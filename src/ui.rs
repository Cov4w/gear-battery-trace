use std::collections::HashMap;

use eframe::egui;

use crate::color_picker::{ColorEditorState, ColorPickerAction, draw_color_editor_panel};
use crate::config::{display_name_for, filter_visible_devices};
use crate::device::{DPI_PRESETS, DeviceBattery, MAX_DPI, MIN_DPI};
use crate::gauge;
use crate::system_bt::{DiscoveredDevice, DiscoveryStatus};

const MAX_COLUMNS: usize = 3;
const GAUGE_CELL_SIZE: f32 = 228.0;
const COMPACT_WIDTH: f32 = 232.0;
const COMPACT_ROW_HEIGHT: f32 = 56.0;
const WINDOW_PADDING: f32 = 16.0;
const TOP_CONTROLS_OFFSET: f32 = 14.0;
const QUIT_DIALOG_MIN_SIZE: egui::Vec2 = egui::vec2(224.0, 136.0);
const EDGE_SNAP_THRESHOLD_DP: f32 = 24.0;
const EDGE_SNAP_MARGIN_DP: f32 = 10.0;
pub const DISCOVERY_WINDOW_SIZE: egui::Vec2 = egui::vec2(360.0, 340.0);
pub const MANAGE_WINDOW_SIZE: egui::Vec2 = egui::vec2(390.0, 350.0);

const CARD_BG: egui::Color32 = egui::Color32::from_rgb(13, 17, 23);
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(48, 54, 61);
const ROW_BG: egui::Color32 = egui::Color32::from_rgb(20, 26, 35);
const ROW_BG_HOVER: egui::Color32 = egui::Color32::from_rgb(28, 36, 48);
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

/// 기기 탐색·색상 목록에서 공용으로 사용하는 둥근 다크 리스트 행 배경 렌더링
pub(crate) fn draw_list_row_rect(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    clickable: bool,
) -> (egui::Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(width, height),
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
    let border = egui::Stroke::new(
        1.0,
        if clickable && resp.hovered() {
            egui::Color32::from_rgb(72, 84, 100)
        } else {
            egui::Color32::from_rgb(36, 42, 52)
        },
    );
    ui.painter()
        .rect(rect, 8.0, bg, border, egui::StrokeKind::Inside);
    (rect, resp)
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

/// 카드/서브패널 렌더링에 필요한 읽기 전용 컨텍스트
pub struct CardRenderContext<'a> {
    pub devices: &'a [DeviceBattery],
    pub known_devices: &'a [String],
    pub device_colors: &'a HashMap<String, [u8; 3]>,
    pub device_aliases: &'a HashMap<String, String>,
    pub hidden_devices: &'a [String],
    pub compact_ui: bool,
    pub close_to_tray: bool,
}

/// 화면 가장자리 자석 스냅 및 마지막 위치 복원 상태
#[derive(Debug, Default)]
pub struct WindowSnapState {
    restored: bool,
    last_pos: Option<(i32, i32)>,
    pending_snap: bool,
}

/// 물리 좌표 기준 화면 가장자리 자석 스냅 계산 (멀티 모니터·혼합 DPI 지원)
pub fn snap_to_monitor_edges(
    win_pos: (i32, i32),
    win_size: (u32, u32),
    mon_pos: (i32, i32),
    mon_size: (u32, u32),
    threshold: i32,
    margin: i32,
) -> (i32, i32) {
    let (mut x, mut y) = win_pos;
    let w = win_size.0 as i32;
    let h = win_size.1 as i32;
    let left_edge = mon_pos.0 + margin;
    let right_edge = mon_pos.0 + mon_size.0 as i32 - margin - w;
    let top_edge = mon_pos.1 + margin;
    let bottom_edge = mon_pos.1 + mon_size.1 as i32 - margin - h;

    if (x - left_edge).abs() <= threshold {
        x = left_edge;
    } else if (x - right_edge).abs() <= threshold {
        x = right_edge;
    }

    if (y - top_edge).abs() <= threshold {
        y = top_edge;
    } else if (y - bottom_edge).abs() <= threshold {
        y = bottom_edge;
    }

    (x, y)
}

