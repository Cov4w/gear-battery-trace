use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use eframe::egui;

use crate::color_picker::ColorEditorState;
use crate::config::AppConfig;
use crate::device::DeviceBattery;
use crate::poller::spawn_hid_poller;
use crate::system_bt::discover_devices;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    DiscoveryState, WindowAction, card_clear_color, card_native_options, compute_window_size,
    handle_card_escape, render_battery_card, sync_window_size,
};

struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

struct ResidentApp {
    devices: Vec<DeviceBattery>,
    known_devices: Vec<String>,
    device_colors: HashMap<String, [u8; 3]>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    config_state: Arc<Mutex<AppConfig>>,
    tracked_system: Arc<Mutex<Vec<String>>>,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    pending_threshold_sync: Arc<Mutex<Option<u8>>>,
    pending_autostart_sync: Arc<Mutex<Option<bool>>>,
    pending_open_discovery: Arc<AtomicBool>,
    pending_open_colors: Arc<AtomicBool>,
    confirm_quit: bool,
    discovery: DiscoveryState,
    color_editor: ColorEditorState,
    last_window_size: egui::Vec2,
}

impl ResidentApp {
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.discovery.open = false;
        self.discovery.pending_confirm = None;
        self.color_editor.open = false;
        self.color_editor.selected_device = None;
        self.visible.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn refresh_discovery(&mut self) {
        let tracked = self
            .tracked_system
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.discovery.devices = discover_devices(&tracked, &self.devices);
    }

    fn sync_tracked_system(&mut self) {
        if let (Ok(cfg), Ok(mut tracked)) = (self.config_state.lock(), self.tracked_system.lock()) {
            tracked.clone_from(&cfg.tracked_system_devices);
        }
    }
}

impl eframe::App for ResidentApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        card_clear_color()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.input(|i| i.viewport().close_requested()) && !self.quitting.load(Ordering::Relaxed) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ui.ctx());
        }

        if handle_card_escape(ui, self.confirm_quit, &mut self.discovery, &mut self.color_editor) {
            self.hide_to_tray(ui.ctx());
        }

        if let Ok(mut pending) = self.pending_threshold_sync.lock()
            && let Some(pct) = pending.take()
        {
            self.tray.set_threshold_checked(pct);
        }

        if let Ok(mut pending) = self.pending_autostart_sync.lock()
            && let Some(enabled) = pending.take()
        {
            self.tray.set_autostart_checked(enabled);
        }

        if self.pending_open_discovery.swap(false, Ordering::Relaxed) {
            self.confirm_quit = false;
            self.color_editor.open = false;
            self.discovery.pending_confirm = None;
            self.discovery.open = true;
            self.refresh_discovery();
        }

        if self.pending_open_colors.swap(false, Ordering::Relaxed) {
            self.confirm_quit = false;
            self.discovery.open = false;
            self.discovery.pending_confirm = None;
            self.color_editor.open_list();
        }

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
            if let Ok(mut cfg) = self.config_state.lock()
                && cfg.record_known_devices(self.devices.iter().map(|d| d.name.as_ref()))
            {
                self.known_devices.clone_from(&cfg.known_devices);
            }
        }

        sync_window_size(
            ui.ctx(),
            self.devices.len(),
            self.discovery.open,
            &self.color_editor,
            &mut self.last_window_size,
        );

        match render_battery_card(
            ui,
            &self.devices,
            &self.known_devices,
            &self.device_colors,
            &mut self.confirm_quit,
            &mut self.discovery,
            &mut self.color_editor,
        ) {
            WindowAction::MinimizeToTray => self.hide_to_tray(ui.ctx()),
            WindowAction::QuitApp => {
                self.quitting.store(true, Ordering::Relaxed);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::AddTrackedDevice(name) => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.add_system_device(name);
                }
                self.sync_tracked_system();
                self.refresh_discovery();
            }
            WindowAction::RemoveTrackedDevice(name) => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.remove_system_device(&name);
                }
                self.sync_tracked_system();
                self.refresh_discovery();
            }
            WindowAction::RescanDiscovery => {
                self.refresh_discovery();
            }
            WindowAction::SetDeviceColor { name, rgb } => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.set_device_color(name.clone(), rgb);
                }
                self.device_colors.insert(name, rgb);
            }
            WindowAction::ClearDeviceColor(name) => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.clear_device_color(&name);
                }
                self.device_colors.remove(&name);
                self.color_editor
                    .select_device(name, &self.devices, &self.device_colors);
            }
            WindowAction::None => {}
        }
    }
}

