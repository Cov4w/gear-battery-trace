use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use eframe::egui;

use crate::config::{AppConfig, filter_visible_devices};
use crate::device::{DeviceBattery, DpiCommand};
use crate::poller::{PollerConfig, spawn_hid_poller};
use crate::system_bt::discover_devices;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    CardRenderContext, CardViewState, WindowAction, WindowSnapState, card_clear_color,
    card_native_options, compute_window_size_for, sync_window_snap,
};

struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

/// 트레이 콜백 스레드에서 UI 메인 스레드로 전달하는 보류 중인 UI/체크 상태 동기화 요청
#[derive(Default)]
struct PendingTrayUpdates {
    threshold: Option<u8>,
    autostart: Option<bool>,
    full_notify: Option<bool>,
    close_to_tray: Option<bool>,
    compact_ui: Option<bool>,
    open_discovery: bool,
    open_colors: bool,
    open_manage: bool,
}

struct ResidentApp {
    devices: Vec<DeviceBattery>,
    known_devices: Vec<String>,
    device_colors: HashMap<String, [u8; 3]>,
    device_aliases: HashMap<String, String>,
    hidden_devices: Vec<String>,
    close_to_tray: bool,
    compact_ui: bool,
    window_pos: Option<(i32, i32)>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    config_state: Arc<Mutex<AppConfig>>,
    tracked_system: Arc<Mutex<Vec<String>>>,
    shared_aliases: Arc<Mutex<HashMap<String, String>>>,
    dpi_commands: Arc<Mutex<Vec<DpiCommand>>>,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    pending_tray: Arc<Mutex<PendingTrayUpdates>>,
    view: CardViewState,
    snap: WindowSnapState,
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

    fn apply_pending_tray_updates(&mut self) {
        let updates = self
            .pending_tray
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default();

        if let Some(pct) = updates.threshold {
            self.tray.set_threshold_checked(pct);
        }
        if let Some(enabled) = updates.autostart {
            self.tray.set_autostart_checked(enabled);
        }
        if let Some(enabled) = updates.full_notify {
            self.tray.set_full_notify_checked(enabled);
        }
        if let Some(enabled) = updates.close_to_tray {
            self.close_to_tray = enabled;
            self.tray.set_close_to_tray_checked(enabled);
        }
        if let Some(enabled) = updates.compact_ui {
            self.compact_ui = enabled;
            self.tray.set_compact_ui_checked(enabled);
        }
        if updates.open_discovery {
            let tracked = self
                .tracked_system
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let found = discover_devices(&tracked, &self.devices);
            self.view.open_discovery(found);
        }
        if updates.open_colors {
            self.view.open_colors();
        }
        if updates.open_manage {
            self.view.open_manage();
        }
    }
}

impl eframe::App for ResidentApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        card_clear_color()
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if ui.input(|i| i.viewport().close_requested()) && !self.quitting.load(Ordering::Relaxed) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ui.ctx());
        }

        if let Some(pos) = sync_window_snap(ui, frame, &mut self.snap, self.window_pos) {
            self.window_pos = Some(pos);
            if let Ok(mut cfg) = self.config_state.lock() {
                cfg.set_window_pos(Some(pos));
            }
        }

        if self.view.handle_escape(ui) {
            self.hide_to_tray(ui.ctx());
        }

        self.apply_pending_tray_updates();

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
        self.view
            .sync_window_size(ui.ctx(), visible_count, self.compact_ui);

        let render_ctx = CardRenderContext {
            devices: &self.devices,
            known_devices: &self.known_devices,
            device_colors: &self.device_colors,
            device_aliases: &self.device_aliases,
            hidden_devices: &self.hidden_devices,
            compact_ui: self.compact_ui,
            close_to_tray: self.close_to_tray,
        };

        match self.view.render(ui, &render_ctx) {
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
            WindowAction::SetDeviceDpi { device_id, dpi } => {
                if let Ok(mut q) = self.dpi_commands.lock() {
                    q.push(DpiCommand { device_id, dpi });
                }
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
    let initial_size = compute_window_size_for(1, initial_config.compact_ui);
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
            let dpi_commands = Arc::new(Mutex::new(Vec::new()));
            let visible = Arc::new(AtomicBool::new(false));
            let quitting = Arc::new(AtomicBool::new(false));
            let config_state = Arc::new(Mutex::new(initial_config.clone()));
            let pending_tray = Arc::new(Mutex::new(PendingTrayUpdates::default()));

            let weak_shared: Weak<Mutex<SharedBatteries>> = Arc::downgrade(&shared);
            let poller_ctx = cc.egui_ctx.clone();
            let poller_weak_check = Weak::clone(&weak_shared);
            spawn_hid_poller(
                PollerConfig {
                    threshold: Arc::clone(&threshold),
                    notify_full_charge: Arc::clone(&notify_full_charge),
                    tracked_system: Arc::clone(&tracked_system),
                    device_aliases: Arc::clone(&shared_aliases),
                    dpi_commands: Arc::clone(&dpi_commands),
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
            let cb_pending = Arc::clone(&pending_tray);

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
                    if let Ok(mut p) = cb_pending.lock() {
                        p.open_discovery = true;
                    }
                    show_and_focus_window(&cb_ctx, &cb_visible);
                }
                TrayAction::OpenColors => {
                    if let Ok(mut p) = cb_pending.lock() {
                        p.open_colors = true;
                    }
                    show_and_focus_window(&cb_ctx, &cb_visible);
                }
                TrayAction::OpenManage => {
                    if let Ok(mut p) = cb_pending.lock() {
                        p.open_manage = true;
                    }
                    show_and_focus_window(&cb_ctx, &cb_visible);
                }
                TrayAction::SetLowBatteryThreshold(pct) => {
                    cb_threshold.store(pct, Ordering::Relaxed);
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.set_low_battery_threshold(pct);
                    }
                    if let Ok(mut p) = cb_pending.lock() {
                        p.threshold = Some(pct);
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
                    if let Ok(mut p) = cb_pending.lock() {
                        p.full_notify = Some(enabled);
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::ToggleCloseToTray => {
                    if let Ok(mut cfg) = cb_config.lock() {
                        let enabled = cfg.toggle_close_to_tray();
                        if let Ok(mut p) = cb_pending.lock() {
                            p.close_to_tray = Some(enabled);
                        }
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::ToggleCompactUi => {
                    if let Ok(mut cfg) = cb_config.lock() {
                        let enabled = cfg.toggle_compact_ui();
                        if let Ok(mut p) = cb_pending.lock() {
                            p.compact_ui = Some(enabled);
                        }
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
                    if let Ok(mut p) = cb_pending.lock() {
                        p.autostart = Some(applied);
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
                close_to_tray: initial_config.close_to_tray,
                compact_ui: initial_config.compact_ui,
                window_pos: initial_config.window_pos,
                shared,
                seen_version: 0,
                tray,
                config_state,
                tracked_system,
                shared_aliases,
                dpi_commands,
                visible,
                quitting,
                pending_tray,
                view: CardViewState::new(initial_size),
                snap: WindowSnapState::default(),
            }))
        }),
    )
}
