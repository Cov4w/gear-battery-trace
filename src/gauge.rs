use std::borrow::Cow;
use std::f32::consts::PI;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Shape, Stroke, Vec2};

const GAUGE_SIZE: f32 = 220.0;
const GAUGE_RADIUS: f32 = 84.0;
const GAUGE_THICKNESS: f32 = 11.0;
const START_DEG: f32 = 135.0; // 7시 30분
const SWEEP_DEG: f32 = 270.0; // 시계 방향 270도 -> 4시 30분(405도)
const ARC_SEGMENTS: usize = 80;
const MAX_DEVICE_NAME_CHARS: usize = 16;

const COLOR_TRACK: Color32 = Color32::from_rgb(34, 40, 52);
const COLOR_GREEN: Color32 = Color32::from_rgb(82, 214, 129);
const COLOR_AMBER: Color32 = Color32::from_rgb(245, 185, 66);
const COLOR_RED: Color32 = Color32::from_rgb(235, 87, 87);
const COLOR_MUTED: Color32 = Color32::from_rgb(130, 140, 155);

/// 오픈형(270도) 라운드 캡 도넛 게이지
/// `custom_color`가 지정되면 잔량별 기본 색상 대신 사용자 지정 RGB로 아크를 렌더링
pub fn draw_donut_gauge(
    ui: &mut egui::Ui,
    device_name: &str,
    percentage: u8,
    is_charging: bool,
    custom_color: Option<[u8; 3]>,
    estimated_remaining_mins: Option<u32>,
) {
    let size = Vec2::splat(GAUGE_SIZE);
    let (rect, _response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();

    // 1. 배경 트랙 (어두운 슬레이트 색 + 양 끝 둥글게)
    draw_rounded_arc(
        painter,
        center,
        GAUGE_RADIUS,
        START_DEG,
        START_DEG + SWEEP_DEG,
        GAUGE_THICKNESS,
        COLOR_TRACK,
    );

    // 2. 현재 배터리 잔량 아크 (사용자 지정 색상 우선, 미지정 시 잔량별 기본 색상)
    let ratio = (percentage.min(100) as f32) / 100.0;
    let active_end_deg = START_DEG + (SWEEP_DEG * ratio);
    let gauge_color = resolve_gauge_color(percentage, is_charging, custom_color);

    if percentage > 0 {
        draw_rounded_arc(
            painter,
            center,
            GAUGE_RADIUS,
            START_DEG,
            active_end_deg,
            GAUGE_THICKNESS,
            gauge_color,
        );
    }

    // 3. 상단 기기 이름 (긴 모델명은 도넛 안쪽에 맞게 말줄임)
    let display_name = truncate_name(device_name, MAX_DEVICE_NAME_CHARS);
    painter.text(
        Pos2::new(center.x, center.y - 42.0),
        Align2::CENTER_CENTER,
        display_name,
        FontId::proportional(13.0),
        COLOR_MUTED,
    );

    // 4. 중앙 큰 % 텍스트
    painter.text(
        Pos2::new(center.x, center.y - 2.0),
        Align2::CENTER_CENTER,
        format!("{percentage}%"),
        FontId::proportional(44.0),
        Color32::WHITE,
    );

    // 5. % 아래 상태 텍스트 (충전 중 / 예상 남은 시간 / Active)
    let (status_text, status_color) = status_label(is_charging, estimated_remaining_mins);

    painter.text(
        Pos2::new(center.x, center.y + 34.0),
        Align2::CENTER_CENTER,
        status_text,
        FontId::proportional(13.5),
        status_color,
    );
}

/// 가로형 컴팩트 위젯 행 (면적 ~1/3, 비정사각형)
/// 좌측 미니 270도 도넛 + 우측 기기명 / % / 상태 텍스트
pub fn draw_compact_row(
    ui: &mut egui::Ui,
    device_name: &str,
    percentage: u8,
    is_charging: bool,
    custom_color: Option<[u8; 3]>,
    estimated_remaining_mins: Option<u32>,
    width: f32,
) {
    let size = Vec2::new(width, 50.0);
    let (rect, _resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();

    let gauge_color = resolve_gauge_color(percentage, is_charging, custom_color);

    // 좌측 미니 도넛 (반경 13.5px)
    let mini_center = Pos2::new(rect.left() + 22.0, rect.center().y + 1.0);
    let mini_radius = 13.5;
    let mini_thickness = 4.0;
    draw_rounded_arc(
        painter,
        mini_center,
        mini_radius,
        START_DEG,
        START_DEG + SWEEP_DEG,
        mini_thickness,
        COLOR_TRACK,
    );
    if percentage > 0 {
        let ratio = (percentage.min(100) as f32) / 100.0;
        draw_rounded_arc(
            painter,
            mini_center,
            mini_radius,
            START_DEG,
            START_DEG + SWEEP_DEG * ratio,
            mini_thickness,
            gauge_color,
        );
    }

    let text_left = rect.left() + 46.0;
    let text_right = rect.right() - 8.0;

    // 1행: 기기명(좌) + 잔량 %(우)
    let display_name = truncate_name(device_name, 14);
    painter.text(
        Pos2::new(text_left, rect.top() + 16.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(12.5),
        Color32::WHITE,
    );
    painter.text(
        Pos2::new(text_right, rect.top() + 16.0),
        Align2::RIGHT_CENTER,
        format!("{percentage}%"),
        FontId::proportional(14.5),
        gauge_color,
    );

    // 2행: 상태 텍스트 (충전 중 / 예상 남은 시간 / Active)
    let (status_text, status_color) = status_label(is_charging, estimated_remaining_mins);
    painter.text(
        Pos2::new(text_left, rect.top() + 34.0),
        Align2::LEFT_CENTER,
        status_text,
        FontId::proportional(11.0),
        status_color,
    );
}

fn resolve_gauge_color(percentage: u8, is_charging: bool, custom_color: Option<[u8; 3]>) -> Color32 {
    match custom_color {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => gauge_color_for(percentage, is_charging),
    }
}

fn status_label(is_charging: bool, estimated_remaining_mins: Option<u32>) -> (Cow<'static, str>, Color32) {
    if is_charging {
        (Cow::Borrowed("⚡ Charging"), COLOR_GREEN)
    } else if let Some(mins) = estimated_remaining_mins {
        (Cow::Owned(format_remaining_time(mins)), COLOR_MUTED)
    } else {
        (Cow::Borrowed("Active"), COLOR_MUTED)
    }
}

/// 예상 남은 시간(분)을 도넛 게이지 하단 표시용 짧은 문자열로 포맷
pub fn format_remaining_time(mins: u32) -> String {
    let mins = mins.max(1);
    if mins < 60 {
        format!("~{mins}m left")
    } else if mins < 600 {
        let hours = mins / 60;
        let rem_mins = mins % 60;
        if rem_mins >= 10 {
            format!("~{hours}h {rem_mins}m left")
        } else {
            format!("~{hours}h left")
        }
    } else {
        let hours = (mins + 30) / 60;
        format!("~{hours}h left")
    }
}

pub fn gauge_color_for(percentage: u8, is_charging: bool) -> Color32 {
    if is_charging || percentage >= 50 {
        COLOR_GREEN // 충전 중 또는 50% 이상: 민트 그린
    } else if percentage >= 20 {
        COLOR_AMBER // 20~49%: 앰버 옐로우
    } else {
        COLOR_RED // 20% 미만: 코랄 레드
    }
}

/// 양 끝부분이 둥근(Round Cap) 원호를 그리는 헬퍼 함수
fn draw_rounded_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    thickness: f32,
    color: Color32,
) {
    let points: Vec<Pos2> = (0..=ARC_SEGMENTS)
        .map(|i| {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let angle_rad = (start_deg + (end_deg - start_deg) * t) * (PI / 180.0);
            Pos2::new(
                center.x + radius * angle_rad.cos(),
                center.y + radius * angle_rad.sin(),
            )
        })
        .collect();

    // 시작점과 끝점을 먼저 복사해 두어 Vec clone 제거
    let endpoints = points.first().copied().zip(points.last().copied());

    painter.add(Shape::line(points, Stroke::new(thickness, color)));

    let cap_radius = thickness / 2.0;
    if let Some((first, last)) = endpoints {
        painter.circle_filled(first, cap_radius, color);
        painter.circle_filled(last, cap_radius, color);
    }
}

fn truncate_name(name: &str, max_chars: usize) -> Cow<'_, str> {
    match name.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => Cow::Owned(format!("{}…", &name[..byte_idx])),
        None => Cow::Borrowed(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_ascii_and_multibyte_names() {
        assert_eq!(truncate_name("MX Keys", 16), "MX Keys");
        assert_eq!(truncate_name("PRO X SUPERLIGHT 2", 16), "PRO X SUPERLIGHT…");
        assert_eq!(truncate_name("로지텍마우스프로", 5), "로지텍마우…");
    }

    #[test]
    fn selects_gauge_color_by_charge_and_level() {
        assert_eq!(gauge_color_for(10, true), COLOR_GREEN);
        assert_eq!(gauge_color_for(50, false), COLOR_GREEN);
        assert_eq!(gauge_color_for(49, false), COLOR_AMBER);
        assert_eq!(gauge_color_for(20, false), COLOR_AMBER);
        assert_eq!(gauge_color_for(19, false), COLOR_RED);
    }

    #[test]
    fn formats_estimated_remaining_time() {
        assert_eq!(format_remaining_time(45), "~45m left");
        assert_eq!(format_remaining_time(65), "~1h left");
        assert_eq!(format_remaining_time(150), "~2h 30m left");
        assert_eq!(format_remaining_time(720), "~12h left");
    }
}