fn show_and_focus_window(ctx: &egui::Context, visible: &AtomicBool) {
    visible.store(true, Ordering::Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// 상주 모드 (단일 프로세스 eframe + 트레이)
pub fn run(initial_config: AppConfig) -> eframe::Result {
    let initial_size = compute_window_size(1);
    let options = card_native_options(initial_size, false, true);

    eframe::run_native(
        "gear-battery-trace",
        options,
        Box::new(move |cc| {
            let shared = Arc::new(Mutex::new(SharedBatteries {
                version: 0,
                devices: Vec::new(),
            }));
            let threshold = Arc::new(AtomicU8::new(initial_config.low_battery_threshold));
            let tracked_system =
                Arc::new(Mutex::new(initial_config.tracked_system_devices.clone()));
            let visible = Arc::new(AtomicBool::new(false));
            let quitting = Arc::new(AtomicBool::new(false));
            let config_state = Arc::new(Mutex::new(initial_config.clone()));
            let pending_threshold_sync = Arc::new(Mutex::new(None));
            let pending_autostart_sync = Arc::new(Mutex::new(None));
            let pending_open_discovery = Arc::new(AtomicBool::new(false));
            let pending_open_colors = Arc::new(AtomicBool::new(false));

            let weak_shared: Weak<Mutex<SharedBatteries>> = Arc::downgrade(&shared);
            let poller_ctx = cc.egui_ctx.clone();
            let poller_weak_check = Weak::clone(&weak_shared);
            spawn_hid_poller(
                Arc::clone(&threshold),
                Arc::clone(&tracked_system),
                move || poller_weak_check.strong_count() > 0,
                move |devices| {
                    if let Some(arc) = weak_shared.upgrade()
                        && let Ok(mut state) = arc.lock()
                    {
                        state.devices = devices;
                        state.version = state.version.wrapping_add(1);
                        poller_ctx.request_repaint();
                    }
                },
            );

            let cb_ctx = cc.egui_ctx.clone();
            let cb_visible = Arc::clone(&visible);
            let cb_quitting = Arc::clone(&quitting);
            let cb_threshold = Arc::clone(&threshold);
            let cb_config = Arc::clone(&config_state);
            let cb_pending = Arc::clone(&pending_threshold_sync);
            let cb_autostart = Arc::clone(&pending_autostart_sync);
            let cb_discover = Arc::clone(&pending_open_discovery);
            let cb_colors = Arc::clone(&pending_open_colors);

            let tray = AppTray::new(&initial_config, move |action| match action {
                TrayAction::ToggleWindow => {
                    if cb_visible.load(Ordering::Relaxed) {
                        cb_visible.store(false, Ordering::Relaxed);
                        cb_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    } else {
                        show_and_focus_window(&cb_ctx, &cb_visible);
                    }
                }
                TrayAction::OpenDiscovery => {
                    cb_discover.store(true, Ordering::Relaxed);
                    show_and_focus_window(&cb_ctx, &cb_visible);
                }
                TrayAction::OpenColors => {
                    cb_colors.store(true, Ordering::Relaxed);
                    show_and_focus_window(&cb_ctx, &cb_visible);
                }
                TrayAction::SetLowBatteryThreshold(pct) => {
                    cb_threshold.store(pct, Ordering::Relaxed);
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.set_low_battery_threshold(pct);
                    }
                    if let Ok(mut pending) = cb_pending.lock() {
                        *pending = Some(pct);
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::ToggleLowMemoryMode => {
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.toggle_low_memory_mode();
                    }
                    crate::spawn_relaunch();
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                TrayAction::ToggleAutoStart => {
                    let next = !crate::autostart::is_enabled();
                    let applied = crate::autostart::set_enabled(next);
                    if let Ok(mut pending) = cb_autostart.lock() {
                        *pending = Some(applied);
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::Quit => {
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            })?;

            Ok(Box::new(ResidentApp {
                devices: Vec::new(),
                known_devices: initial_config.known_devices,
                device_colors: initial_config.device_colors,
                shared,
                seen_version: 0,
                tray,
                config_state,
                tracked_system,
                visible,
                quitting,
                pending_threshold_sync,
                pending_autostart_sync,
                pending_open_discovery,
                pending_open_colors,
                confirm_quit: false,
                discovery: DiscoveryState::default(),
                color_editor: ColorEditorState::default(),
                last_window_size: initial_size,
            }))
        }),
    )
}
