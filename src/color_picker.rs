use std::collections::HashMap;

use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, Vec2};

use crate::device::DeviceBattery;
use crate::gauge;

pub const COLOR_PICKER_WINDOW_SIZE: Vec2 = egui::vec2(468.0, 390.0);

const TEXT_MUTED: Color32 = Color32::from_rgb(139, 148, 158);
const CHIP_BG: Color32 = Color32::from_rgb(20, 26, 35);
const CHIP_BG_ACTIVE: Color32 = Color32::from_rgb(33, 43, 58);
const CHIP_BORDER: Color32 = Color32::from_rgb(48, 54, 61);
const CHIP_BORDER_ACTIVE: Color32 = Color32::from_rgb(88, 166, 255);
const BTN_BG: Color32 = Color32::from_rgb(38, 45, 56);

/// Windows 기본 색 팔레트를 다크 테마 도넛 게이지에 맞게 정선한 24색 (6열 × 4행)
const BASIC_PALETTE: [[u8; 3]; 24] = [
    [255, 118, 117],
    [253, 203, 110],
    [85, 239, 196],
    [82, 214, 129],
    [116, 185, 255],
    [162, 155, 254],
    [235, 87, 87],
    [245, 185, 66],
    [0, 206, 201],
    [46, 204, 113],
    [9, 132, 227],
    [108, 92, 231],
    [214, 48, 49],
    [225, 112, 85],
    [0, 184, 148],
    [39, 174, 96],
    [41, 128, 185],
    [142, 68, 173],
    [253, 121, 168],
    [232, 67, 147],
    [255, 255, 255],
    [178, 190, 195],
    [99, 110, 114],
    [45, 52, 54],
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorPickerAction {
    None,
    Apply { device_name: String, rgb: [u8; 3] },
    Reset { device_name: String },
}

#[derive(Debug)]
pub struct ColorEditorState {
    pub open: bool,
    pub selected_device: Option<String>,
    pub hue: f32,   // 0.0..=360.0
    pub sat: f32,   // 0.0..=1.0
    pub light: f32, // 0.0..=1.0
    pub rgb: [u8; 3],
}

impl Default for ColorEditorState {
    fn default() -> Self {
        let rgb = [82, 214, 129];
        let (hue, sat, light) = rgb_to_hsl(rgb);
        Self {
            open: false,
            selected_device: None,
            hue,
            sat,
            light,
            rgb,
        }
    }
}

impl ColorEditorState {
    pub fn open_for_devices(
        &mut self,
        devices: &[DeviceBattery],
        device_colors: &HashMap<String, [u8; 3]>,
    ) {
        self.open = true;
        let names = collect_editable_device_names(devices, device_colors);
        if let Some(first) = names.first() {
            self.select_device(first.clone(), devices, device_colors);
        } else {
            self.selected_device = None;
        }
    }

    pub fn select_device(
        &mut self,
        name: String,
        devices: &[DeviceBattery],
        device_colors: &HashMap<String, [u8; 3]>,
    ) {
        let c = resolve_device_color(&name, devices, device_colors);
        self.selected_device = Some(name);
        self.set_rgb([c.r(), c.g(), c.b()]);
    }

    fn set_rgb(&mut self, rgb: [u8; 3]) {
        self.rgb = rgb;
        let (h, s, l) = rgb_to_hsl(rgb);
        self.hue = h;
        self.sat = s;
        self.light = l;
    }

    fn sync_rgb_from_hsl(&mut self) {
        self.rgb = hsl_to_rgb(self.hue, self.sat, self.light);
    }
}

fn resolve_device_color(
    name: &str,
    devices: &[DeviceBattery],
    device_colors: &HashMap<String, [u8; 3]>,
) -> Color32 {
    match device_colors.get(name) {
        Some(&[r, g, b]) => Color32::from_rgb(r, g, b),
        None => devices
            .iter()
            .find(|d| d.name.as_ref() == name)
            .map(|d| gauge::gauge_color_for(d.percentage, d.is_charging))
            .unwrap_or(Color32::from_rgb(82, 214, 129)),
    }
}

/// 현재 연결된 기기 + 이미 색상이 저장된 기기 이름 목록(중복 제거) 반환
fn collect_editable_device_names(
    devices: &[DeviceBattery],
    device_colors: &HashMap<String, [u8; 3]>,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for d in devices {
        let name = d.name.to_string();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let mut saved: Vec<&String> = device_colors.keys().collect();
    saved.sort();
    for name in saved {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

/// 색상 변경 패널 전체 렌더링
pub fn draw_color_editor_panel(
    ui: &mut egui::Ui,
    devices: &[DeviceBattery],
    device_colors: &HashMap<String, [u8; 3]>,
    state: &mut ColorEditorState,
) -> ColorPickerAction {
    let mut action = ColorPickerAction::None;

    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Gauge Colors")
                .size(15.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            let back_btn = egui::Button::new(
                egui::RichText::new("Back")
                    .size(11.5)
                    .color(Color32::from_rgb(220, 226, 234)),
            )
            .fill(BTN_BG)
            .corner_radius(6.0);
            if ui.add(back_btn).clicked() {
                state.open = false;
            }
        });
    });

    ui.add_space(6.0);

    // 1. 기기 선택 칩 목록
    let names = collect_editable_device_names(devices, device_colors);
    if names.is_empty() {
        ui.add_space(100.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("No tracked devices found.")
                    .size(13.0)
                    .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Connect a device or add one in 'Discover Devices'.")
                    .size(11.0)
                    .color(TEXT_MUTED),
            );
        });
        return ColorPickerAction::None;
    }

    if state
        .selected_device
        .as_ref()
        .is_none_or(|sel| !names.contains(sel))
    {
        state.select_device(names[0].clone(), devices, device_colors);
    }

    ui.horizontal(|ui| {
        ui.add_space(10.0);
        egui::ScrollArea::horizontal()
            .id_salt("color_device_chips")
            .max_height(32.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for name in &names {
                        let is_selected = state.selected_device.as_deref() == Some(name.as_str());
                        let dot_color = resolve_device_color(name, devices, device_colors);

                        let chip = egui::Button::new(
                            egui::RichText::new(format!("● {name}"))
                                .size(11.5)
                                .color(if is_selected {
                                    Color32::WHITE
                                } else {
                                    Color32::from_rgb(190, 200, 212)
                                }),
                        )
                        .fill(if is_selected { CHIP_BG_ACTIVE } else { CHIP_BG })
                        .stroke(Stroke::new(
                            1.0,
                            if is_selected {
                                CHIP_BORDER_ACTIVE
                            } else {
                                CHIP_BORDER
                            },
                        ))
                        .corner_radius(14.0);

                        let resp = ui.add(chip);
                        // 칩 왼쪽에 실제 적용 색상 점 오버레이
                        let dot_pos = Pos2::new(resp.rect.left() + 11.5, resp.rect.center().y);
                        ui.painter().circle_filled(dot_pos, 4.0, dot_color);

                        if resp.clicked() {
                            state.select_device(name.clone(), devices, device_colors);
                        }
                    }
                });
            });
    });

    ui.add_space(10.0);

    // 2. 본문 2컬럼 (좌: 기본 색 팔레트 + 미리보기, 우: 2D 스펙트럼 + 명도 바 + RGB/HSL 입력)
    ui.horizontal(|ui| {
        ui.add_space(10.0);

        // [좌측 컬럼] 기본 색 팔레트 + 미리보기
        ui.vertical(|ui| {
            ui.set_width(176.0);
            ui.label(
                egui::RichText::new("Basic Colors")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);

            draw_basic_palette(ui, state);

            ui.add_space(14.0);
            ui.label(egui::RichText::new("Preview").size(11.5).color(TEXT_MUTED));
            ui.add_space(6.0);

            let [r, g, b] = state.rgb;
            let preview_color = Color32::from_rgb(r, g, b);
            ui.horizontal(|ui| {
                let (swatch_rect, _) = ui.allocate_exact_size(egui::vec2(54.0, 38.0), Sense::hover());
                ui.painter().rect(
                    swatch_rect,
                    8.0,
                    preview_color,
                    Stroke::new(1.0, Color32::from_rgb(72, 82, 96)),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                            .size(13.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "H:{:.0}  S:{:.0}  L:{:.0}",
                            state.hue,
                            state.sat * 100.0,
                            state.light * 100.0
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                });
            });
        });

        ui.add_space(14.0);

        // [우측 컬럼] 2D Hue×Sat 스펙트럼 + 명도 세로 바 + R/G/B 입력
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                draw_hue_sat_spectrum(ui, state, egui::vec2(210.0, 170.0));
                ui.add_space(10.0);
                draw_lightness_bar(ui, state, egui::vec2(20.0, 170.0));
            });

            ui.add_space(12.0);

            // R / G / B 숫자 입력
            let mut rgb = state.rgb;
            let mut changed = false;
            ui.horizontal(|ui| {
                changed |= draw_rgb_field(ui, "R", &mut rgb[0], Color32::from_rgb(255, 118, 117));
                ui.add_space(6.0);
                changed |= draw_rgb_field(ui, "G", &mut rgb[1], Color32::from_rgb(82, 214, 129));
                ui.add_space(6.0);
                changed |= draw_rgb_field(ui, "B", &mut rgb[2], Color32::from_rgb(116, 185, 255));
            });
            if changed {
                state.set_rgb(rgb);
            }
        });
    });

    ui.add_space(14.0);

    // 3. 하단 액션 버튼 (Reset Default / Apply)
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        if let Some(ref sel_name) = state.selected_device {
            let has_custom = device_colors.contains_key(sel_name);
            let reset_btn = egui::Button::new(
                egui::RichText::new("Reset Default")
                    .size(12.0)
                    .color(if has_custom {
                        Color32::from_rgb(220, 226, 234)
                    } else {
                        TEXT_MUTED
                    }),
            )
            .fill(BTN_BG)
            .corner_radius(6.0);

            if ui.add_enabled(has_custom, reset_btn).clicked() {
                action = ColorPickerAction::Reset {
                    device_name: sel_name.clone(),
                };
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                let apply_btn = egui::Button::new(
                    egui::RichText::new("Apply Color")
                        .size(12.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(Color32::from_rgb(46, 160, 67))
                .corner_radius(6.0);

                if ui.add_sized([110.0, 28.0], apply_btn).clicked() {
                    action = ColorPickerAction::Apply {
                        device_name: sel_name.clone(),
                        rgb: state.rgb,
                    };
                }
            });
        }
    });

    action
}

