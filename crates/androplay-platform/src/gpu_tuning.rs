//! Windows DirectX GPU preference registry tuning for emulator executables.

use std::path::Path;

use crate::error::Result;
use androplay_core::GpuPowerMode;

/// Registry subkey under `HKEY_CURRENT_USER` where Windows stores per-executable GPU preferences.
pub const WINDOWS_GPU_PREFERENCES_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

/// Formats a [`GpuPowerMode`] into the Windows `UserGpuPreferences` registry value string.
///
/// - [`GpuPowerMode::HighPerformance`] -> `"GpuPreference=2;"`
/// - [`GpuPowerMode::PowerSaver`] -> `"GpuPreference=1;"`
/// - [`GpuPowerMode::Balanced`] -> `"GpuPreference=0;"`
pub fn format_gpu_preference_value(mode: GpuPowerMode) -> &'static str {
    match mode {
        GpuPowerMode::HighPerformance => "GpuPreference=2;",
        GpuPowerMode::PowerSaver => "GpuPreference=1;",
        GpuPowerMode::Balanced => "GpuPreference=0;",
    }
}

/// Writes the per-application Windows DirectX GPU preference for `exe_path` into
/// `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`.
///
/// On non-Windows targets this is a no-op that returns `Ok(())`.
#[cfg(windows)]
pub fn set_windows_gpu_preference(exe_path: &Path, mode: GpuPowerMode) -> Result<()> {
    use crate::error::{bail, ResultExt};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let exe_str = exe_path
        .to_str()
        .context("executable path contains invalid UTF-8")?;
    if exe_str.trim().is_empty() {
        bail!("executable path cannot be empty");
    }

    let subkey_wide: Vec<u16> = OsStr::new(WINDOWS_GPU_PREFERENCES_SUBKEY)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_name_wide: Vec<u16> = OsStr::new(exe_str)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_data = format_gpu_preference_value(mode);
    let value_data_wide: Vec<u16> = OsStr::new(value_data)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut hkey: HKEY = std::ptr::null_mut();
    let create_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_wide.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if create_status != ERROR_SUCCESS {
        bail!(
            "RegCreateKeyExW failed for {} with Win32 error {}",
            WINDOWS_GPU_PREFERENCES_SUBKEY,
            create_status
        );
    }

    let byte_len = u32::try_from(value_data_wide.len() * std::mem::size_of::<u16>())
        .context("registry value data exceeds u32 byte length")?;

    let set_status = unsafe {
        RegSetValueExW(
            hkey,
            value_name_wide.as_ptr(),
            0,
            REG_SZ,
            value_data_wide.as_ptr().cast::<u8>(),
            byte_len,
        )
    };

    unsafe {
        RegCloseKey(hkey);
    }

    if set_status != ERROR_SUCCESS {
        bail!(
            "RegSetValueExW failed for {} with Win32 error {}",
            exe_str,
            set_status
        );
    }

    Ok(())
}

/// Non-Windows fallback for [`set_windows_gpu_preference`].
#[cfg(not(windows))]
pub fn set_windows_gpu_preference(_exe_path: &Path, _mode: GpuPowerMode) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_gpu_preference_value_maps_all_modes() {
        assert_eq!(
            format_gpu_preference_value(GpuPowerMode::HighPerformance),
            "GpuPreference=2;"
        );
        assert_eq!(
            format_gpu_preference_value(GpuPowerMode::PowerSaver),
            "GpuPreference=1;"
        );
        assert_eq!(
            format_gpu_preference_value(GpuPowerMode::Balanced),
            "GpuPreference=0;"
        );
    }

    #[test]
    fn set_windows_gpu_preference_rejects_empty_path_without_panicking() {
        let res = set_windows_gpu_preference(Path::new(""), GpuPowerMode::HighPerformance);
        assert!(res.is_err());
    }
}
