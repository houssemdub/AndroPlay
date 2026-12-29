//! Core configuration, theming, and host hardware utilities for AndroPlay.

pub mod accounts;
pub mod config;
pub mod fleet;
pub mod hardware;
pub mod theme;
pub mod updater;

pub use accounts::{AccountStore, GoogleAccount};
pub use config::{
    apply_graphics_preset, delete_saved_accounts_file, format_duration_hms, format_last_used,
    AdvancedGraphicsConfig, AngleBackend, AppConfig, AstcMode, BackendKind, CpuAffinityMode,
    DeviceProfile, FpsCap, GlEsVersion, GpuBackend, GpuPowerMode, GraphicsPresetKind,
    InstanceConfig, NetworkMode, Orientation, SavedWindowBounds, TextureCompressionMode,
};
pub use fleet::{
    FleetDefaults, FleetDisplay, FleetHeader, FleetInstanceDef, FleetProvision, FleetSpec,
};
pub use hardware::{
    apply_process_tuning, compute_p_core_mask, enumerate_tap_adapters, estimate_admission,
    find_descendant_pids, parse_netsh_interfaces, performance_cores_affinity_mask,
    probe_host_hardware, set_background_efficiency, AdmissionEstimate, GpuAdapterInfo,
    HostHardwareInfo, JobObjectGuard,
};
pub use theme::{detect_windows_dark_mode, AppearanceMode, ThemeConfig};
pub use updater::{
    check_latest_release, check_latest_release_for, download_and_verify_update, is_newer_version,
    launch_msi_installer, parse_github_release_json, parse_semver_triplet, parse_sha256sums,
    updates_staging_dir, verify_file_sha256, ReleaseAsset, ReleaseInfo, UpdateCheckResult,
    UpdateDownloadProgress, APP_VERSION, GITHUB_LATEST_RELEASE_URL, GITHUB_REPO,
};