fn draw_basic_palette(ui: &mut egui::Ui, state: &mut ColorEditorState) {
    const COLS: usize = 6;
    let cell = 24.0;
    let gap = 5.0;

    for row in BASIC_PALETTE.chunks(COLS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &rgb in row {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                let is_selected = state.rgb == rgb;
                let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let border = if is_selected {
                    Stroke::new(2.0, Color32::WHITE)
                } else if resp.hovered() {
                    Stroke::new(1.5, Color32::from_rgb(180, 190, 205))
                } else {
                    Stroke::new(1.0, Color32::from_rgb(48, 54, 61))
                };
                ui.painter()
                    .rect(rect, 5.0, fill, border, egui::StrokeKind::Inside);

                if resp.clicked() {
                    state.set_rgb(rgb);
                }
            }
        });
        ui.add_space(gap);
    }
}

/// 2D Hue(가로 0~360°) × Saturation(세로 1.0→0.0) 스펙트럼 박스
fn draw_hue_sat_spectrum(ui: &mut egui::Ui, state: &mut ColorEditorState, size: Vec2) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let u = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        state.hue = u * 360.0;
        state.sat = 1.0 - v;
        state.sync_rgb_from_hsl();
    }

    // GPU 정점 보간 Mesh로 부드러운 2D 스펙트럼 렌더링 (텍스처 할당 0)
    const NX: usize = 24;
    const NY: usize = 12;
    let mut mesh = Mesh::default();
    for iy in 0..=NY {
        let v = iy as f32 / NY as f32;
        let s = 1.0 - v;
        let y = rect.top() + v * rect.height();
        for ix in 0..=NX {
            let u = ix as f32 / NX as f32;
            let h = u * 360.0;
            let x = rect.left() + u * rect.width();
            let [r, g, b] = hsl_to_rgb(h, s, 0.5);
            mesh.colored_vertex(Pos2::new(x, y), Color32::from_rgb(r, g, b));
        }
    }
    let stride = (NX + 1) as u32;
    for iy in 0..NY as u32 {
        for ix in 0..NX as u32 {
            let i0 = iy * stride + ix;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            mesh.add_triangle(i0, i1, i2);
            mesh.add_triangle(i1, i3, i2);
        }
    }

    let painter = ui.painter();
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, Color32::from_rgb(56, 64, 74)),
        egui::StrokeKind::Outside,
    );

    // 현재 선택 위치 십자 커서
    let cx = rect.left() + (state.hue / 360.0).clamp(0.0, 1.0) * rect.width();
    let cy = rect.top() + (1.0 - state.sat.clamp(0.0, 1.0)) * rect.height();
    let center = Pos2::new(cx, cy);
    painter.circle_stroke(center, 6.0, Stroke::new(2.0, Color32::BLACK));
    painter.circle_stroke(center, 4.5, Stroke::new(1.5, Color32::WHITE));
}

