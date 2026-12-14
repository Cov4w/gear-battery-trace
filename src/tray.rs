use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::logitech::DeviceBattery;

const MENU_TOGGLE_ID: &str = "toggle";
const MENU_QUIT_ID: &str = "quit";

/// Windows 10/11 트레이 설정 유지를 위한 고정 GUID
const WINDOWS_TRAY_GUID: u128 = 0x6e4a_8c1b_9f2d_4a3e_b5c6_7d8e_9f0a_1b2c;

/// 시스템 트레이(macOS 메뉴바 / Windows 10·11 작업표시줄) 관리 구조체
pub struct AppTray {
    tray_icon: TrayIcon,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
}

impl AppTray {
    /// 트레이 아이콘과 메뉴를 생성하고 클릭 이벤트 핸들러를 등록
    /// (macOS/Windows 모두 메인 스레드에서 호출해야 함)
    pub fn new(ctx: egui::Context, initially_visible: bool) -> Result<Self, tray_icon::Error> {
        let visible = Arc::new(AtomicBool::new(initially_visible));
        let quitting = Arc::new(AtomicBool::new(false));

        let menu = Menu::new();
        let toggle_item = MenuItem::with_id(MENU_TOGGLE_ID, "열기 / 숨기기", true, None);
        let quit_item = MenuItem::with_id(MENU_QUIT_ID, "종료", true, None);
        let _ = menu.append(&toggle_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit_item);

        let icon = create_tray_icon();
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false) // 좌클릭: 창 토글, 우클릭: 컨텍스트 메뉴
            .with_tooltip("gear-battery-trace")
            .with_autosave_name("gear-battery-trace") // macOS 메뉴바 위치 기억
            .with_guid(WINDOWS_TRAY_GUID); // Windows 10/11 트레이 아이콘 설정 기억

        // macOS는 템플릿 아이콘(라이트/다크 자동 반전), Windows는 컬러 아이콘 사용
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);

        let tray_icon = builder.build()?;

        // 1. 트레이 아이콘 좌클릭 → 팝업 창 토글
        let click_ctx = ctx.clone();
        let click_visible = Arc::clone(&visible);
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_window(&click_ctx, &click_visible);
            }
        }));

        // 2. 트레이 메뉴 항목 클릭 → 토글 또는 완전 종료
        let menu_ctx = ctx;
        let menu_visible = Arc::clone(&visible);
        let menu_quitting = Arc::clone(&quitting);
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            match event.id().as_ref() {
                MENU_TOGGLE_ID => toggle_window(&menu_ctx, &menu_visible),
                MENU_QUIT_ID => {
                    menu_quitting.store(true, Ordering::Relaxed);
                    menu_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        })));

        Ok(Self {
            tray_icon,
            visible,
            quitting,
        })
    }

    /// 팝업 창만 숨기고 앱은 백그라운드(트레이)에 유지
    pub fn hide_window(&self, ctx: &egui::Context) {
        self.visible.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    /// 트레이 메뉴에서 '종료'를 눌렀는지 여부
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Relaxed)
    }

    /// 트레이 툴팁(macOS/Windows) 및 메뉴바 텍스트(macOS)에 연결된 모든 기기 배터리 반영
    pub fn update_batteries(&self, devices: &[DeviceBattery]) {
        if devices.is_empty() {
            let _ = self
                .tray_icon
                .set_tooltip(Some("gear-battery-trace (연결된 기기 없음)"));
            self.tray_icon.set_title(Some(""));
            return;
        }

        let tooltip = devices
            .iter()
            .map(|d| {
                let suffix = if d.is_charging { " ⚡" } else { "" };
                format!("{}: {}%{suffix}", d.name, d.percentage)
            })
            .collect::<Vec<_>>()
            .join("\n");
        let _ = self.tray_icon.set_tooltip(Some(tooltip));

        let title = if devices.len() <= 3 {
            let joined = devices
                .iter()
                .map(|d| format!("{}%", d.percentage))
                .collect::<Vec<_>>()
                .join(" · ");
            format!(" {joined}")
        } else {
            let min_pct = devices.iter().map(|d| d.percentage).min().unwrap_or(0);
            format!(" {min_pct}% ({})", devices.len())
        };
        self.tray_icon.set_title(Some(title));
    }
}

/// 현재 창 표시 상태를 반전시키고 OS 창에 명령 전달
fn toggle_window(ctx: &egui::Context, visible: &AtomicBool) {
    let next = !visible.load(Ordering::Relaxed);
    visible.store(next, Ordering::Relaxed);

    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(next));
    if next {
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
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
