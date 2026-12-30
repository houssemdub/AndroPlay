//! Windows light/dark theme detection via the registry.

/// Maps Windows `AppsUseLightTheme` registry DWORD (`Some(0)` => dark, `Some(1)` => light,
/// `None` => dark fallback) to a dark-mode boolean.
fn apps_use_light_theme_to_dark_mode(value: Option<u32>) -> bool {
    match value {
        Some(v) => v == 0,
        None => true,
    }
}

/// Detects whether Windows apps should use dark mode by reading
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
///
/// Returns `true` when `AppsUseLightTheme == 0`, `false` when `1`, and falls back to `true`
/// on registry read errors or non-Windows platforms.
#[cfg(windows)]
pub fn detect_windows_dark_mode() -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let subkey: Vec<u16> =
        OsStr::new(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
    let value_name: Vec<u16> = OsStr::new("AppsUseLightTheme")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast::<core::ffi::c_void>(),
            &mut size,
        )
    };

    let read_val = if status == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    };
    apps_use_light_theme_to_dark_mode(read_val)
}

/// Non-Windows fallback for [`detect_windows_dark_mode`], defaulting to dark mode (`true`).
#[cfg(not(windows))]
pub fn detect_windows_dark_mode() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dword_maps_to_dark_mode() {
        assert!(apps_use_light_theme_to_dark_mode(Some(0)));
        assert!(!apps_use_light_theme_to_dark_mode(Some(1)));
        assert!(apps_use_light_theme_to_dark_mode(None));
    }

    #[test]
    fn detect_does_not_panic() {
        let _ = detect_windows_dark_mode();
    }
}
