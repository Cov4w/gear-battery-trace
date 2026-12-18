use std::collections::HashMap;

use eframe::egui;

use crate::color_picker::{ColorEditorState, ColorPickerAction, draw_color_editor_panel};
use crate::device::DeviceBattery;
use crate::gauge;
use crate::system_bt::{DiscoveredDevice, DiscoveryStatus};

const MAX_COLUMNS: usize = 3;
const GAUGE_CELL_SIZE: f32 = 228.0;
const WINDOW_PADDING: f32 = 16.0;
const TOP_CONTROLS_OFFSET: f32 = 14.0;
pub const DISCOVERY_WINDOW_SIZE: egui::Vec2 = egui::vec2(360.0, 340.0);

const CARD_BG: egui::Color32 = egui::Color32::from_rgb(13, 17, 23);
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(48, 54, 61);
pub(crate) const ROW_BG: egui::Color32 = egui::Color32::from_rgb(20, 26, 35);
pub(crate) const ROW_BG_HOVER: egui::Color32 = egui::Color32::from_rgb(28, 36, 48);
pub(crate) const BTN_BG: egui::Color32 = egui::Color32::from_rgb(38, 45, 56);
const DIALOG_BG: egui::Color32 = egui::Color32::from_rgb(22, 27, 34);
const DIALOG_BORDER: egui::Color32 = egui::Color32::from_rgb(56, 64, 74);
pub(crate) const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(139, 148, 158);
const ACCENT_GREEN: egui::Color32 = egui::Color32::from_rgb(82, 214, 129);
const ACCENT_AMBER: egui::Color32 = egui::Color32::from_rgb(245, 185, 66);
const ACCENT_BLUE: egui::Color32 = egui::Color32::from_rgb(88, 166, 255);

/// 공용 다크 슬레이트 보조 버튼 생성 헬퍼
pub(crate) fn dark_button(label: &str, font_size: f32) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(label)
            .size(font_size)
            .color(egui::Color32::from_rgb(220, 226, 234)),
    )
    .fill(BTN_BG)
    .corner_radius(6.0)
}

// Windows OpenGL(glow)에서는 투명 둥근 모서리 바깥쪽이 하얗게 비칠 수 있어 직각 불투명 카드 사용
#[cfg(target_os = "windows")]
const CARD_CORNER_RADIUS: f32 = 0.0;
#[cfg(not(target_os = "windows"))]
const CARD_CORNER_RADIUS: f32 = 16.0;

