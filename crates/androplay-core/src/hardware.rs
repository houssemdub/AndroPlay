//! Host hardware probing and Windows process affinity/priority tuning.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sysinfo::System;

/// Summary of the host machine's CPU, memory, display, and virtualization capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostHardwareInfo {
    /// Human-readable CPU brand string.
    pub cpu_brand: String,
    /// Number of physical CPU cores.
    pub physical_cores: usize,
    /// Number of logical CPU threads.
    pub logical_cores: usize,
    /// Total installed physical RAM in megabytes.
    pub total_ram_mb: u64,
    /// Currently available physical RAM in megabytes.
    pub available_ram_mb: u64,
    /// Detected GPU adapter names.
    pub gpu_names: Vec<String>,
    /// Primary monitor refresh rate in Hz (falls back to 60 if unavailable).
    pub primary_refresh_hz: u32,
    /// Whether Windows Hypervisor Platform (`WinHvPlatform.dll`) is available.
    pub whpx_supported: bool,
}

/// Probes the host system for CPU, RAM, GPU, display refresh rate, and WHPX support.
pub fn probe_host_hardware() -> HostHardwareInfo {
    let mut sys = System::new_all();
    sys.refresh_all();

    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());

    let logical_cores = sys.cpus().len().max(1);
    let physical_cores = sys.physical_core_count().unwrap_or(logical_cores);

    let total_ram_mb = sys.total_memory() / (1024 * 1024);
    let available_ram_mb = sys.available_memory() / (1024 * 1024);

    let (gpu_names, primary_refresh_hz, whpx_supported) = probe_windows_capabilities();

    HostHardwareInfo {
        cpu_brand,
        physical_cores,
        logical_cores,
        total_ram_mb,
        available_ram_mb,
        gpu_names,
        primary_refresh_hz,
        whpx_supported,
    }
}

#[cfg(windows)]
fn probe_windows_capabilities() -> (Vec<String>, u32, bool) {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
        ENUM_CURRENT_SETTINGS,
    };
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let refresh_hz = unsafe {
        let mut dev_mode: DEVMODEW = std::mem::zeroed();
        dev_mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dev_mode) != 0
            && dev_mode.dmDisplayFrequency > 0
        {
            dev_mode.dmDisplayFrequency
        } else {
            60
        }
    };

    let mut gpu_names = Vec::new();
    unsafe {
        let mut idx = 0u32;
        loop {
            let mut device: DISPLAY_DEVICEW = std::mem::zeroed();
            device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), idx, &mut device, 0) == 0 {
                break;
            }
            let end = device
                .DeviceString
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(device.DeviceString.len());
            let name = String::from_utf16_lossy(&device.DeviceString[..end])
                .trim()
                .to_string();
            if !name.is_empty() && !gpu_names.contains(&name) {
                gpu_names.push(name);
            }
            idx += 1;
        }
    }

    let whpx_supported = unsafe {
        let wide: Vec<u16> = "WinHvPlatform.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(wide.as_ptr());
        if !module.is_null() {
            FreeLibrary(module);
            true
        } else {
            false
        }
    };

    (gpu_names, refresh_hz, whpx_supported)
}

#[cfg(not(windows))]
fn probe_windows_capabilities() -> (Vec<String>, u32, bool) {
    (Vec::new(), 60, false)
}

/// Applies CPU affinity mask and process priority class to a running Windows process.
#[cfg(windows)]
pub fn apply_process_tuning(
    pid: u32,
    affinity_mask: Option<u64>,
    high_priority: bool,
) -> Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, SetProcessAffinityMask, HIGH_PRIORITY_CLASS,
        NORMAL_PRIORITY_CLASS, PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION,
    };

    if pid == 0 {
        bail!("cannot tune system idle process (pid 0)");
    }

    let handle = unsafe {
        OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION,
            0,
            pid,
        )
    };
    if handle.is_null() {
        let err = std::io::Error::last_os_error();
        return Err(err).with_context(|| format!("OpenProcess failed for pid {pid}"));
    }

    struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    if let Some(mask) = affinity_mask {
        if mask == 0 {
            bail!("affinity_mask cannot be 0");
        }
        let ok = unsafe { SetProcessAffinityMask(handle, mask as usize) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(err)
                .with_context(|| format!("SetProcessAffinityMask({mask:#x}) failed for pid {pid}"));
        }
    }

    let priority_class = if high_priority {
        HIGH_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let ok = unsafe { SetPriorityClass(handle, priority_class) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        return Err(err).with_context(|| format!("SetPriorityClass failed for pid {pid}"));
    }

    Ok(())
}

/// Applies CPU affinity mask and process priority class (non-Windows stub).
#[cfg(not(windows))]
pub fn apply_process_tuning(
    _pid: u32,
    _affinity_mask: Option<u64>,
    _high_priority: bool,
) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_host_hardware_returns_sane_values() {
        let info = probe_host_hardware();
        assert!(!info.cpu_brand.is_empty());
        assert!(info.logical_cores >= 1);
        assert!(info.physical_cores >= 1);
        assert!(info.total_ram_mb > 0);
        assert!(info.primary_refresh_hz > 0);
    }

    #[test]
    fn apply_process_tuning_rejects_invalid_inputs() {
        let err_zero_pid = apply_process_tuning(0, None, false).unwrap_err();
        assert!(err_zero_pid.to_string().contains("pid 0"));

        let pid = std::process::id();
        let err_zero_mask = apply_process_tuning(pid, Some(0), false).unwrap_err();
        assert!(err_zero_mask.to_string().contains("affinity_mask"));
    }

    #[test]
    fn apply_process_tuning_on_self_succeeds() {
        let pid = std::process::id();
        apply_process_tuning(pid, Some(1), false).unwrap();
    }
}