/// 세로 명도(Lightness: 상단 1.0 흰색 → 중앙 0.5 순색 → 하단 0.0 검정) 바
fn draw_lightness_bar(ui: &mut egui::Ui, state: &mut ColorEditorState, size: Vec2) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let v = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        state.light = 1.0 - v;
        state.sync_rgb_from_hsl();
    }

    let [mr, mg, mb] = hsl_to_rgb(state.hue, state.sat, 0.5);
    let mid_color = Color32::from_rgb(mr, mg, mb);
    let mid_y = rect.center().y;

    let mut mesh = Mesh::default();
    // 상단(흰색) → 중앙(순색)
    mesh.colored_vertex(rect.left_top(), Color32::WHITE);
    mesh.colored_vertex(rect.right_top(), Color32::WHITE);
    mesh.colored_vertex(Pos2::new(rect.left(), mid_y), mid_color);
    mesh.colored_vertex(Pos2::new(rect.right(), mid_y), mid_color);
    // 중앙(순색) → 하단(검정)
    mesh.colored_vertex(rect.left_bottom(), Color32::BLACK);
    mesh.colored_vertex(rect.right_bottom(), Color32::BLACK);

    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    mesh.add_triangle(2, 3, 4);
    mesh.add_triangle(3, 5, 4);

    let painter = ui.painter();
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, Color32::from_rgb(56, 64, 74)),
        egui::StrokeKind::Outside,
    );

    // 현재 명도 포인터
    let py = rect.top() + (1.0 - state.light.clamp(0.0, 1.0)) * rect.height();
    let pointer_rect = Rect::from_min_max(
        Pos2::new(rect.left() - 2.0, py - 2.5),
        Pos2::new(rect.right() + 2.0, py + 2.5),
    );
    painter.rect(
        pointer_rect,
        2.0,
        Color32::WHITE,
        Stroke::new(1.0, Color32::BLACK),
        egui::StrokeKind::Outside,
    );
}

