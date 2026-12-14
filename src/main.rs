mod gauge;
mod logitech;
mod notifier;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use eframe::egui;
use hidapi::HidApi;
use logitech::{BatteryInfo, LogitechMouse};
use notifier::LowBatteryNotifier;

const TARGET_PID: u16 = 0xC53F;
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const LOW_BATTERY_THRESHOLD: u8 = 20;
const NOTIFY_RESET_THRESHOLD: u8 = 30;

/// 화면 상태를 들고 있을 앱 구조체
struct BatteryApp {
    info: Option<BatteryInfo>,
    rx: mpsc::Receiver<BatteryInfo>,
}

/// eframe::App 트레이트 구현 (매 프레임마다 ui가 호출됨)
impl eframe::App for BatteryApp {
    /// 투명 배경 창에서 모서리 바깥쪽을 투명하게 비워둠
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 타이틀바가 없으므로 ESC 키로 창을 닫을 수 있게 처리
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // 백그라운드 스레드에서 새 배터리 정보가 도착했으면 꺼내서 갱신 (논블로킹)
        while let Ok(latest) = self.rx.try_recv() {
            self.info = Some(latest);
        }

        let panel_frame = egui::Frame::central_panel(ui.style())
            .fill(egui::Color32::from_rgb(13, 17, 23)) // 딥 다크 네이비 배경
            .corner_radius(16.0) // 둥근 카드 모서리
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 54, 61))); // 은은한 테두리

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ui, |ui| {
                // 카드 영역 어디든 드래그해서 창 이동
                let drag_resp = ui.interact(
                    ui.max_rect(),
                    ui.scope_id().with("window_drag"),
                    egui::Sense::drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.centered_and_justified(|ui| {
                    if let Some(info) = self.info {
                        gauge::draw_donut_gauge(ui, "Logitech", info.percentage, info.is_charging);
                    } else {
                        ui.label("Connecting...");
                    }
                });
            });
    }
}

/// 백그라운드 스레드에서 주기적으로 배터리를 읽어 채널로 전송
fn spawn_battery_poller(tx: mpsc::Sender<BatteryInfo>, ctx: egui::Context) {
    thread::spawn(move || {
        let Ok(api) = HidApi::new() else {
            eprintln!("HidApi 초기화 실패");
            return;
        };
        let Ok(mouse) = LogitechMouse::open(&api, TARGET_PID) else {
            eprintln!("마우스 연결 실패");
            return;
        };

        let mut notifier = LowBatteryNotifier::new(LOW_BATTERY_THRESHOLD, NOTIFY_RESET_THRESHOLD);

        loop {
            match mouse.read_battery() {
                Ok(info) => {
                    notifier.check_and_notify("Logitech", info.percentage);

                    if tx.send(info).is_err() {
                        // 앱이 종료되어 rx가 드롭되면 스레드도 깔끔하게 종료
                        break;
                    }
                    ctx.request_repaint(); // UI에 새 데이터로 다시 그리라고 알림
                }
                Err(e) => eprintln!("배터리 읽기 실패: {e}"),
            }
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn main() -> eframe::Result {
    // 1. 타이틀바 없는 둥근 카드형 팝업 창 옵션 설정
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([240.0, 240.0])
            .with_decorations(false) // 상단 타이틀바(신호등 버튼) 제거
            .with_transparent(true) // 둥근 모서리 밖 배경 투명화
            .with_resizable(false), // 카드 크기 고정
        ..Default::default()
    };

    // 2. GUI 이벤트 루프 실행 (창 생성 시 백그라운드 폴링 스레드 시작)
    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(|cc| {
            let (tx, rx) = mpsc::channel();
            spawn_battery_poller(tx, cc.egui_ctx.clone());
            Ok(Box::new(BatteryApp { info: None, rx }))
        }),
    )
}
