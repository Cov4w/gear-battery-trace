#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod gauge;
mod logitech;
mod notifier;
mod tray;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use config::{
    AppConfig, read_battery_state, reset_threshold_for, state_file_path, write_battery_state,
};
use eframe::egui;
use hidapi::HidApi;
use logitech::{DeviceBattery, LogitechManager};
use notifier::LowBatteryNotifier;
use tray::{AppTray, TrayAction};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

const POPUP_ARG: &str = "--popup";
const POPUP_QUIT_SIGNAL: &[u8] = b"QUIT";
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const RESCAN_EVERY_N_TICKS: u32 = 3; // 15초마다 새 기기/절전 해제 기기 재탐색

const MAX_COLUMNS: usize = 3;
const GAUGE_CELL_SIZE: f32 = 228.0;
const WINDOW_PADDING: f32 = 16.0;

fn compute_window_size(device_count: usize) -> egui::Vec2 {
    let count = device_count.max(1);
    let cols = count.min(MAX_COLUMNS);
    let rows = count.div_ceil(MAX_COLUMNS);
    egui::vec2(
        cols as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING,
        rows as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING,
    )
}

fn spawn_relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).spawn();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowAction {
    None,
    MinimizeToTray,
    QuitApp,
}

/// 공통 도넛 게이지 카드 UI 렌더링 (상주 모드 & --popup 모드 공용)
/// - 상단에 마우스를 올리면 OS 스타일에 맞는 종료(×) / 최소화(−) 버튼 표시
/// - 종료 버튼 클릭 시 확인 오버레이를 한 번 거쳐 최종 종료
fn render_battery_card(
    ui: &mut egui::Ui,
    devices: &[DeviceBattery],
    confirm_quit: &mut bool,
) -> WindowAction {
    let mut action = WindowAction::None;

    let panel_frame = egui::Frame::central_panel(ui.style())
        .fill(egui::Color32::from_rgb(13, 17, 23)) // 딥 다크 네이비 배경
        .corner_radius(16.0) // 둥근 카드 모서리
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 54, 61))); // 은은한 테두리

    egui::CentralPanel::default()
        .frame(panel_frame)
        .show(ui, |ui| {
            let card_rect = ui.max_rect();

            if *confirm_quit {
                action = draw_quit_confirm_overlay(ui, card_rect, confirm_quit);
                return;
            }

            let top_hover_zone = egui::Rect::from_min_size(
                card_rect.min,
                egui::vec2(card_rect.width(), 36.0),
            );
            let show_controls = ui.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| top_hover_zone.contains(p))
            });

            let mut over_control = false;
            if show_controls {
                let (btn_action, hovered) = draw_top_window_controls(ui, card_rect);
                match btn_action {
                    WindowAction::QuitApp => *confirm_quit = true,
                    other => action = other,
                }
                over_control = hovered;
            }

            // 컨트롤 버튼 위가 아닐 때만 카드 드래그로 창 이동
            if !over_control {
                let drag_resp = ui.interact(
                    card_rect,
                    ui.scope_id().with("window_drag"),
                    egui::Sense::drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }

            if devices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label("Searching for Logitech devices...");
                });
            } else {
                ui.vertical_centered(|ui| {
                    for row in devices.chunks(MAX_COLUMNS) {
                        ui.horizontal(|ui| {
                            for dev in row {
                                gauge::draw_donut_gauge(
                                    ui,
                                    &dev.name,
                                    dev.percentage,
                                    dev.is_charging,
                                );
                            }
                        });
                    }
                });
            }
        });

    action
}

