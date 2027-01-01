//! Host hardware probing and Windows process affinity/priority tuning.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::error::{bail, Result, ResultExt};
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessesToUpdate, System};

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

/// Summary of host memory capacity and estimated instance admission headroom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionEstimate {
    /// Total installed physical RAM in megabytes.
    pub total_ram_mb: u64,
    /// Currently available physical RAM in megabytes.
    pub available_ram_mb: u64,
    /// RAM reserved for the host operating system in megabytes.
    pub host_reserve_mb: u64,
    /// Requested RAM per instance in megabytes.
    pub instance_ram_mb: u64,
    /// Estimated number of additional instances that can run without swapping.
    pub estimated_slots: u32,
    /// Whether launching a single instance is likely to cause memory swapping.
    pub will_swap: bool,
}

/// Estimates how many instances of `instance_ram_mb` can be admitted on the host.
pub fn estimate_admission(hw: &HostHardwareInfo, instance_ram_mb: u32) -> AdmissionEstimate {
    let host_reserve_mb = if hw.total_ram_mb < 8192 {
        hw.total_ram_mb / 2
    } else {
        6144
    };
    let instance_ram = instance_ram_mb as u64;
    let will_swap = hw.available_ram_mb < (instance_ram + 1024);
    let slot_divisor = instance_ram_mb.max(512) as u64;
    let estimated_slots = (hw.available_ram_mb.saturating_sub(1024) / slot_divisor) as u32;

    AdmissionEstimate {
        total_ram_mb: hw.total_ram_mb,
        available_ram_mb: hw.available_ram_mb,
        host_reserve_mb,
        instance_ram_mb: instance_ram,
        estimated_slots,
        will_swap,
    }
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

/// Returns the primary display refresh rate in Hz (fast Win32 GDI query; falls back to 60).
#[cfg(windows)]
pub fn primary_display_refresh_hz() -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
    };

    unsafe {
        let mut dev_mode: DEVMODEW = std::mem::zeroed();
        dev_mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dev_mode) != 0
            && dev_mode.dmDisplayFrequency > 0
        {
            dev_mode.dmDisplayFrequency
        } else {
            60
        }
    }
}

/// Returns the primary display refresh rate in Hz (non-Windows fallback: 60).
#[cfg(not(windows))]
pub fn primary_display_refresh_hz() -> u32 {
    60
}

#[cfg(windows)]
fn probe_windows_capabilities() -> (Vec<GpuAdapterInfo>, Vec<String>, u32, bool) {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let refresh_hz = primary_display_refresh_hz();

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
            type WhvGetCapabilityFn = unsafe extern "system" fn(
                capability_code: u32,
                capability_buffer: *mut std::ffi::c_void,
                capability_buffer_size_in_bytes: u32,
                written_size_in_bytes: *mut u32,
            ) -> i32;
            const WHV_CAPABILITY_CODE_HYPERVISOR_PRESENT: u32 = 0x0000_0000;
            let proc = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                module,
                c"WHvGetCapability".as_ptr().cast(),
            );
            let present = if let Some(func) = proc {
                let get_cap: WhvGetCapabilityFn = std::mem::transmute(func);
                let mut hypervisor_present: i32 = 0;
                let mut written: u32 = 0;
                let hr = get_cap(
                    WHV_CAPABILITY_CODE_HYPERVISOR_PRESENT,
                    (&mut hypervisor_present as *mut i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                    &mut written,
                );
                hr >= 0 && hypervisor_present != 0
            } else {
                false
            };
            FreeLibrary(module);
            present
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

    type CreateDxgiFactory1Fn = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;

    unsafe {
        let wide: Vec<u16> = "dxgi.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return Vec::new();
        }
        let _module_guard = ModuleGuard(module);

        let proc = GetProcAddress(module, c"CreateDXGIFactory1".as_ptr().cast());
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

/// Computes a bitmask of logical processors belonging to the highest-efficiency-class
/// cores when a CPU is hybrid (i.e. has cores with differing `EfficiencyClass`).
/// Returns `None` if `cores` is empty, has no non-zero masks, or all cores share the
/// same efficiency class.
pub fn compute_p_core_mask(cores: &[(u8, u64)]) -> Option<u64> {
    let mut min_eff = u8::MAX;
    let mut max_eff = u8::MIN;
    let mut max_mask = 0u64;

    for &(eff, mask) in cores {
        if mask == 0 {
            continue;
        }
        min_eff = min_eff.min(eff);
        if eff > max_eff {
            max_eff = eff;
            max_mask = mask;
        } else if eff == max_eff {
            max_mask |= mask;
        }
    }

    if min_eff >= max_eff || max_mask == 0 {
        None
    } else {
        Some(max_mask)
    }
}

/// Returns a Windows processor affinity bitmask selecting only Performance cores (P-cores)
/// on hybrid CPUs (e.g. Intel 12th/13th/14th+ Gen), or `None` on uniform CPUs or
/// non-Windows platforms.
#[cfg(windows)]
pub fn performance_cores_affinity_mask() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    let mut buffer_len: u32 = 0;
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            std::ptr::null_mut(),
            &mut buffer_len,
        );
    }
    if buffer_len == 0 {
        return None;
    }

    let mut buffer = vec![0u8; buffer_len as usize];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            &mut buffer_len,
        )
    };
    if ok == 0 {
        return None;
    }

    let mut cores = Vec::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
        <= buffer_len as usize
    {
        let info = unsafe {
            &*(buffer.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)
        };
        if info.Size == 0 || offset + info.Size as usize > buffer_len as usize {
            break;
        }
        if info.Relationship == RelationProcessorCore {
            let proc_rel = unsafe { &info.Anonymous.Processor };
            // Only consider processor group 0 (up to 64 logical CPUs) for SetProcessAffinityMask.
            if proc_rel.GroupCount > 0 && proc_rel.GroupMask[0].Group == 0 {
                cores.push((proc_rel.EfficiencyClass, proc_rel.GroupMask[0].Mask as u64));
            }
        }
        offset += info.Size as usize;
    }

    compute_p_core_mask(&cores)
}

