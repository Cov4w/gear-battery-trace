use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use eframe::egui;

use crate::config::{AppConfig, filter_visible_devices};
use crate::device::DeviceBattery;
use crate::poller::{PollerConfig, spawn_hid_poller};
use crate::system_bt::discover_devices;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    CardViewState, WindowAction, card_clear_color, card_native_options, compute_window_size,
};

struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

struct ResidentApp {
    devices: Vec<DeviceBattery>,
    known_devices: Vec<String>,
    device_colors: HashMap<String, [u8; 3]>,
    device_aliases: HashMap<String, String>,
    hidden_devices: Vec<String>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    config_state: Arc<Mutex<AppConfig>>,
    tracked_system: Arc<Mutex<Vec<String>>>,
    shared_aliases: Arc<Mutex<HashMap<String, String>>>,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    pending_threshold_sync: Arc<Mutex<Option<u8>>>,
    pending_autostart_sync: Arc<Mutex<Option<bool>>>,
    pending_full_notify_sync: Arc<Mutex<Option<bool>>>,
    pending_open_discovery: Arc<AtomicBool>,
    pending_open_colors: Arc<AtomicBool>,
    pending_open_manage: Arc<AtomicBool>,
    view: CardViewState,
}

impl ResidentApp {
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.view.close_subpanels();
        self.visible.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn refresh_discovery(&mut self) {
        let tracked = self
            .tracked_system
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.view.discovery.devices = discover_devices(&tracked, &self.devices);
    }

    fn sync_tracked_system(&mut self) {
        if let (Ok(cfg), Ok(mut tracked)) = (self.config_state.lock(), self.tracked_system.lock()) {
            tracked.clone_from(&cfg.tracked_system_devices);
        }
    }

    fn refresh_tray(&mut self) {
        self.tray
            .update_batteries(&self.devices, &self.device_aliases, &self.hidden_devices);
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

        if self.view.handle_escape(ui) {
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

        if let Ok(mut pending) = self.pending_full_notify_sync.lock()
            && let Some(enabled) = pending.take()
        {
            self.tray.set_full_notify_checked(enabled);
        }

        if self.pending_open_discovery.swap(false, Ordering::Relaxed) {
            let tracked = self
                .tracked_system
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let found = discover_devices(&tracked, &self.devices);
            self.view.open_discovery(found);
        }

        if self.pending_open_colors.swap(false, Ordering::Relaxed) {
            self.view.open_colors();
        }

        if self.pending_open_manage.swap(false, Ordering::Relaxed) {
            self.view.open_manage();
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
            self.refresh_tray();
            if let Ok(mut cfg) = self.config_state.lock()
                && cfg.record_known_devices(self.devices.iter().map(|d| d.name.as_ref()))
            {
                self.known_devices.clone_from(&cfg.known_devices);
            }
        }

        let visible_count = filter_visible_devices(&self.devices, &self.hidden_devices).len();
        self.view.sync_window_size(ui.ctx(), visible_count);

        match self.view.render(
            ui,
            &self.devices,
            &self.known_devices,
            &self.device_colors,
            &self.device_aliases,
            &self.hidden_devices,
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
                self.view
                    .color_editor
                    .select_device(name, &self.devices, &self.device_colors);
            }
            WindowAction::SetDeviceAlias { name, alias } => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.set_device_alias(name, alias);
                    self.device_aliases.clone_from(&cfg.device_aliases);
                }
                if let Ok(mut shared) = self.shared_aliases.lock() {
                    shared.clone_from(&self.device_aliases);
                }
                self.refresh_tray();
            }
            WindowAction::SetDeviceHidden { name, hidden } => {
                if let Ok(mut cfg) = self.config_state.lock() {
                    cfg.set_device_hidden(name, hidden);
                    self.hidden_devices.clone_from(&cfg.hidden_devices);
                }
                self.refresh_tray();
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
            let notify_full_charge = Arc::new(AtomicBool::new(initial_config.notify_full_charge));
            let tracked_system =
                Arc::new(Mutex::new(initial_config.tracked_system_devices.clone()));
            let shared_aliases = Arc::new(Mutex::new(initial_config.device_aliases.clone()));
            let visible = Arc::new(AtomicBool::new(false));
            let quitting = Arc::new(AtomicBool::new(false));
            let config_state = Arc::new(Mutex::new(initial_config.clone()));
            let pending_threshold_sync = Arc::new(Mutex::new(None));
            let pending_autostart_sync = Arc::new(Mutex::new(None));
            let pending_full_notify_sync = Arc::new(Mutex::new(None));
            let pending_open_discovery = Arc::new(AtomicBool::new(false));
            let pending_open_colors = Arc::new(AtomicBool::new(false));
            let pending_open_manage = Arc::new(AtomicBool::new(false));

            let weak_shared: Weak<Mutex<SharedBatteries>> = Arc::downgrade(&shared);
            let poller_ctx = cc.egui_ctx.clone();
            let poller_weak_check = Weak::clone(&weak_shared);
            spawn_hid_poller(
                PollerConfig {
                    threshold: Arc::clone(&threshold),
                    notify_full_charge: Arc::clone(&notify_full_charge),
                    tracked_system: Arc::clone(&tracked_system),
                    device_aliases: Arc::clone(&shared_aliases),
                },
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
            let cb_full_notify = Arc::clone(&notify_full_charge);
            let cb_config = Arc::clone(&config_state);
            let cb_pending = Arc::clone(&pending_threshold_sync);
            let cb_autostart = Arc::clone(&pending_autostart_sync);
            let cb_full_sync = Arc::clone(&pending_full_notify_sync);
            let cb_discover = Arc::clone(&pending_open_discovery);
            let cb_colors = Arc::clone(&pending_open_colors);
            let cb_manage = Arc::clone(&pending_open_manage);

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
                TrayAction::OpenManage => {
                    cb_manage.store(true, Ordering::Relaxed);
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
                TrayAction::ToggleFullChargeNotify => {
                    let enabled = if let Ok(mut cfg) = cb_config.lock() {
                        cfg.toggle_full_charge_notify()
                    } else {
                        !cb_full_notify.load(Ordering::Relaxed)
                    };
                    cb_full_notify.store(enabled, Ordering::Relaxed);
                    if let Ok(mut pending) = cb_full_sync.lock() {
                        *pending = Some(enabled);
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
                device_aliases: initial_config.device_aliases,
                hidden_devices: initial_config.hidden_devices,
                shared,
                seen_version: 0,
                tray,
                config_state,
                tracked_system,
                shared_aliases,
                visible,
                quitting,
                pending_threshold_sync,
                pending_autostart_sync,
                pending_full_notify_sync,
                pending_open_discovery,
                pending_open_colors,
                pending_open_manage,
                view: CardViewState::new(initial_size),
            }))
        }),
    )
}
