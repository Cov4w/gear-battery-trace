use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[cfg(any(target_os = "windows", test))]
const RUN_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(any(target_os = "windows", test))]
const STARTUP_APPROVED_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(any(target_os = "windows", test))]
const RUN_VALUE_NAME: &str = "GearBatteryTrace";

#[cfg(any(target_os = "macos", test))]
const MACOS_LAUNCH_AGENT_LABEL: &str = "com.cov4.gear-battery-trace";

/// 현재 OS의 자동 실행 메뉴 라벨 (미지원 OS는 None)
pub fn menu_label() -> Option<&'static str> {
    #[cfg(target_os = "windows")]
    {
        Some("Windows 시작 시 자동 실행")
    }
    #[cfg(target_os = "macos")]
    {
        Some("로그인 시 자동 실행")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// 현재 실행 환경에서 자동 실행 설정이 활성화되어 있는지 조회
pub fn is_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        let Ok(out) = crate::device::hidden_command("reg")
            .args(["query", RUN_REG_KEY, "/v", RUN_VALUE_NAME])
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let Some(registered) = parse_reg_sz_value(&stdout, RUN_VALUE_NAME) else {
            return false;
        };
        if let Ok(exe) = std::env::current_exe()
            && !paths_match_windows(&registered, &exe)
        {
            return false;
        }

        // Windows 10/11 설정 > 시작프로그램에서 비활성화한 경우 StartupApproved\Run에 기록됨
        if let Ok(approved) = crate::device::hidden_command("reg")
            .args(["query", STARTUP_APPROVED_KEY, "/v", RUN_VALUE_NAME])
            .output()
            && approved.status.success()
        {
            let approved_out = String::from_utf8_lossy(&approved.stdout);
            if let Some(enabled) = parse_startup_approved_enabled(&approved_out, RUN_VALUE_NAME) {
                return enabled;
            }
        }
        true
    }
    #[cfg(target_os = "macos")]
    {
        macos_plist_path().is_some_and(|p| p.is_file())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        false
    }
}

/// OS 시작(로그인) 시 자동 실행 등록/해제 후 실제 반영된 상태를 반환
pub fn set_enabled(enable: bool) -> bool {
    if apply_enabled(enable) {
        enable
    } else {
        is_enabled()
    }
}

#[cfg(target_os = "windows")]
fn apply_enabled(enable: bool) -> bool {
    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let quoted = format_registry_command(&exe);
        let added = crate::device::hidden_command("reg")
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
            .is_ok_and(|out| out.status.success());
        if added {
            // Windows 설정에서 이전에 꺼둔 StartupApproved 비활성 플래그 제거
            let _ = crate::device::hidden_command("reg")
                .args(["delete", STARTUP_APPROVED_KEY, "/v", RUN_VALUE_NAME, "/f"])
                .output();
        }
        added
    } else {
        let deleted = crate::device::hidden_command("reg")
            .args(["delete", RUN_REG_KEY, "/v", RUN_VALUE_NAME, "/f"])
            .output()
            .is_ok_and(|out| out.status.success());
        let _ = crate::device::hidden_command("reg")
            .args(["delete", STARTUP_APPROVED_KEY, "/v", RUN_VALUE_NAME, "/f"])
            .output();
        deleted || !is_enabled()
    }
}

#[cfg(target_os = "macos")]
fn apply_enabled(enable: bool) -> bool {
    let Some(plist_path) = macos_plist_path() else {
        return false;
    };

    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        write_macos_plist(&plist_path, &exe)
    } else {
        remove_macos_plist(&plist_path)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn apply_enabled(_enable: bool) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn macos_plist_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCH_AGENT_LABEL}.plist")),
    )
}

#[cfg(any(target_os = "macos", test))]
fn write_macos_plist(plist_path: &Path, exe_path: &Path) -> bool {
    if let Some(parent) = plist_path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    std::fs::write(plist_path, build_macos_launch_agent_plist(exe_path)).is_ok()
}

