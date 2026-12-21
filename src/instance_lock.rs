use std::thread;
use std::time::{Duration, Instant};

const RELAUNCH_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const RELAUNCH_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// 앱 단일 인스턴스 보장을 위한 OS 네이티브 락 가드
/// (프로세스 정상 종료 또는 비정상 종료 시 OS 커널이 자동으로 락 해제)
pub struct InstanceGuard {
    #[cfg(unix)]
    _file: std::fs::File,
    #[cfg(target_os = "windows")]
    handle: *mut std::ffi::c_void,
}

impl InstanceGuard {
    /// 단일 인스턴스 락 획득 시도
    /// - `wait_for_relaunch == true`: 모드 전환 재시작 시 기존 프로세스 종료까지 최대 2초 대기
    pub fn acquire(wait_for_relaunch: bool) -> Option<Self> {
        acquire_with_retry(
            wait_for_relaunch,
            RELAUNCH_WAIT_TIMEOUT,
            RELAUNCH_RETRY_INTERVAL,
            try_acquire_once,
        )
    }
}

fn acquire_with_retry<T>(
    wait_for_relaunch: bool,
    timeout: Duration,
    interval: Duration,
    mut try_once: impl FnMut() -> Option<T>,
) -> Option<T> {
    if !wait_for_relaunch {
        return try_once();
    }

    let deadline = Instant::now() + timeout;
    loop {
        if let Some(guard) = try_once() {
            return Some(guard);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(interval);
    }
}

#[cfg(unix)]
fn try_acquire_once() -> Option<InstanceGuard> {
    let lock_path = std::env::temp_dir().join("gear-battery-trace.lock");
    try_acquire_flock(&lock_path)
}

#[cfg(unix)]
fn try_acquire_flock(path: &std::path::Path) -> Option<InstanceGuard> {
    use std::ffi::c_int;
    use std::fs::OpenOptions;
    use std::os::fd::AsRawFd;

    const LOCK_EX: c_int = 2;
    const LOCK_NB: c_int = 4;

    unsafe extern "C" {
        fn flock(fd: c_int, operation: c_int) -> c_int;
    }

    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .ok()?;

    let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if rc == 0 {
        Some(InstanceGuard { _file: file })
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
mod win_ffi {
    use std::ffi::c_void;

    pub const ERROR_ALREADY_EXISTS: u32 = 183;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        pub fn GetLastError() -> u32;
        pub fn CloseHandle(h_object: *mut c_void) -> i32;
    }
}

#[cfg(target_os = "windows")]
fn try_acquire_once() -> Option<InstanceGuard> {
    let name: Vec<u16> = "Local\\gear-battery-trace-single-instance\0"
        .encode_utf16()
        .collect();

    let handle = unsafe { win_ffi::CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }

    if unsafe { win_ffi::GetLastError() } == win_ffi::ERROR_ALREADY_EXISTS {
        unsafe {
            win_ffi::CloseHandle(handle);
        }
        return None;
    }

    Some(InstanceGuard { handle })
}

#[cfg(target_os = "windows")]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                win_ffi::CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
fn try_acquire_once() -> Option<InstanceGuard> {
    Some(InstanceGuard {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_with_retry_waits_only_when_relaunch_enabled() {
        let mut immediate_calls = 0;
        let res = acquire_with_retry(
            false,
            Duration::from_millis(50),
            Duration::from_millis(5),
            || {
                immediate_calls += 1;
                Option::<()>::None
            },
        );
        assert!(res.is_none());
        assert_eq!(immediate_calls, 1);

        let mut relaunch_calls = 0;
        let acquired = acquire_with_retry(
            true,
            Duration::from_millis(200),
            Duration::from_millis(5),
            || {
                relaunch_calls += 1;
                (relaunch_calls >= 3).then_some(42)
            },
        );
        assert_eq!(acquired, Some(42));
        assert_eq!(relaunch_calls, 3);
    }

    #[cfg(unix)]
    #[test]
    fn flock_blocks_second_instance_and_releases_on_drop() {
        let path = std::env::temp_dir().join(format!(
            "gear-battery-trace-test-{}.lock",
            std::process::id()
        ));

        let first = try_acquire_flock(&path);
        assert!(first.is_some(), "첫 번째 락 획득은 성공해야 함");

        let second = try_acquire_flock(&path);
        assert!(second.is_none(), "이미 점유 중인 락은 중복 획득 불가");

        drop(first);

        let third = try_acquire_flock(&path);
        assert!(third.is_some(), "가드 드롭 후에는 다시 락 획득 가능");

        drop(third);
        let _ = std::fs::remove_file(path);
    }
}
