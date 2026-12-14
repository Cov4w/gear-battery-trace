use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice, HidError};

const LOGITECH_VID: u16 = 0x046D;

// HID++ 2.0 Long Report 인터페이스 Usage Page / Usage
const HIDPP_USAGE_PAGE_LEGACY: u16 = 0xFF00;
const HIDPP_USAGE_LONG_LEGACY: u16 = 0x0002;
const HIDPP_USAGE_PAGE_MODERN: u16 = 0xFF43;
const HIDPP_USAGE_LONG_MODERN: u16 = 0x0202;

const REPORT_ID_SHORT: u8 = 0x10;
const REPORT_ID_LONG: u8 = 0x11;
const DIRECT_DEVICE_INDEX: u8 = 0xFF;
const RECEIVER_SLOTS: std::ops::RangeInclusive<u8> = 0x01..=0x06;

// 응답 패킷 식별용 Software ID (1..=15)
const SW_ID: u8 = 0x0A;

// HID++ 2.0 Feature IDs
const FEATURE_DEVICE_NAME: u16 = 0x0005;
const FEATURE_BATTERY_STATUS: u16 = 0x1000;
const FEATURE_BATTERY_VOLTAGE: u16 = 0x1001;
const FEATURE_UNIFIED_BATTERY: u16 = 0x1004;

const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const READ_TIMEOUT: Duration = Duration::from_millis(1000);