/// Returns `None` on non-Windows platforms.
#[cfg(not(windows))]
pub fn performance_cores_affinity_mask() -> Option<u64> {
    None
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
        OpenProcess, SetPriorityClass, SetProcessAffinityMask, ABOVE_NORMAL_PRIORITY_CLASS,
        NORMAL_PRIORITY_CLASS, PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION,
    };

    if pid == 0 {
        bail!("cannot tune system idle process (pid 0)");
    }

    let handle =
        unsafe { OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, pid) };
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
            return Err(err).with_context(|| {
                format!("SetProcessAffinityMask({mask:#x}) failed for pid {pid}")
            });
        }
    }

    // Use ABOVE_NORMAL instead of HIGH_PRIORITY_CLASS so VM threads never starve
    // Windows audiodg.exe and cause crackling/static noise in headphones.
    let priority_class = if high_priority {
        ABOVE_NORMAL_PRIORITY_CLASS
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

/// RAII guard for a Windows Job Object used to enforce memory limits and lifetime cleanup.
#[cfg(windows)]
pub struct JobObjectGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for JobObjectGuard {}

#[cfg(windows)]
impl JobObjectGuard {
    /// Creates a new Windows Job Object configured with optional process memory limit
    /// and `KILL_ON_JOB_CLOSE` semantics.
    pub fn new_for_instance(memory_limit_mb: Option<u32>, kill_on_close: bool) -> Result<Self> {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        };

        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            let err = std::io::Error::last_os_error();
            return Err(err).context("CreateJobObjectW failed");
        }

        let guard = Self { handle };

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        if kill_on_close {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        if let Some(mb) = memory_limit_mb {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = (mb as usize).saturating_mul(1024 * 1024);
        }

        let ok = unsafe {
            SetInformationJobObject(
                guard.handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(err).context("SetInformationJobObject failed");
        }

        Ok(guard)
    }

    /// Assigns a running process by PID to this Job Object.
    pub fn assign_pid(&self, pid: u32) -> Result<()> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        if pid == 0 {
            bail!("cannot assign system idle process (pid 0) to job object");
        }

        let proc_handle = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if proc_handle.is_null() {
            let err = std::io::Error::last_os_error();
            return Err(err).with_context(|| format!("OpenProcess failed for pid {pid}"));
        }

        struct ProcHandleGuard(windows_sys::Win32::Foundation::HANDLE);
        impl Drop for ProcHandleGuard {
            fn drop(&mut self) {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
        let _proc_guard = ProcHandleGuard(proc_handle);

        let ok = unsafe { AssignProcessToJobObject(self.handle, proc_handle) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(err)
                .with_context(|| format!("AssignProcessToJobObject failed for pid {pid}"));
        }

        Ok(())
    }
}

#[cfg(windows)]
impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// RAII guard for a Job Object (non-Windows stub).
#[cfg(not(windows))]
pub struct JobObjectGuard;

#[cfg(not(windows))]
impl JobObjectGuard {
    /// Creates a new Job Object guard (non-Windows no-op).
    pub fn new_for_instance(_memory_limit_mb: Option<u32>, _kill_on_close: bool) -> Result<Self> {
        Ok(Self)
    }

    /// Assigns a running process by PID to this Job Object (non-Windows no-op).
    pub fn assign_pid(&self, _pid: u32) -> Result<()> {
        Ok(())
    }
}

/// Returns the PID owning the current foreground window on Windows, or `None` if unavailable.
#[cfg(windows)]
pub fn foreground_window_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != 0 {
        Some(pid)
    } else {
        None
    }
}

/// Returns the PID owning the current foreground window (non-Windows stub).
#[cfg(not(windows))]
pub fn foreground_window_pid() -> Option<u32> {
    None
}

/// RAII guard that requests 1ms Windows multimedia timer resolution (`timeBeginPeriod`)
/// for the lifetime of a running emulator instance, cutting scheduler/frame-pacing jitter
/// from 15.6 ms down to ~1 ms.
#[cfg(windows)]
pub struct TimerResolutionGuard {
    period_ms: u32,
}

#[cfg(windows)]
impl TimerResolutionGuard {
    /// Requests `period_ms` timer resolution (typically `1`).
    pub fn new(period_ms: u32) -> Result<Self> {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
        }
        let period_ms = period_ms.max(1);
        let res = unsafe { timeBeginPeriod(period_ms) };
        if res != 0 {
            bail!("timeBeginPeriod({period_ms}) returned error code {res}");
        }
        Ok(Self { period_ms })
    }
}

