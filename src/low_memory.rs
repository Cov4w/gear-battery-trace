use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::config::{AppConfig, read_battery_state, state_file_path, write_battery_state};
use crate::device::DeviceBattery;
use crate::poller::spawn_hid_poller;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    WindowAction, card_clear_color, card_native_options, compute_window_size, render_battery_card,
    sync_window_size,
};

pub const POPUP_ARG: &str = "--popup";
const POPUP_QUIT_SIGNAL: &[u8] = b"QUIT";
const POPUP_SYNC_INTERVAL: Duration = Duration::from_secs(1);

// ============================================================================
// 저메모리 트레이 데몬 (GUI/GPU 없이 상주, 클릭 시 --popup 서브프로세스 실행)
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
        if let Some(mut child) = self.popup_child.take()
            && matches!(child.try_wait(), Ok(None))
        {
            // 이미 떠 있으면 종료(숨기기)
            let _ = child.kill();
            let _ = child.wait();
            return;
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
                crate::spawn_relaunch();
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

pub fn run_daemon(config: AppConfig) {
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
// 저메모리 모드 전용 --popup 서브프로세스 (닫으면 GPU 메모리 즉시 반환)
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
        card_clear_color()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.confirm_quit && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // 팝업이 열려 있는 동안 1초마다 데몬이 기록한 상태 파일 동기화
        if self.last_refresh.elapsed() >= POPUP_SYNC_INTERVAL {
            self.last_refresh = Instant::now();
            let latest = read_battery_state(&self.state_path);
            if latest != self.devices {
                self.devices = latest;
                sync_window_size(ui.ctx(), self.devices.len(), &mut self.last_window_size);
            }
        }
        ui.ctx().request_repaint_after(POPUP_SYNC_INTERVAL);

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

pub fn run_popup(state_path: PathBuf) -> eframe::Result {
    let initial_devices = read_battery_state(&state_path);
    let initial_size = compute_window_size(initial_devices.len());
    let options = card_native_options(initial_size, true, false);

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