/// `eframe::Frame::winit_window()`로 저장된 위치 복원 및 드래그 종료 시 가장자리 자석 스냅 수행
/// 위치가 확정·변경되면 저장할 새 물리 좌표를 반환
pub fn sync_window_snap(
    ui: &egui::Ui,
    frame: &eframe::Frame,
    snap: &mut WindowSnapState,
    saved_pos: Option<(i32, i32)>,
) -> Option<(i32, i32)> {
    let win = frame.winit_window()?;

    // 1. 최초 1회: 저장된 물리 좌표가 현재 연결된 모니터 영역 안에 있을 때만 복원
    if !snap.restored {
        snap.restored = true;
        if let Some((sx, sy)) = saved_pos {
            let valid = win.available_monitors().any(|m| {
                let mp = m.position();
                let ms = m.size();
                sx >= mp.x - 64
                    && sx < mp.x + ms.width as i32
                    && sy >= mp.y - 64
                    && sy < mp.y + ms.height as i32
            });
            if valid {
                win.set_outer_position(winit::dpi::PhysicalPosition::new(sx, sy));
                snap.last_pos = Some((sx, sy));
                return None;
            }
        }
    }

    let Ok(cur) = win.outer_position() else {
        return None;
    };
    let cur_pos = (cur.x, cur.y);

    if snap.last_pos.is_none() {
        snap.last_pos = Some(cur_pos);
        return None;
    }

    if Some(cur_pos) != snap.last_pos {
        snap.last_pos = Some(cur_pos);
        snap.pending_snap = true;
        return None;
    }

    // 드래그 완료(포인터 비눌림 + 위치 안정화) 시 가장자리 자석 스냅 적용
    let pointer_down = ui.input(|i| i.pointer.any_down());
    if snap.pending_snap && !pointer_down {
        snap.pending_snap = false;
        let final_pos = if let Some(mon) = win.current_monitor() {
            let mp = mon.position();
            let ms = mon.size();
            let ws = win.outer_size();
            let scale = win.scale_factor() as f32;
            let threshold = (EDGE_SNAP_THRESHOLD_DP * scale).round() as i32;
            let margin = (EDGE_SNAP_MARGIN_DP * scale).round() as i32;
            let snapped = snap_to_monitor_edges(
                cur_pos,
                (ws.width, ws.height),
                (mp.x, mp.y),
                (ms.width, ms.height),
                threshold,
                margin,
            );
            if snapped != cur_pos {
                win.set_outer_position(winit::dpi::PhysicalPosition::new(snapped.0, snapped.1));
                snap.last_pos = Some(snapped);
            }
            snapped
        } else {
            cur_pos
        };
        return Some(final_pos);
    }

    None
}

/// 연결된 기기 + 이전에 연결했던 기기 + 추가 목록을 중복 없이 정렬·수집하는 공용 헬퍼
pub(crate) fn collect_device_names<'a>(
    devices: &[DeviceBattery],
    known_devices: &[String],
    extra: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push_if_new = |s: &str| {
        if !s.is_empty() && !names.iter().any(|n| n == s) {
            names.push(s.to_string());
        }
    };
    for d in devices {
        push_if_new(d.name.as_ref());
    }
    for name in known_devices {
        push_if_new(name);
    }
    let mut sorted_extra: Vec<&str> = extra.into_iter().collect();
    sorted_extra.sort_unstable();
    for name in sorted_extra {
        push_if_new(name);
    }
    names
}

#[derive(Debug, Default)]
pub struct ManageState {
    pub open: bool,
    pub editing_device: Option<String>,
    pub draft_alias: String,
    pub dpi_target: Option<(String, String)>, // (device_id, display_name)
    pub draft_dpi: String,
}

/// 상주 모드(`ResidentApp`)와 팝업 프로세스(`PopupApp`)가 공용으로 사용하는 카드 UI 상태
#[derive(Debug)]
pub struct CardViewState {
    pub confirm_quit: bool,
    pub discovery: DiscoveryState,
    pub color_editor: ColorEditorState,
    pub manage: ManageState,
    last_window_size: egui::Vec2,
}

