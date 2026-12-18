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
    /// 사용자가 '추가 기기 탐색'에서 추적 대상으로 등록한 시스템/블루투스 기기 이름 목록
    pub tracked_system_devices: Vec<String>,
    /// 한 번이라도 연결되어 배터리가 조회된 기기 이름 기록 (색상 변경 목록용)
    pub known_devices: Vec<String>,
    /// 사용자가 지정한 기기별 도넛 게이지 RGB 색상 (키: 기기 이름)
    pub device_colors: HashMap<String, [u8; 3]>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            low_memory_mode: false,
            low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
            tracked_system_devices: Vec::new(),
            known_devices: Vec::new(),
            device_colors: HashMap::new(),
        }
    }
}

pub fn reset_threshold_for(threshold: u8) -> u8 {
    threshold.saturating_add(10).min(100)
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

    pub fn add_system_device(&mut self, name: String) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() || self.tracked_system_devices.iter().any(|d| d == trimmed) {
            return false;
        }
        self.tracked_system_devices.push(trimmed.to_string());
        self.save();
        true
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
            let trimmed = name.as_ref().trim();
            if !trimmed.is_empty() && !self.known_devices.iter().any(|d| d == trimmed) {
                self.known_devices.push(trimmed.to_string());
                added = true;
            }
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
                "tracked_device" => {
                    let name = v.trim();
                    if !name.is_empty() && !cfg.tracked_system_devices.iter().any(|d| d == name) {
                        cfg.tracked_system_devices.push(name.to_string());
                    }
                }
                "known_device" => {
                    let name = v.trim();
                    if !name.is_empty() && !cfg.known_devices.iter().any(|d| d == name) {
                        cfg.known_devices.push(name.to_string());
                    }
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
                _ => {}
            }
        }
        cfg
    }

    fn serialize(&self) -> String {
        let mut out = format!(
            "low_memory_mode={}\nlow_battery_threshold={}\n",
            self.low_memory_mode, self.low_battery_threshold
        );
        for dev in &self.tracked_system_devices {
            let clean = sanitize_field(dev);
            if !clean.trim().is_empty() {
                let _ = writeln!(out, "tracked_device={}", clean.trim());
            }
        }
        for dev in &self.known_devices {
            let clean = sanitize_field(dev);
            if !clean.trim().is_empty() {
                let _ = writeln!(out, "known_device={}", clean.trim());
            }
        }
        let mut color_entries: Vec<(&String, &[u8; 3])> = self.device_colors.iter().collect();
        color_entries.sort_by(|a, b| a.0.cmp(b.0));
        for (name, [r, g, b]) in color_entries {
            let clean = sanitize_field(name);
            if !clean.trim().is_empty() {
                let _ = writeln!(out, "device_color={}\t#{r:02X}{g:02X}{b:02X}", clean.trim());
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
        let _ = writeln!(out, "{id}\t{}\t{charging}\t{name}", d.percentage);
    }
    out
}

fn parse_battery_state(content: &str) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    for line in content.lines() {
        let mut parts = line.splitn(4, '\t');
        let (Some(id), Some(pct), Some(chg), Some(name)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Ok(percentage) = pct.parse::<u8>() else {
            continue;
        };
        let is_charging = chg == "1";
        out.push(DeviceBattery {
            id: Arc::from(id),
            name: Arc::from(name),
            percentage: percentage.min(100),
            is_charging,
        });
    }
    out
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

        let cfg = AppConfig {
            low_memory_mode: true,
            low_battery_threshold: 15,
            tracked_system_devices: vec!["MAJOR IV".to_string(), "AirPods".to_string()],
            known_devices: vec![
                "Razer DeathAdder V3 HyperSpeed".to_string(),
                "MAJOR IV".to_string(),
            ],
            device_colors,
        };
        let parsed = AppConfig::parse(&cfg.serialize());
        assert_eq!(parsed, cfg);
        assert_eq!(reset_threshold_for(parsed.low_battery_threshold), 25);
    }

    #[test]
    fn battery_state_round_trip() {
        let devices = vec![
            DeviceBattery {
                id: Arc::from("path#01"),
                name: Arc::from("PRO X SUPERLIGHT"),
                percentage: 82,
                is_charging: false,
            },
            DeviceBattery {
                id: Arc::from("path#02"),
                name: Arc::from("MX Keys"),
                percentage: 45,
                is_charging: true,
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
    }

    #[test]
    fn battery_state_sanitizes_control_chars_and_clamps_percentage() {
        let devices = vec![DeviceBattery {
            id: Arc::from("p\t1"),
            name: Arc::from("MX\nMaster\r3"),
            percentage: 120,
            is_charging: false,
        }];
        let parsed = parse_battery_state(&serialize_battery_state(&devices));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id.as_ref(), "p 1");
        assert_eq!(parsed[0].name.as_ref(), "MX Master 3");
        assert_eq!(parsed[0].percentage, 100);
    }
}
