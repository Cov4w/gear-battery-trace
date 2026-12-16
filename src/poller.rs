use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::Duration;

use hidapi::HidApi;

use crate::config::reset_threshold_for;
use crate::logitech::{DeviceBattery, LogitechManager};
use crate::notifier::LowBatteryNotifier;
use crate::razer::RazerManager;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const RESCAN_EVERY_N_TICKS: u32 = 4; // 12초마다 새 기기/절전 해제 기기 재탐색

/// 공통 HID++ 백그라운드 폴러 (상주 모드 & 저메모리 데몬 모드 공용)
pub fn spawn_hid_poller(
    threshold: Arc<AtomicU8>,
    should_continue: impl Fn() -> bool + Send + 'static,
    on_update: impl Fn(Vec<DeviceBattery>) + Send + 'static,
) {
    thread::spawn(move || {
        let mut api = match HidApi::new() {
            Ok(api) => api,
            Err(e) => {
                eprintln!("HidApi 초기화 실패: {e}");
                return;
            }
        };
        let init_threshold = threshold.load(Ordering::Relaxed);
        let mut logitech = LogitechManager::new();
        let mut razer = RazerManager::new();
        let mut notifier =
            LowBatteryNotifier::new(init_threshold, reset_threshold_for(init_threshold));
        let mut prev_devices: Vec<DeviceBattery> = Vec::new();
        let mut has_published = false;
        let mut tick: u32 = 0;

        while should_continue() {
            notifier.set_threshold(threshold.load(Ordering::Relaxed));

            let total_devices = logitech.device_count() + razer.device_count();
            if tick.is_multiple_of(RESCAN_EVERY_N_TICKS) || total_devices == 0 {
                logitech.scan(&mut api);
                razer.scan(&mut api);
            }
            tick = tick.wrapping_add(1);

            let mut devices = logitech.read_all();
            devices.extend(razer.read_all());
            for dev in &devices {
                notifier.check_and_notify(&dev.id, &dev.name, dev.percentage, dev.is_charging);
            }

            if !has_published || devices != prev_devices {
                prev_devices.clone_from(&devices);
                has_published = true;
                on_update(devices);
            }

            thread::sleep(POLL_INTERVAL);
        }
    });
}