impl CardViewState {
    pub fn new(initial_size: egui::Vec2) -> Self {
        Self {
            confirm_quit: false,
            discovery: DiscoveryState::default(),
            color_editor: ColorEditorState::default(),
            manage: ManageState::default(),
            last_window_size: initial_size,
        }
    }

    pub fn close_subpanels(&mut self) {
        self.confirm_quit = false;
        self.discovery.open = false;
        self.discovery.pending_confirm = None;
        self.color_editor.open = false;
        self.color_editor.selected_device = None;
        self.manage.open = false;
        self.manage.editing_device = None;
        self.manage.draft_alias.clear();
        self.manage.dpi_target = None;
        self.manage.draft_dpi.clear();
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

    pub fn open_manage(&mut self) {
        self.close_subpanels();
        self.manage.open = true;
    }

    /// 공통 ESC 키 처리:
    /// - 색상/기기 관리 2단계 → 1단계 목록 → 도넛 카드
    /// - 탐색 화면 → 도넛 카드
    /// - 일반 카드 → 창 숨김/닫기(true)
    pub fn handle_escape(&mut self, ui: &egui::Ui) -> bool {
        if self.confirm_quit || self.discovery.pending_confirm.is_some() {
            return false;
        }
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return false;
        }
        if self.manage.open {
            if self.manage.editing_device.is_some() {
                self.manage.editing_device = None;
                self.manage.draft_alias.clear();
            } else if self.manage.dpi_target.is_some() {
                self.manage.dpi_target = None;
                self.manage.draft_dpi.clear();
            } else {
                self.manage.open = false;
            }
            false
        } else if self.color_editor.open {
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

    pub fn sync_window_size(
        &mut self,
        ctx: &egui::Context,
        visible_device_count: usize,
        compact_ui: bool,
    ) {
        let mut target_size = if self.manage.open {
            MANAGE_WINDOW_SIZE
        } else if self.color_editor.open {
            self.color_editor.window_size()
        } else if self.discovery.open {
            DISCOVERY_WINDOW_SIZE
        } else {
            compute_window_size_for(visible_device_count, compact_ui)
        };
        // 컴팩트 모드(높이 ~84px)에서도 196×112 종료 확인 다이얼로그가 잘리지 않도록 최소 크기 보장
        if self.confirm_quit {
            target_size = egui::vec2(
                target_size.x.max(QUIT_DIALOG_MIN_SIZE.x),
                target_size.y.max(QUIT_DIALOG_MIN_SIZE.y),
            );
        }
        if target_size != self.last_window_size {
            self.last_window_size = target_size;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &CardRenderContext<'_>) -> WindowAction {
        let mut action = WindowAction::None;

        let panel_frame = egui::Frame::central_panel(ui.style())
            .fill(CARD_BG)
            .corner_radius(CARD_CORNER_RADIUS)
            .stroke(egui::Stroke::new(1.0, CARD_BORDER));

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ui, |ui| {
                let card_rect = ui.max_rect();

                if self.confirm_quit {
                    action = draw_quit_confirm_overlay(ui, card_rect, &mut self.confirm_quit);
                    return;
                }

                if self.discovery.open
                    && let Some(pending) = self.discovery.pending_confirm.clone()
                {
                    action =
                        draw_device_confirm_overlay(ui, card_rect, pending, &mut self.discovery);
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
                        WindowAction::QuitApp if ctx.close_to_tray => {
                            action = WindowAction::MinimizeToTray;
                        }
                        WindowAction::QuitApp => self.confirm_quit = true,
                        other => action = other,
                    }
                    over_control = hovered;
                }

                if self.manage.open {
                    let manage_action = draw_manage_panel(ui, ctx, &mut self.manage);
                    if manage_action != WindowAction::None {
                        action = manage_action;
                    }

                    handle_window_drag(ui, top_hover_zone, over_control);
                    return;
                }

                if self.color_editor.open {
                    match draw_color_editor_panel(
                        ui,
                        ctx.devices,
                        ctx.known_devices,
                        ctx.device_colors,
                        &mut self.color_editor,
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

                if self.discovery.open {
                    let disc_action = draw_discovery_panel(ui, &mut self.discovery);
                    if disc_action != WindowAction::None {
                        action = disc_action;
                    }

                    handle_window_drag(ui, top_hover_zone, over_control);
                    return;
                }

                let visible_devices = filter_visible_devices(ctx.devices, ctx.hidden_devices);
                if ctx.devices.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Label::new("Searching for wireless devices...").selectable(false),
                        );
                    });
                } else if visible_devices.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Label::new("All connected devices are hidden.").selectable(false),
                        );
                    });
                } else if ctx.compact_ui {
                    ui.add_space(TOP_CONTROLS_OFFSET + 2.0);
                    let row_w = (card_rect.width() - 16.0).max(180.0);
                    ui.vertical_centered(|ui| {
                        for dev in &visible_devices {
                            let custom_color = ctx.device_colors.get(dev.name.as_ref()).copied();
                            let display_name = display_name_for(&dev.name, ctx.device_aliases);
                            gauge::draw_compact_row(
                                ui,
                                display_name,
                                dev.percentage,
                                dev.is_charging,
                                custom_color,
                                dev.estimated_remaining_mins,
                                row_w,
                            );
                            ui.add_space(4.0);
                        }
                    });
                } else {
                    ui.add_space(TOP_CONTROLS_OFFSET);
                    ui.vertical_centered(|ui| {
                        for row in visible_devices.chunks(MAX_COLUMNS) {
                            ui.horizontal(|ui| {
                                for dev in row {
                                    let custom_color =
                                        ctx.device_colors.get(dev.name.as_ref()).copied();
                                    let display_name =
                                        display_name_for(&dev.name, ctx.device_aliases);
                                    gauge::draw_donut_gauge(
                                        ui,
                                        display_name,
                                        dev.percentage,
                                        dev.is_charging,
                                        custom_color,
                                        dev.estimated_remaining_mins,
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
    SetDeviceAlias { name: String, alias: String },
    SetDeviceHidden { name: String, hidden: bool },
    SetDeviceDpi { device_id: String, dpi: u16 },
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

pub fn compute_window_size_for(device_count: usize, compact_ui: bool) -> egui::Vec2 {
    if !compact_ui {
        return compute_window_size(device_count);
    }
    let count = device_count.max(1);
    egui::vec2(
        COMPACT_WIDTH,
        count as f32 * COMPACT_ROW_HEIGHT + WINDOW_PADDING + TOP_CONTROLS_OFFSET,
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
        centered: true,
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
                    let (rect, resp) = draw_list_row_rect(ui, row_width, 44.0, clickable);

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

/// 기기 별명 변경 및 카드/트레이 숨김 관리 화면
fn draw_manage_panel(
    ui: &mut egui::Ui,
    ctx: &CardRenderContext<'_>,
    manage: &mut ManageState,
) -> WindowAction {
    if let Some(target_name) = manage.editing_device.clone() {
        return draw_alias_editor(ui, &target_name, manage);
    }
    if let Some((device_id, display_name)) = manage.dpi_target.clone() {
        let current_dpi = ctx
            .devices
            .iter()
            .find(|d| d.id.as_ref() == device_id)
            .and_then(|d| d.dpi);
        return draw_dpi_editor(ui, &device_id, &display_name, current_dpi, manage);
    }

    let mut action = WindowAction::None;
    let names = collect_device_names(
        ctx.devices,
        ctx.known_devices,
        ctx.device_aliases
            .keys()
            .chain(ctx.hidden_devices.iter())
            .map(String::as_str),
    );

    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Manage Devices")
                .size(15.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.add(dark_button("Back", 11.5)).clicked() {
                manage.open = false;
            }
        });
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Rename devices with short aliases or hide them from cards.")
                .size(11.0)
                .color(TEXT_MUTED),
        );
    });
    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if names.is_empty() {
                ui.add_space(48.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("No known devices yet.")
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                });
                return;
            }

            for raw_name in &names {
                let alias = ctx.device_aliases.get(raw_name).map(String::as_str);
                let is_hidden = ctx.hidden_devices.iter().any(|h| h == raw_name);
                let live_dev = ctx.devices.iter().find(|d| d.name.as_ref() == raw_name);
                let live_dpi = live_dev.and_then(|d| d.dpi);
                let row_width = (ui.available_width() - 16.0).max(200.0);

                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let (rect, _resp) = draw_list_row_rect(ui, row_width, 48.0, false);

                    let painter = ui.painter();
                    let primary_text = alias.unwrap_or(raw_name.as_str());
                    let primary_color = if is_hidden {
                        TEXT_MUTED
                    } else {
                        egui::Color32::WHITE
                    };
                    painter.text(
                        egui::pos2(rect.left() + 12.0, rect.top() + 16.0),
                        egui::Align2::LEFT_CENTER,
                        primary_text,
                        egui::FontId::proportional(13.0),
                        primary_color,
                    );

                    let mut subtitle = match (alias.is_some(), is_hidden) {
                        (true, true) => format!("{raw_name} · Hidden"),
                        (true, false) => raw_name.clone(),
                        (false, true) => "Hidden".to_string(),
                        (false, false) => "Visible".to_string(),
                    };
                    if let Some(dpi) = live_dpi {
                        subtitle.push_str(&format!(" · {dpi} DPI"));
                    }
                    painter.text(
                        egui::pos2(rect.left() + 12.0, rect.top() + 33.0),
                        egui::Align2::LEFT_CENTER,
                        subtitle,
                        egui::FontId::proportional(10.5),
                        TEXT_MUTED,
                    );

                    // 우측 DPI / Rename / Hide(Show) 버튼 배치
                    let btn_width = if live_dpi.is_some() { 176.0 } else { 130.0 };
                    let btn_area = egui::Rect::from_min_max(
                        egui::pos2(rect.right() - btn_width, rect.top()),
                        egui::pos2(rect.right() - 8.0, rect.bottom()),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(btn_area), |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let hide_label = if is_hidden { "Show" } else { "Hide" };
                            if ui.add(dark_button(hide_label, 11.0)).clicked() {
                                action = WindowAction::SetDeviceHidden {
                                    name: raw_name.clone(),
                                    hidden: !is_hidden,
                                };
                            }
                            if ui.add(dark_button("Rename", 11.0)).clicked() {
                                manage.editing_device = Some(raw_name.clone());
                                manage.draft_alias = alias.unwrap_or(raw_name.as_str()).to_string();
                            }
                            if let (Some(dev), Some(dpi)) = (live_dev, live_dpi)
                                && ui.add(dark_button("DPI", 11.0)).clicked()
                            {
                                manage.dpi_target =
                                    Some((dev.id.to_string(), primary_text.to_string()));
                                manage.draft_dpi = dpi.to_string();
                            }
                        });
                    });
                });
                ui.add_space(6.0);
            }
        });

    action
}

