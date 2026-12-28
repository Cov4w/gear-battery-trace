use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::device::DeviceBattery;

pub const DEFAULT_LOW_BATTERY_THRESHOLD: u8 = 20;
pub const THRESHOLD_PRESETS: &[u8] = &[0, 10, 15, 20, 25, 30, 40, 50];

/// 영구 저장되는 사용자 설정
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    /// false = 상주 모드(원래 모드), true = 저메모리 모드(트레이 데몬 + 팝업 분리)
    pub low_memory_mode: bool,
    /// 저전력 OS 알림 기준 % (0 = 알림 끄기, 기본 20)
    pub low_battery_threshold: u8,
    /// 충전 중 100% 완충 도달 시 OS 알림 1회 발송 여부 (기본 true)
    pub notify_full_charge: bool,
    /// 카드 상단 닫기(×) 버튼 클릭 시 종료 대신 트레이로 최소화 여부 (기본 false)
    pub close_to_tray: bool,
    /// 컴팩트 가로형 위젯 모드 사용 여부 (true = 컴팩트, false = 기존 도넛 카드)
    pub compact_ui: bool,
    /// 마지막 창 물리 좌표 (화면 가장자리 스냅 위치 기억용)
    pub window_pos: Option<(i32, i32)>,
    /// 사용자가 '추가 기기 탐색'에서 추적 대상으로 등록한 시스템/블루투스 기기 이름 목록
    pub tracked_system_devices: Vec<String>,
    /// 한 번이라도 연결되어 배터리가 조회된 기기 이름 기록 (색상 변경·기기 관리 목록용)
    pub known_devices: Vec<String>,
    /// 사용자가 지정한 기기별 도넛 게이지 RGB 색상 (키: 원본 기기 이름)
    pub device_colors: HashMap<String, [u8; 3]>,
    /// 사용자가 지정한 기기별 별명 (키: 원본 기기 이름, 값: 표시 별명)
    pub device_aliases: HashMap<String, String>,
    /// 카드 및 트레이 표시에서 숨긴 기기 원본 이름 목록
    pub hidden_devices: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            low_memory_mode: false,
            low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
            notify_full_charge: true,
            close_to_tray: false,
            compact_ui: true,
            window_pos: None,
            tracked_system_devices: Vec::new(),
            known_devices: Vec::new(),
            device_colors: HashMap::new(),
            device_aliases: HashMap::new(),
            hidden_devices: Vec::new(),
        }
    }
}

pub fn reset_threshold_for(threshold: u8) -> u8 {
    threshold.saturating_add(10).min(100)
}

/// 별명이 설정되어 있으면 별명을, 없으면 원본 기기 이름을 반환
pub fn display_name_for<'a>(raw_name: &'a str, aliases: &'a HashMap<String, String>) -> &'a str {
    aliases
        .get(raw_name)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(raw_name)
}

/// 숨김 목록에 포함되지 않은 기기만 필터링
pub fn filter_visible_devices<'a>(
    devices: &'a [DeviceBattery],
    hidden_devices: &[String],
) -> Vec<&'a DeviceBattery> {
    devices
        .iter()
        .filter(|d| !hidden_devices.iter().any(|h| h == d.name.as_ref()))
        .collect()
}

