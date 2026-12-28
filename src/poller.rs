use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::reset_threshold_for;
use crate::device::{
    BatteryProvider, DeviceBattery, DischargeEstimator, DpiCommand, ESTIMATOR_STALE_AGE,
    open_hid_api,
};
use crate::logitech::LogitechManager;
use crate::notifier::LowBatteryNotifier;
use crate::pulsar::PulsarManager;
use crate::razer::RazerManager;
use crate::system_bt::SystemBtProvider;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const CONNECTED_RESCAN_INTERVAL: Duration = Duration::from_secs(12);
const EMPTY_RESCAN_BACKOFF: &[Duration] = &[
    Duration::from_secs(3),
    Duration::from_secs(6),
    Duration::from_secs(12),
    Duration::from_secs(15),
];

/// 백그라운드 폴러가 런타임에 동적으로 참조하는 공유 설정
pub struct PollerConfig {
    pub threshold: Arc<AtomicU8>,
    pub notify_full_charge: Arc<AtomicBool>,
    pub tracked_system: Arc<Mutex<Vec<String>>>,
    pub device_aliases: Arc<Mutex<HashMap<String, String>>>,
    pub dpi_commands: Arc<Mutex<Vec<DpiCommand>>>,
}

/// HID 기기 유무에 따라 재스캔 간격을 제어하는 스케줄러
/// - 연결된 HID 기기가 있으면 기존 12초 주기 유지
/// - HID 기기가 0대이면 3→6→12→15초 단계적 백오프 (마지막 HID 소실 시 3초부터 재시도)
#[derive(Debug)]
struct RescanSchedule {
    next_scan_at: Option<Instant>,
    empty_backoff_idx: usize,
    had_hid_devices: bool,
}

impl RescanSchedule {
    fn new() -> Self {
        Self {
            next_scan_at: None,
            empty_backoff_idx: 0,
            had_hid_devices: false,
        }
    }

    fn should_scan(&self, now: Instant, hid_device_count: usize) -> bool {
        if self.had_hid_devices && hid_device_count == 0 {
            return true;
        }
        self.next_scan_at.is_none_or(|deadline| now >= deadline)
    }

    fn record_scan(&mut self, now: Instant, hid_device_count: usize) {
        if hid_device_count > 0 {
            self.had_hid_devices = true;
            self.empty_backoff_idx = 0;
            self.next_scan_at = Some(now + CONNECTED_RESCAN_INTERVAL);
        } else {
            if self.had_hid_devices {
                self.had_hid_devices = false;
                self.empty_backoff_idx = 0;
            }
            let delay = EMPTY_RESCAN_BACKOFF[self.empty_backoff_idx];
            self.next_scan_at = Some(now + delay);
            if self.empty_backoff_idx + 1 < EMPTY_RESCAN_BACKOFF.len() {
                self.empty_backoff_idx += 1;
            }
        }
    }
}

/// HID 브랜드 프로바이더(Logitech, Razer, Pulsar) 생성
fn create_hid_providers() -> Vec<Box<dyn BatteryProvider>> {
    vec![
        Box::new(LogitechManager::new()),
        Box::new(RazerManager::new()),
        Box::new(PulsarManager::new()),
    ]
}