#[cfg(windows)]
impl Drop for TimerResolutionGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        extern "system" {
            fn timeEndPeriod(uPeriod: u32) -> u32;
        }
        unsafe {
            let _ = timeEndPeriod(self.period_ms);
        }
    }
}

/// Non-Windows no-op timer resolution guard.
#[cfg(not(windows))]
pub struct TimerResolutionGuard;

#[cfg(not(windows))]
impl TimerResolutionGuard {
    /// No-op on non-Windows hosts.
    pub fn new(_period_ms: u32) -> Result<Self> {
        Ok(Self)
    }
}

/// Toggles Windows 11 EcoQoS (`ProcessPowerThrottling` / `EXECUTION_SPEED`) on `pid`.
///
/// When `enable_eco_qos` is `true`, Windows schedules the process on efficiency cores
/// at lower power/clock without starving critical OS services like `audiodg.exe`.
#[cfg(windows)]
pub fn set_process_power_throttling(pid: u32, enable_eco_qos: bool) -> Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_SET_INFORMATION,
    };

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }
    const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

    if pid == 0 {
        bail!("cannot set power throttling on system idle process (pid 0)");
    }

    let handle = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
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

    let state = ProcessPowerThrottlingState {
        version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        state_mask: if enable_eco_qos {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    let ok = unsafe {
        SetProcessInformation(
            handle,
            ProcessPowerThrottling,
            (&state as *const ProcessPowerThrottlingState).cast(),
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        )
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        return Err(err)
            .with_context(|| format!("SetProcessInformation(EcoQoS) failed for pid {pid}"));
    }
    Ok(())
}

/// Toggles Windows 11 EcoQoS power throttling (non-Windows stub).
#[cfg(not(windows))]
pub fn set_process_power_throttling(_pid: u32, _enable_eco_qos: bool) -> Result<()> {
    Ok(())
}

/// Toggles background efficiency (EcoQoS + priority class) for a running Windows process.
#[cfg(windows)]
pub fn set_background_efficiency(pid: u32, enabled: bool) -> Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        PROCESS_SET_INFORMATION,
    };

    if pid == 0 {
        bail!("cannot set background efficiency on system idle process (pid 0)");
    }

    let handle = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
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

    let priority_class = if enabled {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let ok = unsafe { SetPriorityClass(handle, priority_class) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        return Err(err).with_context(|| format!("SetPriorityClass failed for pid {pid}"));
    }

    // Best-effort EcoQoS throttling (older Windows 10 builds may reject it).
    let _ = set_process_power_throttling(pid, enabled);

    Ok(())
}

/// Toggles background efficiency mode (non-Windows stub).
#[cfg(not(windows))]
pub fn set_background_efficiency(_pid: u32, _enabled: bool) -> Result<()> {
    Ok(())
}

