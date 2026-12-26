//! Host hardware probing and Windows process affinity/priority tuning.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sysinfo::System;

/// Information about a single host GPU adapter discovered via DXGI or GDI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuAdapterInfo {
    /// Zero-based adapter enumeration index.
    pub index: u32,
    /// Human-readable adapter description (e.g., `"NVIDIA GeForce RTX 4080"`).
    pub name: String,
    /// PCI vendor ID (e.g., `0x10DE` for NVIDIA, `0x1002` for AMD, `0x8086` for Intel, `0x1414` for Microsoft).
    pub vendor_id: u32,
    /// Dedicated video memory in megabytes.
    pub dedicated_vram_mb: u64,
    /// Shared system memory in megabytes.
    pub shared_system_memory_mb: u64,
    /// Whether this adapter is a software rasterizer (e.g., Microsoft Basic Render Driver).
    pub is_software: bool,
    /// Whether this adapter is a discrete GPU (`!is_software && dedicated_vram_mb >= 1024`).
    pub is_discrete: bool,
}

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
    /// Detailed GPU adapter descriptors.
    #[serde(default)]
    pub gpu_adapters: Vec<GpuAdapterInfo>,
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

    let (gpu_adapters, gpu_names, primary_refresh_hz, whpx_supported) =
        probe_windows_capabilities();

    HostHardwareInfo {
        cpu_brand,
        physical_cores,
        logical_cores,
        total_ram_mb,
        available_ram_mb,
        gpu_names,
        gpu_adapters,
        primary_refresh_hz,
        whpx_supported,
    }
}

#[cfg(windows)]
fn probe_windows_capabilities() -> (Vec<GpuAdapterInfo>, Vec<String>, u32, bool) {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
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

    let mut gpu_adapters = enumerate_dxgi_adapters();
    if gpu_adapters.is_empty() {
        gpu_adapters = enumerate_gdi_adapters();
    }

    let mut gpu_names = Vec::new();
    for adapter in &gpu_adapters {
        if !adapter.name.is_empty() && !gpu_names.contains(&adapter.name) {
            gpu_names.push(adapter.name.clone());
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

    (gpu_adapters, gpu_names, refresh_hz, whpx_supported)
}

#[cfg(windows)]
fn enumerate_dxgi_adapters() -> Vec<GpuAdapterInfo> {
    use std::ffi::c_void;
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE, LUID};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;
    const MICROSOFT_VENDOR_ID: u32 = 0x1414;
    const IID_IDXGI_FACTORY1: GUID = GUID {
        data1: 0x770a_ae78,
        data2: 0xf26f,
        data3: 0x4dba,
        data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    };

    #[repr(C)]
    struct DxgiAdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        adapter_luid: LUID,
        flags: u32,
    }

    struct ModuleGuard(HMODULE);
    impl Drop for ModuleGuard {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    struct ComPtr(*mut c_void);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtable = *(self.0 as *const *const *const c_void);
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtable.add(2));
                    release(self.0);
                }
            }
        }
    }

    type CreateDxgiFactory1Fn =
        unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;

    unsafe {
        let wide: Vec<u16> = "dxgi.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return Vec::new();
        }
        let _module_guard = ModuleGuard(module);

        let proc = GetProcAddress(module, b"CreateDXGIFactory1\0".as_ptr());
        let Some(proc_fn) = proc else {
            return Vec::new();
        };
        let create_factory: CreateDxgiFactory1Fn = std::mem::transmute(proc_fn);

        let mut factory_raw: *mut c_void = std::ptr::null_mut();
        if create_factory(&IID_IDXGI_FACTORY1, &mut factory_raw) < 0 || factory_raw.is_null() {
            return Vec::new();
        }
        let factory = ComPtr(factory_raw);
        let factory_vtable = *(factory.0 as *const *const *const c_void);
        let enum_adapters1: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut *mut c_void,
        ) -> HRESULT = std::mem::transmute(*factory_vtable.add(12));

        let mut adapters = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut adapter_raw: *mut c_void = std::ptr::null_mut();
            let hr = enum_adapters1(factory.0, idx, &mut adapter_raw);
            if hr < 0 || adapter_raw.is_null() {
                break;
            }
            let adapter = ComPtr(adapter_raw);
            let adapter_vtable = *(adapter.0 as *const *const *const c_void);
            let get_desc1: unsafe extern "system" fn(
                *mut c_void,
                *mut DxgiAdapterDesc1,
            ) -> HRESULT = std::mem::transmute(*adapter_vtable.add(10));

            let mut desc: DxgiAdapterDesc1 = std::mem::zeroed();
            if get_desc1(adapter.0, &mut desc) >= 0 {
                let end = desc
                    .description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.description.len());
                let name = String::from_utf16_lossy(&desc.description[..end])
                    .trim()
                    .to_string();
                let is_software = (desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0
                    || desc.vendor_id == MICROSOFT_VENDOR_ID;
                let dedicated_vram_mb = (desc.dedicated_video_memory as u64) / (1024 * 1024);
                let shared_system_memory_mb = (desc.shared_system_memory as u64) / (1024 * 1024);
                let is_discrete = !is_software && dedicated_vram_mb >= 1024;

                adapters.push(GpuAdapterInfo {
                    index: idx,
                    name,
                    vendor_id: desc.vendor_id,
                    dedicated_vram_mb,
                    shared_system_memory_mb,
                    is_software,
                    is_discrete,
                });
            }
            idx += 1;
        }

        if adapters.iter().any(|a| !a.is_software) {
            adapters.retain(|a| !a.is_software);
        }

        adapters
    }
}

#[cfg(windows)]
fn enumerate_gdi_adapters() -> Vec<GpuAdapterInfo> {
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};

    let mut adapters = Vec::new();
    let mut seen = Vec::new();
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
            if !name.is_empty() && !seen.contains(&name) {
                let adapter_index = adapters.len() as u32;
                seen.push(name.clone());
                adapters.push(GpuAdapterInfo {
                    index: adapter_index,
                    name,
                    vendor_id: 0,
                    dedicated_vram_mb: 0,
                    shared_system_memory_mb: 0,
                    is_software: false,
                    is_discrete: false,
                });
            }
            idx += 1;
        }
    }
    adapters
}

#[cfg(not(windows))]
fn probe_windows_capabilities() -> (Vec<GpuAdapterInfo>, Vec<String>, u32, bool) {
    (Vec::new(), Vec::new(), 60, false)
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
    fn probe_host_hardware_gpu_adapter_invariants() {
        let info = probe_host_hardware();
        let has_hardware = info.gpu_adapters.iter().any(|a| !a.is_software);
        for adapter in &info.gpu_adapters {
            assert!(!adapter.name.is_empty());
            assert_eq!(
                adapter.is_discrete,
                !adapter.is_software && adapter.dedicated_vram_mb >= 1024
            );
            if has_hardware {
                assert!(
                    !adapter.is_software,
                    "software adapter {} should be filtered when hardware adapters exist",
                    adapter.name
                );
            }
            assert!(info.gpu_names.contains(&adapter.name));
        }
        assert_eq!(info.gpu_names.is_empty(), info.gpu_adapters.is_empty());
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
