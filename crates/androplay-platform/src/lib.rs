//! Centralized platform layer: every `unsafe` Win32 FFI call in AndroPlay lives in this crate.

pub mod error;
pub mod gpu_tuning;
pub mod hardware;
pub mod input;
pub mod network;
pub mod process;
pub mod shell;
pub mod theme;
pub mod window_embed;

pub use error::{PlatformError, Result};

pub use gpu_tuning::{format_gpu_preference_value, set_windows_gpu_preference};
pub use hardware::{
    apply_process_tuning, compute_p_core_mask, enumerate_tap_adapters, estimate_admission,
    find_descendant_pids, find_descendant_processes, foreground_window_pid,
    parse_netsh_interfaces, performance_cores_affinity_mask, primary_display_refresh_hz,
    probe_host_hardware, set_background_efficiency, set_process_power_throttling,
    AdmissionEstimate, GpuAdapterInfo, HostHardwareInfo, JobObjectGuard, TimerResolutionGuard,
};
pub use input::{
    clipboard_sequence_number, is_vk_down, key_name_to_vk, read_clipboard_text,
    run_paste_hotkey_hook, send_vk, xinput_get_state, XInputRaw,
};
pub use network::{
    create_tap_adapter, find_tapctl_path, validate_adapter_name, DEFAULT_TAP_ADAPTER_NAME,
};
pub use process::{apply_no_window, no_window_command, CREATE_NO_WINDOW};
pub use shell::{open_url, validate_web_url};
pub use theme::detect_windows_dark_mode;
pub use window_embed::{
    arrange_windows_grid, compute_aspect_fitted_size, compute_centered_rect,
    compute_full_height_rect, compute_grid_rects, compute_scaled_window_size, compute_snap_rect,
    enumerate_monitors, find_main_window_by_pid, get_window_bounds, move_window_async,
    resize_window_to_size, set_window_always_on_top, set_window_fullscreen, set_window_rect,
    set_window_rect_async, snap_window_to_region, toggle_borderless_window, MonitorInfo,
    SnapRegion, WindowRect,
};
