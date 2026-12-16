use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use eframe::egui;

use crate::config::AppConfig;
use crate::device::DeviceBattery;
use crate::poller::spawn_hid_poller;
use crate::tray::{AppTray, TrayAction};
use crate::ui::{
    WindowAction, card_clear_color, card_native_options, compute_window_size, render_battery_card,
    sync_window_size,
};

struct SharedBatteries {
    version: u64,
    devices: Vec<DeviceBattery>,
}

struct ResidentApp {
    devices: Vec<DeviceBattery>,
    shared: Arc<Mutex<SharedBatteries>>,
    seen_version: u64,
    tray: AppTray,
    visible: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    pending_threshold_sync: Arc<Mutex<Option<u8>>>,
    confirm_quit: bool,
    last_window_size: egui::Vec2,
}

impl ResidentApp {
    fn hide_to_tray(&self, ctx: &egui::Context) {
        self.visible.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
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

        if !self.confirm_quit && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.hide_to_tray(ui.ctx());
        }

        if let Ok(mut pending) = self.pending_threshold_sync.lock()
            && let Some(pct) = pending.take()
        {
            self.tray.set_threshold_checked(pct);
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
            sync_window_size(ui.ctx(), self.devices.len(), &mut self.last_window_size);
        }

        match render_battery_card(ui, &self.devices, &mut self.confirm_quit) {
            WindowAction::MinimizeToTray => self.hide_to_tray(ui.ctx()),
            WindowAction::QuitApp => {
                self.quitting.store(true, Ordering::Relaxed);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            WindowAction::None => {}
        }
    }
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
            let visible = Arc::new(AtomicBool::new(false));
            let quitting = Arc::new(AtomicBool::new(false));
            let config_state = Arc::new(Mutex::new(initial_config));
            let pending_threshold_sync = Arc::new(Mutex::new(None));

            let weak_shared: Weak<Mutex<SharedBatteries>> = Arc::downgrade(&shared);
            let poller_ctx = cc.egui_ctx.clone();
            let poller_weak_check = Weak::clone(&weak_shared);
            spawn_hid_poller(
                Arc::clone(&threshold),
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

            let tray = AppTray::new(initial_config, move |action| match action {
                TrayAction::ToggleWindow => {
                    let next = !cb_visible.load(Ordering::Relaxed);
                    cb_visible.store(next, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(next));
                    if next {
                        cb_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        cb_ctx.request_repaint();
                    }
                }
                TrayAction::SetLowBatteryThreshold(pct) => {
                    cb_threshold.store(pct, Ordering::Relaxed);
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.low_battery_threshold = pct;
                        cfg.save();
                    }
                    if let Ok(mut pending) = cb_pending.lock() {
                        *pending = Some(pct);
                    }
                    cb_ctx.request_repaint();
                }
                TrayAction::ToggleLowMemoryMode => {
                    if let Ok(mut cfg) = cb_config.lock() {
                        cfg.low_memory_mode = !cfg.low_memory_mode;
                        cfg.save();
                    }
                    crate::spawn_relaunch();
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                TrayAction::Quit => {
                    cb_quitting.store(true, Ordering::Relaxed);
                    cb_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            })?;

            Ok(Box::new(ResidentApp {
                devices: Vec::new(),
                shared,
                seen_version: 0,
                tray,
                visible,
                quitting,
                pending_threshold_sync,
                confirm_quit: false,
                last_window_size: initial_size,
            }))
        }),
    )
}
