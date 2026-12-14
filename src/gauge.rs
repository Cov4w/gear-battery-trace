use eframe::egui::{self, Align2, Color32, FontId, Pos2, Shape, Stroke, Vec2};
use std::borrow::Cow;
use std::f32::consts::PI;

/// 두 번째 이미지 스타일의 오픈형(270도) 라운드 캡 도넛 게이지
pub fn draw_donut_gauge(ui: &mut egui::Ui, device_name: &str, percentage: u8, is_charging: bool) {
    let size = Vec2::splat(220.0);
    let (rect, _response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();

    let center = rect.center();
    let radius = 84.0;
    let thickness = 11.0;

    // 7시 30분(135도) -> 시계 방향으로 270도 -> 4시 30분(405도)
    let start_deg: f32 = 135.0;
    let sweep_deg: f32 = 270.0;

    // 1. 배경 트랙 (어두운 슬레이트 색 + 양 끝 둥글게)
    let track_color = Color32::from_rgb(34, 40, 52);
    draw_rounded_arc(
        painter,
        center,
        radius,
        start_deg,
        start_deg + sweep_deg,
        thickness,
        track_color,
    );

    // 2. 현재 배터리 잔량 아크 (잔량별 색상 분기 + 양 끝 둥글게)
    let ratio = (percentage.min(100) as f32) / 100.0;
    let active_end_deg = start_deg + (sweep_deg * ratio);

    let gauge_color = if is_charging {
        Color32::from_rgb(82, 214, 129) // 충전 중: 민트 그린
    } else if percentage >= 50 {
        Color32::from_rgb(82, 214, 129) // 50% 이상: 민트 그린
    } else if percentage >= 20 {
        Color32::from_rgb(245, 185, 66) // 20~49%: 앰버 옐로우
    } else {
        Color32::from_rgb(235, 87, 87) // 20% 미만: 코랄 레드
    };

    if percentage > 0 {
        draw_rounded_arc(
            painter,
            center,
            radius,
            start_deg,
            active_end_deg,
            thickness,
            gauge_color,
        );
    }

    // 3. 상단 기기 이름 (긴 모델명은 도넛 안쪽에 맞게 말줄임)
    let display_name = truncate_name(device_name, 16);
    painter.text(
        Pos2::new(center.x, center.y - 42.0),
        Align2::CENTER_CENTER,
        display_name,
        FontId::proportional(13.0),
        Color32::from_rgb(130, 140, 155),
    );

    // 4. 중앙 큰 % 텍스트
    painter.text(
        Pos2::new(center.x, center.y - 2.0),
        Align2::CENTER_CENTER,
        format!("{percentage}%"),
        FontId::proportional(44.0),
        Color32::WHITE,
    );

    // 5. % 아래 상태 텍스트
    let (status_text, status_color) = if is_charging {
        ("⚡ Charging", Color32::from_rgb(82, 214, 129))
    } else {
        ("Active", Color32::from_rgb(130, 140, 155))
    };

    painter.text(
        Pos2::new(center.x, center.y + 34.0),
        Align2::CENTER_CENTER,
        status_text,
        FontId::proportional(14.0),
        status_color,
    );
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
    let segments = 80; // 숫자가 클수록 곡선이 매끄러워짐
    let points: Vec<Pos2> = (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let angle_rad = (start_deg + (end_deg - start_deg) * t) * (PI / 180.0);
            Pos2::new(
                center.x + radius * angle_rad.cos(),
                center.y + radius * angle_rad.sin(),
            )
        })
        .collect();

    // 시작점과 끝점을 먼저 복사해 두어 Vec clone 제거
    let endpoints = points.first().copied().zip(points.last().copied());

    // 본체 선 그리기
    painter.add(Shape::line(points, Stroke::new(thickness, color)));

    // 시작점과 끝점에 반지름 = 두께/2 인 원을 채워 둥근 캡 효과 구현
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
