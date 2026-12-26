//! Core configuration, theming, and host hardware utilities for AndroPlay.

pub mod accounts;
pub mod config;
pub mod hardware;
pub mod theme;

pub use accounts::{AccountStore, GoogleAccount};
pub use config::{
    apply_graphics_preset, format_duration_hms, format_last_used, AdvancedGraphicsConfig,
    AngleBackend, AppConfig, AstcMode, BackendKind, CpuAffinityMode, DeviceProfile, FpsCap,
    GlEsVersion, GpuBackend, GpuPowerMode, GraphicsPresetKind, InstanceConfig, Orientation,
    TextureCompressionMode,
};
pub use hardware::{apply_process_tuning, probe_host_hardware, GpuAdapterInfo, HostHardwareInfo};
pub use theme::ThemeConfig;
