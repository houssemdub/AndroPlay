//! Core domain types and configuration for AndroPlay (pure data: no Win32, HTTP, or UI).

pub mod config;
pub mod error;
pub mod fleet;
pub mod theme;

pub use config::{
    apply_graphics_preset, delete_saved_accounts_file, format_duration_hms, format_last_used,
    AdvancedGraphicsConfig, AngleBackend, AppConfig, AstcMode, BackendKind, CpuAffinityMode,
    DeviceProfile, FpsCap, GlEsVersion, GpuBackend, GpuPowerMode, GraphicsPresetKind,
    InstanceConfig, NetworkMode, Orientation, SavedWindowBounds, TextureCompressionMode,
};
pub use error::{CoreError, Result};
pub use fleet::{
    FleetDefaults, FleetDisplay, FleetHeader, FleetInstanceDef, FleetProvision, FleetSpec,
};
pub use theme::{AppearanceMode, ThemeConfig};
