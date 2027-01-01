//! Application and instance configuration types with TOML persistence.

mod device;
mod graphics;
mod network;
mod presets;

pub use device::{CpuAffinityMode, DeviceProfile, FpsCap, Orientation, SavedWindowBounds};
pub use graphics::{
    AdvancedGraphicsConfig, AngleBackend, AstcMode, GlEsVersion, GpuBackend, GpuPowerMode,
    GraphicsPresetKind, TextureCompressionMode,
};
pub use network::NetworkMode;
pub use presets::apply_graphics_preset;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Result, ResultExt};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::theme::AppearanceMode;

/// Virtualization or bridge backend used to run an Android instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BackendKind {
    /// Official Android SDK emulator (`emulator.exe`).
    AndroidSdk,
    /// QEMU with Windows Hypervisor Platform (WHPX) acceleration.
    #[default]
    QemuWhpx,
    /// Windows Subsystem for Android over ADB.
    WsaAdb,
    /// Custom crosvm-based lightweight VM.
    CrosvmCustom,
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AndroidSdk => write!(f, "Android SDK"),
            Self::QemuWhpx => write!(f, "QEMU (WHPX)"),
            Self::WsaAdb => write!(f, "WSA (ADB)"),
            Self::CrosvmCustom => write!(f, "crosvm (Custom)"),
        }
    }
}

/// Complete configuration for a single Android emulator instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceConfig {
    /// Unique stable identifier for the instance.
    pub id: Uuid,
    /// Human-readable instance name.
    pub name: String,
    /// Virtualization/bridge backend.
    pub backend: BackendKind,
    /// Number of virtual CPU cores allocated to the guest.
    pub cpu_cores: u32,
    /// Host CPU affinity policy.
    pub cpu_affinity: CpuAffinityMode,
    /// Whether to elevate the emulator process priority on the host.
    pub high_priority: bool,
    /// Guest RAM allocation in megabytes.
    pub ram_mb: u32,
    /// Guest userdata disk size in gigabytes.
    pub disk_gb: u32,
    /// Display width in pixels.
    pub width: u32,
    /// Display height in pixels.
    pub height: u32,
    /// Display pixel density (DPI).
    pub dpi: u32,
    /// Initial screen orientation.
    pub orientation: Orientation,
    /// Maximum frame rate for rendering.
    pub fps_cap: FpsCap,
    /// Enable vertical sync.
    pub vsync: bool,
    /// Host/guest GPU acceleration backend.
    pub gpu: GpuBackend,
    /// Network connectivity mode (NAT default or bridged TAP adapter).
    #[serde(default)]
    pub network_mode: NetworkMode,
    /// Automatically optimize guest networking via ADB after boot (disables cellular data & Private DNS).
    #[serde(default = "default_true")]
    pub auto_optimize_network: bool,
    /// Cold-boot the instance instead of loading a quick-boot snapshot.
    #[serde(default)]
    pub cold_boot: bool,
    /// Advanced graphics, rendering, presentation, and spoofing options.
    #[serde(default)]
    pub graphics: AdvancedGraphicsConfig,
    /// Enable ARM-to-x86 binary translation (e.g., Houdini/ndk_translation).
    pub arm_translation: bool,
    /// Enable root access inside the guest.
    pub root_enabled: bool,
    /// Include Google Play Store / GMS services.
    pub play_store: bool,
    /// Spoofed device identity profile.
    pub device_profile: DeviceProfile,
    /// Optional path to an existing AVD directory or disk image.
    pub avd_or_image_path: Option<String>,
    /// Optional kernel image path (`bzImage` / `kernel-ranchu`) for `CrosvmCustom` or direct-boot `QemuWhpx`.
    #[serde(default)]
    pub kernel_path: Option<String>,
    /// Optional initial ramdisk (`initrd.img` / `ramdisk.img`) for `CrosvmCustom` or direct-boot `QemuWhpx`.
    #[serde(default)]
    pub initrd_path: Option<String>,
    /// Optional live/installer ISO path (e.g. BlissOS / Android-x86) attached as `-cdrom` on `QemuWhpx`.
    #[serde(default)]
    pub boot_iso_path: Option<String>,
    /// Optional Google account ID associated with this instance.
    #[serde(default)]
    pub account_id: Option<Uuid>,
    /// Optional saved viewport window bounds and presentation flags.
    #[serde(default)]
    pub window_bounds: Option<SavedWindowBounds>,
    /// UTC timestamp when the instance was created.
    pub created_at: DateTime<Utc>,
    /// UTC timestamp when the instance was last launched.
    #[serde(default)]
    pub last_used_at: Option<DateTime<Utc>>,
    /// Cumulative runtime of this instance in seconds.
    #[serde(default)]
    pub total_runtime_secs: u64,
    /// Free-form user notes.
    pub notes: String,
}

