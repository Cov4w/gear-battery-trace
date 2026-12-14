use notify_rust::Notification;

/// 저전력 알림 상태를 관리하는 구조체 (히스테리시스 적용)
pub struct LowBatteryNotifier {
    threshold: u8,       // 이 값 이하로 떨어지면 알림 발송 (예: 20%)
    reset_threshold: u8, // 이 값 이상으로 회복되면 알림 상태 초기화 (예: 30%)
    already_notified: bool,
}

impl LowBatteryNotifier {
    pub fn new(threshold: u8, reset_threshold: u8) -> Self {
        Self {
            threshold,
            reset_threshold,
            already_notified: false,
        }
    }

    /// 배터리 잔량을 확인하고, 조건 충족 시 OS 알림을 1회 발송
    pub fn check_and_notify(&mut self, device_name: &str, percentage: u8) {
        if !self.should_notify(percentage) {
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
    fn should_notify(&mut self, percentage: u8) -> bool {
        if percentage <= self.threshold && !self.already_notified {
            self.already_notified = true;
            true
        } else if percentage >= self.reset_threshold && self.already_notified {
            // 건전지 교체 등으로 잔량이 충분히 회복되면 다시 알림 가능 상태로 복귀
            self.already_notified = false;
            false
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

        assert!(!notifier.should_notify(50)); // 정상 구간: 알림 없음
        assert!(notifier.should_notify(20)); // 20% 도달: 첫 알림 발송
        assert!(!notifier.should_notify(20)); // 계속 20%: 중복 알림 방지
        assert!(!notifier.should_notify(25)); // 경계 근처 출렁임(25%): 아직 초기화 안 됨
        assert!(!notifier.should_notify(18)); // 다시 떨어져도 중복 알림 방지
        assert!(!notifier.should_notify(100)); // 건전지 교체 등으로 30% 이상 회복: 상태 초기화
        assert!(notifier.should_notify(15)); // 이후 다시 20% 이하가 되면 재알림 발송
    }

    #[test]
    #[ignore = "실제 macOS OS 알림을 띄우는 수동 테스트 (cargo test -- --ignored 로 실행)"]
    fn send_real_os_notification() {
        let mut notifier = LowBatteryNotifier::new(20, 30);
        notifier.check_and_notify("Logitech (테스트)", 15);
    }
}