/// Returns all descendant process IDs of `root_pid` (excluding `root_pid` itself).
///
/// Walks `parent()` links across all live host processes using `sysinfo::System`.
pub fn find_descendant_pids(root_pid: u32) -> Vec<u32> {
    find_descendant_processes(root_pid)
        .into_iter()
        .map(|(pid, _)| pid)
        .collect()
}

/// Returns `(pid, process_name)` for all descendants of `root_pid` (excluding `root_pid` itself).
pub fn find_descendant_processes(root_pid: u32) -> Vec<(u32, String)> {
    if root_pid == 0 {
        return Vec::new();
    }

    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let pid_parents: Vec<(u32, Option<u32>)> = sys
        .processes()
        .iter()
        .map(|(pid, proc_info)| (pid.as_u32(), proc_info.parent().map(|p| p.as_u32())))
        .collect();

    let descendants = collect_descendant_pids(root_pid, &pid_parents);
    descendants
        .into_iter()
        .map(|pid| {
            let name = sys
                .process(sysinfo::Pid::from_u32(pid))
                .map(|p| p.name().to_string_lossy().into_owned())
                .unwrap_or_default();
            (pid, name)
        })
        .collect()
}

fn collect_descendant_pids(root_pid: u32, pid_parents: &[(u32, Option<u32>)]) -> Vec<u32> {
    if root_pid == 0 {
        return Vec::new();
    }

    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, parent) in pid_parents {
        if let Some(parent_pid) = parent {
            if pid != 0 && pid != parent_pid {
                children_by_parent.entry(parent_pid).or_default().push(pid);
            }
        }
    }

    let mut descendants = Vec::new();
    let mut visited = HashSet::new();
    visited.insert(root_pid);
    let mut queue = VecDeque::new();
    queue.push_back(root_pid);

    while let Some(current) = queue.pop_front() {
        if let Some(children) = children_by_parent.get(&current) {
            for &child in children {
                if visited.insert(child) {
                    descendants.push(child);
                    queue.push_back(child);
                }
            }
        }
    }

    descendants
}

/// Extracts the 4th whitespace-delimited column (Interface Name) from a `netsh interface show interface` line.
fn extract_netsh_interface_name(line: &str) -> Option<&str> {
    let mut in_token = false;
    let mut token_count = 0usize;
    for (idx, ch) in line.char_indices() {
        if ch.is_whitespace() {
            in_token = false;
        } else if !in_token {
            in_token = true;
            token_count += 1;
            if token_count == 4 {
                let name = line[idx..].trim();
                return (!name.is_empty()).then_some(name);
            }
        }
    }
    None
}

/// Parses `netsh interface show interface` stdout into Windows TAP / Bridge adapter names,
/// filtering out regular physical NICs that cannot be used with `-wifi-tap` / `-netdev tap`.
pub fn parse_netsh_interfaces(output: &str) -> Vec<String> {
    let mut tap_or_bridge = Vec::new();

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("---") || trimmed.starts_with("Admin State") {
            continue;
        }

        let Some(name) = extract_netsh_interface_name(trimmed) else {
            continue;
        };
        if name.eq_ignore_ascii_case("Interface Name") {
            continue;
        }

        let lower = name.to_ascii_lowercase();
        if lower.contains("tap")
            || lower.contains("bridge")
            || lower.contains("openvpn")
            || lower.contains("wintun")
        {
            tap_or_bridge.push(name.to_string());
        }
    }

    // Prioritize real TAP-Windows adapters first, then Bridge, ahead of ovpn-dco / Wintun.
    tap_or_bridge.sort_by_key(|name| {
        let lower = name.to_ascii_lowercase();
        let rank = if lower.contains("data channel offload") || lower.contains("wintun") {
            3
        } else if lower.contains("tap") {
            0
        } else if lower.contains("bridge") {
            1
        } else {
            2
        };
        (rank, lower)
    });

    tap_or_bridge
}

