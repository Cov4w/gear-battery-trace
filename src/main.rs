#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gauge;
mod logitech;
mod notifier;
mod tray;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use eframe::egui;
use hidapi::HidApi;
use logitech::{BatteryInfo, LogitechMouse};
use notifier::LowBatteryNotifier;
use tray::AppTray;

const TARGET_PID: u16 = 0xC53F;
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const LOW_BATTERY_THRESHOLD: u8 = 20;
const NOTIFY_RESET_THRESHOLD: u8 = 30;

/// 화면 상태를 들고 있을 앱 구조체
struct BatteryApp {
    info: Option<BatteryInfo>,
    rx: mpsc::Receiver<BatteryInfo>,
    tray: AppTray,
}

/// eframe::App 트레이트 구현 (매 프레임마다 ui가 호출됨)
impl eframe::App for BatteryApp {
    /// 투명 배경 창에서 모서리 바깥쪽을 투명하게 비워둠
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 트레이의 '종료'가 아닌 일반 창 닫기(Cmd+W, Alt+F4)는 숨기기로 전환
        if ui.input(|i| i.viewport().close_requested()) && !self.tray.is_quitting() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.tray.hide_window(ui.ctx());
        }

        // ESC 키를 누르면 앱 종료 대신 팝업 창만 숨김
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.tray.hide_window(ui.ctx());
        }

        // 백그라운드 스레드에서 새 배터리 정보가 도착했으면 꺼내서 갱신 (논블로킹)
        while let Ok(latest) = self.rx.try_recv() {
            self.info = Some(latest);
            self.tray.update_battery("Logitech", latest.percentage);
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
        let mut api = match HidApi::new() {
            Ok(api) => api,
            Err(e) => {
                eprintln!("HidApi 초기화 실패: {e}");
                return;
            }
        };
        let mut mouse: Option<LogitechMouse> = None;
        let mut notifier = LowBatteryNotifier::new(LOW_BATTERY_THRESHOLD, NOTIFY_RESET_THRESHOLD);

        loop {
            // 아직 연결되지 않았으면 장치 목록을 새로고침하고 재연결 시도
            if mouse.is_none() {
                let _ = api.refresh_devices();
                match LogitechMouse::open(&api, TARGET_PID) {
                    Ok(m) => {
                        eprintln!("마우스 연결 성공");
                        mouse = Some(m);
                    }
                    Err(e) => eprintln!("마우스 연결 실패 (재시도 예정): {e}"),
                }
            }

            if let Some(ref m) = mouse {
                match m.read_battery() {
                    Ok(info) => {
                        notifier.check_and_notify("Logitech", info.percentage);

                        if tx.send(info).is_err() {
                            // 앱이 종료되어 rx가 드롭되면 스레드도 깔끔하게 종료
                            break;
                        }
                        ctx.request_repaint(); // UI에 새 데이터로 다시 그리라고 알림
                    }
                    Err(e) => {
                        eprintln!("배터리 읽기 실패 (재연결 예정): {e}");
                        mouse = None;
                    }
                }
            }

            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn main() -> eframe::Result {
    // 1. 타이틀바 없는 둥근 카드형 팝업 창 옵션 설정 (시작 시 트레이에 숨김 상태)
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([240.0, 240.0])
            .with_decorations(false) // 상단 타이틀바(신호등 버튼) 제거
            .with_transparent(true) // 둥근 모서리 밖 배경 투명화
            .with_resizable(false) // 카드 크기 고정
            .with_taskbar(false) // Windows 작업표시줄에 팝업 창 중복 표시 방지
            .with_visible(false), // 평소 백그라운드 상주 (트레이 클릭 시 토글)
        ..Default::default()
    };

    // 2. GUI 이벤트 루프 실행 (창 생성 시 트레이 아이콘 + 백그라운드 폴링 시작)
    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(|cc| {
            let (tx, rx) = mpsc::channel();
            spawn_battery_poller(tx, cc.egui_ctx.clone());

            let tray = AppTray::new(cc.egui_ctx.clone(), false)?;
            Ok(Box::new(BatteryApp {
                info: None,
                rx,
                tray,
            }))
        }),
    )
}