fn draw_alias_editor(
    ui: &mut egui::Ui,
    raw_name: &str,
    manage: &mut ManageState,
) -> WindowAction {
    let mut action = WindowAction::None;

    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Rename Device")
                .size(15.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.add(dark_button("Back", 11.5)).clicked() {
                manage.editing_device = None;
                manage.draft_alias.clear();
            }
        });
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!("Original: {raw_name}"))
                .size(11.5)
                .color(TEXT_MUTED),
        );
    });

    ui.add_space(10.0);
    let mut submit = false;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let edit_resp = ui.add_sized(
            [ui.available_width() - 16.0, 28.0],
            egui::TextEdit::singleline(&mut manage.draft_alias)
                .hint_text("Enter short alias (ASCII/English)")
                .char_limit(32),
        );
        if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            submit = true;
        }
    });

    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if ui.add_sized([74.0, 28.0], primary_button("Save", 12.0)).clicked() || submit {
            action = WindowAction::SetDeviceAlias {
                name: raw_name.to_string(),
                alias: manage.draft_alias.trim().to_string(),
            };
            manage.editing_device = None;
            manage.draft_alias.clear();
        }

        if ui
            .add_sized([74.0, 28.0], dark_button("Reset", 12.0))
            .clicked()
        {
            action = WindowAction::SetDeviceAlias {
                name: raw_name.to_string(),
                alias: String::new(),
            };
            manage.editing_device = None;
            manage.draft_alias.clear();
        }
    });

    action
}

