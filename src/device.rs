use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use hidapi::{DeviceInfo, HidApi, HidError};

pub const LOGITECH_VID: u16 = 0x046D;
pub const RAZER_VID: u16 = 0x1532;
pub const PULSAR_VID: u16 = 0x3710;

/// Windows에서 콘솔 창 깜빡임 없이 백그라운드 명령(`reg`, `powershell` 등)을 실행하기 위한 헬퍼
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn hidden_command(program: &str) -> Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new(program);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(target_os = "windows"))]
    {
        Command::new(program)
    }
}

pub const MIN_DPI: u16 = 100;
pub const MAX_DPI: u16 = 25_600;
pub const DPI_PRESETS: &[u16] = &[400, 800, 1200, 1600, 2400, 3200];

/// UI/팝업에서 폴러로 전달하는 마우스 DPI 변경 요청
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpiCommand {
    pub device_id: String,
    pub dpi: u16,
}

/// 앱 전역(poller, UI, tray, notifier, config)에서 공용으로 사용하는 기기 배터리 정보
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceBattery {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub percentage: u8,
    pub is_charging: bool,
    /// 방전 속도 기반 예상 남은 사용 시간(분). 충전 중이거나 샘플이 부족하면 None
    pub estimated_remaining_mins: Option<u32>,
    /// 현재 마우스 DPI (지원 기기만 Some)
    pub dpi: Option<u16>,
}

impl DeviceBattery {
    pub fn new(id: Arc<str>, name: Arc<str>, percentage: u8, is_charging: bool) -> Self {
        Self {
            id,
            name,
            percentage,
            is_charging,
            estimated_remaining_mins: None,
            dpi: None,
        }
    }
}

/// 최소 방전 변화량(%) 및 경과 시간(초) 이상 누적되었을 때만 잔여 시간 추정
const MIN_ESTIMATE_DROP_PCT: u8 = 2;
const MIN_ESTIMATE_ELAPSED_SECS: f64 = 120.0;
const MAX_ESTIMATE_MINS: u32 = 999 * 60;
pub const ESTIMATOR_STALE_AGE: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Copy)]
struct DischargeAnchor {
    anchor_pct: u8,
    anchor_time: Instant,
    last_seen: Instant,
    last_pct: u8,
    last_estimate_mins: Option<u32>,
}

/// 기기별 배터리 방전 속도를 추적해 예상 남은 사용 시간(분)을 계산
#[derive(Debug, Default)]
pub struct DischargeEstimator {
    states: HashMap<String, DischargeAnchor>,
}

impl DischargeEstimator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(
        &mut self,
        device_id: &str,
        percentage: u8,
        is_charging: bool,
        now: Instant,
    ) -> Option<u32> {
        if is_charging || percentage == 0 {
            self.states.remove(device_id);
            return None;
        }

        // 장시간(1시간 이상) 미관측 후 복귀한 기기는 이전 앵커를 버리고 새로 측정
        if self
            .states
            .get(device_id)
            .is_some_and(|s| now.saturating_duration_since(s.last_seen) >= ESTIMATOR_STALE_AGE)
        {
            self.states.remove(device_id);
        }

        let state = self
            .states
            .entry(device_id.to_string())
            .or_insert(DischargeAnchor {
                anchor_pct: percentage,
                anchor_time: now,
                last_seen: now,
                last_pct: percentage,
                last_estimate_mins: None,
            });

        state.last_seen = now;

        // 잔량이 이전보다 올라갔으면(재충전·건전지 교체 등) 기준점 초기화
        if percentage > state.last_pct {
            state.anchor_pct = percentage;
            state.anchor_time = now;
            state.last_pct = percentage;
            state.last_estimate_mins = None;
            return None;
        }

        state.last_pct = percentage;
        let dropped = state.anchor_pct.saturating_sub(percentage);
        let elapsed_secs = now.saturating_duration_since(state.anchor_time).as_secs_f64();

        if dropped >= MIN_ESTIMATE_DROP_PCT && elapsed_secs >= MIN_ESTIMATE_ELAPSED_SECS {
            let secs_per_pct = elapsed_secs / f64::from(dropped);
            let remaining_mins = (f64::from(percentage) * secs_per_pct / 60.0).round() as u32;
            state.last_estimate_mins = Some(remaining_mins.clamp(1, MAX_ESTIMATE_MINS));
        }

        state.last_estimate_mins
    }

    /// `max_age` 이상 관측되지 않은 오래된 기기 ID 상태 정리
    pub fn prune_stale(&mut self, now: Instant, max_age: Duration) {
        self.states
            .retain(|_, state| now.saturating_duration_since(state.last_seen) < max_age);
    }
}

