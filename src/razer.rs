use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use hidapi::{HidApi, HidDevice, HidError};

use crate::logitech::DeviceBattery;

const RAZER_VID: u16 = 0x1532;
const RAZER_REPORT_LEN: usize = 90;
const HID_PACKET_LEN: usize = RAZER_REPORT_LEN + 1; // 선두 Report ID(0x00) 포함

const STATUS_NEW_COMMAND: u8 = 0x00;
const STATUS_BUSY: u8 = 0x01;
const STATUS_SUCCESS: u8 = 0x02;
const STATUS_NO_RESPONSE: u8 = 0x04;

const CMD_CLASS_POWER: u8 = 0x07;
const CMD_GET_BATTERY: u8 = 0x80;
const CMD_GET_CHARGING: u8 = 0x84;

// 최신 무선 마우스(0x1F) → 구형 무선(0x3F) → 레거시(0xFF) 순으로 탐색
const CANDIDATE_TX_IDS: &[u8] = &[0x1F, 0x3F, 0xFF];

const RESPONSE_WAIT: Duration = Duration::from_millis(35);
const RETRY_DELAY: Duration = Duration::from_millis(35);
const MAX_BUSY_RETRIES: usize = 3;
const MAX_READ_RETRIES: usize = 3;
const MAX_CONSECUTIVE_FAILURES: u8 = 3;

#[derive(Debug, PartialEq, Eq)]
enum RazerError {
    Io,
    Offline,
    Protocol,
}

impl From<HidError> for RazerError {
    fn from(_: HidError) -> Self {
        Self::Io
    }
}

#[derive(Default)]
struct BatteryCache {
    last_battery: Option<(u8, bool)>,
    consecutive_failures: u8,
}

impl BatteryCache {
    /// 폴링 결과를 반영해 (표시할 배터리 값, 기기 유지 여부)를 반환
    fn apply(&mut self, outcome: Result<(u8, bool), RazerError>) -> (Option<(u8, bool)>, bool) {
        match outcome {
            Ok(reading) => {
                self.last_battery = Some(reading);
                self.consecutive_failures = 0;
                (Some(reading), true)
            }
            Err(RazerError::Io) => (None, false),
            Err(RazerError::Offline | RazerError::Protocol) => {
                // Synapse 동시 통신 등으로 일시 실패한 경우 직전 정상 값을 유지
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                if self.consecutive_failures < MAX_CONSECUTIVE_FAILURES {
                    (self.last_battery, true)
                } else {
                    (None, false)
                }
            }
        }
    }
}

struct OpenedRazerDevice {
    id: Arc<str>,
    name: Arc<str>,
    device_key: (u16, String),
    hid: HidDevice,
    tx_id: u8,
    cache: BatteryCache,
}

/// 연결된 Razer 무선 기기(90바이트 HID Feature Report 프로토콜) 탐색 및 배터리 조회 매니저
#[derive(Default)]
pub struct RazerManager {
    devices: HashMap<String, OpenedRazerDevice>,
}

impl RazerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scan(&mut self, api: &mut HidApi) {
        let mut seen_paths = HashSet::new();
        let mut tracked_keys: HashSet<(u16, String)> = self
            .devices
            .values()
            .map(|d| d.device_key.clone())
            .collect();

        for info in api.device_list() {
            if !is_razer_candidate_interface(
                info.vendor_id(),
                info.usage_page(),
                info.usage(),
                info.interface_number(),
            ) {
                continue;
            }

            let path = info.path().to_string_lossy().into_owned();
            if !seen_paths.insert(path.clone()) {
                continue;
            }

            if self.devices.contains_key(&path) {
                continue;
            }

            let serial = info.serial_number().unwrap_or("").to_string();
            let device_key = (info.product_id(), serial);
            if tracked_keys.contains(&device_key) {
                continue;
            }

            let Ok(hid) = info.open_device(api) else {
                continue;
            };

            let Some(tx_id) = probe_transaction_id(&hid) else {
                continue;
            };

            let name = info
                .product_string()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Razer")
                .to_string();

            let id = Arc::from(format!("razer:{:04X}:{path}", info.product_id()));
            tracked_keys.insert(device_key.clone());
            self.devices.insert(
                path,
                OpenedRazerDevice {
                    id,
                    name: Arc::from(name),
                    device_key,
                    hid,
                    tx_id,
                    cache: BatteryCache::default(),
                },
            );
        }