impl AppConfig {
    pub fn load() -> Self {
        let Some(path) = config_file_path() else {
            return Self::default();
        };
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&content)
    }

    pub fn save(&self) {
        let Some(path) = config_file_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, self.serialize());
    }

    pub fn set_low_battery_threshold(&mut self, pct: u8) {
        self.low_battery_threshold = pct.min(100);
        self.save();
    }

    pub fn toggle_low_memory_mode(&mut self) -> bool {
        self.low_memory_mode = !self.low_memory_mode;
        self.save();
        self.low_memory_mode
    }

    pub fn toggle_full_charge_notify(&mut self) -> bool {
        self.notify_full_charge = !self.notify_full_charge;
        self.save();
        self.notify_full_charge
    }

    pub fn toggle_close_to_tray(&mut self) -> bool {
        self.close_to_tray = !self.close_to_tray;
        self.save();
        self.close_to_tray
    }

    pub fn toggle_compact_ui(&mut self) -> bool {
        self.compact_ui = !self.compact_ui;
        self.save();
        self.compact_ui
    }

    pub fn set_window_pos(&mut self, pos: Option<(i32, i32)>) {
        if self.window_pos != pos {
            self.window_pos = pos;
            self.save();
        }
    }

    /// 팝업 프로세스 등 별도 프로세스에서 설정을 수정할 때 디스크 최신본을 먼저 반영해 덮어쓰기 방지
    pub fn reload_and_save(&mut self, mutate: impl FnOnce(&mut AppConfig)) {
        let mut fresh = Self::load();
        mutate(&mut fresh);
        fresh.save();
        *self = fresh;
    }

    pub fn add_system_device(&mut self, name: String) -> bool {
        if push_unique(&mut self.tracked_system_devices, &name) {
            self.save();
            true
        } else {
            false
        }
    }

    pub fn remove_system_device(&mut self, name: &str) -> bool {
        let before = self.tracked_system_devices.len();
        self.tracked_system_devices.retain(|d| d != name);
        let removed = self.tracked_system_devices.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    pub fn record_known_devices<I, S>(&mut self, names: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut added = false;
        for name in names {
            added |= push_unique(&mut self.known_devices, name.as_ref());
        }
        if added {
            self.save();
        }
        added
    }

    pub fn set_device_color(&mut self, name: String, rgb: [u8; 3]) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        self.device_colors.insert(trimmed.to_string(), rgb);
        self.save();
    }

    pub fn clear_device_color(&mut self, name: &str) -> bool {
        let removed = self.device_colors.remove(name).is_some();
        if removed {
            self.save();
        }
        removed
    }

    /// 기기 별명 설정 (빈 문자열이면 별명 해제)
    pub fn set_device_alias(&mut self, name: String, alias: String) {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return;
        }
        let clean_alias = sanitize_field(&alias);
        let clean_alias = clean_alias.trim();
        if clean_alias.is_empty() || clean_alias == clean_name {
            self.device_aliases.remove(clean_name);
        } else {
            self.device_aliases
                .insert(clean_name.to_string(), clean_alias.to_string());
        }
        self.save();
    }

    /// 기기 숨김/표시 설정
    pub fn set_device_hidden(&mut self, name: String, hidden: bool) {
        let changed = if hidden {
            push_unique(&mut self.hidden_devices, &name)
        } else {
            let before = self.hidden_devices.len();
            self.hidden_devices.retain(|d| d != name.trim());
            self.hidden_devices.len() != before
        };
        if changed {
            self.save();
        }
    }

    fn parse(content: &str) -> Self {
        let mut cfg = Self::default();
        for line in content.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "low_memory_mode" => {
                    if let Ok(b) = v.trim().parse::<bool>() {
                        cfg.low_memory_mode = b;
                    }
                }
                "low_battery_threshold" => {
                    if let Ok(pct) = v.trim().parse::<u8>() {
                        cfg.low_battery_threshold = pct.min(100);
                    }
                }
                "notify_full_charge" => {
                    if let Ok(b) = v.trim().parse::<bool>() {
                        cfg.notify_full_charge = b;
                    }
                }
                "close_to_tray" => {
                    if let Ok(b) = v.trim().parse::<bool>() {
                        cfg.close_to_tray = b;
                    }
                }
                "compact_ui" => {
                    if let Ok(b) = v.trim().parse::<bool>() {
                        cfg.compact_ui = b;
                    }
                }
                "window_pos" => {
                    if let Some((xs, ys)) = v.trim().split_once(',')
                        && let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>())
                    {
                        cfg.window_pos = Some((x, y));
                    }
                }
                "tracked_device" => {
                    push_unique(&mut cfg.tracked_system_devices, v);
                }
                "known_device" => {
                    push_unique(&mut cfg.known_devices, v);
                }
                "hidden_device" => {
                    push_unique(&mut cfg.hidden_devices, v);
                }
                "device_color" => {
                    if let Some((name, hex)) = v.split_once('\t')
                        && let Some(rgb) = parse_hex_rgb(hex.trim())
                    {
                        let name = name.trim();
                        if !name.is_empty() {
                            cfg.device_colors.insert(name.to_string(), rgb);
                        }
                    }
                }
                "device_alias" => {
                    if let Some((name, alias)) = v.split_once('\t') {
                        let name = name.trim();
                        let alias = alias.trim();
                        if !name.is_empty() && !alias.is_empty() {
                            cfg.device_aliases
                                .insert(name.to_string(), alias.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    fn serialize(&self) -> String {
        let mut out = format!(
            "low_memory_mode={}\nlow_battery_threshold={}\nnotify_full_charge={}\nclose_to_tray={}\ncompact_ui={}\n",
            self.low_memory_mode,
            self.low_battery_threshold,
            self.notify_full_charge,
            self.close_to_tray,
            self.compact_ui
        );
        if let Some((x, y)) = self.window_pos {
            let _ = writeln!(out, "window_pos={x},{y}");
        }
        write_clean_list(&mut out, "tracked_device", &self.tracked_system_devices);
        write_clean_list(&mut out, "known_device", &self.known_devices);
        write_clean_list(&mut out, "hidden_device", &self.hidden_devices);

        let mut color_entries: Vec<(&String, &[u8; 3])> = self.device_colors.iter().collect();
        color_entries.sort_by(|a, b| a.0.cmp(b.0));
        for (name, [r, g, b]) in color_entries {
            let clean = sanitize_field(name);
            if !clean.trim().is_empty() {
                let _ = writeln!(out, "device_color={}\t#{r:02X}{g:02X}{b:02X}", clean.trim());
            }
        }
        let mut alias_entries: Vec<(&String, &String)> = self.device_aliases.iter().collect();
        alias_entries.sort_by(|a, b| a.0.cmp(b.0));
        for (name, alias) in alias_entries {
            let clean_name = sanitize_field(name);
            let clean_alias = sanitize_field(alias);
            if !clean_name.trim().is_empty() && !clean_alias.trim().is_empty() {
                let _ = writeln!(
                    out,
                    "device_alias={}\t{}",
                    clean_name.trim(),
                    clean_alias.trim()
                );
            }
        }
        out
    }
}

fn config_file_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))?;

    Some(base.join("gear-battery-trace").join("config.txt"))
}

