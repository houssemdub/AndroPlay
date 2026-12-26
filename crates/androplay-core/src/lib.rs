//! Core configuration, theming, and host hardware utilities for AndroPlay.

pub mod accounts;
pub mod config;
pub mod hardware;
pub mod theme;

pub use accounts::{AccountStore, GoogleAccount};
pub use config::{
    format_duration_hms, format_last_used, AppConfig, BackendKind, CpuAffinityMode, DeviceProfile,
    FpsCap, GpuBackend, InstanceConfig, Orientation,
};
pub use hardware::{apply_process_tuning, probe_host_hardware, HostHardwareInfo};
pub use theme::ThemeConfig;
