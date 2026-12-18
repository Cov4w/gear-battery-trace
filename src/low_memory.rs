use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::color_picker::{COLOR_LIST_WINDOW_SIZE, ColorEditorState};
use crate::config::{AppConfig, read_battery_state, state_file_path, write_battery_state};
use crate::device::DeviceBattery;
use crate::poller::spawn_hid_poller;
use crate::system_bt::discover_devices;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    DISCOVERY_WINDOW_SIZE, DiscoveryState, WindowAction, card_clear_color, card_native_options,
    compute_window_size, handle_card_escape, render_battery_card, sync_window_size,
};

pub const POPUP_ARG: &str = "--popup";
pub const DISCOVER_ARG: &str = "--discover";
pub const COLORS_ARG: &str = "--colors";
const POPUP_QUIT_SIGNAL: &str = "QUIT";
const POPUP_RELOAD_SIGNAL: &str = "RELOAD_CONFIG";
const POPUP_SYNC_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupStartMode {
    Normal,
    Discovery,
    Colors,
}

// ============================================================================
// 저메모리 트레이 데몬 (GUI/GPU 없이 상주, 클릭 시 --popup 서브프로세스 실행)
// ============================================================================

#[derive(Debug)]
enum DaemonEvent {
    Tray(TrayAction),
    BatteriesUpdated(Vec<DeviceBattery>),
    ReloadConfig,
    PopupClosed { quit_app: bool },
}

struct LowMemoryDaemon {
    config: AppConfig,
    threshold: Arc<AtomicU8>,
    tracked_system: Arc<Mutex<Vec<String>>>,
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

    fn spawn_popup(&mut self, mode: PopupStartMode) {
        write_battery_state(&self.state_path, &self.latest_devices);
        let Ok(exe) = std::env::current_exe() else {
            return;
        };

        let mut cmd = Command::new(exe);
        cmd.arg(POPUP_ARG).arg(&self.state_path);
        match mode {
            PopupStartMode::Normal => {}
            PopupStartMode::Discovery => {
                cmd.arg(DISCOVER_ARG);
            }
            PopupStartMode::Colors => {
                cmd.arg(COLORS_ARG);
            }
        }

        if let Ok(mut child) = cmd.stdout(Stdio::piped()).spawn() {
            if let Some(stdout) = child.stdout.take() {
                let proxy = self.proxy.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(stdout);
                    let mut quit_app = false;
                    for line in reader.lines().map_while(Result::ok) {
                        match line.trim() {
                            POPUP_QUIT_SIGNAL => quit_app = true,
                            POPUP_RELOAD_SIGNAL => {
                                let _ = proxy.send_event(DaemonEvent::ReloadConfig);
                            }
                            _ => {}
                        }
                    }
                    let _ = proxy.send_event(DaemonEvent::PopupClosed { quit_app });
                });
            }
            self.popup_child = Some(child);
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
        self.spawn_popup(PopupStartMode::Normal);
    }

    fn open_popup_mode(&mut self, mode: PopupStartMode) {
        self.kill_popup();
        self.spawn_popup(mode);
    }
}

