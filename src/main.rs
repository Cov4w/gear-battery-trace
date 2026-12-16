#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod device;
mod gauge;
mod logitech;
mod low_memory;
mod notifier;
mod poller;
mod razer;
mod resident;
mod tray;
mod ui;

use std::path::PathBuf;
use std::process::Command;

use config::{AppConfig, state_file_path};

pub(crate) fn spawn_relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).spawn();
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(low_memory::POPUP_ARG) {
        let path = args
            .next()
            .map(PathBuf::from)
            .unwrap_or_else(state_file_path);
        return low_memory::run_popup(path);
    }

    let config = AppConfig::load();
    if config.low_memory_mode {
        low_memory::run_daemon(config);
        Ok(())
    } else {
        resident::run(config)
    }
}