/// 외부(main, UI, tray, notifier)에 전달할 단일 기기 배터리 정보
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceBattery {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub percentage: u8,
    pub is_charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatteryProtocol {
    Unified(u8), // 0x1004
    Status(u8),  // 0x1000
    Voltage(u8), // 0x1001
}

struct LogicalDevice {
    id: Arc<str>,
    device_index: u8,
    name: Arc<str>,
    battery_protocol: BatteryProtocol,
}

struct OpenedInterface {
    hid: HidDevice,
    fallback_name: String,
    is_direct: bool,
    devices: Vec<LogicalDevice>,
}

/// 연결된 모든 로지텍 HID++ 2.0 기기를 탐색하고 배터리를 읽는 매니저
pub struct LogitechManager {
    interfaces: HashMap<String, OpenedInterface>,
}

impl LogitechManager {
    pub fn new() -> Self {
        Self {
            interfaces: HashMap::new(),
        }
    }

    /// 현재 시스템의 로지텍 HID++ 인터페이스를 스캔해 새 기기를 등록
    pub fn scan(&mut self, api: &mut HidApi) {
        let _ = api.refresh_devices();

        let mut seen_paths = HashSet::new();

        for info in api.device_list() {
            if !is_logitech_hidpp_interface(info.vendor_id(), info.usage_page(), info.usage()) {
                continue;
            }

            let path = info.path().to_string_lossy().into_owned();
            if !seen_paths.insert(path.clone()) {
                continue;
            }

            // 이미 열려 있는 수신기라면 새로 깨어난 슬롯만 추가 탐색
            if let Some(iface) = self.interfaces.get_mut(&path) {
                if !iface.is_direct {
                    probe_receiver_slots(&path, iface);
                }
                continue;
            }

            let Ok(hid) = info.open_device(api) else {
                continue;
            };

            let fallback_name = info
                .product_string()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Logitech")
                .to_string();

            let mut iface = OpenedInterface {
                hid,
                fallback_name,
                is_direct: false,
                devices: Vec::new(),
            };

            // 1. 유선 직결 / 블루투스(0xFF) 우선 탐색
            if let Some(dev) = probe_slot(&path, &iface.hid, DIRECT_DEVICE_INDEX, &iface.fallback_name) {
                iface.is_direct = true;
                iface.devices.push(dev);
            } else {
                // 2. 수신기 슬롯(0x01..=0x06) 탐색 (Unifying, Bolt, LIGHTSPEED 등)
                probe_receiver_slots(&path, &mut iface);
            }

            if !iface.devices.is_empty() {
                self.interfaces.insert(path, iface);
            }
        }

        // 물리적으로 분리된 인터페이스 정리
        self.interfaces.retain(|path, _| seen_paths.contains(path));
    }

    /// 등록된 모든 기기의 배터리 정보를 읽어 정렬된 목록으로 반환
    pub fn read_all(&mut self) -> Vec<DeviceBattery> {
        let mut results = Vec::new();
        let mut dead_interfaces = Vec::new();

        for (path, iface) in &mut self.interfaces {
            let mut alive_devices = Vec::with_capacity(iface.devices.len());
            let mut any_write_error = false;

            for dev in iface.devices.drain(..) {
                match read_device_battery(&iface.hid, &dev) {
                    Ok((percentage, is_charging)) => {
                        results.push(DeviceBattery {
                            id: dev.id.clone(),
                            name: dev.name.clone(),
                            percentage,
                            is_charging,
                        });
                        alive_devices.push(dev);
                    }
                    Err(HidppError::Io) => {
                        any_write_error = true;
                    }
                    Err(_) => {
                        // 절전 진입·전원 꺼짐 등: 목록에서 제외하고 다음 스캔 때 재탐색
                    }
                }
            }

            iface.devices = alive_devices;
            if any_write_error || iface.devices.is_empty() {
                dead_interfaces.push(path.clone());
            }
        }

        for path in dead_interfaces {
            self.interfaces.remove(&path);
        }

        results.sort_by(|a, b| a.id.cmp(&b.id));
        results
    }

    pub fn device_count(&self) -> usize {
        self.interfaces.values().map(|i| i.devices.len()).sum()
    }
}

#[derive(Debug)]
enum HidppError {
    Io,
    ProtocolError,
    Timeout,
}

impl From<HidError> for HidppError {
    fn from(_: HidError) -> Self {
        Self::Io
    }
}

fn is_logitech_hidpp_interface(vid: u16, usage_page: u16, usage: u16) -> bool {
    vid == LOGITECH_VID
        && ((usage_page == HIDPP_USAGE_PAGE_LEGACY && usage == HIDPP_USAGE_LONG_LEGACY)
            || (usage_page == HIDPP_USAGE_PAGE_MODERN && usage == HIDPP_USAGE_LONG_MODERN))
}

fn probe_receiver_slots(path: &str, iface: &mut OpenedInterface) {
    for slot in RECEIVER_SLOTS {
        if iface.devices.iter().any(|d| d.device_index == slot) {
            continue;
        }
        if let Some(dev) = probe_slot(path, &iface.hid, slot, &iface.fallback_name) {
            iface.devices.push(dev);
        }
    }
}

fn probe_slot(
    path: &str,
    hid: &HidDevice,
    device_index: u8,
    fallback_name: &str,
) -> Option<LogicalDevice> {
    // IRoot::getProtocolVersion (feature 0x00, func 0x01)으로 HID++ 2.0 이상 기기인지 확인
    let ping = send_hidpp(hid, device_index, 0x00, 0x01, &[0x00, 0x00, 0xAA], PROBE_TIMEOUT).ok()?;
    if ping[4] < 2 {
        return None;
    }

    let battery_protocol = detect_battery_protocol(hid, device_index)?;
    let name = read_device_name(hid, device_index)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());

    Some(LogicalDevice {
        id: Arc::from(format!("{path}#{device_index:02X}")),
        device_index,
        name: Arc::from(name),
        battery_protocol,
    })
}

fn detect_battery_protocol(hid: &HidDevice, device_index: u8) -> Option<BatteryProtocol> {
    if let Ok(Some(idx)) = find_feature_index(hid, device_index, FEATURE_UNIFIED_BATTERY) {
        return Some(BatteryProtocol::Unified(idx));
    }
    if let Ok(Some(idx)) = find_feature_index(hid, device_index, FEATURE_BATTERY_STATUS) {
        return Some(BatteryProtocol::Status(idx));
    }
    if let Ok(Some(idx)) = find_feature_index(hid, device_index, FEATURE_BATTERY_VOLTAGE) {
        return Some(BatteryProtocol::Voltage(idx));
    }
    None
}

