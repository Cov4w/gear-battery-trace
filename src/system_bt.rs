use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hidapi::HidApi;

use crate::device::{BatteryProvider, DeviceBattery, open_hid_api, product_name_or};

const SYSTEM_POLL_COOLDOWN: Duration = Duration::from_secs(10);

const LOGITECH_VID: u16 = 0x046D;
const RAZER_VID: u16 = 0x1532;
const APPLE_INTERNAL_VID: u16 = 0x05AC;

/// 추가 기기 탐색 화면에서 표시할 기기 상태
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryStatus {
    /// Logitech/Razer 등 기본 프로바이더로 이미 자동 추적 중
    BuiltInTracking(u8),
    /// 사용자가 직접 추가해 추적 중 (현재 연결되어 있으면 잔량 포함)
    UserTracking(Option<u8>),
    /// OS 전원 소스에서 배터리 조회 가능 (클릭해 추적 목록에 추가 가능)
    Trackable(u8),
    /// 연결되어 있으나 배터리 정보를 제공하지 않음
    Unsupported,
}

/// 추가 기기 탐색 목록의 단일 항목
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    pub name: String,
    pub transport: &'static str,
    pub status: DiscoveryStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemBatteryEntry {
    name: String,
    part: Option<String>, // macOS IOKit "Part Identifier" ("Left", "Right", "Case" 등)
    percentage: u8,
    is_charging: bool,
}

/// 사용자가 '추가 기기 탐색'에서 등록한 시스템/블루투스 기기 배터리를 조회하는 프로바이더
pub struct SystemBtProvider {
    tracked_names: Arc<Mutex<Vec<String>>>,
    last_tracked_snapshot: Vec<String>,
    last_poll: Option<Instant>,
    cached: Vec<DeviceBattery>,
}

impl SystemBtProvider {
    pub fn new(tracked_names: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            tracked_names,
            last_tracked_snapshot: Vec::new(),
            last_poll: None,
            cached: Vec::new(),
        }
    }
}

impl BatteryProvider for SystemBtProvider {
    fn scan(&mut self, _api: &HidApi) {
        // OS 전원 소스는 별도 핸들 오픈이 필요 없고 read_all()에서 쿨다운 주기로 조회
    }

    fn read_all(&mut self) -> Vec<DeviceBattery> {
        let tracked = self
            .tracked_names
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();

        // 사용자가 추가한 기기가 없으면 OS 조회를 건너뛰어 저메모리/저CPU 유지
        if tracked.is_empty() {
            self.cached.clear();
            self.last_tracked_snapshot.clear();
            self.last_poll = None;
            return Vec::new();
        }

        let tracked_changed = tracked != self.last_tracked_snapshot;
        let cooldown_elapsed = self
            .last_poll
            .is_none_or(|t| t.elapsed() >= SYSTEM_POLL_COOLDOWN);

        if tracked_changed || cooldown_elapsed {
            let raw_entries = query_system_bt_batteries();
            self.cached = filter_and_format_tracked(&raw_entries, &tracked);
            self.last_tracked_snapshot = tracked;
            self.last_poll = Some(Instant::now());
        }

        self.cached.clone()
    }

    fn device_count(&self) -> usize {
        self.cached.len()
    }
}