/// Formats a duration in seconds as `HH:MM:SS` (e.g., `00:12:45` or `01:24:05`).
pub fn format_duration_hms(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Formats an optional UTC timestamp in local time (e.g., `Today at 11:18 AM`,
/// `Yesterday at 4:05 PM`, `Dec 26, 11:18`, or `Never`).
pub fn format_last_used(dt: Option<DateTime<Utc>>) -> String {
    let Some(utc) = dt else {
        return "Never".to_string();
    };
    let local = utc.with_timezone(&Local);
    let date = local.date_naive();
    let today = Local::now().date_naive();
    if date == today {
        local.format("Today at %-I:%M %p").to_string()
    } else if today.pred_opt() == Some(date) {
        local.format("Yesterday at %-I:%M %p").to_string()
    } else {
        local.format("%b %d, %H:%M").to_string()
    }
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

/// Top-level application configuration persisted as TOML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    /// Name of the active UI theme preset or custom theme.
    pub active_theme_name: String,
    /// Preferred UI appearance mode (`System`, `Light`, or `Dark`).
    #[serde(default)]
    pub appearance_mode: AppearanceMode,
    /// Global UI scale factor (clamped to `0.80..=1.50`).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// Whether to persist and restore per-instance viewport window bounds.
    #[serde(default = "default_true")]
    pub remember_window_bounds: bool,
    /// Root directory for AndroPlay data.
    pub data_dir: PathBuf,
    /// Directory where instance disk images and AVDs are stored.
    pub instances_dir: PathBuf,
    /// Directory where exported profiles and keymaps are stored.
    pub profiles_dir: PathBuf,
    /// Automatically apply high-priority / affinity tuning when launching instances.
    pub auto_boost_priority: bool,
    /// Minimize to the system tray instead of exiting when the window closes.
    pub close_to_tray: bool,
    /// Automatically check GitHub Releases for application updates on startup.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    /// Release version string skipped by the user for update prompts.
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    /// Configured Android instances.
    #[serde(default)]
    pub instances: Vec<InstanceConfig>,
}

impl AppConfig {
    /// Returns [`Self::ui_scale`] clamped to the supported `0.80..=1.50` range
    /// (falling back to `1.0` if non-finite).
    pub fn clamped_ui_scale(&self) -> f32 {
        if !self.ui_scale.is_finite() {
            return 1.0;
        }
        self.ui_scale.clamp(0.80, 1.50)
    }

    /// Returns the default AndroPlay data directory (`%LOCALAPPDATA%\AndroPlay`).
    pub fn default_data_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("AndroPlay")
    }

    /// Returns the default path for `config.toml`.
    pub fn default_config_path() -> PathBuf {
        Self::default_data_dir().join("config.toml")
    }

    /// Loads `AppConfig` from `path`, or returns `AppConfig::default()` if the file
    /// does not exist yet.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config from {}", path.display()))?;
        let parsed: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML config at {}", path.display()))?;
        Ok(parsed)
    }

    /// Serializes `AppConfig` to TOML and atomically writes it to `path`, creating parent
    /// directories as needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create config directory {}", parent.display())
            })?;
        }
        let encoded = toml::to_string_pretty(self).context("failed to serialize AppConfig")?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml");
        let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
        fs::write(&tmp_path, encoded)
            .with_context(|| format!("failed to write temp config to {}", tmp_path.display()))?;
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err)
                .with_context(|| format!("failed to replace config at {}", path.display()))?;
        }
        Ok(())
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let data_dir = Self::default_data_dir();
        Self {
            active_theme_name: "Graphite".to_string(),
            appearance_mode: AppearanceMode::default(),
            ui_scale: default_ui_scale(),
            remember_window_bounds: true,
            instances_dir: data_dir.join("instances"),
            profiles_dir: data_dir.join("profiles"),
            data_dir,
            auto_boost_priority: true,
            close_to_tray: false,
            auto_check_updates: true,
            skipped_update_version: None,
            instances: Vec::new(),
        }
    }
}