impl ApplicationHandler<DaemonEvent> for LowMemoryDaemon {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.tray.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        match AppTray::new(&self.config, move |action| {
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
                self.config
                    .record_known_devices(self.latest_devices.iter().map(|d| d.name.as_ref()));
                if let Some(ref tray) = self.tray {
                    tray.update_batteries(&self.latest_devices);
                }
            }
            DaemonEvent::ReloadConfig => {
                let fresh = AppConfig::load();
                self.config.tracked_system_devices = fresh.tracked_system_devices.clone();
                if let Ok(mut tracked) = self.tracked_system.lock() {
                    *tracked = fresh.tracked_system_devices;
                }
            }
            DaemonEvent::Tray(TrayAction::ToggleWindow) => {
                self.toggle_popup();
            }
            DaemonEvent::Tray(TrayAction::OpenDiscovery) => {
                self.open_popup_mode(PopupStartMode::Discovery);
            }
            DaemonEvent::Tray(TrayAction::OpenColors) => {
                self.open_popup_mode(PopupStartMode::Colors);
            }
            DaemonEvent::Tray(TrayAction::SetLowBatteryThreshold(pct)) => {
                self.config.set_low_battery_threshold(pct);
                self.threshold.store(pct, Ordering::Relaxed);
                if let Some(ref tray) = self.tray {
                    tray.set_threshold_checked(pct);
                }
            }
            DaemonEvent::Tray(TrayAction::ToggleLowMemoryMode) => {
                let low_memory_mode = self.config.toggle_low_memory_mode();
                if let Some(ref tray) = self.tray {
                    tray.set_low_memory_checked(low_memory_mode);
                }
                self.kill_popup();
                self.running.store(false, Ordering::Relaxed);
                crate::spawn_relaunch();
                event_loop.exit();
            }
            DaemonEvent::Tray(TrayAction::ToggleAutoStart) => {
                let next = !crate::autostart::is_enabled();
                let applied = crate::autostart::set_enabled(next);
                if let Some(ref tray) = self.tray {
                    tray.set_autostart_checked(applied);
                }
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
    let tracked_system = Arc::new(Mutex::new(config.tracked_system_devices.clone()));
    let running = Arc::new(AtomicBool::new(true));
    let state_path = state_file_path();
    write_battery_state(&state_path, &[]);

    let poller_running = Arc::clone(&running);
    let poller_proxy = proxy.clone();
    let poller_state_path = state_path.clone();
    spawn_hid_poller(
        Arc::clone(&threshold),
        Arc::clone(&tracked_system),
        move || poller_running.load(Ordering::Relaxed),
        move |devices| {
            write_battery_state(&poller_state_path, &devices);
            let _ = poller_proxy.send_event(DaemonEvent::BatteriesUpdated(devices));
        },
    );

    let mut daemon = LowMemoryDaemon {
        config,
        threshold,
        tracked_system,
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
    config: AppConfig,
    devices: Vec<DeviceBattery>,
    last_refresh: Instant,
    confirm_quit: bool,
    discovery: DiscoveryState,
    color_editor: ColorEditorState,
    last_window_size: egui::Vec2,
}

impl PopupApp {
    fn send_signal(signal: &str) {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{signal}");
        let _ = stdout.flush();
    }

    fn refresh_discovery(&mut self) {
        self.discovery.devices =
            discover_devices(&self.config.tracked_system_devices, &self.devices);
    }
}

impl eframe::App for PopupApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        card_clear_color()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if handle_card_escape(ui, self.confirm_quit, &mut self.discovery, &mut self.color_editor) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // 팝업이 열려 있는 동안 1초마다 데몬이 기록한 상태 파일 동기화
        if self.last_refresh.elapsed() >= POPUP_SYNC_INTERVAL {
            self.last_refresh = Instant::now();
            let latest = read_battery_state(&self.state_path);
            if latest != self.devices {
                self.devices = latest;
            }
        }
        sync_window_size(
            ui.ctx(),
            self.devices.len(),
            self.discovery.open,
            &self.color_editor,
            &mut self.last_window_size,
        );
        ui.ctx().request_repaint_after(POPUP_SYNC_INTERVAL);

        match render_battery_card(
            ui,
            &self.devices,
            &self.config.known_devices,
            &self.config.device_colors,
            &mut self.confirm_quit,
            &mut self.discovery,
            &mut self.color_editor,
        ) {
            WindowAction::MinimizeToTray => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::QuitApp => {
                Self::send_signal(POPUP_QUIT_SIGNAL);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::AddTrackedDevice(name) => {
                self.config.add_system_device(name);
                Self::send_signal(POPUP_RELOAD_SIGNAL);
                self.refresh_discovery();
            }
            WindowAction::RemoveTrackedDevice(name) => {
                self.config.remove_system_device(&name);
                Self::send_signal(POPUP_RELOAD_SIGNAL);
                self.refresh_discovery();
            }
            WindowAction::RescanDiscovery => {
                self.refresh_discovery();
            }
            WindowAction::SetDeviceColor { name, rgb } => {
                self.config.set_device_color(name, rgb);
                Self::send_signal(POPUP_RELOAD_SIGNAL);
            }
            WindowAction::ClearDeviceColor(name) => {
                self.config.clear_device_color(&name);
                Self::send_signal(POPUP_RELOAD_SIGNAL);
                self.color_editor
                    .select_device(name, &self.devices, &self.config.device_colors);
            }
            WindowAction::None => {}
        }
    }
}

pub fn run_popup(state_path: PathBuf, start_mode: PopupStartMode) -> eframe::Result {
    let config = AppConfig::load();
    let initial_devices = read_battery_state(&state_path);
    let mut discovery = DiscoveryState::default();
    let mut color_editor = ColorEditorState::default();

    let initial_size = match start_mode {
        PopupStartMode::Discovery => {
            discovery.open = true;
            discovery.devices = discover_devices(&config.tracked_system_devices, &initial_devices);
            DISCOVERY_WINDOW_SIZE
        }
        PopupStartMode::Colors => {
            color_editor.open_list();
            COLOR_LIST_WINDOW_SIZE
        }
        PopupStartMode::Normal => compute_window_size(initial_devices.len()),
    };
    let options = card_native_options(initial_size, true, false);

    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(PopupApp {
                state_path,
                config,
                devices: initial_devices,
                last_refresh: Instant::now(),
                confirm_quit: false,
                discovery,
                color_editor,
                last_window_size: initial_size,
            }))
        }),
    )
}