fn draw_rgb_field(ui: &mut egui::Ui, label: &str, value: &mut u8, accent: Color32) -> bool {
    ui.label(egui::RichText::new(label).size(12.0).strong().color(accent));
    let drag = egui::DragValue::new(value).range(0..=255).speed(1.0);
    ui.add_sized([46.0, 24.0], drag).changed()
}

/// HSL(h: 0..360, s: 0..1, l: 0..1) → RGB([u8; 3])
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);

    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;

    let (r1, g1, b1) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };

    [
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// RGB([u8; 3]) → HSL(h: 0..360, s: 0..1, l: 0..1)
pub fn rgb_to_hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) / 2.0;

    if delta < 1e-6 {
        return (0.0, 0.0, l);
    }

    let s = delta / (1.0 - (2.0 * l - 1.0).abs());
    let mut h = if (max - rf).abs() < 1e-6 {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max - gf).abs() < 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }

    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_rgb_round_trip_for_primary_and_custom_colors() {
        for rgb in [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [82, 214, 129],
            [88, 166, 255],
            [255, 255, 255],
            [0, 0, 0],
        ] {
            let (h, s, l) = rgb_to_hsl(rgb);
            let back = hsl_to_rgb(h, s, l);
            for i in 0..3 {
                assert!(
                    rgb[i].abs_diff(back[i]) <= 1,
                    "mismatch for {rgb:?} -> ({h}, {s}, {l}) -> {back:?}"
                );
            }
        }
    }
}