pub fn card_clear_color() -> [f32; 4] {
    #[cfg(target_os = "windows")]
    {
        egui::Rgba::from(CARD_BG).to_array()
    }
    #[cfg(not(target_os = "windows"))]
    {
        egui::Rgba::TRANSPARENT.to_array()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmDeviceAction {
    Add(String),
    Remove(String),
}

#[derive(Debug, Default)]
pub struct DiscoveryState {
    pub open: bool,
    pub devices: Vec<DiscoveredDevice>,
    pub pending_confirm: Option<ConfirmDeviceAction>,
}

/// 상주 모드(`ResidentApp`)와 팝업 프로세스(`PopupApp`)가 공용으로 사용하는 카드 UI 상태
#[derive(Debug)]
pub struct CardViewState {
    pub confirm_quit: bool,
    pub discovery: DiscoveryState,
    pub color_editor: ColorEditorState,
    last_window_size: egui::Vec2,
}

impl CardViewState {
    pub fn new(initial_size: egui::Vec2) -> Self {
        Self {
            confirm_quit: false,
            discovery: DiscoveryState::default(),
            color_editor: ColorEditorState::default(),
            last_window_size: initial_size,
        }
    }

    pub fn close_subpanels(&mut self) {
        self.confirm_quit = false;
        self.discovery.open = false;
        self.discovery.pending_confirm = None;
        self.color_editor.open = false;
        self.color_editor.selected_device = None;
    }

    pub fn open_discovery(&mut self, devices: Vec<DiscoveredDevice>) {
        self.close_subpanels();
        self.discovery.open = true;
        self.discovery.devices = devices;
    }

    pub fn open_colors(&mut self) {
        self.close_subpanels();
        self.color_editor.open_list();
    }

    /// 공통 ESC 키 처리:
    /// - 색상 RGB 선택(2단계) → 기기 목록(1단계) → 도넛 카드
    /// - 탐색 화면 → 도넛 카드
    /// - 일반 카드 → 창 숨김/닫기(true)
    pub fn handle_escape(&mut self, ui: &egui::Ui) -> bool {
        if self.confirm_quit || self.discovery.pending_confirm.is_some() {
            return false;
        }
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return false;
        }
        if self.color_editor.open {
            if self.color_editor.selected_device.is_some() {
                self.color_editor.selected_device = None;
            } else {
                self.color_editor.open = false;
            }
            false
        } else if self.discovery.open {
            self.discovery.open = false;
            false
        } else {
            true
        }
    }

    pub fn sync_window_size(&mut self, ctx: &egui::Context, device_count: usize) {
        let target_size = if self.color_editor.open {
            self.color_editor.window_size()
        } else if self.discovery.open {
            DISCOVERY_WINDOW_SIZE
        } else {
            compute_window_size(device_count)
        };
        if target_size != self.last_window_size {
            self.last_window_size = target_size;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
        }
    }

    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        devices: &[DeviceBattery],
        known_devices: &[String],
        device_colors: &HashMap<String, [u8; 3]>,
    ) -> WindowAction {
        render_battery_card(
            ui,
            devices,
            known_devices,
            device_colors,
            &mut self.confirm_quit,
            &mut self.discovery,
            &mut self.color_editor,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowAction {
    None,
    MinimizeToTray,
    QuitApp,
    AddTrackedDevice(String),
    RemoveTrackedDevice(String),
    RescanDiscovery,
    SetDeviceColor { name: String, rgb: [u8; 3] },
    ClearDeviceColor(String),
}

pub fn compute_window_size(device_count: usize) -> egui::Vec2 {
    let count = device_count.max(1);
    let cols = count.min(MAX_COLUMNS);
    let rows = count.div_ceil(MAX_COLUMNS);
    egui::vec2(
        cols as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING,
        rows as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING + TOP_CONTROLS_OFFSET,
    )
}

pub fn card_native_options(
    initial_size: egui::Vec2,
    visible: bool,
    hide_taskbar: bool,
) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(initial_size)
        .with_decorations(false)
        .with_transparent(!cfg!(target_os = "windows"))
        .with_resizable(false)
        .with_visible(visible);

    if hide_taskbar {
        viewport = viewport.with_taskbar(false);
    }

    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_activation_policy(ActivationPolicy::Accessory);
        }));
    }

    options
}

/// 공통 도넛 게이지 카드, 추가 기기 탐색 & 색상 변경 UI 렌더링 (상주 모드 & --popup 모드 공용)
/// - 상단에 마우스를 올리면 OS 스타일에 맞는 종료(×) / 최소화(−) 버튼 표시
/// - 종료 버튼 클릭 시 확인 오버레이를 한 번 거쳐 최종 종료
fn render_battery_card(
    ui: &mut egui::Ui,
    devices: &[DeviceBattery],
    known_devices: &[String],
    device_colors: &HashMap<String, [u8; 3]>,
    confirm_quit: &mut bool,
    discovery: &mut DiscoveryState,
    color_editor: &mut ColorEditorState,
) -> WindowAction {
    let mut action = WindowAction::None;

    let panel_frame = egui::Frame::central_panel(ui.style())
        .fill(CARD_BG)
        .corner_radius(CARD_CORNER_RADIUS)
        .stroke(egui::Stroke::new(1.0, CARD_BORDER));

    egui::CentralPanel::default()
        .frame(panel_frame)
        .show(ui, |ui| {
            let card_rect = ui.max_rect();

            if *confirm_quit {
                action = draw_quit_confirm_overlay(ui, card_rect, confirm_quit);
                return;
            }

            if discovery.open
                && let Some(pending) = discovery.pending_confirm.clone()
            {
                action = draw_device_confirm_overlay(ui, card_rect, pending, discovery);
                return;
            }

            let top_hover_zone =
                egui::Rect::from_min_size(card_rect.min, egui::vec2(card_rect.width(), 36.0));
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

            if color_editor.open {
                match draw_color_editor_panel(
                    ui,
                    devices,
                    known_devices,
                    device_colors,
                    color_editor,
                ) {
                    ColorPickerAction::Apply { device_name, rgb } => {
                        action = WindowAction::SetDeviceColor {
                            name: device_name,
                            rgb,
                        };
                    }
                    ColorPickerAction::Reset { device_name } => {
                        action = WindowAction::ClearDeviceColor(device_name);
                    }
                    ColorPickerAction::None => {}
                }

                handle_window_drag(ui, top_hover_zone, over_control);
                return;
            }

            if discovery.open {
                let disc_action = draw_discovery_panel(ui, discovery);
                if disc_action != WindowAction::None {
                    action = disc_action;
                }

                handle_window_drag(ui, top_hover_zone, over_control);
                return;
            }

            if devices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Label::new("Searching for wireless devices...").selectable(false));
                });
            } else {
                ui.add_space(TOP_CONTROLS_OFFSET);
                ui.vertical_centered(|ui| {
                    for row in devices.chunks(MAX_COLUMNS) {
                        ui.horizontal(|ui| {
                            for dev in row {
                                let custom_color = device_colors.get(dev.name.as_ref()).copied();
                                gauge::draw_donut_gauge(
                                    ui,
                                    &dev.name,
                                    dev.percentage,
                                    dev.is_charging,
                                    custom_color,
                                );
                            }
                        });
                    }
                });
            }

            // 컨트롤 버튼 위가 아닐 때만 카드 어디든 드래그해서 창 이동
            handle_window_drag(ui, card_rect, over_control);
        });

    action
}

