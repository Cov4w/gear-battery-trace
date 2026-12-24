use std::collections::HashMap;
use std::sync::Arc;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::{
    AppConfig, DEFAULT_LOW_BATTERY_THRESHOLD, THRESHOLD_PRESETS, display_name_for,
    filter_visible_devices,
};
use crate::device::DeviceBattery;

const MENU_TOGGLE_ID: &str = "toggle";
const MENU_DISCOVER_ID: &str = "discover";
const MENU_COLORS_ID: &str = "colors";
const MENU_MANAGE_ID: &str = "manage";
const MENU_LOW_MEMORY_ID: &str = "low_memory_mode";
const MENU_AUTOSTART_ID: &str = "autostart";
const MENU_FULL_NOTIFY_ID: &str = "notify_full_charge";
const MENU_THRESHOLD_PREFIX: &str = "threshold:";
const MENU_QUIT_ID: &str = "quit";

/// Windows NOTIFYICONDATAW.szTip 최대 길이 (NUL 종단 문자 제외 127 UTF-16 코드 유닛)
const MAX_TOOLTIP_UTF16_UNITS: usize = 127;

/// 트레이 아이콘 클릭 및 메뉴 선택 이벤트
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleWindow,
    OpenDiscovery,
    OpenColors,
    OpenManage,
    ToggleLowMemoryMode,
    ToggleAutoStart,
    ToggleFullChargeNotify,
    SetLowBatteryThreshold(u8),
    Quit,
}

const INITIAL_STATUS_LABEL: &str = "기기 검색 중...";
const INITIAL_TOOLTIP: &str = "gear-battery-trace (기기 검색 중...)";

/// 시스템 트레이(macOS 메뉴바 / Windows 10·11 작업표시줄) 관리 구조체
pub struct AppTray {
    tray_icon: TrayIcon,
    menu: Menu,
    device_status_items: Vec<MenuItem>,
    last_tooltip: String,
    last_title: String,
    last_menu_lines: Vec<String>,
    low_memory_item: CheckMenuItem,
    autostart_item: Option<CheckMenuItem>,
    full_notify_item: CheckMenuItem,
    threshold_items: Vec<(u8, CheckMenuItem)>,
}

impl AppTray {
    /// 트레이 아이콘과 설정 메뉴를 생성하고 이벤트 콜백을 등록
    /// (macOS/Windows 모두 메인 스레드에서 호출해야 함)
    pub fn new(
        config: &AppConfig,
        on_action: impl Fn(TrayAction) + Send + Sync + 'static,
    ) -> Result<Self, tray_icon::Error> {
        let on_action = Arc::new(on_action);

        let menu = Menu::new();

        // 상단: 연결된 기기 배터리 잔량 읽기 전용 표시 영역
        let initial_status = MenuItem::new(INITIAL_STATUS_LABEL, false, None);
        let _ = menu.append(&initial_status);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let device_status_items = vec![initial_status];

        let toggle_item = MenuItem::with_id(MENU_TOGGLE_ID, "열기 / 숨기기", true, None);
        let discover_item = MenuItem::with_id(MENU_DISCOVER_ID, "추가 기기 탐색...", true, None);
        let colors_item = MenuItem::with_id(MENU_COLORS_ID, "색상 변경...", true, None);
        let manage_item = MenuItem::with_id(MENU_MANAGE_ID, "기기 관리...", true, None);
        let _ = menu.append(&toggle_item);
        let _ = menu.append(&discover_item);
        let _ = menu.append(&colors_item);
        let _ = menu.append(&manage_item);
        let _ = menu.append(&PredefinedMenuItem::separator());

        // 설정 서브메뉴
        let settings_menu = Submenu::new("설정", true);
        let low_memory_item = CheckMenuItem::with_id(
            MENU_LOW_MEMORY_ID,
            "저메모리 모드 (팝업 분리)",
            true,
            config.low_memory_mode,
            None,
        );
        let _ = settings_menu.append(&low_memory_item);

        // OS 시작(로그인) 시 자동 실행 체크 항목 (Windows / macOS 지원)
        let autostart_item = crate::autostart::menu_label().map(|label| {
            let item = CheckMenuItem::with_id(
                MENU_AUTOSTART_ID,
                label,
                true,
                crate::autostart::is_enabled(),
                None,
            );
            let _ = settings_menu.append(&item);
            item
        });

        let full_notify_item = CheckMenuItem::with_id(
            MENU_FULL_NOTIFY_ID,
            "완충(100%) 알림",
            true,
            config.notify_full_charge,
            None,
        );
        let _ = settings_menu.append(&full_notify_item);

        // 저전력 OS 알림 기준 서브메뉴
        let threshold_menu = Submenu::new("저전력 알림 기준", true);
        let mut threshold_items = Vec::with_capacity(THRESHOLD_PRESETS.len());
        for &pct in THRESHOLD_PRESETS {
            let id = format!("{MENU_THRESHOLD_PREFIX}{pct}");
            let label = threshold_label(pct);
            let checked = config.low_battery_threshold == pct;
            let item = CheckMenuItem::with_id(id, label, true, checked, None);
            let _ = threshold_menu.append(&item);
            threshold_items.push((pct, item));
        }
        let _ = settings_menu.append(&threshold_menu);
        let _ = menu.append(&settings_menu);

        let _ = menu.append(&PredefinedMenuItem::separator());
        let quit_item = MenuItem::with_id(MENU_QUIT_ID, "종료", true, None);
        let _ = menu.append(&quit_item);

        let icon = create_tray_icon();
        // 참고: tray-icon 0.28.0 Windows 구현의 set_tooltip()은 NIF_GUID를 전달하지 않아
        // with_guid() 사용 시 툴팁 갱신이 실패하므로 GUID 없이 등록함
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(false) // 좌클릭: 창 토글, 우클릭: 컨텍스트 메뉴
            .with_tooltip(INITIAL_TOOLTIP)
            .with_autosave_name("gear-battery-trace"); // macOS 메뉴바 위치 기억

        // macOS는 템플릿 아이콘(라이트/다크 자동 반전), Windows는 컬러 아이콘 사용
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);

