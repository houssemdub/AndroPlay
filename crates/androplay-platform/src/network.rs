//! Windows TAP / bridged network adapter discovery and creation helpers.

use std::path::{Path, PathBuf};

use crate::error::{bail, Result};
use crate::hardware::enumerate_tap_adapters;

/// Default name used when creating an AndroPlay TAP bridge adapter (no spaces, for QEMU/emulator CLI compatibility).
pub const DEFAULT_TAP_ADAPTER_NAME: &str = "AndroPlay-TAP";

/// Validates a Windows network adapter name (non-empty, max 64 chars, `[A-Za-z0-9 _-]`).
pub fn validate_adapter_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("adapter name must not be empty");
    }
    if trimmed.len() > 64 {
        bail!("adapter name must be at most 64 characters");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '_' || c == '-')
    {
        bail!("adapter name may only contain ASCII letters, digits, spaces, '-' and '_'");
    }
    Ok(trimmed)
}

/// Locates `tapctl.exe` from OpenVPN / TAP-Windows installations or `PATH`.
pub fn find_tapctl_path() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(r"C:\Program Files\OpenVPN\bin\tapctl.exe"),
        PathBuf::from(r"C:\Program Files (x86)\OpenVPN\bin\tapctl.exe"),
    ];
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join("tapctl.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Formats the argument string passed to `tapctl.exe create --hwid root\tap0901 --name "<name>"`.
pub fn format_tapctl_create_args(name: &str) -> Result<String> {
    let valid = validate_adapter_name(name)?;
    Ok(format!("create --hwid root\\tap0901 --name \"{valid}\""))
}

/// Runs `exe` with `args_line` elevated via UAC (`ShellExecuteExW` `"runas"`) and waits for exit.
#[cfg(windows)]
fn run_elevated_and_wait(exe: &Path, args_line: &str) -> Result<()> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(args_line);

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = params.as_ptr();
    sei.nShow = SW_HIDE;

    // SAFETY: `sei` is properly initialized and all UTF-16 buffers outlive the call.
    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        bail!("failed to elevate {}: {err}", exe.display());
    }

    if !sei.hProcess.is_null() {
        // SAFETY: `hProcess` is a valid process handle returned by `ShellExecuteExW`.
        let wait = unsafe { WaitForSingleObject(sei.hProcess, INFINITE) };
        let mut exit_code: u32 = 1;
        let got_code = unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) };
        unsafe { CloseHandle(sei.hProcess) };
        if wait != WAIT_OBJECT_0 {
            bail!("waiting for elevated {} failed", exe.display());
        }
        if got_code != 0 && exit_code != 0 {
            bail!("{} exited with status code {exit_code}", exe.display());
        }
    }
    Ok(())
}

/// Creates a Windows TAP bridge adapter named `name` (defaults to [`DEFAULT_TAP_ADAPTER_NAME`]).
///
/// If an adapter with that name already exists, returns it without prompting UAC.
/// Requires `tapctl.exe` (OpenVPN TAP-Windows).
#[cfg(windows)]
pub fn create_tap_adapter(name: &str) -> Result<String> {
    let target = if name.trim().is_empty() {
        DEFAULT_TAP_ADAPTER_NAME
    } else {
        validate_adapter_name(name)?
    };

    if enumerate_tap_adapters()
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(target))
    {
        return Ok(target.to_string());
    }

    let Some(tapctl) = find_tapctl_path() else {
        bail!("tapctl.exe not found; install OpenVPN TAP-Windows driver first");
    };

    let args_line = format_tapctl_create_args(target)?;
    run_elevated_and_wait(&tapctl, &args_line)?;

    // Confirm the newly created interface is visible to `netsh`.
    let adapters = enumerate_tap_adapters();
    if let Some(found) = adapters
        .into_iter()
        .find(|a| a.eq_ignore_ascii_case(target))
    {
        return Ok(found);
    }

    Ok(target.to_string())
}

/// Non-Windows stub: TAP adapter creation is only supported on Windows.
#[cfg(not(windows))]
pub fn create_tap_adapter(_name: &str) -> Result<String> {
    bail!("TAP bridge adapter creation is only supported on Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_adapter_name_accepts_safe_names_and_rejects_metacharacters() {
        assert_eq!(
            validate_adapter_name(" AndroPlay-TAP ").unwrap(),
            "AndroPlay-TAP"
        );
        assert_eq!(validate_adapter_name("tap_0-br").unwrap(), "tap_0-br");
        assert!(validate_adapter_name("").is_err());
        assert!(validate_adapter_name("   ").is_err());
        assert!(validate_adapter_name("tap & calc").is_err());
        assert!(validate_adapter_name("tap\"quote").is_err());
        assert!(validate_adapter_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn format_tapctl_create_args_quotes_validated_name() {
        assert_eq!(
            format_tapctl_create_args("AndroPlay-TAP").unwrap(),
            "create --hwid root\\tap0901 --name \"AndroPlay-TAP\""
        );
        assert!(format_tapctl_create_args("bad;cmd").is_err());
    }
}