fn handle_window_drag(ui: &mut egui::Ui, drag_rect: egui::Rect, over_control: bool) {
    if over_control {
        return;
    }
    let drag_resp = ui.interact(
        drag_rect,
        ui.scope_id().with("window_drag"),
        egui::Sense::drag(),
    );
    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// 추가 기기 탐색 화면 렌더링
fn draw_discovery_panel(ui: &mut egui::Ui, discovery: &mut DiscoveryState) -> WindowAction {
    let mut action = WindowAction::None;

    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Discover Devices")
                .size(15.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.add(dark_button("Back", 11.5)).clicked() {
                discovery.open = false;
            }
            if ui.add(dark_button("Refresh", 11.5)).clicked() {
                action = WindowAction::RescanDiscovery;
            }
        });
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Click a trackable device to add or remove.")
                .size(11.0)
                .color(TEXT_MUTED),
        );
    });
    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if discovery.devices.is_empty() {
                ui.add_space(48.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("No devices found.")
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                });
                return;
            }

            for dev in &discovery.devices {
                let clickable = matches!(
                    dev.status,
                    DiscoveryStatus::Trackable(_) | DiscoveryStatus::UserTracking(_)
                );

                let (badge_text, badge_color) = match dev.status {
                    DiscoveryStatus::BuiltInTracking(pct) => (format!("Auto {pct}%"), ACCENT_BLUE),
                    DiscoveryStatus::UserTracking(Some(pct)) => {
                        (format!("Tracking {pct}%"), ACCENT_GREEN)
                    }
                    DiscoveryStatus::UserTracking(None) => {
                        ("Tracking (Offline)".to_string(), ACCENT_GREEN)
                    }
                    DiscoveryStatus::Trackable(pct) => (format!("Trackable {pct}%"), ACCENT_AMBER),
                    DiscoveryStatus::Unsupported => ("Unsupported".to_string(), TEXT_MUTED),
                };

                let row_width = (ui.available_width() - 16.0).max(180.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(row_width, 44.0),
                        if clickable {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        },
                    );

                    let bg = if clickable && resp.hovered() {
                        ROW_BG_HOVER
                    } else {
                        ROW_BG
                    };
                    let border = if clickable && resp.hovered() {
                        egui::Stroke::new(1.0, egui::Color32::from_rgb(72, 84, 100))
                    } else {
                        egui::Stroke::new(1.0, egui::Color32::from_rgb(36, 42, 52))
                    };
                    ui.painter()
                        .rect(rect, 8.0, bg, border, egui::StrokeKind::Inside);

                    let painter = ui.painter();
                    let name_color = if matches!(dev.status, DiscoveryStatus::Unsupported) {
                        TEXT_MUTED
                    } else {
                        egui::Color32::WHITE
                    };
                    painter.text(
                        egui::pos2(rect.left() + 12.0, rect.top() + 15.0),
                        egui::Align2::LEFT_CENTER,
                        &dev.name,
                        egui::FontId::proportional(13.0),
                        name_color,
                    );
                    painter.text(
                        egui::pos2(rect.left() + 12.0, rect.top() + 31.0),
                        egui::Align2::LEFT_CENTER,
                        dev.transport,
                        egui::FontId::proportional(10.5),
                        TEXT_MUTED,
                    );
                    painter.text(
                        egui::pos2(rect.right() - 12.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        badge_text,
                        egui::FontId::proportional(11.5),
                        badge_color,
                    );

                    if resp.clicked() {
                        match dev.status {
                            DiscoveryStatus::Trackable(_) => {
                                discovery.pending_confirm =
                                    Some(ConfirmDeviceAction::Add(dev.name.clone()));
                            }
                            DiscoveryStatus::UserTracking(_) => {
                                discovery.pending_confirm =
                                    Some(ConfirmDeviceAction::Remove(dev.name.clone()));
                            }
                            _ => {}
                        }
                    }
                });
                ui.add_space(6.0);
            }
        });

    action
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmOutcome {
    Pending,
    Cancelled,
    Confirmed,
}