/// 현재 연결된 시스템 블루투스 기기 및 USB HID 기기를 모두 탐색해 상태별 목록으로 반환
pub fn discover_devices(
    tracked_system: &[String],
    active_batteries: &[DeviceBattery],
) -> Vec<DiscoveredDevice> {
    let mut results = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // 1. 기본 지원(Logitech/Razer)으로 이미 추적 중인 기기
    for dev in active_batteries {
        if dev.id.starts_with("sysbt:") {
            continue;
        }
        let name = dev.name.to_string();
        if seen_names.insert(name.clone()) {
            results.push(DiscoveredDevice {
                name,
                transport: "HID",
                status: DiscoveryStatus::BuiltInTracking(dev.percentage),
            });
        }
    }

    // 2. OS 전원 소스에서 배터리 조회 가능한 블루투스/무선 기기 (이름별 그룹화, 최저 잔량 표시)
    let bt_entries = query_system_bt_batteries();
    let mut bt_min_pct: HashMap<String, u8> = HashMap::new();
    let mut bt_order: Vec<String> = Vec::new();
    for entry in bt_entries {
        if !bt_min_pct.contains_key(&entry.name) {
            bt_order.push(entry.name.clone());
        }
        bt_min_pct
            .entry(entry.name)
            .and_modify(|pct| *pct = (*pct).min(entry.percentage))
            .or_insert(entry.percentage);
    }

    for name in bt_order {
        let pct = bt_min_pct[&name];
        let status = if tracked_system.iter().any(|t| t == &name) {
            DiscoveryStatus::UserTracking(Some(pct))
        } else {
            DiscoveryStatus::Trackable(pct)
        };
        seen_names.insert(name.clone());
        results.push(DiscoveredDevice {
            name,
            transport: "Bluetooth",
            status,
        });
    }

    // 3. 사용자가 등록해 둔 기기 중 현재 오프라인인 항목도 해제할 수 있도록 표시
    for name in tracked_system {
        if seen_names.insert(name.clone()) {
            results.push(DiscoveredDevice {
                name: name.clone(),
                transport: "Bluetooth",
                status: DiscoveryStatus::UserTracking(None),
            });
        }
    }

    // 4. 연결된 기타 USB HID 장치 (배터리 미지원 안내용)
    if let Ok(api) = open_hid_api() {
        let mut seen_usb: HashSet<(u16, u16)> = HashSet::new();
        for info in api.device_list() {
            let vid = info.vendor_id();
            let pid = info.product_id();
            if vid == 0 || vid == APPLE_INTERNAL_VID {
                continue;
            }
            if !seen_usb.insert((vid, pid)) {
                continue;
            }
            let name = product_name_or(info, "");
            if name.is_empty() || seen_names.contains(&name) {
                continue;
            }
            if (vid == LOGITECH_VID || vid == RAZER_VID)
                && results
                    .iter()
                    .any(|r| matches!(r.status, DiscoveryStatus::BuiltInTracking(_)) && r.name == name)
            {
                continue;
            }
            seen_names.insert(name.clone());
            results.push(DiscoveredDevice {
                name,
                transport: "USB HID",
                status: DiscoveryStatus::Unsupported,
            });
        }
    }

    results.sort_by_key(|d| match d.status {
        DiscoveryStatus::UserTracking(_) => 0,
        DiscoveryStatus::BuiltInTracking(_) => 1,
        DiscoveryStatus::Trackable(_) => 2,
        DiscoveryStatus::Unsupported => 3,
    });
    results
}

fn short_part_label(part: &str) -> &str {
    match part {
        "Left" => "L",
        "Right" => "R",
        "Case" => "Case",
        other => other,
    }
}

fn part_sort_rank(part: Option<&str>) -> u8 {
    match part {
        Some("Left") => 0,
        Some("Right") => 1,
        Some("Case") => 2,
        Some(_) => 3,
        None => 4,
    }
}

/// 등록된 기기 이름 목록에 해당하는 엔트리만 추출하고,
/// macOS Part Identifier(Left/Right/Case)가 있으면 `(L)/(R)/(Case)`로, 없으면 단일/번호 폴백으로 포맷
fn filter_and_format_tracked(
    entries: &[SystemBatteryEntry],
    tracked_names: &[String],
) -> Vec<DeviceBattery> {
    let mut matched: Vec<&SystemBatteryEntry> = entries
        .iter()
        .filter(|e| tracked_names.iter().any(|t| t == &e.name))
        .collect();

    // 기기명 → Left → Right → Case 순으로 정렬해 UI 카드 순서 고정
    matched.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| part_sort_rank(a.part.as_deref()).cmp(&part_sort_rank(b.part.as_deref())))
    });

    let mut totals_without_part: HashMap<&str, usize> = HashMap::new();
    for entry in &matched {
        if entry.part.is_none() {
            *totals_without_part.entry(entry.name.as_str()).or_insert(0) += 1;
        }
    }

    let mut seen_without_part: HashMap<&str, usize> = HashMap::new();
    let mut devices = Vec::with_capacity(matched.len());
    for entry in matched {
        let (id, display_name) = if let Some(ref part) = entry.part {
            let label = short_part_label(part);
            (
                format!("sysbt:{}#{part}", entry.name),
                format!("{} ({label})", entry.name),
            )
        } else {
            let idx = seen_without_part.entry(entry.name.as_str()).or_insert(0);
            *idx += 1;
            let total = totals_without_part[entry.name.as_str()];
            let name = if total > 1 {
                format!("{} ({idx})", entry.name)
            } else {
                entry.name.clone()
            };
            (format!("sysbt:{}#{idx}", entry.name), name)
        };

        devices.push(DeviceBattery {
            id: Arc::from(id),
            name: Arc::from(display_name),
            percentage: entry.percentage,
            is_charging: entry.is_charging,
        });
    }

    devices
}

/// OS별 시스템 블루투스/액세서리 배터리 조회
#[cfg(target_os = "macos")]
fn query_system_bt_batteries() -> Vec<SystemBatteryEntry> {
    macos_iokit::query_accessory_power_sources()
}

