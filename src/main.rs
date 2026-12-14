#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gauge;
mod logitech;
mod notifier;
mod tray;

use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use eframe::egui;
use hidapi::HidApi;
use logitech::{DeviceBattery, LogitechManager};
use notifier::LowBatteryNotifier;
use tray::AppTray;

const POLL_INTERVAL: Duration = Duration::from_secs(5);
const RESCAN_EVERY_N_TICKS: u32 = 3; // 15초마다 새 기기/절전 해제 기기 재탐색
const LOW_BATTERY_THRESHOLD: u8 = 20;
const NOTIFY_RESET_THRESHOLD: u8 = 30;

const MAX_COLUMNS: usize = 3;
const GAUGE_CELL_SIZE: f32 = 228.0;
const WINDOW_PADDING: f32 = 16.0;

/// 폴러와 UI가 공유하는 최신 배터리 스냅샷 (무제한 큐 누적 방지)
struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

/// 화면 상태를 들고 있을 앱 구조체
struct BatteryApp {
    devices: Vec<DeviceBattery>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    last_window_size: egui::Vec2,
}

fn compute_window_size(device_count: usize) -> egui::Vec2 {
    let count = device_count.max(1);
    let cols = count.min(MAX_COLUMNS);
    let rows = count.div_ceil(MAX_COLUMNS);
    egui::vec2(
        cols as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING,
        rows as f32 * GAUGE_CELL_SIZE + WINDOW_PADDING,
    )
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

        // 공유 스냅샷에 새 버전이 있을 때만 동기화 및 트레이/창 크기 갱신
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

                if self.devices.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.label("Searching for Logitech devices...");
                    });
                } else {
                    ui.vertical_centered(|ui| {
                        for row in self.devices.chunks(MAX_COLUMNS) {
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
    }
}

/// 백그라운드 스레드에서 주기적으로 연결된 모든 로지텍 기기 배터리를 읽어 공유 상태 갱신
fn spawn_battery_poller(shared: Weak<Mutex<SharedBatteries>>, ctx: egui::Context) {
    thread::spawn(move || {
        let mut api = match HidApi::new() {
            Ok(api) => api,
            Err(e) => {
                eprintln!("HidApi 초기화 실패: {e}");
                return;
            }
        };
        let mut manager = LogitechManager::new();
        let mut notifier = LowBatteryNotifier::new(LOW_BATTERY_THRESHOLD, NOTIFY_RESET_THRESHOLD);
        let mut prev_devices: Vec<DeviceBattery> = Vec::new();
        let mut has_published = false;
        let mut tick: u32 = 0;

        loop {
            let Some(shared_arc) = shared.upgrade() else {
                // 앱이 종료되어 BatteryApp이 드롭되면 스레드도 깔끔하게 종료
                break;
            };

            if tick.is_multiple_of(RESCAN_EVERY_N_TICKS) || manager.device_count() == 0 {
                manager.scan(&mut api);
            }
            tick = tick.wrapping_add(1);

            let devices = manager.read_all();
            for dev in &devices {
                notifier.check_and_notify(&dev.id, &dev.name, dev.percentage, dev.is_charging);
            }

            // 배터리 상태가 실제로 변했을 때만 스냅샷 갱신 및 UI 리페인트 요청
            if !has_published || devices != prev_devices {
                prev_devices.clone_from(&devices);
                has_published = true;

                if let Ok(mut state) = shared_arc.lock() {
                    state.devices = devices;
                    state.version = state.version.wrapping_add(1);
                }
                ctx.request_repaint();
            }

            drop(shared_arc);
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn main() -> eframe::Result {
    let initial_size = compute_window_size(1);

    // 1. 타이틀바 없는 둥근 카드형 팝업 창 옵션 설정 (시작 시 트레이에 숨김 상태)
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(initial_size)
            .with_decorations(false) // 상단 타이틀바(신호등 버튼) 제거
            .with_transparent(true) // 둥근 모서리 밖 배경 투명화
            .with_resizable(false) // 기기 수에 따라 코드에서 크기 자동 조절
            .with_taskbar(false) // Windows 작업표시줄에 팝업 창 중복 표시 방지
            .with_visible(false), // 평소 백그라운드 상주 (트레이 클릭 시 토글)
        ..Default::default()
    };

    // 2. GUI 이벤트 루프 실행 (창 생성 시 트레이 아이콘 + 백그라운드 폴링 시작)
    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(move |cc| {
            let shared = Arc::new(Mutex::new(SharedBatteries {
                version: 0,
                devices: Vec::new(),
            }));
            spawn_battery_poller(Arc::downgrade(&shared), cc.egui_ctx.clone());

            let tray = AppTray::new(cc.egui_ctx.clone(), false)?;
            Ok(Box::new(BatteryApp {
                devices: Vec::new(),
                shared,
                seen_version: 0,
                tray,
                last_window_size: initial_size,
            }))
        }),
    )
}