fn find_feature_index(
    hid: &HidDevice,
    device_index: u8,
    feature_id: u16,
) -> Result<Option<u8>, HidppError> {
    let high = (feature_id >> 8) as u8;
    let low = (feature_id & 0xFF) as u8;
    let resp = send_hidpp(hid, device_index, 0x00, 0x00, &[high, low], PROBE_TIMEOUT)?;

    if resp[4] == 0 {
        Ok(None)
    } else {
        Ok(Some(resp[4]))
    }
}

fn read_device_name(hid: &HidDevice, device_index: u8) -> Option<String> {
    let feature_idx = find_feature_index(hid, device_index, FEATURE_DEVICE_NAME).ok()??;
    let count_resp = send_hidpp(hid, device_index, feature_idx, 0x00, &[], PROBE_TIMEOUT).ok()?;
    let total_len = count_resp[4] as usize;
    if total_len == 0 || total_len > 64 {
        return None;
    }

    let mut bytes = Vec::with_capacity(total_len);
    while bytes.len() < total_len {
        let offset = bytes.len() as u8;
        let chunk = send_hidpp(hid, device_index, feature_idx, 0x01, &[offset], PROBE_TIMEOUT).ok()?;
        let remaining = total_len - bytes.len();
        let take = remaining.min(16);
        bytes.extend_from_slice(&chunk[4..4 + take]);
    }

    let name = String::from_utf8_lossy(&bytes)
        .trim_matches('\0')
        .trim()
        .to_string();
    Some(name)
}

fn read_device_battery(hid: &HidDevice, dev: &LogicalDevice) -> Result<(u8, bool), HidppError> {
    match dev.battery_protocol {
        BatteryProtocol::Unified(idx) => {
            let resp = send_hidpp(hid, dev.device_index, idx, 0x01, &[], READ_TIMEOUT)?;
            Ok(parse_unified_battery(&resp))
        }
        BatteryProtocol::Status(idx) => {
            let resp = send_hidpp(hid, dev.device_index, idx, 0x00, &[], READ_TIMEOUT)?;
            Ok(parse_battery_status(&resp))
        }
        BatteryProtocol::Voltage(idx) => {
            let resp = send_hidpp(hid, dev.device_index, idx, 0x00, &[], READ_TIMEOUT)?;
            Ok(parse_battery_voltage(&resp))
        }
    }
}

/// HID++ 2.0 Long 패킷 송수신 (비동기 알림 패킷은 건너뛰고 내 요청의 응답만 수신)
fn send_hidpp(
    device: &HidDevice,
    device_index: u8,
    feature_index: u8,
    function_id: u8,
    params: &[u8],
    timeout: Duration,
) -> Result<[u8; 20], HidppError> {
    let func_and_sw = (function_id << 4) | (SW_ID & 0x0F);

    let mut req = [0u8; 20];
    req[0] = REPORT_ID_LONG;
    req[1] = device_index;
    req[2] = feature_index;
    req[3] = func_and_sw;

    for (i, &byte) in params.iter().take(16).enumerate() {
        req[4 + i] = byte;
    }

    device.write(&req)?;

    let deadline = Instant::now() + timeout;
    let mut resp = [0u8; 20];

    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(HidppError::Timeout);
        };
        let wait_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;

        resp.fill(0);
        let n = device.read_timeout(&mut resp, wait_ms)?;
        if n == 0 {
            return Err(HidppError::Timeout);
        }

        if (resp[0] != REPORT_ID_LONG && resp[0] != REPORT_ID_SHORT) || resp[1] != device_index {
            continue;
        }

        // HID++ 1.0 에러 응답 (예: 빈 슬롯 / 오프라인 기기)
        if resp[0] == REPORT_ID_SHORT && resp[2] == 0x8F {
            return Err(HidppError::ProtocolError);
        }

        // HID++ 2.0 에러 응답
        if resp[2] == 0xFF && resp[3] == feature_index && resp[4] == func_and_sw {
            return Err(HidppError::ProtocolError);
        }

        // 정상 응답 매칭
        if resp[2] == feature_index && resp[3] == func_and_sw {
            return Ok(resp);
        }
    }
}