struct ConfirmDialogSpec<'a> {
    title: &'a str,
    subtitle: &'a str,
    confirm_label: &'a str,
    confirm_color: egui::Color32,
    dialog_size: egui::Vec2,
    button_size: [f32; 2],
}

/// 카드 중앙 확인 다이얼로그 공통 렌더러 (종료 확인 / 기기 추가·제거 확인 공용)
fn draw_confirm_dialog(
    ui: &mut egui::Ui,
    card_rect: egui::Rect,
    spec: &ConfirmDialogSpec<'_>,
) -> ConfirmOutcome {
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return ConfirmOutcome::Cancelled;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        return ConfirmOutcome::Confirmed;
    }

    let mut outcome = ConfirmOutcome::Pending;
    ui.painter().rect_filled(
        card_rect,
        CARD_CORNER_RADIUS,
        egui::Color32::from_rgba_unmultiplied(10, 14, 20, 220),
    );

    let dialog_rect = egui::Rect::from_center_size(card_rect.center(), spec.dialog_size);
    ui.painter().rect(
        dialog_rect,
        12.0,
        DIALOG_BG,
        egui::Stroke::new(1.0, DIALOG_BORDER),
        egui::StrokeKind::Inside,
    );

    ui.scope_builder(
        egui::UiBuilder::new().max_rect(dialog_rect.shrink(12.0)),
        |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(spec.title)
                        .size(15.0)
                        .strong()
                        .color(egui::Color32::WHITE),
                );
                ui.add_space(5.0);
                ui.label(
                    egui::RichText::new(spec.subtitle)
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(14.0);

                ui.columns(2, |cols| {
                    cols[0].vertical_centered_justified(|ui| {
                        if ui
                            .add_sized(spec.button_size, dark_button("Cancel", 12.5))
                            .clicked()
                        {
                            outcome = ConfirmOutcome::Cancelled;
                        }
                    });

                    cols[1].vertical_centered_justified(|ui| {
                        let ok_btn = egui::Button::new(
                            egui::RichText::new(spec.confirm_label)
                                .size(12.5)
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(spec.confirm_color)
                        .corner_radius(6.0);
                        if ui.add_sized(spec.button_size, ok_btn).clicked() {
                            outcome = ConfirmOutcome::Confirmed;
                        }
                    });
                });
            });
        },
    );

    outcome
}

/// 추가 기기 클릭 시 추적 추가/제거를 확인하는 오버레이 다이얼로그
fn draw_device_confirm_overlay(
    ui: &mut egui::Ui,
    card_rect: egui::Rect,
    pending: ConfirmDeviceAction,
    discovery: &mut DiscoveryState,
) -> WindowAction {
    let (title, subtitle, confirm_label, confirm_color, confirm_action) = match pending {
        ConfirmDeviceAction::Add(name) => (
            "Add to tracking?",
            format!("Track battery for '{name}'."),
            "Add",
            egui::Color32::from_rgb(46, 160, 67),
            WindowAction::AddTrackedDevice(name),
        ),
        ConfirmDeviceAction::Remove(name) => (
            "Stop tracking?",
            format!("Remove '{name}' from tracking."),
            "Remove",
            egui::Color32::from_rgb(218, 54, 51),
            WindowAction::RemoveTrackedDevice(name),
        ),
    };

    let spec = ConfirmDialogSpec {
        title,
        subtitle: &subtitle,
        confirm_label,
        confirm_color,
        dialog_size: egui::vec2(260.0, 124.0),
        button_size: [92.0, 28.0],
    };

    match draw_confirm_dialog(ui, card_rect, &spec) {
        ConfirmOutcome::Pending => WindowAction::None,
        ConfirmOutcome::Cancelled => {
            discovery.pending_confirm = None;
            WindowAction::None
        }
        ConfirmOutcome::Confirmed => {
            discovery.pending_confirm = None;
            confirm_action
        }
    }
}