/// 종료 버튼 클릭 시 한 번 더 확인하는 카드 내 오버레이 다이얼로그
fn draw_quit_confirm_overlay(
    ui: &mut egui::Ui,
    card_rect: egui::Rect,
    confirm_quit: &mut bool,
) -> WindowAction {
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *confirm_quit = false;
        return WindowAction::None;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        *confirm_quit = false;
        return WindowAction::QuitApp;
    }

    let mut action = WindowAction::None;
    ui.painter().rect_filled(
        card_rect,
        16.0,
        egui::Color32::from_rgba_unmultiplied(10, 14, 20, 220),
    );

    let dialog_size = egui::vec2(196.0, 112.0);
    let dialog_rect = egui::Rect::from_center_size(card_rect.center(), dialog_size);
    ui.painter().rect(
        dialog_rect,
        12.0,
        egui::Color32::from_rgb(22, 27, 34),
        egui::Stroke::new(1.0, egui::Color32::from_rgb(56, 64, 74)),
        egui::StrokeKind::Inside,
    );

    ui.scope_builder(egui::UiBuilder::new().max_rect(dialog_rect.shrink(12.0)), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Quit app?")
                    .size(15.0)
                    .strong()
                    .color(egui::Color32::WHITE),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Background tracking will stop.")
                    .size(11.0)
                    .color(egui::Color32::from_rgb(139, 148, 158)),
            );
            ui.add_space(14.0);

            ui.columns(2, |cols| {
                cols[0].vertical_centered_justified(|ui| {
                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("Cancel")
                            .size(12.5)
                            .color(egui::Color32::from_rgb(220, 226, 234)),
                    )
                    .fill(egui::Color32::from_rgb(38, 45, 56))
                    .corner_radius(6.0);
                    if ui.add_sized([74.0, 26.0], cancel_btn).clicked() {
                        *confirm_quit = false;
                    }
                });

                cols[1].vertical_centered_justified(|ui| {
                    let quit_btn = egui::Button::new(
                        egui::RichText::new("Quit")
                            .size(12.5)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(218, 54, 51))
                    .corner_radius(6.0);
                    if ui.add_sized([74.0, 26.0], quit_btn).clicked() {
                        *confirm_quit = false;
                        action = WindowAction::QuitApp;
                    }
                });
            });
        });
    });

    action
}

/// 실행 환경(macOS / Windows)에 맞는 상단 호버 컨트롤 버튼 렌더링
#[cfg(target_os = "macos")]
fn draw_top_window_controls(ui: &mut egui::Ui, card_rect: egui::Rect) -> (WindowAction, bool) {
    let radius = 6.5_f32;
    let close_center = egui::pos2(card_rect.left() + 18.0, card_rect.top() + 16.0);
    let min_center = egui::pos2(card_rect.left() + 38.0, card_rect.top() + 16.0);

    let close_rect = egui::Rect::from_center_size(close_center, egui::vec2(16.0, 16.0));
    let min_rect = egui::Rect::from_center_size(min_center, egui::vec2(16.0, 16.0));

    let close_resp = ui
        .interact(
            close_rect,
            ui.scope_id().with("win_close_btn"),
            egui::Sense::click(),
        )
        .on_hover_text("Quit");
    let min_resp = ui
        .interact(
            min_rect,
            ui.scope_id().with("win_min_btn"),
            egui::Sense::click(),
        )
        .on_hover_text("Minimize (Sleep)");

    let painter = ui.painter();
    let icon_color = egui::Color32::from_rgb(45, 20, 18);

    // 1. 종료 버튼 (macOS 빨강 신호등)
    let close_fill = if close_resp.hovered() {
        egui::Color32::from_rgb(255, 110, 102)
    } else {
        egui::Color32::from_rgb(255, 95, 86)
    };
    painter.circle_filled(close_center, radius, close_fill);
    if close_resp.hovered() {
        let d = 3.0;
        let stroke = egui::Stroke::new(1.4, icon_color);
        painter.line_segment(
            [
                egui::pos2(close_center.x - d, close_center.y - d),
                egui::pos2(close_center.x + d, close_center.y + d),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(close_center.x + d, close_center.y - d),
                egui::pos2(close_center.x - d, close_center.y + d),
            ],
            stroke,
        );
    }

    // 2. 최소화 버튼 (macOS 노랑 신호등)
    let min_fill = if min_resp.hovered() {
        egui::Color32::from_rgb(255, 204, 72)
    } else {
        egui::Color32::from_rgb(255, 189, 46)
    };
    painter.circle_filled(min_center, radius, min_fill);
    if min_resp.hovered() {
        let d = 3.2;
        let stroke = egui::Stroke::new(1.5, icon_color);
        painter.line_segment(
            [
                egui::pos2(min_center.x - d, min_center.y),
                egui::pos2(min_center.x + d, min_center.y),
            ],
            stroke,
        );
    }

    let hovered = close_resp.hovered() || min_resp.hovered();
    let action = if close_resp.clicked() {
        WindowAction::QuitApp
    } else if min_resp.clicked() {
        WindowAction::MinimizeToTray
    } else {
        WindowAction::None
    };

    (action, hovered)
}