#[cfg(target_os = "windows")]
fn query_system_bt_batteries() -> Vec<SystemBatteryEntry> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const PS_SCRIPT: &str = "\
        $ErrorActionPreference = 'SilentlyContinue'; \
        Get-PnpDevice -Class Bluetooth -Status OK | ForEach-Object { \
            $p = Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName '{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2'; \
            if ($p -and $null -ne $p.Data) { \
                Write-Output ($_.FriendlyName + \"`t\" + $p.Data) \
            } \
        }";

    let Ok(output) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", PS_SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_windows_pnp_batteries(&stdout)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn query_system_bt_batteries() -> Vec<SystemBatteryEntry> {
    Vec::new()
}

/// macOS IOKit `IOPSCopyPowerSourcesByType(4)` 직접 호출 (서브프로세스 없이 Part Identifier 포함 조회)
#[cfg(target_os = "macos")]
mod macos_iokit {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};

    use super::SystemBatteryEntry;

    type CFTypeRef = *const c_void;
    type CFArrayRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFStringRef = *const c_void;

    const K_IOPS_SOURCE_ACCESSORIES: c_int = 4;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_CF_NUMBER_SINT32_TYPE: isize = 3;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesByType(source_type: c_int) -> CFTypeRef;
        fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
        fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: CFArrayRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
        fn CFStringCreateWithCString(
            alloc: CFTypeRef,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> bool;
        fn CFNumberGetValue(num: CFTypeRef, num_type: isize, value_ptr: *mut c_void) -> bool;
        fn CFBooleanGetValue(b: CFTypeRef) -> bool;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFRelease(cf: CFTypeRef);
    }

    struct CfOwned(CFTypeRef);

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn cf_str(s: &str) -> Option<CfOwned> {
        let cstr = CString::new(s).ok()?;
        let ptr = unsafe {
            CFStringCreateWithCString(std::ptr::null(), cstr.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        };
        if ptr.is_null() {
            None
        } else {
            Some(CfOwned(ptr))
        }
    }

    unsafe fn dict_get_raw(dict: CFDictionaryRef, key: &str) -> CFTypeRef {
        let Some(k) = cf_str(key) else {
            return std::ptr::null();
        };
        unsafe { CFDictionaryGetValue(dict, k.0) }
    }

    unsafe fn dict_get_string(dict: CFDictionaryRef, key: &str) -> Option<String> {
        let val = unsafe { dict_get_raw(dict, key) };
        if val.is_null() || unsafe { CFGetTypeID(val) != CFStringGetTypeID() } {
            return None;
        }
        let mut buf = [0u8; 256];
        let ok = unsafe {
            CFStringGetCString(
                val,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
            )
        };
        if !ok {
            return None;
        }
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr().cast::<c_char>()) };
        Some(cstr.to_string_lossy().trim().to_string())
    }

    unsafe fn dict_get_i32(dict: CFDictionaryRef, key: &str) -> Option<i32> {
        let val = unsafe { dict_get_raw(dict, key) };
        if val.is_null() || unsafe { CFGetTypeID(val) != CFNumberGetTypeID() } {
            return None;
        }
        let mut out: i32 = 0;
        let ok = unsafe {
            CFNumberGetValue(
                val,
                K_CF_NUMBER_SINT32_TYPE,
                (&mut out as *mut i32).cast::<c_void>(),
            )
        };
        ok.then_some(out)
    }

    unsafe fn dict_get_bool(dict: CFDictionaryRef, key: &str) -> bool {
        let val = unsafe { dict_get_raw(dict, key) };
        if val.is_null() {
            return false;
        }
        let tid = unsafe { CFGetTypeID(val) };
        if tid == unsafe { CFBooleanGetTypeID() } {
            unsafe { CFBooleanGetValue(val) }
        } else if tid == unsafe { CFNumberGetTypeID() } {
            let mut out: i32 = 0;
            unsafe {
                CFNumberGetValue(
                    val,
                    K_CF_NUMBER_SINT32_TYPE,
                    (&mut out as *mut i32).cast::<c_void>(),
                ) && out != 0
            }
        } else {
            false
        }
    }

    pub fn query_accessory_power_sources() -> Vec<SystemBatteryEntry> {
        let blob_ptr = unsafe { IOPSCopyPowerSourcesByType(K_IOPS_SOURCE_ACCESSORIES) };
        if blob_ptr.is_null() {
            return Vec::new();
        }
        let blob = CfOwned(blob_ptr);

        let list_ptr = unsafe { IOPSCopyPowerSourcesList(blob.0) };
        if list_ptr.is_null() {
            return Vec::new();
        }
        let list = CfOwned(list_ptr);

        let count = unsafe { CFArrayGetCount(list.0) };
        let mut entries = Vec::new();

        for i in 0..count {
            let ps = unsafe { CFArrayGetValueAtIndex(list.0, i) };
            if ps.is_null() {
                continue;
            }
            let desc = unsafe { IOPSGetPowerSourceDescription(blob.0, ps) };
            if desc.is_null() {
                continue;
            }

            let Some(name) = (unsafe { dict_get_string(desc, "Name") }) else {
                continue;
            };
            if name.is_empty() || name.starts_with("InternalBattery") {
                continue;
            }

            let Some(cap) = (unsafe { dict_get_i32(desc, "Current Capacity") }) else {
                continue;
            };
            let percentage = cap.clamp(0, 100) as u8;
            let is_charging = unsafe { dict_get_bool(desc, "Is Charging") };
            let part = unsafe { dict_get_string(desc, "Part Identifier") }.filter(|s| !s.is_empty());

            entries.push(SystemBatteryEntry {
                name,
                part,
                percentage,
                is_charging,
            });
        }

        entries
    }
}

