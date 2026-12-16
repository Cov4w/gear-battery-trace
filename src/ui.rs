use eframe::egui;

use crate::gauge;
use crate::device::DeviceBattery;

const MAX_COLUMNS: usize = 3;
const GAUGE_CELL_SIZE: f32 = 228.0;
const WINDOW_PADDING: f32 = 16.0;
const TOP_CONTROLS_OFFSET: f32 = 14.0;

const CARD_BG: egui::Color32 = egui::Color32::from_rgb(13, 17, 23);
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(48, 54, 61);
const DIALOG_BG: egui::Color32 = egui::Color32::from_rgb(22, 27, 34);
const DIALOG_BORDER: egui::Color32 = egui::Color32::from_rgb(56, 64, 74);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(139, 148, 158);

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    None,
    MinimizeToTray,
    QuitApp,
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

    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

pub fn sync_window_size(ctx: &egui::Context, device_count: usize, last_size: &mut egui::Vec2) {
    let target_size = compute_window_size(device_count);
    if target_size != *last_size {
        *last_size = target_size;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
    }
}

/// 공통 도넛 게이지 카드 UI 렌더링 (상주 모드 & --popup 모드 공용)
/// - 상단에 마우스를 올리면 OS 스타일에 맞는 종료(×) / 최소화(−) 버튼 표시
/// - 종료 버튼 클릭 시 확인 오버레이를 한 번 거쳐 최종 종료
pub fn render_battery_card(
    ui: &mut egui::Ui,
    devices: &[DeviceBattery],
    confirm_quit: &mut bool,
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

            if devices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.add(
                        egui::Label::new("Searching for wireless devices...").selectable(false),
                    );
                });
            } else {
                ui.add_space(TOP_CONTROLS_OFFSET);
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

            // 컨트롤 버튼 위가 아닐 때만 카드 어디든 드래그해서 창 이동
            // (검색 중 문구 위에서도 동작하도록 본문 렌더링 뒤에 배치)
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
        CARD_CORNER_RADIUS,
        egui::Color32::from_rgba_unmultiplied(10, 14, 20, 220),
    );

    let dialog_size = egui::vec2(196.0, 112.0);
    let dialog_rect = egui::Rect::from_center_size(card_rect.center(), dialog_size);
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
                    egui::RichText::new("Quit app?")
                        .size(15.0)
                        .strong()
                        .color(egui::Color32::WHITE),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Background tracking will stop.")
                        .size(11.0)
                        .color(TEXT_MUTED),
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
        },
    );

    action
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