/// Deletes the saved `accounts.toml` file under `%LOCALAPPDATA%\AndroPlay\accounts.toml`
/// if it exists, returning `Ok(true)` if removed or `Ok(false)` if not present.
pub fn delete_saved_accounts_file() -> Result<bool> {
    delete_saved_accounts_file_at(&AppConfig::default_data_dir().join("accounts.toml"))
}

fn delete_saved_accounts_file_at(path: &Path) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(path)
        .with_context(|| format!("failed to delete saved accounts file {}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaming_portrait_preset_values() {
        let inst = InstanceConfig::create_preset_gaming_portrait("Arena");
        assert_eq!(inst.name, "Arena");
        assert_eq!(inst.width, 1080);
        assert_eq!(inst.height, 1920);
        assert_eq!(inst.dpi, 420);
        assert_eq!(inst.cpu_cores, 6);
        assert_eq!(inst.ram_mb, 8192);
        assert_eq!(inst.gpu, GpuBackend::VulkanHost);
        assert_eq!(inst.fps_cap, FpsCap::Fps165);
        assert_eq!(inst.fps_cap.as_u32(), Some(165));
        assert_eq!(inst.orientation, Orientation::Portrait);
        assert_eq!(inst.device_profile.manufacturer, "ASUS");
        assert_eq!(inst.device_profile.android_id.len(), 16);
        assert_eq!(inst.graphics.gpu_cache_size_mb, 1024);
        assert_eq!(inst.network_mode, NetworkMode::NatDefault);
        assert!(inst.auto_optimize_network);
        assert!(!inst.cold_boot);
    }

    #[test]
    fn network_mode_defaults_and_toml_roundtrip() {
        assert_eq!(NetworkMode::default(), NetworkMode::NatDefault);

        let mut inst = InstanceConfig::create_preset_gaming_portrait("TapTest");
        inst.network_mode = NetworkMode::BridgedTap {
            interface_name: "TAP-Windows Adapter V9".to_string(),
            mac_address: Some("02:00:00:11:22:33".to_string()),
        };
        inst.auto_optimize_network = false;
        inst.cold_boot = true;

        let serialized = toml::to_string_pretty(&inst).unwrap();
        let deserialized: InstanceConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.network_mode, inst.network_mode);
        assert!(!deserialized.auto_optimize_network);
        assert!(deserialized.cold_boot);
    }

    #[test]
    fn clone_instance_generates_fresh_identity() {
        let original = InstanceConfig::create_preset_gaming_portrait("Main");
        let cloned = original.clone_instance("Alt");
        assert_ne!(original.id, cloned.id);
        assert_eq!(cloned.name, "Alt");
        assert_ne!(
            original.device_profile.android_id,
            cloned.device_profile.android_id
        );
        assert_eq!(original.ram_mb, cloned.ram_mb);
        assert_eq!(original.gpu, cloned.gpu);
    }

    #[test]
    fn device_profile_presets_and_custom() {
        let presets = DeviceProfile::presets();
        assert_eq!(presets.len(), 4);
        assert_eq!(presets[0].0, "Pixel 8 Pro");
        assert_eq!(presets[1].0, "ROG Phone 8");
        assert_eq!(presets[2].0, "Galaxy S24 Ultra");
        assert_eq!(presets[3].0, "Custom");

        let custom = DeviceProfile::custom("Acme", "X1", "acme", "x1", "Vulkan");
        assert_eq!(custom.manufacturer, "Acme");
        assert_eq!(custom.android_id.len(), 16);
    }

    #[test]
    fn app_config_toml_roundtrip() {
        let temp_dir = std::env::temp_dir().join(format!("androplay_test_{}", Uuid::new_v4()));
        let config_path = temp_dir.join("config.toml");

        // Missing file returns default without error.
        let loaded_missing = AppConfig::load_or_default(&config_path).unwrap();
        assert_eq!(loaded_missing.active_theme_name, "Graphite");
        assert!(loaded_missing.instances.is_empty());

        let mut cfg = AppConfig {
            appearance_mode: AppearanceMode::Light,
            close_to_tray: true,
            ..Default::default()
        };
        cfg.instances
            .push(InstanceConfig::create_preset_gaming_portrait("Gaming 1"));
        cfg.save(&config_path).unwrap();

        let reloaded = AppConfig::load_or_default(&config_path).unwrap();
        assert_eq!(cfg, reloaded);

        // Legacy TOML without appearance_mode defaults to AppearanceMode::System.
        let legacy_toml = r#"
active_theme_name = "Graphite"
data_dir = "C:\\AndroPlay"
instances_dir = "C:\\AndroPlay\\instances"
profiles_dir = "C:\\AndroPlay\\profiles"
auto_boost_priority = true
close_to_tray = false
"#;
        let legacy_cfg: AppConfig = toml::from_str(legacy_toml).unwrap();
        assert_eq!(legacy_cfg.appearance_mode, AppearanceMode::System);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn format_duration_hms_formats_correctly() {
        assert_eq!(format_duration_hms(0), "00:00:00");
        assert_eq!(format_duration_hms(59), "00:00:59");
        assert_eq!(format_duration_hms(765), "00:12:45");
        assert_eq!(format_duration_hms(5045), "01:24:05");
        assert_eq!(format_duration_hms(360_000), "100:00:00");
    }

    #[test]
    fn format_last_used_formats_relative_and_never() {
        assert_eq!(format_last_used(None), "Never");

        let now = Utc::now();
        let today_str = format_last_used(Some(now));
        assert!(today_str.starts_with("Today at "), "got: {today_str}");

        let yesterday = now - chrono::Duration::days(1);
        let yesterday_str = format_last_used(Some(yesterday));
        assert!(
            yesterday_str.starts_with("Yesterday at "),
            "got: {yesterday_str}"
        );

        let older = now - chrono::Duration::days(10);
        let older_str = format_last_used(Some(older));
        assert!(!older_str.starts_with("Today"), "got: {older_str}");
        assert!(!older_str.starts_with("Yesterday"), "got: {older_str}");
        assert!(older_str.contains(','), "got: {older_str}");
    }

    #[test]
    fn clone_resets_usage_fields_and_default_initializes_them() {
        let mut original = InstanceConfig::default();
        assert_eq!(original.last_used_at, None);
        assert_eq!(original.total_runtime_secs, 0);

        original.last_used_at = Some(Utc::now());
        original.total_runtime_secs = 420;

        let cloned = original.clone_instance("Cloned");
        assert_eq!(cloned.last_used_at, None);
        assert_eq!(cloned.total_runtime_secs, 0);
    }

    #[test]
    fn advanced_graphics_config_defaults_and_toml_roundtrip() {
        let defaults = AdvancedGraphicsConfig::default();
        assert_eq!(defaults.gpu_adapter_index, None);
        assert_eq!(defaults.gpu_power_mode, GpuPowerMode::HighPerformance);
        assert_eq!(defaults.angle_backend, AngleBackend::Auto);
        assert!(defaults.vulkan_enabled);
        assert_eq!(defaults.gl_es_version, GlEsVersion::Auto);
        assert!((defaults.render_scale - 1.0).abs() < f32::EPSILON);
        assert_eq!(defaults.msaa_samples, 0);
        assert_eq!(defaults.anisotropic_filtering, 4);
        assert_eq!(defaults.astc_decoding, AstcMode::GpuHardware);
        assert_eq!(defaults.texture_compression, TextureCompressionMode::Auto);
        assert!(!defaults.triple_buffering);
        assert!(defaults.low_latency_present);
        assert!(defaults.shader_cache);
        assert_eq!(defaults.gpu_cache_size_mb, 512);
        assert!(defaults.hw_video_decode);

        let custom = AdvancedGraphicsConfig {
            gpu_adapter_index: Some(1),
            gpu_power_mode: GpuPowerMode::Balanced,
            angle_backend: AngleBackend::Vulkan,
            vulkan_enabled: false,
            gl_es_version: GlEsVersion::Es31,
            render_scale: 1.25,
            msaa_samples: 4,
            anisotropic_filtering: 8,
            astc_decoding: AstcMode::Cpu,
            texture_compression: TextureCompressionMode::Bptc,
            triple_buffering: true,
            low_latency_present: false,
            shader_cache: false,
            gpu_cache_size_mb: 1024,
            hw_video_decode: false,
        };

        let toml_str = toml::to_string_pretty(&custom).unwrap();
        let decoded: AdvancedGraphicsConfig = toml::from_str(&toml_str).unwrap();
        assert_eq!(custom, decoded);
    }

    #[test]
    fn legacy_advanced_graphics_toml_with_removed_fields_deserializes_cleanly() {
        let legacy_toml = r#"
gpu_adapter_index = 0
vsync = true
spoof_gpu_renderer = "Adreno (TM) 750"
spoof_gpu_vendor = "Qualcomm"
msaa_samples = 2
"#;
        let decoded: AdvancedGraphicsConfig = toml::from_str(legacy_toml).unwrap();
        assert_eq!(decoded.gpu_adapter_index, Some(0));
        assert_eq!(decoded.msaa_samples, 2);
        assert!(decoded.vulkan_enabled);
    }

    #[test]
    fn delete_saved_accounts_file_at_removes_existing_and_ignores_missing() {
        let temp_dir = std::env::temp_dir().join(format!("androplay_del_acc_{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();
        let path = temp_dir.join("accounts.toml");

        assert!(!delete_saved_accounts_file_at(&path).unwrap());

        fs::write(&path, b"accounts = []\n").unwrap();
        assert!(path.exists());
        assert!(delete_saved_accounts_file_at(&path).unwrap());
        assert!(!path.exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn legacy_instance_config_without_graphics_deserializes_with_defaults() {
        let inst = InstanceConfig::create_preset_gaming_portrait("Legacy");
        let mut value = toml::Value::try_from(&inst).unwrap();
        let table = value.as_table_mut().unwrap();
        assert!(table.remove("graphics").is_some());
        let legacy_toml = toml::to_string_pretty(&value).unwrap();

        let parsed: InstanceConfig = toml::from_str(&legacy_toml).unwrap();
        assert_eq!(parsed.name, "Legacy");
        assert_eq!(parsed.graphics, AdvancedGraphicsConfig::default());
    }

    #[test]
    fn apply_graphics_preset_configures_instance_coherently() {
        let mut inst = InstanceConfig::create_preset_gaming_portrait("PresetTest");
        inst.graphics.gpu_adapter_index = Some(2);

        apply_graphics_preset(&mut inst, GraphicsPresetKind::EsportsLowLatency);
        assert_eq!(inst.gpu, GpuBackend::VulkanHost);
        assert_eq!(inst.fps_cap, FpsCap::Fps240);
        assert!(!inst.vsync);
        assert!(inst.graphics.low_latency_present);
        assert_eq!(inst.graphics.msaa_samples, 0);
        assert_eq!(inst.graphics.gpu_adapter_index, Some(2));

        apply_graphics_preset(&mut inst, GraphicsPresetKind::MaxFidelity);
        assert_eq!(inst.gpu, GpuBackend::VulkanHost);
        assert_eq!(inst.fps_cap, FpsCap::Fps120);
        assert!(!inst.vsync);
        assert!((inst.graphics.render_scale - 1.5).abs() < f32::EPSILON);
        assert_eq!(inst.graphics.msaa_samples, 4);
        assert_eq!(inst.graphics.anisotropic_filtering, 16);
        assert_eq!(inst.graphics.gpu_cache_size_mb, 1024);

        apply_graphics_preset(&mut inst, GraphicsPresetKind::Balanced120Fps);
        assert_eq!(inst.gpu, GpuBackend::Auto);
        assert_eq!(inst.fps_cap, FpsCap::Fps120);
        assert!(!inst.vsync);
        assert_eq!(inst.graphics.gpu_power_mode, GpuPowerMode::Balanced);
        assert!((inst.graphics.render_scale - 1.0).abs() < f32::EPSILON);

        apply_graphics_preset(&mut inst, GraphicsPresetKind::MultiInstanceLite);
        assert_eq!(inst.gpu, GpuBackend::AngleD3d11);
        assert_eq!(inst.fps_cap, FpsCap::Fps30);
        assert!(inst.vsync);
        assert!(!inst.graphics.vulkan_enabled);
        assert!((inst.graphics.render_scale - 0.75).abs() < f32::EPSILON);
        assert_eq!(inst.graphics.gpu_power_mode, GpuPowerMode::PowerSaver);
        assert_eq!(inst.graphics.gpu_adapter_index, Some(2));
    }

    #[test]
    fn saved_window_bounds_defaults_and_toml_roundtrip() {
        let defaults = SavedWindowBounds::default();
        assert_eq!(defaults.x, None);
        assert_eq!(defaults.y, None);
        assert_eq!(defaults.width, 540);
        assert_eq!(defaults.height, 960);
        assert!(!defaults.maximized);
        assert!(!defaults.always_on_top);
        assert!(!defaults.borderless);
        assert!(defaults.aspect_locked);
        assert_eq!(defaults.scale_percent, 100);

        let custom = SavedWindowBounds {
            x: Some(120),
            y: Some(-40),
            width: 720,
            height: 1280,
            maximized: true,
            always_on_top: true,
            borderless: true,
            aspect_locked: false,
            scale_percent: 125,
            full_height: true,
        };
        let encoded = toml::to_string_pretty(&custom).unwrap();
        let decoded: SavedWindowBounds = toml::from_str(&encoded).unwrap();
        assert_eq!(custom, decoded);

        let partial_toml = r#"
width = 800
"#;
        let partial: SavedWindowBounds = toml::from_str(partial_toml).unwrap();
        assert_eq!(partial.width, 800);
        assert_eq!(partial.height, 960);
        assert!(partial.aspect_locked);
        assert_eq!(partial.scale_percent, 100);
        assert!(!partial.full_height);
    }

    #[test]
    fn clone_instance_resets_window_position_but_preserves_bounds_prefs() {
        let mut original = InstanceConfig::create_preset_gaming_portrait("Main");
        original.window_bounds = Some(SavedWindowBounds {
            x: Some(300),
            y: Some(200),
            width: 600,
            height: 1000,
            maximized: false,
            always_on_top: true,
            borderless: false,
            aspect_locked: false,
            scale_percent: 150,
            full_height: true,
        });

        let cloned = original.clone_instance("Clone");
        let cloned_bounds = cloned.window_bounds.expect("window_bounds preserved");
        assert_eq!(cloned_bounds.x, None);
        assert_eq!(cloned_bounds.y, None);
        assert_eq!(cloned_bounds.width, 600);
        assert_eq!(cloned_bounds.height, 1000);
        assert!(cloned_bounds.always_on_top);
        assert!(!cloned_bounds.aspect_locked);
        assert_eq!(cloned_bounds.scale_percent, 150);
    }

    #[test]
    fn app_config_ui_scale_clamping_and_legacy_toml() {
        let mut cfg = AppConfig::default();
        assert!((cfg.ui_scale - 1.0).abs() < f32::EPSILON);
        assert!((cfg.clamped_ui_scale() - 1.0).abs() < f32::EPSILON);
        assert!(cfg.remember_window_bounds);

        cfg.ui_scale = 0.5;
        assert!((cfg.clamped_ui_scale() - 0.80).abs() < f32::EPSILON);

        cfg.ui_scale = 2.0;
        assert!((cfg.clamped_ui_scale() - 1.50).abs() < f32::EPSILON);

        cfg.ui_scale = 1.25;
        assert!((cfg.clamped_ui_scale() - 1.25).abs() < f32::EPSILON);

        cfg.ui_scale = f32::NAN;
        assert!((cfg.clamped_ui_scale() - 1.0).abs() < f32::EPSILON);

        let legacy_toml = r#"
active_theme_name = "Graphite"
data_dir = "C:\\AndroPlay"
instances_dir = "C:\\AndroPlay\\instances"
profiles_dir = "C:\\AndroPlay\\profiles"
auto_boost_priority = true
close_to_tray = false
"#;
        let parsed: AppConfig = toml::from_str(legacy_toml).unwrap();
        assert!((parsed.ui_scale - 1.0).abs() < f32::EPSILON);
        assert!(parsed.remember_window_bounds);
    }

    #[test]
    fn app_config_legacy_toml_defaults_update_fields() {
        let legacy_toml = r#"
active_theme_name = "Graphite"
data_dir = "C:\\AndroPlay"
instances_dir = "C:\\AndroPlay\\instances"
profiles_dir = "C:\\AndroPlay\\profiles"
auto_boost_priority = true
close_to_tray = false
"#;
        let parsed: AppConfig = toml::from_str(legacy_toml).unwrap();
        assert!(parsed.auto_check_updates);
        assert_eq!(parsed.skipped_update_version, None);

        let defaults = AppConfig::default();
        assert!(defaults.auto_check_updates);
        assert_eq!(defaults.skipped_update_version, None);
    }
}
