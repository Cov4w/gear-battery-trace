use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice, HidError};

use crate::device::{
    BatteryCache, BatteryProvider, DeviceBattery, LOGITECH_VID, MAX_DPI, MIN_DPI, product_name_or,
    retry_transient,
};

// HID++ 2.0 Long Report 인터페이스 Usage Page / Usage
const HIDPP_USAGE_PAGE_LEGACY: u16 = 0xFF00;
const HIDPP_USAGE_LONG_LEGACY: u16 = 0x0002;
const HIDPP_USAGE_PAGE_MODERN: u16 = 0xFF43;
const HIDPP_USAGE_LONG_MODERN: u16 = 0x0202;

const REPORT_ID_SHORT: u8 = 0x10;
const REPORT_ID_LONG: u8 = 0x11;
const DIRECT_DEVICE_INDEX: u8 = 0xFF;
const RECEIVER_SLOTS: std::ops::RangeInclusive<u8> = 0x01..=0x06;

// G HUB/Options+가 주로 쓰는 0x01..=0x0A 대역을 피해 0x0B..=0x0F 순환 사용
const SW_ID_MIN: u8 = 0x0B;
const SW_ID_SPAN: u8 = 5; // 0x0B, 0x0C, 0x0D, 0x0E, 0x0F
static NEXT_SW_ID: AtomicU8 = AtomicU8::new(0);

// HID++ 2.0 Root / Error 상수
const ROOT_FEATURE_INDEX: u8 = 0x00;
const FUNC_GET_FEATURE: u8 = 0x00;
const FUNC_GET_PROTOCOL_VERSION: u8 = 0x01;
const HIDPP1_DEVICE_CONNECTION_EVENT: u8 = 0x41;
const HIDPP1_LINK_NOT_ESTABLISHED: u8 = 0x40;
const HIDPP1_ERROR_TAG: u8 = 0x8F;
const HIDPP2_ERROR_FEATURE: u8 = 0xFF;
const HIDPP_ERR_RESOURCE_ERROR: u8 = 0x09; // 무선 기기 오프라인/응답 불가

// HID++ 2.0 Feature IDs
const FEATURE_DEVICE_NAME: u16 = 0x0005;
const FEATURE_BATTERY_STATUS: u16 = 0x1000;
const FEATURE_BATTERY_VOLTAGE: u16 = 0x1001;
const FEATURE_UNIFIED_BATTERY: u16 = 0x1004;
const FEATURE_ADJUSTABLE_DPI: u16 = 0x2201;
const FUNC_GET_SENSOR_DPI: u8 = 0x02;
const FUNC_SET_SENSOR_DPI: u8 = 0x03;

const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const READ_TIMEOUT: Duration = Duration::from_millis(300);
const RETRY_DELAY: Duration = Duration::from_millis(35);
const MAX_BATTERY_RETRIES: usize = 3;
const MAX_CONSECUTIVE_FAILURES: u8 = 1;
const MAX_DRAIN_PACKETS: usize = 64;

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
    dpi_feature: Option<u8>,
    cache: BatteryCache,
}

impl LogicalDevice {
    fn to_battery(&self, percentage: u8, is_charging: bool, dpi: Option<u16>) -> DeviceBattery {
        let mut dev =
            DeviceBattery::new(self.id.clone(), self.name.clone(), percentage, is_charging);
        dev.dpi = dpi;
        dev
    }
}

struct OpenedInterface {
    hid: HidDevice,
    fallback_name: String,
    is_direct: bool,
    devices: Vec<LogicalDevice>,
}

/// 연결된 모든 로지텍 HID++ 2.0 기기를 탐색하고 배터리를 읽는 매니저
#[derive(Default)]
pub struct LogitechManager {
    interfaces: HashMap<String, OpenedInterface>,
}

impl LogitechManager {
    pub fn new() -> Self {
        Self::default()
    }
}