/// 공통 멀티 브랜드 백그라운드 폴러 (상주 모드 & 저메모리 데몬 모드 공용)
pub fn spawn_hid_poller(
    cfg: PollerConfig,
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
        let init_threshold = cfg.threshold.load(Ordering::Relaxed);
        let init_full = cfg.notify_full_charge.load(Ordering::Relaxed);
        let mut hid_providers = create_hid_providers();
        let mut system_provider = SystemBtProvider::new(cfg.tracked_system);
        let mut notifier =
            LowBatteryNotifier::new(init_threshold, reset_threshold_for(init_threshold), init_full);
        let mut estimator = DischargeEstimator::new();
        let mut rescan = RescanSchedule::new();
        let mut is_first_scan = true;
        let mut prev_devices: Vec<DeviceBattery> = Vec::new();
        let mut has_published = false;

        while should_continue() {
            let now = Instant::now();
            notifier.set_threshold(cfg.threshold.load(Ordering::Relaxed));
            notifier.set_notify_full_charge(cfg.notify_full_charge.load(Ordering::Relaxed));

            // 대기 중인 마우스 DPI 변경 명령을 엄격한 device_id 기준으로 적용
            let pending_dpi: Vec<DpiCommand> = cfg
                .dpi_commands
                .lock()
                .map(|mut q| std::mem::take(&mut *q))
                .unwrap_or_default();
            for cmd in pending_dpi {
                for provider in &mut hid_providers {
                    if provider.set_dpi(&cmd.device_id, cmd.dpi) {
                        break;
                    }
                }
            }

            let hid_count_before: usize = hid_providers.iter().map(|p| p.device_count()).sum();
            if rescan.should_scan(now, hid_count_before) {
                // HidApi::new()가 이미 초기 열거를 마쳤으므로 첫 틱은 refresh_devices() 생략
                let refresh_ok = if is_first_scan {
                    is_first_scan = false;
                    true
                } else {
                    api.refresh_devices().is_ok()
                };
                if refresh_ok {
                    for provider in &mut hid_providers {
                        provider.scan(&api);
                    }
                }
                let hid_count_after: usize = hid_providers.iter().map(|p| p.device_count()).sum();
                rescan.record_scan(now, hid_count_after);
                estimator.prune_stale(now, ESTIMATOR_STALE_AGE);
            }

            let mut devices = Vec::new();
            for provider in &mut hid_providers {
                devices.extend(provider.read_all());
            }
            devices.extend(system_provider.read_all());

            for dev in &mut devices {
                dev.estimated_remaining_mins =
                    estimator.update(&dev.id, dev.percentage, dev.is_charging, now);
                let display_name = cfg
                    .device_aliases
                    .lock()
                    .ok()
                    .and_then(|aliases| aliases.get(dev.name.as_ref()).cloned());
                let notify_name = display_name.as_deref().unwrap_or(dev.name.as_ref());
                notifier.check_and_notify(&dev.id, notify_name, dev.percentage, dev.is_charging);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_schedule_backs_off_when_empty_and_resets_on_disconnect() {
        let mut sched = RescanSchedule::new();
        let t0 = Instant::now();

        // 첫 틱은 즉시 스캔, 무기기 시 3→6→12→15초 백오프
        assert!(sched.should_scan(t0, 0));
        sched.record_scan(t0, 0);
        assert!(!sched.should_scan(t0 + Duration::from_secs(2), 0));
        assert!(sched.should_scan(t0 + Duration::from_secs(3), 0));

        let t1 = t0 + Duration::from_secs(3);
        sched.record_scan(t1, 0);
        assert!(!sched.should_scan(t1 + Duration::from_secs(5), 0));
        assert!(sched.should_scan(t1 + Duration::from_secs(6), 0));

        let t2 = t1 + Duration::from_secs(6);
        sched.record_scan(t2, 0);
        assert!(sched.should_scan(t2 + Duration::from_secs(12), 0));

        let t3 = t2 + Duration::from_secs(12);
        sched.record_scan(t3, 0);
        assert!(!sched.should_scan(t3 + Duration::from_secs(14), 0));
        assert!(sched.should_scan(t3 + Duration::from_secs(15), 0));

        // 기기 연결 시 12초 주기 유지
        let t4 = t3 + Duration::from_secs(15);
        sched.record_scan(t4, 1);
        assert!(!sched.should_scan(t4 + Duration::from_secs(11), 1));
        assert!(sched.should_scan(t4 + Duration::from_secs(12), 1));

        // 마지막 HID 기기 소실 시 즉시 재스캔 + 3초 백오프부터 재시작
        assert!(sched.should_scan(t4 + Duration::from_secs(3), 0));
        sched.record_scan(t4 + Duration::from_secs(3), 0);
        assert!(sched.should_scan(t4 + Duration::from_secs(6), 0));
    }
}