/// Windows / 기타 OS 스타일 우상단 캡션 버튼([ — ][ × ]) 렌더링
#[cfg(not(target_os = "macos"))]
fn draw_top_window_controls(ui: &mut egui::Ui, card_rect: egui::Rect) -> (WindowAction, bool) {
    let btn_w = 34.0_f32;
    let btn_h = 26.0_f32;
    let top_y = card_rect.top() + 4.0;
    let right_x = card_rect.right() - 4.0;

    let close_rect = egui::Rect::from_min_size(
        egui::pos2(right_x - btn_w, top_y),
        egui::vec2(btn_w, btn_h),
    );
    let min_rect = egui::Rect::from_min_size(
        egui::pos2(right_x - btn_w * 2.0 - 2.0, top_y),
        egui::vec2(btn_w, btn_h),
    );

    let min_resp = ui
        .interact(
            min_rect,
            ui.scope_id().with("win_min_btn"),
            egui::Sense::click(),
        )
        .on_hover_text("Minimize (Sleep)");
    let close_resp = ui
        .interact(
            close_rect,
            ui.scope_id().with("win_close_btn"),
            egui::Sense::click(),
        )
        .on_hover_text("Quit");

    let painter = ui.painter();

    // 1. 최소화 버튼 (Windows 스타일)
    let min_bg = if min_resp.hovered() {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    painter.rect_filled(min_rect, 6.0, min_bg);
    let mc = min_rect.center();
    painter.line_segment(
        [egui::pos2(mc.x - 5.0, mc.y), egui::pos2(mc.x + 5.0, mc.y)],
        egui::Stroke::new(1.3, egui::Color32::from_rgb(215, 222, 232)),
    );

    // 2. 종료 버튼 (Windows 스타일: 호버 시 크림슨 레드)
    let close_bg = if close_resp.hovered() {
        egui::Color32::from_rgb(196, 43, 28)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    painter.rect_filled(close_rect, 6.0, close_bg);
    let cc = close_rect.center();
    let d = 4.5;
    let close_stroke = egui::Stroke::new(
        1.3,
        if close_resp.hovered() {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(215, 222, 232)
        },
    );
    painter.line_segment(
        [
            egui::pos2(cc.x - d, cc.y - d),
            egui::pos2(cc.x + d, cc.y + d),
        ],
        close_stroke,
    );
    painter.line_segment(
        [
            egui::pos2(cc.x + d, cc.y - d),
            egui::pos2(cc.x - d, cc.y + d),
        ],
        close_stroke,
    );

    let hovered = close_resp.hovered() || min_resp.hovered();
    let action = if close_resp.clicked() {
        WindowAction::QuitApp
    } else if min_resp.clicked() {
        WindowAction::MinimizeToTray
    } else {
        WindowAction::None
    };

    (action, hovered)
}

/// 공통 HID++ 백그라운드 폴러 (상주 모드 & 저메모리 데몬 모드 공용)
fn spawn_hid_poller(
    threshold: Arc<AtomicU8>,
    should_continue: impl Fn() -> bool + Send + 'static,
    on_update: impl Fn(Vec<DeviceBattery>) + Send + 'static,
) {
    thread::spawn(move || {
        let mut api = match HidApi::new() {
            Ok(api) => api,
            Err(e) => {
                eprintln!("HidApi 초기화 실패: {e}");
                return;
            }
        };
        let init_threshold = threshold.load(Ordering::Relaxed);
        let mut manager = LogitechManager::new();
        let mut notifier =
            LowBatteryNotifier::new(init_threshold, reset_threshold_for(init_threshold));
        let mut prev_devices: Vec<DeviceBattery> = Vec::new();
        let mut has_published = false;
        let mut tick: u32 = 0;

        loop {
            if !should_continue() {
                break;
            }

            notifier.set_threshold(threshold.load(Ordering::Relaxed));

            if tick.is_multiple_of(RESCAN_EVERY_N_TICKS) || manager.device_count() == 0 {
                manager.scan(&mut api);
            }
            tick = tick.wrapping_add(1);

            let devices = manager.read_all();
            for dev in &devices {
                notifier.check_and_notify(&dev.id, &dev.name, dev.percentage, dev.is_charging);
            }

            if !has_published || devices != prev_devices {
                prev_devices.clone_from(&devices);
                has_published = true;
                on_update(devices);
            }

            thread::sleep(POLL_INTERVAL);
        }
    });
}

// ============================================================================
// 1. 상주 모드 (원래 모드: 단일 프로세스 eframe + 트레이)
// ============================================================================

struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

struct ResidentApp {
    devices: Vec<DeviceBattery>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    pending_threshold_sync: Arc<Mutex<Option<u8>>>,
    confirm_quit: bool,
    last_window_size: egui::Vec2,
}

impl eframe::App for ResidentApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.input(|i| i.viewport().close_requested()) && !self.quitting.load(Ordering::Relaxed) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.visible.store(false, Ordering::Relaxed);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        if !self.confirm_quit && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.visible.store(false, Ordering::Relaxed);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        if let Ok(mut pending) = self.pending_threshold_sync.lock()
            && let Some(pct) = pending.take()
        {
            self.tray.set_threshold_checked(pct);
        }

        let mut updated = false;
        if let Ok(state) = self.shared.lock()
            && state.version != self.seen_version
        {
            self.devices.clone_from(&state.devices);
            self.seen_version = state.version;
            updated = true;
        }
        if updated {
            self.tray.update_batteries(&self.devices);
            let target_size = compute_window_size(self.devices.len());
            if target_size != self.last_window_size {
                self.last_window_size = target_size;
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
            }
        }

        match render_battery_card(ui, &self.devices, &mut self.confirm_quit) {
            WindowAction::MinimizeToTray => {
                self.visible.store(false, Ordering::Relaxed);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            WindowAction::QuitApp => {
                self.quitting.store(true, Ordering::Relaxed);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::None => {}
        }
    }
}

fn run_resident_app(initial_config: AppConfig) -> eframe::Result {
    let initial_size = compute_window_size(1);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(initial_size)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_visible(false),
        ..Default::default()
    };

    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(move |cc| {
            let shared = Arc::new(Mutex::new(SharedBatteries {
                version: 0,
                devices: Vec::new(),
            }));
            let threshold = Arc::new(AtomicU8::new(initial_config.low_battery_threshold));
            let visible = Arc::new(AtomicBool::new(false));
            let quitting = Arc::new(AtomicBool::new(false));
            let config_state = Arc::new(Mutex::new(initial_config));
            let pending_threshold_sync = Arc::new(Mutex::new(None));

            let weak_shared: Weak<Mutex<SharedBatteries>> = Arc::downgrade(&shared);
            let poller_ctx = cc.egui_ctx.clone();
            let poller_weak_check = Weak::clone(&weak_shared);
            spawn_hid_poller(
                Arc::clone(&threshold),
                move || poller_weak_check.strong_count() > 0,
                move |devices| {
                    if let Some(arc) = weak_shared.upgrade()
                        && let Ok(mut state) = arc.lock()
                    {
                        state.devices = devices;
                        state.version = state.version.wrapping_add(1);
                        poller_ctx.request_repaint();
                    }
                },
            );

            let cb_ctx = cc.egui_ctx.clone();
            let cb_visible = Arc::clone(&visible);
            let cb_quitting = Arc::clone(&quitting);
            let cb_threshold = Arc::clone(&threshold);
            let cb_config = Arc::clone(&config_state);
            let cb_pending = Arc::clone(&pending_threshold_sync);

            let tray = AppTray::new(initial_config, move |action| match action {
                TrayAction::ToggleWindow => {
                    let next = !cb_visible.load(Ordering::Relaxed);
                    cb_visible.store(next, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(next));
                    if next {
                        cb_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        cb_ctx.request_repaint();
                    }
                }
                TrayAction::SetLowBatteryThreshold(pct) => {
                    cb_threshold.store(pct, Ordering::Relaxed);
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.low_battery_threshold = pct;
                        cfg.save();
                    }
                    if let Ok(mut pending) = cb_pending.lock() {
                        *pending = Some(pct);
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::ToggleLowMemoryMode => {
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.low_memory_mode = !cfg.low_memory_mode;
                        cfg.save();
                    }
                    spawn_relaunch();
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                TrayAction::Quit => {
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            })?;

            Ok(Box::new(ResidentApp {
                devices: Vec::new(),
                shared,
                seen_version: 0,
                tray,
                visible,
                quitting,
                pending_threshold_sync,
                confirm_quit: false,
                last_window_size: initial_size,
            }))
        }),
    )
}

// ============================================================================
// 2. 저메모리 모드 (2단계: GUI/GPU 없는 트레이 데몬 + 클릭 시 --popup 실행)
// ============================================================================

#[derive(Debug)]
enum DaemonEvent {
    Tray(TrayAction),
    BatteriesUpdated(Vec<DeviceBattery>),
    PopupClosed { quit_app: bool },
}

struct LowMemoryDaemon {
    config: AppConfig,
    threshold: Arc<AtomicU8>,
    running: Arc<AtomicBool>,
    state_path: PathBuf,
    proxy: EventLoopProxy<DaemonEvent>,
    tray: Option<AppTray>,
    popup_child: Option<Child>,
    latest_devices: Vec<DeviceBattery>,
}

impl LowMemoryDaemon {
    fn kill_popup(&mut self) {
        if let Some(mut child) = self.popup_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn toggle_popup(&mut self) {
        if let Some(mut child) = self.popup_child.take() {
            match child.try_wait() {
                Ok(None) => {
                    // 이미 떠 있으면 종료(숨기기)
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                _ => {
                    // 이미 사용자가 닫은 상태 → 아래에서 새로 실행
                }
            }
        }

        write_battery_state(&self.state_path, &self.latest_devices);
        if let Ok(exe) = std::env::current_exe()
            && let Ok(mut child) = Command::new(exe)
                .arg(POPUP_ARG)
                .arg(&self.state_path)
                .stdout(Stdio::piped())
                .spawn()
        {
            if let Some(mut stdout) = child.stdout.take() {
                let proxy = self.proxy.clone();
                thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = stdout.read_to_end(&mut buf);
                    let quit_app = buf == POPUP_QUIT_SIGNAL;
                    let _ = proxy.send_event(DaemonEvent::PopupClosed { quit_app });
                });
            }
            self.popup_child = Some(child);
        }
    }
}

impl ApplicationHandler<DaemonEvent> for LowMemoryDaemon {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.tray.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        match AppTray::new(self.config, move |action| {
            let _ = proxy.send_event(DaemonEvent::Tray(action));
        }) {
            Ok(tray) => {
                tray.update_batteries(&self.latest_devices);
                self.tray = Some(tray);
            }
            Err(e) => eprintln!("트레이 생성 실패: {e}"),
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        _event: WindowEvent,
    ) {
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DaemonEvent) {
        match event {
            DaemonEvent::BatteriesUpdated(devices) => {
                self.latest_devices = devices;
                if let Some(ref tray) = self.tray {
                    tray.update_batteries(&self.latest_devices);
                }
            }
            DaemonEvent::Tray(TrayAction::ToggleWindow) => {
                self.toggle_popup();
            }
            DaemonEvent::Tray(TrayAction::SetLowBatteryThreshold(pct)) => {
                self.config.low_battery_threshold = pct;
                self.config.save();
                self.threshold.store(pct, Ordering::Relaxed);
                if let Some(ref tray) = self.tray {
                    tray.set_threshold_checked(pct);
                }
            }
            DaemonEvent::Tray(TrayAction::ToggleLowMemoryMode) => {
                self.config.low_memory_mode = !self.config.low_memory_mode;
                self.config.save();
                if let Some(ref tray) = self.tray {
                    tray.set_low_memory_checked(self.config.low_memory_mode);
                }
                self.kill_popup();
                self.running.store(false, Ordering::Relaxed);
                spawn_relaunch();
                event_loop.exit();
            }
            DaemonEvent::Tray(TrayAction::Quit) => {
                self.kill_popup();
                self.running.store(false, Ordering::Relaxed);
                event_loop.exit();
            }
            DaemonEvent::PopupClosed { quit_app } => {
                if let Some(mut child) = self.popup_child.take() {
                    let _ = child.wait();
                }
                if quit_app {
                    self.running.store(false, Ordering::Relaxed);
                    event_loop.exit();
                }
            }
        }
    }
}

fn run_low_memory_daemon(config: AppConfig) {
    let mut builder = EventLoop::<DaemonEvent>::with_user_event();

    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }

    let event_loop = match builder.build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("이벤트 루프 초기화 실패: {e}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let threshold = Arc::new(AtomicU8::new(config.low_battery_threshold));
    let running = Arc::new(AtomicBool::new(true));
    let state_path = state_file_path();
    write_battery_state(&state_path, &[]);

    let poller_running = Arc::clone(&running);
    let poller_proxy = proxy.clone();
    let poller_state_path = state_path.clone();
    spawn_hid_poller(
        Arc::clone(&threshold),
        move || poller_running.load(Ordering::Relaxed),
        move |devices| {
            write_battery_state(&poller_state_path, &devices);
            let _ = poller_proxy.send_event(DaemonEvent::BatteriesUpdated(devices));
        },
    );

    let mut daemon = LowMemoryDaemon {
        config,
        threshold,
        running,
        state_path,
        proxy,
        tray: None,
        popup_child: None,
        latest_devices: Vec::new(),
    };

    if let Err(e) = event_loop.run_app(&mut daemon) {
        eprintln!("데몬 이벤트 루프 오류: {e}");
    }
}

// ============================================================================
// 3. 저메모리 모드 전용 --popup 서브프로세스 (닫으면 GPU 메모리 즉시 반환)
// ============================================================================

struct PopupApp {
    state_path: PathBuf,
    devices: Vec<DeviceBattery>,
    last_refresh: Instant,
    confirm_quit: bool,
    last_window_size: egui::Vec2,
}

impl eframe::App for PopupApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.confirm_quit && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // 팝업이 열려 있는 동안 1초마다 데몬이 기록한 상태 파일 동기화
        if self.last_refresh.elapsed() >= Duration::from_secs(1) {
            self.last_refresh = Instant::now();
            let latest = read_battery_state(&self.state_path);
            if latest != self.devices {
                self.devices = latest;
                let target_size = compute_window_size(self.devices.len());
                if target_size != self.last_window_size {
                    self.last_window_size = target_size;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
                }
            }
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        match render_battery_card(ui, &self.devices, &mut self.confirm_quit) {
            WindowAction::MinimizeToTray => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::QuitApp => {
                let mut stdout = std::io::stdout().lock();
                let _ = stdout.write_all(POPUP_QUIT_SIGNAL);
                let _ = stdout.flush();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::None => {}
        }
    }
}

fn run_popup_window(state_path: PathBuf) -> eframe::Result {
    let initial_devices = read_battery_state(&state_path);
    let initial_size = compute_window_size(initial_devices.len());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(initial_size)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(true),
        ..Default::default()
    };

    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(PopupApp {
                state_path,
                devices: initial_devices,
                last_refresh: Instant::now(),
                confirm_quit: false,
                last_window_size: initial_size,
            }))
        }),
    )
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(POPUP_ARG) {
        let path = args.next().map(PathBuf::from).unwrap_or_else(state_file_path);
        return run_popup_window(path);
    }

    let config = AppConfig::load();
    if config.low_memory_mode {
        run_low_memory_daemon(config);
        Ok(())
    } else {
        run_resident_app(config)
    }
}
