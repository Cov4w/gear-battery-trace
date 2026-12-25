use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::Arc;
use std::time::Duration;

use hidapi::{DeviceInfo, HidApi, HidDevice};

use crate::device::{
    BatteryCache, BatteryProvider, DeviceBattery, PULSAR_VID, product_name_or, retry_transient,
};

const PULSAR_USAGE_PAGE: u16 = 0xFF02;
const PULSAR_USAGE: u16 = 0x02;
const REPORT_ID: u8 = 0x08;
const CMD_BATTERY: u8 = 0x04;
const REPORT_LEN: usize = 17;
const CHECKSUM_SEED: u8 = 0x55;
const READ_TIMEOUT_MS: i32 = 250;
const MAX_READ_FRAMES: usize = 8;
const QUERY_MAX_ATTEMPTS: usize = 3;
const QUERY_RETRY_DELAY: Duration = Duration::from_millis(35);
const MAX_CONSECUTIVE_FAILURES: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PulsarError {
    Io,
    Protocol,
    Offline,
}

struct OpenedPulsarDevice {
    id: Arc<str>,
    name: Arc<str>,
    hid: HidDevice,
    cache: BatteryCache,
}

/// Pulsar 무선 마우스(VID 0x3710, 17바이트 Report ID 0x08) 탐색 및 배터리 조회 매니저
#[derive(Default)]
pub struct PulsarManager {
    devices: HashMap<CString, OpenedPulsarDevice>,
}

impl PulsarManager {
    pub fn new() -> Self {
        Self::default()
    }
}

impl BatteryProvider for PulsarManager {
    fn scan(&mut self, api: &HidApi) {
        let mut seen_paths = HashSet::new();
        let mut candidates: Vec<&DeviceInfo> = api
            .device_list()
            .filter(|info| {
                is_pulsar_candidate_interface(
                    info.vendor_id(),
                    info.usage_page(),
                    info.usage(),
                    info.interface_number(),
                )
            })
            .collect();
        candidates.sort_by(|a, b| a.path().cmp(b.path()));

        for info in candidates {
            let path = info.path().to_owned();
            if !seen_paths.insert(path.clone()) || self.devices.contains_key(&path) {
                continue;
            }

            let Ok(hid) = info.open_device(api) else {
                continue;
            };

            let name = product_name_or(info, "Pulsar Wireless Mouse");
            let id = format!(
                "pulsar:{:04x}:{:04x}:{}",
                info.vendor_id(),
                info.product_id(),
                path.to_string_lossy()
            );

            self.devices.insert(
                path,
                OpenedPulsarDevice {
                    id: Arc::from(id),
                    name: Arc::from(name),
                    hid,
                    cache: BatteryCache::new(MAX_CONSECUTIVE_FAILURES),
                },
            );
        }

        // 물리적으로 분리된 인터페이스 정리
        self.devices.retain(|path, _| seen_paths.contains(path));
    }

    fn read_all(&mut self) -> Vec<DeviceBattery> {
        let mut results = Vec::new();
        let mut dead_paths = Vec::new();

        for (path, dev) in &mut self.devices {
            let (reading, keep_alive) = dev
                .cache
                .apply_result(query_battery_with_retry(&dev.hid), |e| {
                    matches!(e, PulsarError::Io)
                });
            if let Some((percentage, is_charging)) = reading {
                results.push(DeviceBattery::new(
                    dev.id.clone(),
                    dev.name.clone(),
                    percentage,
                    is_charging,
                ));
            }
            if !keep_alive {
                dead_paths.push(path.clone());
            }
        }

        for path in dead_paths {
            self.devices.remove(&path);
        }

        results.sort_by(|a, b| a.id.cmp(&b.id));
        results
    }

    fn device_count(&self) -> usize {
        self.devices.len()
    }
}

fn is_pulsar_candidate_interface(
    vid: u16,
    usage_page: u16,
    usage: u16,
    interface_number: i32,
) -> bool {
    if vid != PULSAR_VID {
        return false;
    }
    // macOS / Windows: 17바이트 Report ID 0x08이 속한 벤더 컬렉션(0xFF02 / 0x02)
    // Linux hidraw 등 usage_page가 0으로 내려오는 환경은 Interface 1 폴백
    (usage_page == PULSAR_USAGE_PAGE && usage == PULSAR_USAGE)
        || (usage_page == 0 && interface_number == 1)
}

fn calc_checksum(payload_without_checksum: &[u8]) -> u8 {
    let sum = payload_without_checksum
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    CHECKSUM_SEED.wrapping_sub(sum)
}

fn build_battery_request() -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_BATTERY;
    pkt[REPORT_LEN - 1] = calc_checksum(&pkt[..REPORT_LEN - 1]);
    pkt
}