fn draw_dpi_editor(
    ui: &mut egui::Ui,
    device_id: &str,
    display_name: &str,
    current_dpi: Option<u16>,
    manage: &mut ManageState,
) -> WindowAction {
    let mut action = WindowAction::None;

    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("Mouse DPI")
                .size(15.0)
                .strong()
                .color(egui::Color32::WHITE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.add(dark_button("Back", 11.5)).clicked() {
                manage.dpi_target = None;
                manage.draft_dpi.clear();
            }
        });
    });

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let cur_text = current_dpi
            .map(|d| format!("{display_name} · Current: {d} DPI"))
            .unwrap_or_else(|| display_name.to_string());
        ui.label(egui::RichText::new(cur_text).size(11.5).color(TEXT_MUTED));
    });

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        for &preset in DPI_PRESETS {
            if ui
                .add_sized([54.0, 28.0], dark_button(&preset.to_string(), 11.5))
                .clicked()
            {
                manage.draft_dpi = preset.to_string();
                action = WindowAction::SetDeviceDpi {
                    device_id: device_id.to_string(),
                    dpi: preset,
                };
            }
        }
    });

    ui.add_space(12.0);
    let mut submit = false;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let edit_resp = ui.add_sized(
            [120.0, 28.0],
            egui::TextEdit::singleline(&mut manage.draft_dpi)
                .hint_text("100 - 25600")
                .char_limit(5),
        );
        if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            submit = true;
        }
        if (ui.add_sized([74.0, 28.0], primary_button("Apply", 12.0)).clicked() || submit)
            && let Ok(parsed) = manage.draft_dpi.trim().parse::<u16>()
        {
            let clamped = parsed.clamp(MIN_DPI, MAX_DPI);
            manage.draft_dpi = clamped.to_string();
            action = WindowAction::SetDeviceDpi {
                device_id: device_id.to_string(),
                dpi: clamped,
            };
        }
    });

    action
}

