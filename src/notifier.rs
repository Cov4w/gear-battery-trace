use std::collections::HashMap;

use notify_rust::Notification;

use crate::config::reset_threshold_for;

/// 기기별 저전력 알림 상태를 관리하는 구조체 (히스테리시스 적용)
pub struct LowBatteryNotifier {
    threshold: u8,       // 이 값 이하로 떨어지면 알림 발송 (예: 20%)
    reset_threshold: u8, // 이 값 이상으로 회복되면 알림 상태 초기화 (예: 30%)
    notified_devices: HashMap<String, bool>,
}

impl LowBatteryNotifier {
    pub fn new(threshold: u8, reset_threshold: u8) -> Self {
        Self {
            threshold,
            reset_threshold,
            notified_devices: HashMap::new(),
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

    /// 특정 기기의 배터리 잔량을 확인하고, 조건 충족 시 OS 알림을 1회 발송
    pub fn check_and_notify(
        &mut self,
        device_id: &str,
        device_name: &str,
        percentage: u8,
        is_charging: bool,
    ) {
        if !self.should_notify(device_id, percentage, is_charging) {
            return;
        }

        let result = Notification::new()
            .summary("배터리 부족 알림")
            .body(&format!(
                "{device_name} 배터리가 {percentage}% 남았습니다."
            ))
            .show();

        if let Err(e) = result {
            eprintln!("OS 알림 발송 실패: {e}");
        }
    }

    /// 순수 상태 전이 로직 (알림을 보내야 하면 true 반환)
    fn should_notify(&mut self, device_id: &str, percentage: u8, is_charging: bool) -> bool {
        if self.threshold == 0 {
            return false;
        }

        let already_notified = if let Some(flag) = self.notified_devices.get_mut(device_id) {
            flag
        } else {
            self.notified_devices
                .entry(device_id.to_string())
                .or_insert(false)
        };

        if percentage >= self.reset_threshold && *already_notified {
            // 충전·건전지 교체 등으로 잔량이 충분히 회복되면 다시 알림 가능 상태로 복귀
            *already_notified = false;
            false
        } else if !is_charging && percentage <= self.threshold && !*already_notified {
            *already_notified = true;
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
        let mut notifier = LowBatteryNotifier::new(20, 30);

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
        let mut notifier = LowBatteryNotifier::new(20, 30);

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
        let mut notifier = LowBatteryNotifier::new(20, 30);
        assert!(!notifier.should_notify("dev-1", 25, false));

        notifier.set_threshold(30);
        assert!(notifier.should_notify("dev-1", 25, false));

        notifier.set_threshold(0); // 알림 끄기
        assert!(!notifier.should_notify("dev-1", 5, false));
    }

    #[test]
    #[ignore = "실제 macOS OS 알림을 띄우는 수동 테스트 (cargo test -- --ignored 로 실행)"]
    fn send_real_os_notification() {
        let mut notifier = LowBatteryNotifier::new(20, 30);
        notifier.check_and_notify("test", "Logitech (테스트)", 15, false);
    }
}
