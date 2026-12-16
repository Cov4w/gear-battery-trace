use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::device::DeviceBattery;

pub const DEFAULT_LOW_BATTERY_THRESHOLD: u8 = 20;
pub const THRESHOLD_PRESETS: &[u8] = &[0, 10, 15, 20, 25, 30, 40, 50];

/// 영구 저장되는 사용자 설정
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppConfig {
    /// false = 상주 모드(원래 모드), true = 저메모리 모드(트레이 데몬 + 팝업 분리)
    pub low_memory_mode: bool,
    /// 저전력 OS 알림 기준 % (0 = 알림 끄기, 기본 20)
    pub low_battery_threshold: u8,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            low_memory_mode: false,
            low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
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
                _ => {}
            }
        }
        cfg
    }

    fn serialize(&self) -> String {
        format!(
            "low_memory_mode={}\nlow_battery_threshold={}\n",
            self.low_memory_mode, self.low_battery_threshold
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip() {
        let cfg = AppConfig {
            low_memory_mode: true,
            low_battery_threshold: 15,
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