/// 0x1004 Unified Battery 응답 파싱
fn parse_unified_battery(resp: &[u8; 20]) -> (u8, bool) {
    let soc = resp[4];
    let percentage = if soc > 0 {
        soc.min(100)
    } else {
        // state_of_charge 미지원 시 battery_level 비트마스크 폴백
        let level_mask = resp[5];
        if (level_mask & 0x08) != 0 {
            100
        } else if (level_mask & 0x04) != 0 {
            70
        } else if (level_mask & 0x02) != 0 {
            25
        } else if (level_mask & 0x01) != 0 {
            5
        } else {
            0
        }
    };
    let is_charging = matches!(resp[6], 1..=4);
    (percentage, is_charging)
}

/// 0x1000 Battery Status 응답 파싱
fn parse_battery_status(resp: &[u8; 20]) -> (u8, bool) {
    let percentage = resp[4].min(100);
    let is_charging = matches!(resp[6], 1..=4);
    (percentage, is_charging)
}

/// 0x1001 Battery Voltage 응답 파싱
fn parse_battery_voltage(resp: &[u8; 20]) -> (u8, bool) {
    let mv = u16::from_be_bytes([resp[4], resp[5]]);
    let flags = resp[6];
    let is_charging = (flags & 0x80) != 0;
    let percentage = voltage_mv_to_percentage(mv);
    (percentage, is_charging)
}

/// 로지텍 Li-ion 배터리 전압(mV) → 잔량(%) 선형 보간 변환
fn voltage_mv_to_percentage(mv: u16) -> u8 {
    // Solaar / Linux hid-logitech-hidpp 표준 방전 곡선 기준
    const CURVE: &[(u16, u8)] = &[
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3646, 5),
        (3500, 0),
    ];

    if mv >= CURVE[0].0 {
        return 100;
    }
    if mv <= CURVE[CURVE.len() - 1].0 {
        return 0;
    }

    for pair in CURVE.windows(2) {
        let (v_hi, p_hi) = pair[0];
        let (v_lo, p_lo) = pair[1];
        if mv <= v_hi && mv >= v_lo {
            let span = (v_hi - v_lo) as u32;
            let pos = (mv - v_lo) as u32;
            let pct = p_lo as u32 + (pos * (p_hi - p_lo) as u32 + span / 2) / span;
            return pct.min(100) as u8;
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unified_battery_soc_and_charging() {
        let mut resp = [0u8; 20];
        resp[4] = 82;
        resp[6] = 1; // recharging
        assert_eq!(parse_unified_battery(&resp), (82, true));

        resp[4] = 0;
        resp[5] = 0x04; // good level fallback
        resp[6] = 0; // discharging
        assert_eq!(parse_unified_battery(&resp), (70, false));
    }

    #[test]
    fn parses_battery_status_ignores_error_codes_as_charging() {
        let mut resp = [0u8; 20];
        resp[4] = 45;
        resp[6] = 0;
        assert_eq!(parse_battery_status(&resp), (45, false));

        resp[6] = 3; // full (plugged in)
        assert_eq!(parse_battery_status(&resp), (45, true));

        resp[6] = 5; // invalid battery error
        assert_eq!(parse_battery_status(&resp), (45, false));
    }

    #[test]
    fn parses_battery_voltage_and_curve() {
        let mut resp = [0u8; 20];
        let mv: u16 = 3989; // 80%
        resp[4..6].copy_from_slice(&mv.to_be_bytes());
        resp[6] = 0x80; // external power
        assert_eq!(parse_battery_voltage(&resp), (80, true));

        assert_eq!(voltage_mv_to_percentage(4200), 100);
        assert_eq!(voltage_mv_to_percentage(3500), 0);
        assert_eq!(voltage_mv_to_percentage(3200), 0);
    }

    #[test]
    fn matches_logitech_hidpp_interfaces() {
        assert!(is_logitech_hidpp_interface(0x046D, 0xFF00, 0x0002));
        assert!(is_logitech_hidpp_interface(0x046D, 0xFF43, 0x0202));
        assert!(!is_logitech_hidpp_interface(0x046D, 0xFF00, 0x0001));
        assert!(!is_logitech_hidpp_interface(0x1234, 0xFF00, 0x0002));
    }
}
