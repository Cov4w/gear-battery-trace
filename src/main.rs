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
mod pulsar;
mod razer;
mod resident;
mod system_bt;
mod tray;
mod ui;

use std::path::PathBuf;
use std::process::Command;

use config::{AppConfig, state_file_path};
use instance_lock::InstanceGuard;
use low_memory::PopupStartMode;

const RELAUNCH_ARG: &str = "--relaunch";

#[derive(Debug, PartialEq, Eq)]
enum LaunchCommand {
    Popup {
        state_path: PathBuf,
        start_mode: PopupStartMode,
    },
    Run {
        wait_for_relaunch: bool,
    },
}

fn parse_launch_command(args: &[String]) -> LaunchCommand {
    if args.first().map(String::as_str) == Some(low_memory::POPUP_ARG) {
        let start_mode = if args.iter().any(|a| a == low_memory::DISCOVER_ARG) {
            PopupStartMode::Discovery
        } else if args.iter().any(|a| a == low_memory::COLORS_ARG) {
            PopupStartMode::Colors
        } else if args.iter().any(|a| a == low_memory::MANAGE_ARG) {
            PopupStartMode::Manage
        } else {
            PopupStartMode::Normal
        };
        let state_path = args
            .get(1)
            .filter(|a| {
                !matches!(
                    a.as_str(),
                    low_memory::DISCOVER_ARG | low_memory::COLORS_ARG | low_memory::MANAGE_ARG
                )
            })
            .map(PathBuf::from)
            .unwrap_or_else(state_file_path);

        return LaunchCommand::Popup {
            state_path,
            start_mode,
        };
    }

    LaunchCommand::Run {
        wait_for_relaunch: args.iter().any(|a| a == RELAUNCH_ARG),
    }
}

pub(crate) fn spawn_relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg(RELAUNCH_ARG).spawn();
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wait_for_relaunch = match parse_launch_command(&args) {
        LaunchCommand::Popup {
            state_path,
            start_mode,
        } => return low_memory::run_popup(state_path, start_mode),
        LaunchCommand::Run { wait_for_relaunch } => wait_for_relaunch,
    };

    // 중복 실행 방지: 이미 실행 중인 인스턴스가 있으면 조용히 종료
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

#[cfg(test)]
mod tests {
    use super::*;

    fn to_args(slice: &[&str]) -> Vec<String> {
        slice.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_launch_commands() {
        assert_eq!(
            parse_launch_command(&[]),
            LaunchCommand::Run {
                wait_for_relaunch: false
            }
        );
        assert_eq!(
            parse_launch_command(&to_args(&["--relaunch"])),
            LaunchCommand::Run {
                wait_for_relaunch: true
            }
        );
        assert_eq!(
            parse_launch_command(&to_args(&["--popup", "/tmp/state.txt", "--colors"])),
            LaunchCommand::Popup {
                state_path: PathBuf::from("/tmp/state.txt"),
                start_mode: PopupStartMode::Colors,
            }
        );
        assert_eq!(
            parse_launch_command(&to_args(&["--popup", "--discover"])),
            LaunchCommand::Popup {
                state_path: state_file_path(),
                start_mode: PopupStartMode::Discovery,
            }
        );
        assert_eq!(
            parse_launch_command(&to_args(&["--popup", "--manage"])),
            LaunchCommand::Popup {
                state_path: state_file_path(),
                start_mode: PopupStartMode::Manage,
            }
        );
    }
}
