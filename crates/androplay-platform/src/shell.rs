//! Safe URL opening via `ShellExecuteW` with strict scheme validation (no `cmd /C start`).

use crate::error::{bail, Result};

/// Validates that `url` is an absolute `http://` or `https://` URL without control
/// characters or whitespace, returning the trimmed URL.
pub fn validate_web_url(url: &str) -> Result<&str> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        bail!("refusing to open non-http(s) URL: {url}");
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        bail!("refusing to open URL containing whitespace or control characters");
    }
    if url.len() > 2048 {
        bail!("refusing to open over-long URL");
    }
    Ok(url)
}

/// Opens `url` in the default browser after validating it is plain `http(s)`.
#[cfg(windows)]
pub fn open_url(url: &str) -> Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let url = validate_web_url(url)?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("open");
    let target = wide(url);
    // SAFETY: `verb` and `target` are NUL-terminated UTF-16 buffers that outlive the call;
    // the remaining pointer arguments are documented as optional and passed as null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value > 32 on success.
    if (result as usize) <= 32 {
        bail!(
            "ShellExecuteW failed to open {url} (code {})",
            result as usize
        );
    }
    Ok(())
}

/// Non-Windows stub: validates the URL, then reports that opening is unsupported.
#[cfg(not(windows))]
pub fn open_url(url: &str) -> Result<()> {
    validate_web_url(url)?;
    bail!("opening URLs is only supported on Windows");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https() {
        assert!(validate_web_url("https://github.com/a/b").is_ok());
        assert!(validate_web_url(" HTTP://example.com/x?a=1&b=2 ").is_ok());
    }

    #[test]
    fn rejects_other_schemes_and_shell_metacharacters() {
        assert!(validate_web_url("file:///C:/Windows/notepad.exe").is_err());
        assert!(validate_web_url("calc.exe").is_err());
        assert!(validate_web_url("javascript:alert(1)").is_err());
        assert!(validate_web_url("https://a.com/ & calc").is_err());
        assert!(validate_web_url("https://a.com/\nx").is_err());
    }

    #[test]
    fn open_url_rejects_invalid_before_spawning() {
        assert!(open_url("cmd /C calc").is_err());
    }
}