fn primary_button(label: &str, font_size: f32) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(label)
            .size(font_size)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(egui::Color32::from_rgb(46, 160, 67))
    .corner_radius(6.0)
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
        // 컴팩트 위젯 면적이 기존 1대 도넛 카드 대비 ~1/3 수준인지 검증
        let compact_1 = compute_window_size_for(1, true);
        let full_1 = compute_window_size_for(1, false);
        assert!(compact_1.x * compact_1.y < (full_1.x * full_1.y) * 0.4);
    }

    #[test]
    fn snaps_window_to_monitor_edges_including_secondary_monitor() {
        // 좌측 상단 모서리 근접 → 여백 10px로 스냅
        assert_eq!(
            snap_to_monitor_edges((24, 28), (232, 86), (0, 0), (1920, 1080), 24, 10),
            (10, 10)
        );
        // 우측 하단 모서리 근접 (보조 모니터 origin = (1920, 0))
        assert_eq!(
            snap_to_monitor_edges(
                (1920 + 1920 - 232 - 20, 1080 - 86 - 25),
                (232, 86),
                (1920, 0),
                (1920, 1080),
                24,
                10
            ),
            (1920 + 1920 - 232 - 10, 1080 - 86 - 10)
        );
        // 중앙 영역은 스냅 없이 유지
        assert_eq!(
            snap_to_monitor_edges((600, 400), (232, 86), (0, 0), (1920, 1080), 24, 10),
            (600, 400)
        );
    }
}
