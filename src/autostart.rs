#[cfg(any(target_os = "windows", test))]
use std::path::Path;

#[cfg(any(target_os = "windows", test))]
const RUN_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(any(target_os = "windows", test))]
const RUN_VALUE_NAME: &str = "GearBatteryTrace";

/// 현재 실행 환경에서 자동 실행 설정이 활성화되어 있는지 조회
/// (Windows: HKCU\...\Run 레지스트리 조회, 그 외 OS: false)
pub fn is_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::device::hidden_command("reg")
            .args(["query", RUN_REG_KEY, "/v", RUN_VALUE_NAME])
            .output()
            .is_ok_and(|out| out.status.success())
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Windows 시작 시 자동 실행 등록/해제 후 실제 반영된 상태를 반환
pub fn set_enabled(enable: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        let ok = if enable {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let quoted = format_registry_command(&exe);
            crate::device::hidden_command("reg")
                .args([
                    "add",
                    RUN_REG_KEY,
                    "/v",
                    RUN_VALUE_NAME,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &quoted,
                    "/f",
                ])
                .output()
                .is_ok_and(|out| out.status.success())
        } else {
            crate::device::hidden_command("reg")
                .args(["delete", RUN_REG_KEY, "/v", RUN_VALUE_NAME, "/f"])
                .output()
                .is_ok_and(|out| out.status.success())
        };

        if ok { enable } else { is_enabled() }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enable;
        false
    }
}

#[cfg(any(target_os = "windows", test))]
fn format_registry_command(exe_path: &Path) -> String {
    format!("\"{}\"", exe_path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_executable_path_for_windows_run_registry() {
        let path = Path::new(r"C:\Program Files\Gear Battery Trace\gear-battery-trace.exe");
        assert_eq!(
            format_registry_command(path),
            r#""C:\Program Files\Gear Battery Trace\gear-battery-trace.exe""#
        );
        assert_eq!(RUN_VALUE_NAME, "GearBatteryTrace");
        assert!(RUN_REG_KEY.ends_with(r"\Run"));
    }
}