        let tray_icon = builder.build()?;

        // 1. 트레이 아이콘 좌클릭 → 팝업 창 토글
        let click_cb = Arc::clone(&on_action);
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                click_cb(TrayAction::ToggleWindow);
            }
        }));

        // 2. 트레이 메뉴 항목 클릭 → 액션 전달
        let menu_cb = on_action;
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some(action) = parse_menu_action(event.id().as_ref()) {
                menu_cb(action);
            }
        })));

        Ok(Self {
            tray_icon,
            menu,
            device_status_items,
            last_tooltip: INITIAL_TOOLTIP.to_string(),
            last_title: String::new(),
            last_menu_lines: vec![INITIAL_STATUS_LABEL.to_string()],
            low_memory_item,
            autostart_item,
            full_notify_item,
            threshold_items,
        })
    }

    pub fn set_low_memory_checked(&self, enabled: bool) {
        self.low_memory_item.set_checked(enabled);
    }

    pub fn set_autostart_checked(&self, enabled: bool) {
        if let Some(ref item) = self.autostart_item {
            item.set_checked(enabled);
        }
    }

    pub fn set_full_notify_checked(&self, enabled: bool) {
        self.full_notify_item.set_checked(enabled);
    }

    pub fn set_threshold_checked(&self, threshold: u8) {
        for (pct, item) in &self.threshold_items {
            item.set_checked(*pct == threshold);
        }
    }

    /// 트레이 툴팁, 메뉴바 텍스트(macOS), 우클릭 상단 읽기 전용 잔량 목록을 변경분만 갱신
    pub fn update_batteries(
        &mut self,
        devices: &[DeviceBattery],
        aliases: &HashMap<String, String>,
        hidden_devices: &[String],
    ) {
        let visible = filter_visible_devices(devices, hidden_devices);

        let tooltip = format_tooltip(&visible, aliases);
        if tooltip != self.last_tooltip {
            match self.tray_icon.set_tooltip(Some(&tooltip)) {
                Ok(()) => self.last_tooltip = tooltip,
                Err(e) => eprintln!("트레이 툴팁 갱신 실패: {e}"),
            }
        }

        let title = format_title(&visible);
        if title != self.last_title {
            self.tray_icon.set_title(Some(&title));
            self.last_title = title;
        }

        // 우클릭 메뉴 상단 기기별 잔량 읽기 전용 항목을 제자리(set_text) + 차이분만 반영
        let new_lines = format_menu_status_lines(&visible, aliases);
        if new_lines == self.last_menu_lines {
            return;
        }

        let common_len = self.device_status_items.len().min(new_lines.len());
        for i in 0..common_len {
            if self.last_menu_lines.get(i) != Some(&new_lines[i]) {
                self.device_status_items[i].set_text(&new_lines[i]);
                if let Some(slot) = self.last_menu_lines.get_mut(i) {
                    *slot = new_lines[i].clone();
                }
            }
        }

        // 개수가 줄어든 경우 뒤쪽 초과 항목부터 제거 (구분선 인덱스 유지)
        while self.device_status_items.len() > new_lines.len() {
            let Some(item) = self.device_status_items.last() else {
                break;
            };
            if self.menu.remove(item).is_ok() {
                self.device_status_items.pop();
                self.last_menu_lines.pop();
            } else {
                break;
            }
        }

        // 개수가 늘어난 경우 구분선 앞 오름차순 인덱스에 삽입
        for (idx, line) in new_lines.iter().enumerate().skip(common_len) {
            let item = MenuItem::new(line, false, None);
            if self.menu.insert(&item, idx).is_ok() {
                self.device_status_items.push(item);
                self.last_menu_lines.push(line.clone());
            } else {
                break;
            }
        }
    }
}

