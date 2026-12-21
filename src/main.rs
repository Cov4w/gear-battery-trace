#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod color_picker;
mod config;
mod device;
mod gauge;
mod instance_lock;
mod logitech;
mod low_memory;
mod notifier;
mod poller;
mod razer;
mod resident;
mod system_bt;
mod tray;
mod ui;

use std::path::PathBuf;
use std::process::Command;

use config::{AppConfig, state_file_path};
use instance_lock::InstanceGuard;

const RELAUNCH_ARG: &str = "--relaunch";

pub(crate) fn spawn_relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg(RELAUNCH_ARG).spawn();
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(low_memory::POPUP_ARG) {
        let start_mode = if args.iter().any(|a| a == low_memory::DISCOVER_ARG) {
            low_memory::PopupStartMode::Discovery
        } else if args.iter().any(|a| a == low_memory::COLORS_ARG) {
            low_memory::PopupStartMode::Colors
        } else {
            low_memory::PopupStartMode::Normal
        };
        let path = args
            .get(1)
            .filter(|a| a.as_str() != low_memory::DISCOVER_ARG && a.as_str() != low_memory::COLORS_ARG)
            .map(PathBuf::from)
            .unwrap_or_else(state_file_path);
        return low_memory::run_popup(path, start_mode);
    }

    // 중복 실행 방지: 이미 실행 중인 인스턴스가 있으면 조용히 종료
    let wait_for_relaunch = args.iter().any(|a| a == RELAUNCH_ARG);
    let Some(_instance_guard) = InstanceGuard::acquire(wait_for_relaunch) else {
        eprintln!("gear-battery-trace가 이미 실행 중입니다.");
        return Ok(());
    };

    let config = AppConfig::load();
    if config.low_memory_mode {
        low_memory::run_daemon(config);
        Ok(())
    } else {
        resident::run(config)
    }
}