/// Enumerates Windows network interface names via `netsh interface show interface`,
/// prioritizing TAP and Bridge adapters first. Returns an empty list on non-Windows
/// platforms or if `netsh` fails.
pub fn enumerate_tap_adapters() -> Vec<String> {
    #[cfg(windows)]
    {
        let Ok(output) = crate::process::no_window_command("netsh")
            .args(["interface", "show", "interface"])
            .output()
        else {
            return Vec::new();
        };

        if !output.status.success() {
            return Vec::new();
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_netsh_interfaces(&stdout)
    }

    #[cfg(not(windows))]
    {
        Vec::new()
    }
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

    #[test]
    fn estimate_admission_calculates_slots_and_swap_risk() {
        let hw_large = HostHardwareInfo {
            cpu_brand: "Test CPU".to_string(),
            physical_cores: 8,
            logical_cores: 16,
            total_ram_mb: 32768,
            available_ram_mb: 18432,
            gpu_names: Vec::new(),
            gpu_adapters: Vec::new(),
            primary_refresh_hz: 60,
            whpx_supported: true,
        };
        let est = estimate_admission(&hw_large, 4096);
        assert_eq!(est.host_reserve_mb, 6144);
        assert_eq!(est.instance_ram_mb, 4096);
        assert!(!est.will_swap);
        assert_eq!(est.estimated_slots, 4);

        let hw_small = HostHardwareInfo {
            total_ram_mb: 4096,
            available_ram_mb: 2048,
            ..hw_large
        };
        let est_small = estimate_admission(&hw_small, 2048);
        assert_eq!(est_small.host_reserve_mb, 2048);
        assert!(est_small.will_swap);
        assert_eq!(est_small.estimated_slots, 0);
    }

    #[test]
    fn job_object_guard_creation_and_drop_succeeds() {
        let guard = JobObjectGuard::new_for_instance(Some(2048), true)
            .expect("JobObjectGuard creation should succeed");
        drop(guard);

        let unlimited = JobObjectGuard::new_for_instance(None, false)
            .expect("unlimited JobObjectGuard creation should succeed");
        drop(unlimited);
    }

    #[test]
    fn set_background_efficiency_rejects_invalid_pids() {
        let err_zero = set_background_efficiency(0, true).unwrap_err();
        assert!(err_zero.to_string().contains("pid 0"));

        let err_invalid = set_background_efficiency(u32::MAX, true).unwrap_err();
        assert!(err_invalid.to_string().contains("OpenProcess failed"));
    }

    #[test]
    fn find_descendant_pids_walks_multi_level_tree_and_handles_cycles() {
        let links = vec![
            (10, Some(1)),
            (20, Some(10)),
            (21, Some(10)),
            (30, Some(20)),
            (40, Some(30)),
            // Cycle back to 20 and self-parenting should not loop or duplicate.
            (20, Some(40)),
            (99, Some(99)),
            (50, Some(2)),
        ];
        let mut descendants = collect_descendant_pids(10, &links);
        descendants.sort_unstable();
        assert_eq!(descendants, vec![20, 21, 30, 40]);

        assert!(collect_descendant_pids(0, &links).is_empty());
        assert!(collect_descendant_pids(999, &links).is_empty());
    }

    #[test]
    fn find_descendant_pids_on_zero_and_self_is_safe() {
        assert!(find_descendant_pids(0).is_empty());
        assert!(find_descendant_processes(0).is_empty());
        let self_pid = std::process::id();
        let descendants = find_descendant_pids(self_pid);
        assert!(!descendants.contains(&self_pid));
        assert!(primary_display_refresh_hz() >= 30);
    }

    #[test]
    fn compute_p_core_mask_distinguishes_hybrid_vs_uniform_topologies() {
        // Uniform CPU: all cores have efficiency class 0 -> returns None.
        let uniform = vec![(0, 0b0011), (0, 0b1100)];
        assert_eq!(compute_p_core_mask(&uniform), None);

        // Hybrid CPU: efficiency class 1 (P-cores) + efficiency class 0 (E-cores).
        let hybrid = vec![
            (1, 0b0000_0011),
            (1, 0b0000_1100),
            (0, 0b0001_0000),
            (0, 0b0010_0000),
        ];
        assert_eq!(compute_p_core_mask(&hybrid), Some(0b0000_1111));

        // Empty or zero-mask entries -> None.
        assert_eq!(compute_p_core_mask(&[]), None);
        assert_eq!(compute_p_core_mask(&[(1, 0)]), None);
    }

    #[test]
    fn parse_netsh_interfaces_prioritizes_tap_and_bridge_adapters() {
        let sample = "\r\n\
Admin State    State          Type             Interface Name\r\n\
-------------------------------------------------------------------------\r\n\
Enabled        Disconnected   Dedicated        Ethernet\r\n\
Enabled        Connected      Dedicated        Wi-Fi AX\r\n\
Enabled        Connected      Dedicated        TAP-Windows Adapter V9\r\n\
Disabled       Disconnected   Dedicated        Network Bridge\r\n";

        let parsed = parse_netsh_interfaces(sample);
        assert_eq!(parsed, vec!["TAP-Windows Adapter V9", "Network Bridge"]);
        assert!(parse_netsh_interfaces("").is_empty());
    }
}
