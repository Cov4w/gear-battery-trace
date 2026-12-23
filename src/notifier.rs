use std::collections::HashSet;

use notify_rust::Notification;

use crate::config::reset_threshold_for;

const FULL_CHARGE_RESET_THRESHOLD: u8 = 95;

/// 기기별 저전력 및 완충(100%) 알림 상태를 관리하는 구조체 (히스테리시스 적용)
pub struct LowBatteryNotifier {
    threshold: u8,       // 이 값 이하로 떨어지면 알림 발송 (예: 20%)
    reset_threshold: u8, // 이 값 이상으로 회복되면 알림 상태 초기화 (예: 30%)
    notify_full_charge: bool,
    notified_devices: HashSet<String>,
    full_notified_devices: HashSet<String>,
}

impl LowBatteryNotifier {
    pub fn new(threshold: u8, reset_threshold: u8, notify_full_charge: bool) -> Self {
        Self {
            threshold,
            reset_threshold,
            notify_full_charge,
            notified_devices: HashSet::new(),
            full_notified_devices: HashSet::new(),
        }
    }

    /// 실행 중 저전력 알림 기준 % 변경 (0이면 알림 비활성화)
    pub fn set_threshold(&mut self, threshold: u8) {
        let clamped = threshold.min(100);
        if self.threshold != clamped {
            self.threshold = clamped;
            self.reset_threshold = reset_threshold_for(clamped);
            self.notified_devices.clear();
        }
    }

    /// 실행 중 완충(100%) 알림 활성화 여부 변경
    pub fn set_notify_full_charge(&mut self, enabled: bool) {
        if self.notify_full_charge != enabled {
            self.notify_full_charge = enabled;
            self.full_notified_devices.clear();
        }
    }

    /// 특정 기기의 배터리 잔량을 확인하고, 저전력/완충 조건 충족 시 OS 알림을 1회 발송
    pub fn check_and_notify(
        &mut self,
        device_id: &str,
        device_name: &str,
        percentage: u8,
        is_charging: bool,
    ) {
        if self.should_notify(device_id, percentage, is_charging) {
            let result = Notification::new()
                .summary("배터리 부족 알림")
                .body(&format!("{device_name} 배터리가 {percentage}% 남았습니다."))
                .show();

            if let Err(e) = result {
                eprintln!("OS 알림 발송 실패: {e}");
            }
        }

        if self.should_notify_full(device_id, percentage, is_charging) {
            let result = Notification::new()
                .summary("배터리 완충 알림")
                .body(&format!(
                    "{device_name} 배터리가 100% 완충되었습니다. 충전 케이블을 분리하셔도 됩니다."
                ))
                .show();

            if let Err(e) = result {
                eprintln!("완충 OS 알림 발송 실패: {e}");
            }
        }
    }

    /// 저전력 알림 순수 상태 전이 로직 (알림을 보내야 하면 true 반환)
    fn should_notify(&mut self, device_id: &str, percentage: u8, is_charging: bool) -> bool {
        if self.threshold == 0 {
            return false;
        }

        if percentage >= self.reset_threshold {
            // 충전·건전지 교체 등으로 잔량이 충분히 회복되면 다시 알림 가능 상태로 복귀
            self.notified_devices.remove(device_id);
            false
        } else if !is_charging
            && percentage <= self.threshold
            && !self.notified_devices.contains(device_id)
        {
            self.notified_devices.insert(device_id.to_string());
            true
        } else {
            false
        }
    }