/// Windows PowerShell PnP 블루투스 배터리 출력(`<FriendlyName>\t<Percentage>`) 파싱
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_windows_pnp_batteries(output: &str) -> Vec<SystemBatteryEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let Some((name, pct_str)) = line.split_once('\t') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let Ok(percentage) = pct_str.trim().parse::<u8>() else {
            continue;
        };
        entries.push(SystemBatteryEntry {
            name: name.to_string(),
            part: None,
            percentage: percentage.min(100),
            is_charging: false,
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_macos_part_identifiers_in_left_right_case_order() {
        // IOKit에서 Right가 먼저 내려와도 UI에는 L → R → Case 순으로 정렬되어야 함
        let entries = vec![
            SystemBatteryEntry {
                name: "MAJOR IV".to_string(),
                part: None,
                percentage: 80,
                is_charging: false,
            },
            SystemBatteryEntry {
                name: "AirPods".to_string(),
                part: Some("Right".to_string()),
                percentage: 97,
                is_charging: false,
            },
            SystemBatteryEntry {
                name: "AirPods".to_string(),
                part: Some("Case".to_string()),
                percentage: 65,
                is_charging: true,
            },
            SystemBatteryEntry {
                name: "AirPods".to_string(),
                part: Some("Left".to_string()),
                percentage: 96,
                is_charging: false,
            },
        ];

        let tracked = vec!["MAJOR IV".to_string(), "AirPods".to_string()];
        let formatted = filter_and_format_tracked(&entries, &tracked);
        assert_eq!(formatted.len(), 4);
        assert_eq!(formatted[0].name.as_ref(), "AirPods (L)");
        assert_eq!(formatted[0].percentage, 96);
        assert_eq!(formatted[1].name.as_ref(), "AirPods (R)");
        assert_eq!(formatted[1].percentage, 97);
        assert_eq!(formatted[2].name.as_ref(), "AirPods (Case)");
        assert!(formatted[2].is_charging);
        assert_eq!(formatted[3].name.as_ref(), "MAJOR IV");
    }

    #[test]
    fn parses_windows_pnp_battery_lines_and_falls_back_to_numbered_labels() {
        let sample = "MAJOR IV\t80\nAirPods\t100\nAirPods\t95\ninvalid\n";
        let entries = parse_windows_pnp_batteries(sample);
        assert_eq!(entries.len(), 3);

        let tracked = vec!["MAJOR IV".to_string(), "AirPods".to_string()];
        let formatted = filter_and_format_tracked(&entries, &tracked);
        assert_eq!(formatted[0].name.as_ref(), "AirPods (1)");
        assert_eq!(formatted[1].name.as_ref(), "AirPods (2)");
        assert_eq!(formatted[2].name.as_ref(), "MAJOR IV");
    }

    #[test]
    #[ignore = "실제 연결된 기기 탐색 결과 출력 수동 테스트 (cargo test probe_real_discovery -- --ignored --nocapture)"]
    fn probe_real_discovery() {
        let found = discover_devices(&[], &[]);
        println!("탐색된 기기 목록 ({}개):", found.len());
        for dev in &found {
            println!("  - {} [{}] => {:?}", dev.name, dev.transport, dev.status);
        }
        let tracked: Vec<String> = found
            .iter()
            .filter(|d| matches!(d.status, DiscoveryStatus::Trackable(_)))
            .map(|d| d.name.clone())
            .collect();
        let raw = query_system_bt_batteries();
        let formatted = filter_and_format_tracked(&raw, &tracked);
        println!("포맷된 추적 기기 ({}개):", formatted.len());
        for dev in &formatted {
            println!("  - {} ({}% / charging={})", dev.name, dev.percentage, dev.is_charging);
        }
        assert!(!found.is_empty(), "탐색된 기기가 없습니다");
    }
}