fn parse_menu_action(id: &str) -> Option<TrayAction> {
    match id {
        MENU_TOGGLE_ID => Some(TrayAction::ToggleWindow),
        MENU_DISCOVER_ID => Some(TrayAction::OpenDiscovery),
        MENU_COLORS_ID => Some(TrayAction::OpenColors),
        MENU_MANAGE_ID => Some(TrayAction::OpenManage),
        MENU_LOW_MEMORY_ID => Some(TrayAction::ToggleLowMemoryMode),
        MENU_AUTOSTART_ID => Some(TrayAction::ToggleAutoStart),
        MENU_FULL_NOTIFY_ID => Some(TrayAction::ToggleFullChargeNotify),
        MENU_QUIT_ID => Some(TrayAction::Quit),
        _ => id
            .strip_prefix(MENU_THRESHOLD_PREFIX)?
            .parse::<u8>()
            .ok()
            .map(TrayAction::SetLowBatteryThreshold),
    }
}

fn format_device_line(d: &DeviceBattery, aliases: &HashMap<String, String>) -> String {
    let name = display_name_for(&d.name, aliases);
    let suffix = if d.is_charging { " ⚡" } else { "" };
    format!("{name}: {}%{suffix}", d.percentage)
}

fn format_menu_status_lines(
    devices: &[&DeviceBattery],
    aliases: &HashMap<String, String>,
) -> Vec<String> {
    if devices.is_empty() {
        return vec!["연결된 기기 없음".to_string()];
    }
    devices
        .iter()
        .map(|d| format_device_line(d, aliases))
        .collect()
}

fn format_tooltip(devices: &[&DeviceBattery], aliases: &HashMap<String, String>) -> String {
    if devices.is_empty() {
        return "gear-battery-trace (연결된 기기 없음)".to_string();
    }

    let raw = devices
        .iter()
        .map(|d| format_device_line(d, aliases))
        .collect::<Vec<_>>()
        .join("\n");

    truncate_utf16(&raw, MAX_TOOLTIP_UTF16_UNITS)
}

fn truncate_utf16(text: &str, max_units: usize) -> String {
    if text.encode_utf16().count() <= max_units {
        return text.to_string();
    }

    let mut out = String::new();
    let mut units = 0;
    let limit = max_units.saturating_sub(1); // 말줄임표('…', 1 UTF-16 unit) 자리 확보
    for ch in text.chars() {
        let len = ch.len_utf16();
        if units + len > limit {
            break;
        }
        out.push(ch);
        units += len;
    }
    out.push('…');
    out
}

fn format_title(devices: &[&DeviceBattery]) -> String {
    let Some(min_pct) = devices.iter().map(|d| d.percentage).min() else {
        return String::new();
    };
    // macOS 노치/좁은 메뉴바에서 아이콘이 잘려 사라지지 않도록 최저 잔량만 간결하게 표시
    format!(" {min_pct}%")
}

fn threshold_label(pct: u8) -> String {
    if pct == 0 {
        "끄기".to_string()
    } else if pct == DEFAULT_LOW_BATTERY_THRESHOLD {
        format!("{pct}% (기본)")
    } else {
        format!("{pct}%")
    }
}

