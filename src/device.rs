use std::sync::Arc;

use hidapi::{DeviceInfo, HidApi};

/// 앱 전역(poller, UI, tray, notifier, config)에서 공용으로 사용하는 기기 배터리 정보
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceBattery {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub percentage: u8,
    pub is_charging: bool,
}

/// 브랜드별 HID 기기 탐색 및 배터리 조회 공통 인터페이스
pub trait BatteryProvider: Send {
    fn scan(&mut self, api: &HidApi);
    fn read_all(&mut self) -> Vec<DeviceBattery>;
    fn device_count(&self) -> usize;
}

/// 일시적 통신 충돌(G HUB / Synapse 공존 등) 시 직전 정상 배터리 값을 유예 유지하는 캐시
#[derive(Debug, Clone)]
pub struct BatteryCache {
    last_battery: Option<(u8, bool)>,
    consecutive_failures: u8,
    max_consecutive_failures: u8,
}

impl BatteryCache {
    pub fn new(max_consecutive_failures: u8) -> Self {
        Self {
            last_battery: None,
            consecutive_failures: 0,
            max_consecutive_failures,
        }
    }

    pub fn record_success(&mut self, reading: (u8, bool)) -> (u8, bool) {
        self.last_battery = Some(reading);
        self.consecutive_failures = 0;
        reading
    }

    /// 일시적 실패를 기록하고 (표시할 직전 값, 기기 유지 여부)를 반환
    pub fn record_transient_failure(&mut self) -> (Option<(u8, bool)>, bool) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures < self.max_consecutive_failures {
            (self.last_battery, true)
        } else {
            (None, false)
        }
    }
}

/// HID 장치 정보에서 제품명을 추출하고 비어 있으면 기본값을 반환
pub fn product_name_or(info: &DeviceInfo, fallback: &str) -> String {
    info.product_string()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_cache_retains_value_until_failure_limit() {
        let mut cache = BatteryCache::new(3);

        assert_eq!(cache.record_success((80, false)), (80, false));
        assert_eq!(cache.record_transient_failure(), (Some((80, false)), true));
        assert_eq!(cache.record_transient_failure(), (Some((80, false)), true));

        // 중간에 성공하면 실패 횟수 초기화
        assert_eq!(cache.record_success((79, true)), (79, true));
        assert_eq!(cache.record_transient_failure(), (Some((79, true)), true));
        assert_eq!(cache.record_transient_failure(), (Some((79, true)), true));
        // 3회째 연속 실패 시 오프라인 처리
        assert_eq!(cache.record_transient_failure(), (None, false));
    }

    #[test]
    fn battery_cache_with_limit_one_drops_immediately() {
        let mut cache = BatteryCache::new(1);
        cache.record_success((60, false));
        assert_eq!(cache.record_transient_failure(), (None, false));
    }
}