/// 저메모리 모드에서 데몬과 --popup 프로세스가 배터리 스냅샷을 주고받는 임시 파일 경로
pub fn state_file_path() -> PathBuf {
    std::env::temp_dir().join("gear-battery-trace-state.txt")
}

pub fn write_battery_state(path: &Path, devices: &[DeviceBattery]) {
    let serialized = serialize_battery_state(devices);
    let _ = fs::write(path, serialized);
}

pub fn read_battery_state(path: &Path) -> Vec<DeviceBattery> {
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_battery_state(&content)
}

fn serialize_battery_state(devices: &[DeviceBattery]) -> String {
    let mut out = String::new();
    for d in devices {
        let id = sanitize_field(&d.id);
        let name = sanitize_field(&d.name);
        let charging = u8::from(d.is_charging);
        let eta = d
            .estimated_remaining_mins
            .map(|m| m.to_string())
            .unwrap_or_default();
        let dpi = d.dpi.map(|v| v.to_string()).unwrap_or_default();
        let _ = writeln!(out, "{id}\t{}\t{charging}\t{eta}\t{dpi}\t{name}", d.percentage);
    }
    out
}

fn parse_battery_state(content: &str) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        let (id, pct, chg, eta, dpi, name) = match parts.as_slice() {
            [id, pct, chg, eta, dpi, name] => (
                *id,
                *pct,
                *chg,
                eta.parse::<u32>().ok(),
                dpi.parse::<u16>().ok(),
                *name,
            ),
            [id, pct, chg, eta, name] => (*id, *pct, *chg, eta.parse::<u32>().ok(), None, *name),
            [id, pct, chg, name] => (*id, *pct, *chg, None, None, *name),
            _ => continue,
        };
        let Ok(percentage) = pct.parse::<u8>() else {
            continue;
        };
        let is_charging = chg == "1";
        let mut dev = DeviceBattery::new(Arc::from(id), Arc::from(name), percentage.min(100), is_charging);
        dev.estimated_remaining_mins = eta;
        dev.dpi = dpi;
        out.push(dev);
    }
    out
}