fn drain_input_buffer(hid: &HidDevice) {
    let mut junk = [0u8; 64];
    for _ in 0..8 {
        match hid.read_timeout(&mut junk, 0) {
            Ok(n) if n > 0 => continue,
            _ => break,
        }
    }
}

fn query_battery_with_retry(hid: &HidDevice) -> Result<(u8, bool), PulsarError> {
    retry_transient(
        QUERY_MAX_ATTEMPTS,
        QUERY_RETRY_DELAY,
        |e| matches!(e, PulsarError::Io),
        || query_battery_once(hid),
    )
}

fn query_battery_once(hid: &HidDevice) -> Result<(u8, bool), PulsarError> {
    drain_input_buffer(hid);
    let req = build_battery_request();
    hid.write(&req).map_err(|_| PulsarError::Io)?;

    let mut resp = [0u8; 64];
    for _ in 0..MAX_READ_FRAMES {
        let n = hid
            .read_timeout(&mut resp, READ_TIMEOUT_MS)
            .map_err(|_| PulsarError::Io)?;
        if n == 0 {
            return Err(PulsarError::Offline);
        }
        if n >= REPORT_LEN && resp[0] == REPORT_ID && resp[1] == CMD_BATTERY {
            return parse_battery_response(&resp[..REPORT_LEN]);
        }
    }

    Err(PulsarError::Protocol)
}

fn parse_battery_response(resp: &[u8]) -> Result<(u8, bool), PulsarError> {
    if resp.len() < REPORT_LEN
        || resp[0] != REPORT_ID
        || resp[1] != CMD_BATTERY
        || resp[2] != 0x00
    {
        return Err(PulsarError::Protocol);
    }

    if resp[REPORT_LEN - 1] != calc_checksum(&resp[..REPORT_LEN - 1]) {
        return Err(PulsarError::Protocol);
    }

    let percentage = resp[6];
    let charging_raw = resp[7];

    // 마우스가 절전·미연결 상태면 0%가 내려옴
    if percentage == 0 || percentage > 100 || charging_raw > 1 {
        return Err(PulsarError::Offline);
    }

    Ok((percentage, charging_raw == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pulsar_candidate_interfaces() {
        assert!(is_pulsar_candidate_interface(PULSAR_VID, 0xFF02, 0x02, 1));
        assert!(is_pulsar_candidate_interface(PULSAR_VID, 0x0000, 0x00, 1));
        assert!(!is_pulsar_candidate_interface(PULSAR_VID, 0x0001, 0x02, 0));
        assert!(!is_pulsar_candidate_interface(PULSAR_VID, 0xFF04, 0x02, 1));
        assert!(!is_pulsar_candidate_interface(0x046D, 0xFF02, 0x02, 1));
    }

    #[test]
    fn builds_valid_17byte_battery_request() {
        let pkt = build_battery_request();
        assert_eq!(pkt[0], 0x08);
        assert_eq!(pkt[1], 0x04);
        assert_eq!(pkt[16], 0x49); // 0x55 - (0x08 + 0x04) = 0x49
    }

    #[test]
    fn parses_valid_response_and_rejects_invalid_or_offline() {
        let mut resp = [0u8; REPORT_LEN];
        resp[0] = 0x08;
        resp[1] = 0x04;
        resp[5] = 0x02;
        resp[6] = 87;
        resp[7] = 1;
        resp[8] = 0x0F;
        resp[9] = 0xF0;
        resp[16] = calc_checksum(&resp[..16]);

        assert_eq!(parse_battery_response(&resp), Ok((87, true)));

        // 오프라인(0%) 거부
        let mut offline = resp;
        offline[6] = 0;
        offline[16] = calc_checksum(&offline[..16]);
        assert_eq!(parse_battery_response(&offline), Err(PulsarError::Offline));

        // 에러 상태 바이트(Byte 2 != 0) 거부
        let mut nack = resp;
        nack[2] = 0x01;
        nack[16] = calc_checksum(&nack[..16]);
        assert_eq!(parse_battery_response(&nack), Err(PulsarError::Protocol));

        // 체크섬 불일치 거부
        let mut bad_crc = resp;
        bad_crc[16] ^= 0xFF;
        assert_eq!(parse_battery_response(&bad_crc), Err(PulsarError::Protocol));
    }

    #[test]
    #[ignore = "실제 연결된 Pulsar 무선 마우스 배터리 조회 수동 테스트 (cargo test probe_real_pulsar -- --ignored --nocapture)"]
    fn probe_real_pulsar_devices() {
        let api = crate::device::open_hid_api().expect("HidApi 초기화 실패");
        let mut mgr = PulsarManager::new();
        mgr.scan(&api);
        let batteries = mgr.read_all();
        println!(
            "PulsarManager 조회 결과 ({}대): {batteries:?}",
            batteries.len()
        );
    }
}
