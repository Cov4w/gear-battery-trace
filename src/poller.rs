use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::config::reset_threshold_for;
use crate::device::{BatteryProvider, DeviceBattery, open_hid_api};
use crate::logitech::LogitechManager;
use crate::notifier::LowBatteryNotifier;
use crate::razer::RazerManager;
use crate::system_bt::SystemBtProvider;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const RESCAN_EVERY_N_TICKS: u32 = 4; // 12초마다 새 기기/절전 해제 기기 재탐색

/// 등록된 모든 브랜드 프로바이더(Logitech, Razer, 사용자 추가 시스템/BT) 생성
fn create_providers(tracked_system: Arc<Mutex<Vec<String>>>) -> Vec<Box<dyn BatteryProvider>> {
    vec![
        Box::new(LogitechManager::new()),
        Box::new(RazerManager::new()),
        Box::new(SystemBtProvider::new(tracked_system)),
    ]
}

/// 공통 멀티 브랜드 백그라운드 폴러 (상주 모드 & 저메모리 데몬 모드 공용)
pub fn spawn_hid_poller(
    threshold: Arc<AtomicU8>,
    tracked_system: Arc<Mutex<Vec<String>>>,
    should_continue: impl Fn() -> bool + Send + 'static,
    on_update: impl Fn(Vec<DeviceBattery>) + Send + 'static,
) {
    thread::spawn(move || {
        let mut api = match open_hid_api() {
            Ok(api) => api,
            Err(e) => {
                eprintln!("HidApi 초기화 실패: {e}");
                return;
            }
        };
        let init_threshold = threshold.load(Ordering::Relaxed);
        let mut providers = create_providers(tracked_system);
        let mut notifier =
            LowBatteryNotifier::new(init_threshold, reset_threshold_for(init_threshold));
        let mut prev_devices: Vec<DeviceBattery> = Vec::new();
        let mut has_published = false;
        let mut tick: u32 = 0;

        while should_continue() {
            notifier.set_threshold(threshold.load(Ordering::Relaxed));

            let total_devices: usize = providers.iter().map(|p| p.device_count()).sum();
            if tick.is_multiple_of(RESCAN_EVERY_N_TICKS) || total_devices == 0 {
                let _ = api.refresh_devices();
                for provider in &mut providers {
                    provider.scan(&api);
                }
            }
            tick = tick.wrapping_add(1);

            let mut devices = Vec::new();
            for provider in &mut providers {
                devices.extend(provider.read_all());
            }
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