/// 종료 버튼 클릭 시 한 번 더 확인하는 카드 내 오버레이 다이얼로그
fn draw_quit_confirm_overlay(
    ui: &mut egui::Ui,
    card_rect: egui::Rect,
    confirm_quit: &mut bool,
) -> WindowAction {
    let spec = ConfirmDialogSpec {
        title: "Quit app?",
        subtitle: "Background tracking will stop.",
        confirm_label: "Quit",
        confirm_color: egui::Color32::from_rgb(218, 54, 51),
        dialog_size: egui::vec2(196.0, 112.0),
        button_size: [74.0, 26.0],
    };

    match draw_confirm_dialog(ui, card_rect, &spec) {
        ConfirmOutcome::Pending => WindowAction::None,
        ConfirmOutcome::Cancelled => {
            *confirm_quit = false;
            WindowAction::None
        }
        ConfirmOutcome::Confirmed => {
            *confirm_quit = false;
            WindowAction::QuitApp
        }
    }
}

fn draw_x_glyph(painter: &egui::Painter, center: egui::Pos2, half_size: f32, stroke: egui::Stroke) {
    painter.line_segment(
        [
            egui::pos2(center.x - half_size, center.y - half_size),
            egui::pos2(center.x + half_size, center.y + half_size),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(center.x + half_size, center.y - half_size),
            egui::pos2(center.x - half_size, center.y + half_size),
        ],
        stroke,
    );
}

fn draw_minus_glyph(
    painter: &egui::Painter,
    center: egui::Pos2,
    half_width: f32,
    stroke: egui::Stroke,
) {
    painter.line_segment(
        [
            egui::pos2(center.x - half_width, center.y),
            egui::pos2(center.x + half_width, center.y),
        ],
        stroke,
    );
}

fn resolve_control_action(
    close_resp: &egui::Response,
    min_resp: &egui::Response,
) -> (WindowAction, bool) {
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
        draw_x_glyph(
            painter,
            close_center,
            3.0,
            egui::Stroke::new(1.4, icon_color),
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
        draw_minus_glyph(painter, min_center, 3.2, egui::Stroke::new(1.5, icon_color));
    }

    resolve_control_action(&close_resp, &min_resp)
}

/// Windows / 기타 OS 스타일 우상단 캡션 버튼([ — ][ × ]) 렌더링
#[cfg(not(target_os = "macos"))]
fn draw_top_window_controls(ui: &mut egui::Ui, card_rect: egui::Rect) -> (WindowAction, bool) {
    let btn_w = 28.0_f32;
    let btn_h = 22.0_f32;
    let top_y = card_rect.top() + 2.0;
    let right_x = card_rect.right() - 2.0;

    let close_rect =
        egui::Rect::from_min_size(egui::pos2(right_x - btn_w, top_y), egui::vec2(btn_w, btn_h));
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
    let default_glyph = egui::Color32::from_rgb(215, 222, 232);

    // 1. 최소화 버튼 (Windows 스타일)
    let min_bg = if min_resp.hovered() {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    painter.rect_filled(min_rect, 5.0, min_bg);
    draw_minus_glyph(
        painter,
        min_rect.center(),
        4.5,
        egui::Stroke::new(1.3, default_glyph),
    );

    // 2. 종료 버튼 (Windows 스타일: 호버 시 크림슨 레드)
    let close_bg = if close_resp.hovered() {
        egui::Color32::from_rgb(196, 43, 28)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    painter.rect_filled(close_rect, 5.0, close_bg);
    let close_stroke = egui::Stroke::new(
        1.3,
        if close_resp.hovered() {
            egui::Color32::WHITE
        } else {
            default_glyph
        },
    );
    draw_x_glyph(painter, close_rect.center(), 4.0, close_stroke);

    resolve_control_action(&close_resp, &min_resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_grid_window_size() {
        assert_eq!(
            compute_window_size(0),
            egui::vec2(
                GAUGE_CELL_SIZE + WINDOW_PADDING,
                GAUGE_CELL_SIZE + WINDOW_PADDING + TOP_CONTROLS_OFFSET
            )
        );
        assert_eq!(
            compute_window_size(3),
            egui::vec2(
                3.0 * GAUGE_CELL_SIZE + WINDOW_PADDING,
                GAUGE_CELL_SIZE + WINDOW_PADDING + TOP_CONTROLS_OFFSET
            )
        );
        assert_eq!(
            compute_window_size(4),
            egui::vec2(
                3.0 * GAUGE_CELL_SIZE + WINDOW_PADDING,
                2.0 * GAUGE_CELL_SIZE + WINDOW_PADDING + TOP_CONTROLS_OFFSET
            )
        );
    }
}