#[cfg(any(target_os = "macos", test))]
fn remove_macos_plist(plist_path: &Path) -> bool {
    match std::fs::remove_file(plist_path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_launch_agent_plist(exe_path: &Path) -> String {
    let escaped = escape_xml(&exe_path.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MACOS_LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
    )
}

#[cfg(any(target_os = "macos", test))]
fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(any(target_os = "windows", test))]
fn format_registry_command(exe_path: &Path) -> String {
    format!("\"{}\"", exe_path.display())
}

#[cfg(any(target_os = "windows", test))]
fn parse_reg_sz_value(stdout: &str, value_name: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(value_name) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(data) = rest.strip_prefix("REG_SZ") else {
            continue;
        };
        let val = data.trim();
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn paths_match_windows(registered_cmd: &str, exe_path: &Path) -> bool {
    let cleaned = registered_cmd.trim().trim_matches('"');
    cleaned.eq_ignore_ascii_case(&exe_path.display().to_string())
}

/// Windows `StartupApproved\Run` REG_BINARY 첫 바이트가 0x02/0x06(짝수)이면 활성, 0x03/0x07(홀수)이면 비활성
#[cfg(any(target_os = "windows", test))]
fn parse_startup_approved_enabled(stdout: &str, value_name: &str) -> Option<bool> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(value_name) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(hex) = rest.strip_prefix("REG_BINARY") else {
            continue;
        };
        let hex = hex.trim();
        if hex.len() >= 2
            && let Ok(first_byte) = u8::from_str_radix(&hex[..2], 16)
        {
            return Some((first_byte & 0x01) == 0);
        }
    }
    None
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
        assert!(STARTUP_APPROVED_KEY.ends_with(r"\StartupApproved\Run"));
    }

    #[test]
    fn parses_windows_run_path_and_startup_approved_flag() {
        let reg_out = "\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\n    GearBatteryTrace    REG_SZ    \"C:\\Apps\\gear-battery-trace.exe\"\n";
        let parsed = parse_reg_sz_value(reg_out, RUN_VALUE_NAME).unwrap();
        assert!(paths_match_windows(
            &parsed,
            Path::new(r"c:\apps\gear-battery-trace.exe")
        ));
        assert!(!paths_match_windows(
            &parsed,
            Path::new(r"C:\Other\gear-battery-trace.exe")
        ));

        let disabled = "    GearBatteryTrace    REG_BINARY    030000001234567800000000\n";
        let enabled = "    GearBatteryTrace    REG_BINARY    020000000000000000000000\n";
        assert_eq!(
            parse_startup_approved_enabled(disabled, RUN_VALUE_NAME),
            Some(false)
        );
        assert_eq!(
            parse_startup_approved_enabled(enabled, RUN_VALUE_NAME),
            Some(true)
        );
    }

    #[test]
    fn builds_valid_macos_launch_agent_plist_with_xml_escaping() {
        let path = Path::new("/Applications/Gear & Battery.app/Contents/MacOS/gear-battery-trace");
        let plist = build_macos_launch_agent_plist(path);
        assert!(plist.contains("<string>com.cov4.gear-battery-trace</string>"));
        assert!(plist.contains(
            "<string>/Applications/Gear &amp; Battery.app/Contents/MacOS/gear-battery-trace</string>"
        ));
        assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(plist.contains("<key>KeepAlive</key>\n    <false/>"));
    }

    #[test]
    fn writes_and_idempotently_removes_macos_plist() {
        let dir = std::env::temp_dir().join(format!(
            "gear-battery-trace-autostart-test-{}",
            std::process::id()
        ));
        let plist_path = dir.join("LaunchAgents").join("test.plist");
        let exe =
            Path::new("/Applications/Gear Battery Trace.app/Contents/MacOS/gear-battery-trace");

        assert!(write_macos_plist(&plist_path, exe));
        assert!(plist_path.is_file());

        assert!(remove_macos_plist(&plist_path));
        assert!(!plist_path.exists());
        // 이미 삭제된 상태에서도 멱등하게 true 반환
        assert!(remove_macos_plist(&plist_path));

        let _ = std::fs::remove_dir_all(dir);
    }
}