/// 브랜드별 HID 기기 탐색 및 배터리 조회 공통 인터페이스
pub trait BatteryProvider: Send {
    fn scan(&mut self, api: &HidApi);
    fn read_all(&mut self) -> Vec<DeviceBattery>;
    fn device_count(&self) -> usize;
    fn set_dpi(&mut self, _device_id: &str, _dpi: u16) -> bool {
        false
    }
}

/// macOS 공유 열기 설정이 적용된 HidApi 초기화 헬퍼
/// (Razer 등 마우스 인터페이스 열기 시 macOS 커서 독점 방지)
pub fn open_hid_api() -> Result<HidApi, HidError> {
    let api = HidApi::new()?;
    #[cfg(target_os = "macos")]
    api.set_open_exclusive(false);
    Ok(api)
}

/// 치명적 오류가 아닌 일시적 통신 충돌에 대해 짧은 지연 후 최대 `max_attempts`회 재시도
pub fn retry_transient<T, E>(
    max_attempts: usize,
    delay: Duration,
    is_fatal: impl Fn(&E) -> bool,
    mut op: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let attempts = max_attempts.max(1);
    for attempt in 0..attempts {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) if is_fatal(&err) || attempt + 1 >= attempts => return Err(err),
            Err(_) => thread::sleep(delay),
        }
    }
    unreachable!("attempts >= 1 guarantees loop returns")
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

    /// 조회 결과를 캐시에 반영하고 (표시할 값, 기기 유지 여부)를 반환
    pub fn apply_result<E>(
        &mut self,
        result: Result<(u8, bool), E>,
        is_fatal: impl Fn(&E) -> bool,
    ) -> (Option<(u8, bool)>, bool) {
        match result {
            Ok(reading) => (Some(self.record_success(reading)), true),
            Err(err) if is_fatal(&err) => (None, false),
            Err(_) => self.record_transient_failure(),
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

    #[test]
    fn retry_transient_retries_non_fatal_and_stops_on_fatal() {
        let mut calls = 0;
        let res = retry_transient(
            3,
            Duration::ZERO,
            |e: &&str| *e == "fatal",
            || {
                calls += 1;
                if calls < 3 { Err("busy") } else { Ok(42) }
            },
        );
        assert_eq!(res, Ok(42));
        assert_eq!(calls, 3);

        let mut fatal_calls = 0;
        let res: Result<u8, &str> = retry_transient(
            3,
            Duration::ZERO,
            |e| *e == "fatal",
            || {
                fatal_calls += 1;
                Err("fatal")
            },
        );
        assert_eq!(res, Err("fatal"));
        assert_eq!(fatal_calls, 1);
    }

    #[test]
    fn discharge_estimator_computes_remaining_minutes_and_resets_on_charge() {
        let mut est = DischargeEstimator::new();
        let t0 = Instant::now();

        // 초기 샘플 및 1% 감소만으로는 추정치 미생성
        assert_eq!(est.update("mouse", 80, false, t0), None);
        assert_eq!(
            est.update("mouse", 79, false, t0 + Duration::from_secs(300)),
            None
        );

        // 10분(600초) 동안 2% 감소 → 1%당 5분 → 남은 78%는 390분(6.5시간)
        assert_eq!(
            est.update("mouse", 78, false, t0 + Duration::from_secs(600)),
            Some(390)
        );

        // 충전 시작 시 즉시 초기화
        assert_eq!(
            est.update("mouse", 78, true, t0 + Duration::from_secs(660)),
            None
        );
        assert_eq!(
            est.update("mouse", 85, false, t0 + Duration::from_secs(900)),
            None
        );

        // 1시간 이상 미관측 후 복귀 시 기존 앵커 만료 및 prune_stale 동작 확인
        let t_later = t0 + Duration::from_secs(900) + ESTIMATOR_STALE_AGE;
        assert_eq!(est.update("mouse", 80, false, t_later), None);
        est.prune_stale(t_later + ESTIMATOR_STALE_AGE, ESTIMATOR_STALE_AGE);
        assert!(est.states.is_empty());
    }
}