impl BatteryProvider for LogitechManager {
    /// 현재 시스템의 로지텍 HID++ 인터페이스를 스캔해 새 기기를 등록
    fn scan(&mut self, api: &HidApi) {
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

            let fallback_name = product_name_or(info, "Logitech");

            let mut iface = OpenedInterface {
                hid,
                fallback_name,
                is_direct: false,
                devices: Vec::new(),
            };

            // 1. 유선 직결 / 블루투스(0xFF) 우선 탐색
            if let Some(dev) =
                probe_slot(&path, &iface.hid, DIRECT_DEVICE_INDEX, &iface.fallback_name)
            {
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
    fn read_all(&mut self) -> Vec<DeviceBattery> {
        let mut results = Vec::new();
        let mut dead_interfaces = Vec::new();

        for (path, iface) in &mut self.interfaces {
            let mut alive_devices = Vec::with_capacity(iface.devices.len());
            let mut any_write_error = false;

            for mut dev in iface.devices.drain(..) {
                match read_device_battery_with_retry(&iface.hid, &dev) {
                    Ok(reading) => {
                        let (percentage, is_charging) = dev.cache.record_success(reading);
                        let dpi = dev
                            .dpi_feature
                            .and_then(|feat| read_sensor_dpi(&iface.hid, dev.device_index, feat));
                        results.push(dev.to_battery(percentage, is_charging, dpi));
                        alive_devices.push(dev);
                    }
                    Err(HidppError::Io) => {
                        any_write_error = true;
                    }
                    Err(HidppError::DeviceOffline) => {
                        // 수신기가 명시적으로 기기 오프라인(0x09 / 0x41 링크 끊김)을 보고 → 즉시 제외
                    }
                    Err(_) => {
                        // 일시적 타임아웃·충돌 시 허용 횟수 내에서 직전 정상 값 유지
                        let (cached, keep_alive) = dev.cache.record_transient_failure();
                        if keep_alive {
                            if let Some((percentage, is_charging)) = cached {
                                results.push(dev.to_battery(percentage, is_charging, None));
                            }
                            alive_devices.push(dev);
                        }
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

    fn device_count(&self) -> usize {
        self.interfaces.values().map(|i| i.devices.len()).sum()
    }

    fn set_dpi(&mut self, device_id: &str, dpi: u16) -> bool {
        let clamped = dpi.clamp(MIN_DPI, MAX_DPI);
        let [hi, lo] = clamped.to_be_bytes();
        for iface in self.interfaces.values() {
            if let Some(dev) = iface.devices.iter().find(|d| d.id.as_ref() == device_id)
                && let Some(feat) = dev.dpi_feature
            {
                return send_probe(
                    &iface.hid,
                    dev.device_index,
                    feat,
                    FUNC_SET_SENSOR_DPI,
                    &[0x00, hi, lo],
                )
                .is_ok();
            }
        }
        false
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HidppError {
    Io,
    DeviceOffline,
    ProtocolError,
    InvalidData,
    Timeout,
}

impl From<HidError> for HidppError {
    fn from(_: HidError) -> Self {
        Self::Io
    }
}

fn next_sw_id() -> u8 {
    let n = NEXT_SW_ID.fetch_add(1, Ordering::Relaxed);
    SW_ID_MIN + (n % SW_ID_SPAN)
}

fn is_logitech_hidpp_interface(vid: u16, usage_page: u16, usage: u16) -> bool {
    vid == LOGITECH_VID
        && ((usage_page == HIDPP_USAGE_PAGE_LEGACY && usage == HIDPP_USAGE_LONG_LEGACY)
            || (usage_page == HIDPP_USAGE_PAGE_MODERN && usage == HIDPP_USAGE_LONG_MODERN))
}

/// 이전 폴링 사이에 쌓인 HID++ 입력 패킷 비우기
/// - 비우는 도중 대상 기기의 최신 연결 이벤트(0x41)가 '링크 끊김'이면 true 반환
fn drain_input_buffer(device: &HidDevice, device_index: u8) -> bool {
    let mut buf = [0u8; 20];
    let mut saw_disconnect = false;
    for _ in 0..MAX_DRAIN_PACKETS {
        match device.read_timeout(&mut buf, 0) {
            Ok(n) if n > 0 => {
                if let Some(connected) = parse_device_connection_event(&buf, device_index) {
                    saw_disconnect = !connected;
                }
            }
            _ => break,
        }
    }
    saw_disconnect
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
    // IRoot::getProtocolVersion (feature 0x00, func 0x01): ping 에코 바이트(0x5A)까지 검증
    const PING_BYTE: u8 = 0x5A;
    let ping = send_probe(
        hid,
        device_index,
        ROOT_FEATURE_INDEX,
        FUNC_GET_PROTOCOL_VERSION,
        &[0x00, 0x00, PING_BYTE],
    )
    .ok()?;
    if ping[4] < 2 || ping[6] != PING_BYTE {
        return None;
    }

    let battery_protocol = detect_battery_protocol(hid, device_index)?;
    let dpi_feature = find_feature_index(hid, device_index, FEATURE_ADJUSTABLE_DPI)
        .ok()
        .flatten();
    let name = read_device_name(hid, device_index)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());

    Some(LogicalDevice {
        id: Arc::from(format!("{path}#{device_index:02X}")),
        device_index,
        name: Arc::from(name),
        battery_protocol,
        dpi_feature,
        cache: BatteryCache::new(MAX_CONSECUTIVE_FAILURES),
    })
}

fn read_sensor_dpi(hid: &HidDevice, device_index: u8, feature_index: u8) -> Option<u16> {
    let resp = send_probe(
        hid,
        device_index,
        feature_index,
        FUNC_GET_SENSOR_DPI,
        &[0x00],
    )
    .ok()?;
    parse_adjustable_dpi(&resp)
}

fn parse_adjustable_dpi(resp: &[u8]) -> Option<u16> {
    if resp.len() < 7 {
        return None;
    }
    let dpi = u16::from_be_bytes([resp[5], resp[6]]);
    (MIN_DPI..=MAX_DPI).contains(&dpi).then_some(dpi)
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
    let resp = send_probe(
        hid,
        device_index,
        ROOT_FEATURE_INDEX,
        FUNC_GET_FEATURE,
        &[high, low],
    )?;

    if resp[4] == 0 {
        Ok(None)
    } else {
        Ok(Some(resp[4]))
    }
}

fn read_device_name(hid: &HidDevice, device_index: u8) -> Option<String> {
    let feature_idx = find_feature_index(hid, device_index, FEATURE_DEVICE_NAME).ok()??;
    let count_resp = send_probe(hid, device_index, feature_idx, 0x00, &[]).ok()?;
    let total_len = count_resp[4] as usize;
    if total_len == 0 || total_len > 64 {
        return None;
    }

    let mut bytes = Vec::with_capacity(total_len);
    while bytes.len() < total_len {
        let offset = bytes.len() as u8;
        let chunk = send_probe(hid, device_index, feature_idx, 0x01, &[offset]).ok()?;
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

fn read_device_battery_with_retry(
    hid: &HidDevice,
    dev: &LogicalDevice,
) -> Result<(u8, bool), HidppError> {
    retry_transient(
        MAX_BATTERY_RETRIES,
        RETRY_DELAY,
        |err| matches!(err, HidppError::Io | HidppError::DeviceOffline),
        || read_device_battery(hid, dev),
    )
}

fn read_device_battery(hid: &HidDevice, dev: &LogicalDevice) -> Result<(u8, bool), HidppError> {
    match dev.battery_protocol {
        BatteryProtocol::Unified(idx) => {
            let resp = send_battery_query(hid, dev.device_index, idx, 0x01)?;
            parse_unified_battery(&resp).ok_or(HidppError::InvalidData)
        }
        BatteryProtocol::Status(idx) => {
            let resp = send_battery_query(hid, dev.device_index, idx, 0x00)?;
            parse_battery_status(&resp).ok_or(HidppError::InvalidData)
        }
        BatteryProtocol::Voltage(idx) => {
            let resp = send_battery_query(hid, dev.device_index, idx, 0x00)?;
            parse_battery_voltage(&resp).ok_or(HidppError::InvalidData)
        }
    }
}

fn send_probe(
    device: &HidDevice,
    device_index: u8,
    feature_index: u8,
    function_id: u8,
    params: &[u8],
) -> Result<[u8; 20], HidppError> {
    send_hidpp(
        device,
        device_index,
        feature_index,
        function_id,
        params,
        PROBE_TIMEOUT,
        false,
    )
}

fn send_battery_query(
    device: &HidDevice,
    device_index: u8,
    feature_index: u8,
    function_id: u8,
) -> Result<[u8; 20], HidppError> {
    send_hidpp(
        device,
        device_index,
        feature_index,
        function_id,
        &[],
        READ_TIMEOUT,
        true,
    )
}

/// HID++ 2.0 Long 패킷 송수신
/// - 요청 전 버퍼를 비워 G HUB 잔류 패킷 제거
/// - 매 요청마다 SW_ID를 순환해 G HUB 응답과의 충돌 방지
/// - `accept_any_sw_id`가 true면 같은 feature/function의 G HUB 응답·브로드캐스트도 재활용
fn send_hidpp(
    device: &HidDevice,
    device_index: u8,
    feature_index: u8,
    function_id: u8,
    params: &[u8],
    timeout: Duration,
    accept_any_sw_id: bool,
) -> Result<[u8; 20], HidppError> {
    let sw_id = next_sw_id();
    let func_and_sw = (function_id << 4) | (sw_id & 0x0F);

    if drain_input_buffer(device, device_index) && accept_any_sw_id {
        return Err(HidppError::DeviceOffline);
    }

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

        // 수신기의 무선 링크 끊김 알림(0x41) 수신 시 즉시 오프라인 처리
        if parse_device_connection_event(&resp, device_index) == Some(false) {
            return Err(HidppError::DeviceOffline);
        }

        // 내 요청에 대한 HID++ 1.0 에러 응답만 처리 (G HUB의 에러는 무시)
        if is_matching_hidpp1_error(&resp, feature_index, func_and_sw) {
            return Err(classify_hidpp_error(resp[5]));
        }

        // 내 요청에 대한 HID++ 2.0 에러 응답만 처리
        if resp[2] == HIDPP2_ERROR_FEATURE && resp[3] == feature_index && resp[4] == func_and_sw {
            return Err(classify_hidpp_error(resp[5]));
        }

        // 정상 응답 매칭
        if resp[2] == feature_index
            && (resp[3] == func_and_sw || (accept_any_sw_id && (resp[3] >> 4) == function_id))
        {
            return Ok(resp);
        }
    }
}

fn classify_hidpp_error(error_code: u8) -> HidppError {
    if error_code == HIDPP_ERR_RESOURCE_ERROR {
        HidppError::DeviceOffline
    } else {
        HidppError::ProtocolError
    }
}

/// HID++ 1.0 Device Connection(0x41) 알림 파싱: Some(true)=연결됨, Some(false)=링크 끊김
fn parse_device_connection_event(resp: &[u8; 20], device_index: u8) -> Option<bool> {
    if (resp[0] == REPORT_ID_SHORT || resp[0] == REPORT_ID_LONG)
        && resp[1] == device_index
        && resp[2] == HIDPP1_DEVICE_CONNECTION_EVENT
    {
        let link_lost = (resp[4] & HIDPP1_LINK_NOT_ESTABLISHED) != 0;
        Some(!link_lost)
    } else {
        None
    }
}

fn is_matching_hidpp1_error(resp: &[u8; 20], feature_index: u8, func_and_sw: u8) -> bool {
    (resp[0] == REPORT_ID_SHORT || resp[0] == REPORT_ID_LONG)
        && resp[2] == HIDPP1_ERROR_TAG
        && resp[3] == feature_index
        && resp[4] == func_and_sw
}

/// 0x1004 Unified Battery 응답 파싱 (비정상/에러 응답은 None 반환)
fn parse_unified_battery(resp: &[u8; 20]) -> Option<(u8, bool)> {
    let status = resp[6];
    if status >= 5 {
        return None;
    }

    let soc = resp[4];
    let percentage = if (1..=100).contains(&soc) {
        soc
    } else if soc == 0 {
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
            // soc==0 && level_mask==0: 충돌/초기화 전 무효 응답
            return None;
        }
    } else {
        return None;
    };

    let is_charging = matches!(status, 1..=4);
    Some((percentage, is_charging))
}

/// 0x1000 Battery Status 응답 파싱 (비정상 0%/에러 응답은 None 반환)
fn parse_battery_status(resp: &[u8; 20]) -> Option<(u8, bool)> {
    let percentage = resp[4];
    let status = resp[6];
    if percentage == 0 || percentage > 100 || status >= 5 {
        return None;
    }
    let is_charging = matches!(status, 1..=4);
    Some((percentage, is_charging))
}

/// 0x1001 Battery Voltage 응답 파싱 (비정상 전압은 None 반환)
fn parse_battery_voltage(resp: &[u8; 20]) -> Option<(u8, bool)> {
    let mv = u16::from_be_bytes([resp[4], resp[5]]);
    if !(2000..=5000).contains(&mv) {
        return None;
    }
    let flags = resp[6];
    let is_charging = (flags & 0x80) != 0;
    let percentage = voltage_mv_to_percentage(mv);
    Some((percentage, is_charging))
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
    fn parses_unified_battery_and_rejects_zero_or_error() {
        let mut resp = [0u8; 20];
        resp[4] = 82;
        resp[6] = 1; // recharging
        assert_eq!(parse_unified_battery(&resp), Some((82, true)));

        resp[4] = 0;
        resp[5] = 0x04; // good level fallback
        resp[6] = 0; // discharging
        assert_eq!(parse_unified_battery(&resp), Some((70, false)));

        // soc==0 && level_mask==0 (충돌/무효 패킷) → 거부
        resp[5] = 0x00;
        assert_eq!(parse_unified_battery(&resp), None);

        // status >= 5 (에러 상태) → 거부
        resp[4] = 50;
        resp[6] = 5;
        assert_eq!(parse_unified_battery(&resp), None);
    }

    #[test]
    fn parses_battery_status_and_rejects_zero_or_error() {
        let mut resp = [0u8; 20];
        resp[4] = 45;
        resp[6] = 0;
        assert_eq!(parse_battery_status(&resp), Some((45, false)));

        resp[6] = 3; // full (plugged in)
        assert_eq!(parse_battery_status(&resp), Some((45, true)));

        resp[6] = 5; // invalid battery error
        assert_eq!(parse_battery_status(&resp), None);

        resp[4] = 0; // 충돌로 0%가 들어온 경우 거부
        resp[6] = 0;
        assert_eq!(parse_battery_status(&resp), None);
    }

    #[test]
    fn parses_battery_voltage_and_rejects_invalid_mv() {
        let mut resp = [0u8; 20];
        let mv: u16 = 3989; // 80%
        resp[4..6].copy_from_slice(&mv.to_be_bytes());
        resp[6] = 0x80; // external power
        assert_eq!(parse_battery_voltage(&resp), Some((80, true)));

        // 0 mV (충돌/빈 패킷) → 거부
        resp[4..6].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(parse_battery_voltage(&resp), None);

        assert_eq!(voltage_mv_to_percentage(4200), 100);
        assert_eq!(voltage_mv_to_percentage(3500), 0);
        assert_eq!(voltage_mv_to_percentage(3200), 0);
    }

    #[test]
    fn matches_only_own_hidpp1_error_and_rotates_sw_id() {
        let mut err_pkt = [0u8; 20];
        err_pkt[0] = REPORT_ID_SHORT;
        err_pkt[1] = 0x01;
        err_pkt[2] = 0x8F;
        err_pkt[3] = 0x05;
        err_pkt[4] = 0x0B;

        assert!(is_matching_hidpp1_error(&err_pkt, 0x05, 0x0B));
        // Long Report(0x11)로 오는 0x8F 에러도 매칭해야 함
        err_pkt[0] = REPORT_ID_LONG;
        assert!(is_matching_hidpp1_error(&err_pkt, 0x05, 0x0B));
        // G HUB의 다른 SW_ID(0x01) 에러는 무시해야 함
        assert!(!is_matching_hidpp1_error(&err_pkt, 0x05, 0x0C));

        assert_eq!(
            classify_hidpp_error(HIDPP_ERR_RESOURCE_ERROR),
            HidppError::DeviceOffline
        );
        assert_eq!(classify_hidpp_error(0x02), HidppError::ProtocolError);

        for _ in 0..10 {
            let id = next_sw_id();
            assert!((0x0B..=0x0F).contains(&id));
        }
    }

    #[test]
    fn detects_device_connection_disconnect_events() {
        let mut pkt = [0u8; 20];
        pkt[0] = REPORT_ID_SHORT;
        pkt[1] = 0x01;
        pkt[2] = HIDPP1_DEVICE_CONNECTION_EVENT;
        pkt[4] = HIDPP1_LINK_NOT_ESTABLISHED;
        assert_eq!(parse_device_connection_event(&pkt, 0x01), Some(false));
        assert_eq!(parse_device_connection_event(&pkt, 0x02), None);

        pkt[4] = 0x00;
        assert_eq!(parse_device_connection_event(&pkt, 0x01), Some(true));
    }

    #[test]
    fn matches_logitech_hidpp_interfaces() {
        assert!(is_logitech_hidpp_interface(0x046D, 0xFF00, 0x0002));
        assert!(is_logitech_hidpp_interface(0x046D, 0xFF43, 0x0202));
        assert!(!is_logitech_hidpp_interface(0x046D, 0xFF00, 0x0001));
        assert!(!is_logitech_hidpp_interface(0x1234, 0xFF00, 0x0002));
    }

    #[test]
    fn parses_adjustable_dpi_response() {
        let mut resp = [0u8; 20];
        // 1600 DPI = 0x0640
        resp[5] = 0x06;
        resp[6] = 0x40;
        assert_eq!(parse_adjustable_dpi(&resp), Some(1600));

        resp[5] = 0x00;
        resp[6] = 0x00;
        assert_eq!(parse_adjustable_dpi(&resp), None);
    }
}