    /// 완충(100%) 알림 순수 상태 전이 로직 (충전 중 100% 도달 시 1회 발송)
    fn should_notify_full(&mut self, device_id: &str, percentage: u8, is_charging: bool) -> bool {
        if !self.notify_full_charge {
            return false;
        }

        if !is_charging || percentage <= FULL_CHARGE_RESET_THRESHOLD {
            self.full_notified_devices.remove(device_id);
            false
        } else if percentage >= 100 && !self.full_notified_devices.contains(device_id) {
            self.full_notified_devices.insert(device_id.to_string());
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LowBatteryNotifier;

    #[test]
    fn hysteresis_prevents_duplicate_notifications() {
        let mut notifier = LowBatteryNotifier::new(20, 30, true);

        assert!(!notifier.should_notify("dev-1", 50, false)); // 정상 구간: 알림 없음
        assert!(!notifier.should_notify("dev-1", 15, true)); // 충전 중이면 알림 생략
        assert!(notifier.should_notify("dev-1", 20, false)); // 20% 도달: 첫 알림 발송
        assert!(!notifier.should_notify("dev-1", 20, false)); // 계속 20%: 중복 알림 방지
        assert!(!notifier.should_notify("dev-1", 25, false)); // 경계 근처 출렁임(25%): 아직 초기화 안 됨
        assert!(!notifier.should_notify("dev-1", 18, false)); // 다시 떨어져도 중복 알림 방지
        assert!(!notifier.should_notify("dev-1", 100, false)); // 회복: 상태 초기화
        assert!(notifier.should_notify("dev-1", 15, false)); // 이후 다시 20% 이하가 되면 재알림 발송
    }

    #[test]
    fn tracks_multiple_devices_independently() {
        let mut notifier = LowBatteryNotifier::new(20, 30, true);

        assert!(notifier.should_notify("mouse", 18, false));
        assert!(notifier.should_notify("keyboard", 15, false));
        assert!(!notifier.should_notify("mouse", 18, false));
        assert!(!notifier.should_notify("keyboard", 15, false));

        // 마우스만 회복되어도 키보드 알림 상태에는 영향 없음
        assert!(!notifier.should_notify("mouse", 80, true));
        assert!(notifier.should_notify("mouse", 19, false));
        assert!(!notifier.should_notify("keyboard", 14, false));
    }

    #[test]
    fn supports_dynamic_threshold_and_disable() {
        let mut notifier = LowBatteryNotifier::new(20, 30, true);
        assert!(!notifier.should_notify("dev-1", 25, false));

        notifier.set_threshold(30);
        assert!(notifier.should_notify("dev-1", 25, false));

        notifier.set_threshold(0); // 알림 끄기
        assert!(!notifier.should_notify("dev-1", 5, false));
    }

    #[test]
    fn full_charge_notification_fires_once_and_resets_when_unplugged() {
        let mut notifier = LowBatteryNotifier::new(20, 30, true);

        // 충전 중 99%는 미발송
        assert!(!notifier.should_notify_full("mouse", 99, true));
        // 비충전 100%도 미발송
        assert!(!notifier.should_notify_full("mouse", 100, false));
        // 충전 중 100% 도달: 1회 발송
        assert!(notifier.should_notify_full("mouse", 100, true));
        // 계속 꽂아두거나 98~100% 미세 출렁임 시 중복 방지
        assert!(!notifier.should_notify_full("mouse", 100, true));
        assert!(!notifier.should_notify_full("mouse", 98, true));
        assert!(!notifier.should_notify_full("mouse", 100, true));
        // 케이블 분리 시 상태 초기화 → 다음 충전 완충 시 재발송
        assert!(!notifier.should_notify_full("mouse", 100, false));
        assert!(notifier.should_notify_full("mouse", 100, true));

        // 옵션 끄기 시 미발송
        notifier.set_notify_full_charge(false);
        assert!(!notifier.should_notify_full("mouse", 100, true));
    }

    #[test]
    #[ignore = "실제 macOS OS 알림을 띄우는 수동 테스트 (cargo test -- --ignored 로 실행)"]
    fn send_real_os_notification() {
        let mut notifier = LowBatteryNotifier::new(20, 30, true);
        notifier.check_and_notify("test", "Logitech (테스트)", 15, false);
    }
}