/// 외부 이미지 파일 없이 코드로 32x32 도넛 모양 RGBA 트레이 아이콘 생성
fn create_tray_icon() -> Icon {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];

    let center = (SIZE as f32 - 1.0) / 2.0;
    let outer_r = 12.5_f32;
    let inner_r = 7.5_f32;

    // macOS 템플릿 아이콘은 알파 채널만 사용, Windows는 민트 그린으로 렌더링
    #[cfg(target_os = "macos")]
    let (r, g, b) = (0u8, 0u8, 0u8);
    #[cfg(not(target_os = "macos"))]
    let (r, g, b) = (82u8, 214u8, 129u8);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();

            // 아래쪽 90도를 비운 오픈형 도넛 (gauge.rs와 통일된 디자인)
            let is_bottom_gap = dy > 0.0 && dx.abs() < dy;
            if dist >= inner_r && dist <= outer_r && !is_bottom_gap {
                let idx = ((y * SIZE + x) * 4) as usize;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE).expect("트레이 아이콘 생성 실패")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_device(name: &str, percentage: u8, is_charging: bool) -> DeviceBattery {
        DeviceBattery {
            id: Arc::from(name),
            name: Arc::from(name),
            percentage,
            is_charging,
            estimated_remaining_mins: None,
        }
    }

    #[test]
    fn parses_menu_actions() {
        assert_eq!(parse_menu_action("toggle"), Some(TrayAction::ToggleWindow));
        assert_eq!(
            parse_menu_action("discover"),
            Some(TrayAction::OpenDiscovery)
        );
        assert_eq!(parse_menu_action("colors"), Some(TrayAction::OpenColors));
        assert_eq!(parse_menu_action("manage"), Some(TrayAction::OpenManage));
        assert_eq!(
            parse_menu_action("low_memory_mode"),
            Some(TrayAction::ToggleLowMemoryMode)
        );
        assert_eq!(
            parse_menu_action("autostart"),
            Some(TrayAction::ToggleAutoStart)
        );
        assert_eq!(
            parse_menu_action("notify_full_charge"),
            Some(TrayAction::ToggleFullChargeNotify)
        );
        assert_eq!(parse_menu_action("quit"), Some(TrayAction::Quit));
        assert_eq!(
            parse_menu_action("threshold:25"),
            Some(TrayAction::SetLowBatteryThreshold(25))
        );
        assert_eq!(parse_menu_action("threshold:abc"), None);
        assert_eq!(parse_menu_action("unknown"), None);
    }

    #[test]
    fn formats_tooltip_title_and_menu_lines_with_aliases() {
        let mut aliases = HashMap::new();
        aliases.insert("Mouse".to_string(), "DAV3".to_string());

        assert_eq!(
            format_tooltip(&[], &aliases),
            "gear-battery-trace (연결된 기기 없음)"
        );
        assert_eq!(format_title(&[]), "");
        assert_eq!(format_menu_status_lines(&[], &aliases), vec!["연결된 기기 없음"]);

        let two = [
            sample_device("Mouse", 80, false),
            sample_device("Keyboard", 45, true),
        ];
        let two_refs: Vec<&DeviceBattery> = two.iter().collect();
        assert_eq!(
            format_tooltip(&two_refs, &aliases),
            "DAV3: 80%\nKeyboard: 45% ⚡"
        );
        assert_eq!(format_title(&two_refs), " 45%");
        assert_eq!(
            format_menu_status_lines(&two_refs, &aliases),
            vec!["DAV3: 80%", "Keyboard: 45% ⚡"]
        );

        let four = [
            sample_device("A", 90, false),
            sample_device("B", 30, false),
            sample_device("C", 75, false),
            sample_device("D", 50, false),
        ];
        let four_refs: Vec<&DeviceBattery> = four.iter().collect();
        assert_eq!(format_title(&four_refs), " 30%");

        // Windows NOTIFYICONDATAW.szTip 127 UTF-16 제한 준수 검증
        let many: Vec<DeviceBattery> = (1..=6)
            .map(|i| sample_device(&format!("Razer DeathAdder V3 HyperSpeed #{i}"), 50, true))
            .collect();
        let many_refs: Vec<&DeviceBattery> = many.iter().collect();
        let tooltip = format_tooltip(&many_refs, &aliases);
        assert!(tooltip.encode_utf16().count() <= MAX_TOOLTIP_UTF16_UNITS);
        assert!(tooltip.ends_with('…'));
    }
}