fn write_clean_list(out: &mut String, key: &str, items: &[String]) {
    for item in items {
        let clean = sanitize_field(item);
        let trimmed = clean.trim();
        if !trimmed.is_empty() {
            let _ = writeln!(out, "{key}={trimmed}");
        }
    }
}

fn push_unique(list: &mut Vec<String>, value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || list.iter().any(|item| item == trimmed) {
        return false;
    }
    list.push(trimmed.to_string());
    true
}

fn sanitize_field(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip() {
        let mut device_colors = HashMap::new();
        device_colors.insert("MAJOR IV".to_string(), [88, 166, 255]);
        device_colors.insert("AirPods (L)".to_string(), [255, 95, 86]);

        let mut device_aliases = HashMap::new();
        device_aliases.insert(
            "Razer DeathAdder V3 HyperSpeed".to_string(),
            "DAV3".to_string(),
        );

        let cfg = AppConfig {
            low_memory_mode: true,
            low_battery_threshold: 15,
            notify_full_charge: false,
            close_to_tray: true,
            compact_ui: false,
            window_pos: Some((120, -40)),
            tracked_system_devices: vec!["MAJOR IV".to_string(), "AirPods".to_string()],
            known_devices: vec![
                "Razer DeathAdder V3 HyperSpeed".to_string(),
                "MAJOR IV".to_string(),
            ],
            device_colors,
            device_aliases,
            hidden_devices: vec!["MAJOR IV".to_string()],
        };
        let parsed = AppConfig::parse(&cfg.serialize());
        assert_eq!(parsed, cfg);
        assert_eq!(reset_threshold_for(parsed.low_battery_threshold), 25);
        assert_eq!(
            display_name_for("Razer DeathAdder V3 HyperSpeed", &parsed.device_aliases),
            "DAV3"
        );
        assert_eq!(display_name_for("Unknown", &parsed.device_aliases), "Unknown");
    }

    #[test]
    fn battery_state_round_trip() {
        let devices = vec![
            DeviceBattery {
                id: Arc::from("path#01"),
                name: Arc::from("PRO X SUPERLIGHT"),
                percentage: 82,
                is_charging: false,
                estimated_remaining_mins: Some(720),
                dpi: Some(800),
            },
            DeviceBattery {
                id: Arc::from("path#02"),
                name: Arc::from("MX Keys"),
                percentage: 45,
                is_charging: true,
                estimated_remaining_mins: None,
                dpi: None,
            },
        ];
        let raw = serialize_battery_state(&devices);
        assert_eq!(parse_battery_state(&raw), devices);
    }

    #[test]
    fn config_parse_ignores_invalid_and_clamps_threshold() {
        let parsed =
            AppConfig::parse("invalid_line\nlow_memory_mode=notabool\nlow_battery_threshold=150\n");
        assert!(!parsed.low_memory_mode);
        assert_eq!(parsed.low_battery_threshold, 100);
        assert!(parsed.notify_full_charge);
    }

    #[test]
    fn battery_state_sanitizes_control_chars_and_clamps_percentage() {
        let devices = vec![DeviceBattery {
            id: Arc::from("p\t1"),
            name: Arc::from("MX\nMaster\r3"),
            percentage: 120,
            is_charging: false,
            estimated_remaining_mins: Some(90),
            dpi: None,
        }];
        let parsed = parse_battery_state(&serialize_battery_state(&devices));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id.as_ref(), "p 1");
        assert_eq!(parsed[0].name.as_ref(), "MX Master 3");
        assert_eq!(parsed[0].percentage, 100);
        assert_eq!(parsed[0].estimated_remaining_mins, Some(90));
    }
}