        // 물리적으로 분리된 인터페이스 정리
        self.devices.retain(|path, _| seen_paths.contains(path));
    }

    pub fn read_all(&mut self) -> Vec<DeviceBattery> {
        let mut results = Vec::new();
        let mut dead_paths = Vec::new();

        for (path, dev) in &mut self.devices {
            let outcome = read_battery_and_charging_with_retry(&dev.hid, dev.tx_id);
            let (reading, keep_alive) = dev.cache.apply(outcome);
            if let Some((percentage, is_charging)) = reading {
                results.push(DeviceBattery {
                    id: dev.id.clone(),
                    name: dev.name.clone(),
                    percentage,
                    is_charging,
                });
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

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }
}

fn is_razer_candidate_interface(
    vid: u16,
    usage_page: u16,
    usage: u16,
    interface_number: i32,
) -> bool {
    vid == RAZER_VID
        && (usage_page == 0xFF00
            || (usage_page == 0x0001 && usage == 0x0002)
            || interface_number == 0)
}

fn probe_transaction_id(hid: &HidDevice) -> Option<u8> {
    CANDIDATE_TX_IDS
        .iter()
        .copied()
        .find(|&tx_id| read_battery_level(hid, tx_id).is_ok())
}

fn read_battery_and_charging_with_retry(
    hid: &HidDevice,
    tx_id: u8,
) -> Result<(u8, bool), RazerError> {
    let mut last_err = RazerError::Offline;
    for attempt in 0..MAX_READ_RETRIES {
        match read_battery_and_charging(hid, tx_id) {
            Ok(reading) => return Ok(reading),
            Err(RazerError::Io) => return Err(RazerError::Io),
            Err(e) => {
                last_err = e;
                if attempt + 1 < MAX_READ_RETRIES {
                    thread::sleep(RETRY_DELAY);
                }
            }
        }
    }
    Err(last_err)
}

fn read_battery_and_charging(hid: &HidDevice, tx_id: u8) -> Result<(u8, bool), RazerError> {
    let percentage = read_battery_level(hid, tx_id)?;
    let is_charging = read_charging_status(hid, tx_id).unwrap_or(false);
    Ok((percentage, is_charging))
}

fn read_battery_level(hid: &HidDevice, tx_id: u8) -> Result<u8, RazerError> {
    let resp = send_razer_command(hid, tx_id, CMD_CLASS_POWER, CMD_GET_BATTERY, 0x02)?;
    let raw = resp[9];
    if raw == 0 {
        // 무선 마우스 전원 꺼짐/절전 시 동글이 0을 반환하는 경우 오프라인 처리
        return Err(RazerError::Offline);
    }
    Ok(raw_battery_to_percentage(raw))
}

fn read_charging_status(hid: &HidDevice, tx_id: u8) -> Result<bool, RazerError> {
    let resp = send_razer_command(hid, tx_id, CMD_CLASS_POWER, CMD_GET_CHARGING, 0x02)?;
    Ok(resp[9] == 0x01)
}

fn send_razer_command(
    hid: &HidDevice,
    tx_id: u8,
    command_class: u8,
    command_id: u8,
    data_size: u8,
) -> Result<[u8; RAZER_REPORT_LEN], RazerError> {
    let req = build_report(tx_id, command_class, command_id, data_size);
    let mut send_buf = [0u8; HID_PACKET_LEN];
    send_buf[0] = 0x00;
    send_buf[1..].copy_from_slice(&req);

    hid.send_feature_report(&send_buf)?;

    let mut recv_buf = [0u8; HID_PACKET_LEN];
    for _ in 0..MAX_BUSY_RETRIES {
        thread::sleep(RESPONSE_WAIT);
        recv_buf.fill(0);
        recv_buf[0] = 0x00;

        let n = hid.get_feature_report(&mut recv_buf)?;
        if n < RAZER_REPORT_LEN {
            return Err(RazerError::Protocol);
        }

        // OS/hidapi에 따라 Report ID(0x00)가 포함되거나(91바이트) 제외(90바이트)될 수 있음
        let report_slice = if n >= HID_PACKET_LEN {
            &recv_buf[1..HID_PACKET_LEN]
        } else {
            &recv_buf[..RAZER_REPORT_LEN]
        };
        let mut report = [0u8; RAZER_REPORT_LEN];
        report.copy_from_slice(report_slice);

        match report[0] {
            STATUS_BUSY => continue,
            STATUS_NO_RESPONSE => return Err(RazerError::Offline),
            STATUS_SUCCESS => {
                if validate_response(&report, command_class, command_id) {
                    return Ok(report);
                }
                return Err(RazerError::Protocol);
            }
            _ => return Err(RazerError::Protocol),
        }
    }

    Err(RazerError::Offline)
}

fn build_report(
    tx_id: u8,
    command_class: u8,
    command_id: u8,
    data_size: u8,
) -> [u8; RAZER_REPORT_LEN] {
    let mut report = [0u8; RAZER_REPORT_LEN];
    report[0] = STATUS_NEW_COMMAND;
    report[1] = tx_id;
    report[5] = data_size;
    report[6] = command_class;
    report[7] = command_id;
    report[88] = calculate_crc(&report);
    report
}

fn calculate_crc(report: &[u8; RAZER_REPORT_LEN]) -> u8 {
    report[2..88].iter().fold(0u8, |acc, &b| acc ^ b)
}

fn validate_response(report: &[u8; RAZER_REPORT_LEN], command_class: u8, command_id: u8) -> bool {
    report[0] == STATUS_SUCCESS
        && report[6] == command_class
        && report[7] == command_id
        && calculate_crc(report) == report[88]
}

fn raw_battery_to_percentage(raw: u8) -> u8 {
    (((raw as u16 * 100) + 127) / 255).min(100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_razer_report_with_crc() {
        let report = build_report(0x1F, CMD_CLASS_POWER, CMD_GET_BATTERY, 0x02);
        assert_eq!(report[0], STATUS_NEW_COMMAND);
        assert_eq!(report[1], 0x1F);
        assert_eq!(report[5], 0x02);
        assert_eq!(report[6], CMD_CLASS_POWER);
        assert_eq!(report[7], CMD_GET_BATTERY);
        assert_eq!(report[88], 0x02 ^ CMD_CLASS_POWER ^ CMD_GET_BATTERY);
        assert_eq!(calculate_crc(&report), report[88]);
    }

    #[test]
    fn validates_response_and_converts_raw_battery() {
        let mut resp = build_report(0x1F, CMD_CLASS_POWER, CMD_GET_BATTERY, 0x02);
        resp[0] = STATUS_SUCCESS;
        resp[9] = 204; // 80%
        resp[88] = calculate_crc(&resp);

        assert!(validate_response(&resp, CMD_CLASS_POWER, CMD_GET_BATTERY));
        assert!(!validate_response(&resp, CMD_CLASS_POWER, CMD_GET_CHARGING));

        assert_eq!(raw_battery_to_percentage(255), 100);
        assert_eq!(raw_battery_to_percentage(204), 80);
        assert_eq!(raw_battery_to_percentage(128), 50);
        assert_eq!(raw_battery_to_percentage(1), 0);
    }

    #[test]
    fn matches_razer_candidate_interfaces() {
        assert!(is_razer_candidate_interface(RAZER_VID, 0x0001, 0x0002, 0));
        assert!(is_razer_candidate_interface(RAZER_VID, 0xFF00, 0x0002, 2));
        assert!(!is_razer_candidate_interface(RAZER_VID, 0x0001, 0x0006, 1));
        assert!(!is_razer_candidate_interface(0x046D, 0xFF00, 0x0002, 0));
    }

    #[test]
    fn retains_last_battery_on_transient_failures_until_threshold() {
        let mut cache = BatteryCache::default();

        assert_eq!(cache.apply(Ok((76, false))), (Some((76, false)), true));
        // 1~2회 일시 충돌은 직전 정상 값 유지
        assert_eq!(
            cache.apply(Err(RazerError::Protocol)),
            (Some((76, false)), true)
        );
        assert_eq!(
            cache.apply(Err(RazerError::Offline)),
            (Some((76, false)), true)
        );
        // 중간에 다시 성공하면 실패 카운터 초기화
        assert_eq!(cache.apply(Ok((75, true))), (Some((75, true)), true));

        // 3회 연속 실패 시 오프라인으로 판단해 제거
        assert_eq!(
            cache.apply(Err(RazerError::Offline)),
            (Some((75, true)), true)
        );
        assert_eq!(
            cache.apply(Err(RazerError::Offline)),
            (Some((75, true)), true)
        );
        assert_eq!(cache.apply(Err(RazerError::Offline)), (None, false));

        // 물리적 분리(Io)는 즉시 제거
        assert_eq!(cache.apply(Ok((50, false))), (Some((50, false)), true));
        assert_eq!(cache.apply(Err(RazerError::Io)), (None, false));
    }

    #[test]
    #[ignore = "실제 연결된 Razer 무선 마우스 배터리 조회 수동 테스트 (cargo test probe_real_razer -- --ignored --nocapture)"]
    fn probe_real_razer_devices() {
        let mut api = HidApi::new().expect("HidApi 초기화 실패");
        let mut manager = RazerManager::new();
        manager.scan(&mut api);
        let devices = manager.read_all();
        println!("감지된 Razer 기기: {devices:?}");
        assert!(
            !devices.is_empty(),
            "연결된 Razer 무선 기기를 찾지 못했습니다 (macOS에서는 '개인정보 보호 및 보안 → 입력 모니터링' 권한이 필요합니다)"
        );
    }
}
