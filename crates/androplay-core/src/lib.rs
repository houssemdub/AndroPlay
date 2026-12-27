//! Core configuration, theming, and host hardware utilities for AndroPlay.

pub mod accounts;
pub mod config;
pub mod fleet;
pub mod hardware;
pub mod theme;

pub use accounts::{AccountStore, GoogleAccount};
pub use config::{
    apply_graphics_preset, delete_saved_accounts_file, format_duration_hms, format_last_used,
    AdvancedGraphicsConfig, AngleBackend, AppConfig, AstcMode, BackendKind, CpuAffinityMode,
    DeviceProfile, FpsCap, GlEsVersion, GpuBackend, GpuPowerMode, GraphicsPresetKind,
    InstanceConfig, Orientation, SavedWindowBounds, TextureCompressionMode,
};
pub use fleet::{
    FleetDefaults, FleetDisplay, FleetHeader, FleetInstanceDef, FleetProvision, FleetSpec,
};
pub use hardware::{
    apply_process_tuning, estimate_admission, find_descendant_pids, probe_host_hardware,
    set_background_efficiency, AdmissionEstimate, GpuAdapterInfo, HostHardwareInfo,
    JobObjectGuard,
};
pub use theme::{detect_windows_dark_mode, AppearanceMode, ThemeConfig};
