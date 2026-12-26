//! Core configuration types, device profiles, and TOML persistence for AndroPlay.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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

/// Graphics rendering backend for guest GPU acceleration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GpuBackend {
    /// Host Vulkan passthrough / Molten-style translation.
    VulkanHost,
    /// ANGLE translating OpenGL ES to Direct3D 11.
    AngleD3d11,
    /// Native host OpenGL driver.
    OpenGlHost,
    /// VirtIO-GPU paravirtualized device.
    VirtioGpu,
    /// Automatically select the best backend for the host and guest.
    #[default]
    Auto,
}

impl fmt::Display for GpuBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VulkanHost => write!(f, "Vulkan (Host)"),
            Self::AngleD3d11 => write!(f, "ANGLE (D3D11)"),
            Self::OpenGlHost => write!(f, "OpenGL (Host)"),
            Self::VirtioGpu => write!(f, "VirtIO-GPU"),
            Self::Auto => write!(f, "Auto"),
        }
    }
}

/// Screen orientation for an Android instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Orientation {
    /// Vertical portrait mode (width < height).
    #[default]
    Portrait,
    /// Horizontal landscape mode (width > height).
    Landscape,
}

/// Frame-rate cap applied to the instance display pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FpsCap {
    /// Capped at 30 FPS.
    Fps30,
    /// Capped at 60 FPS.
    #[default]
    Fps60,
    /// Capped at 120 FPS.
    Fps120,
    /// Capped at 165 FPS.
    Fps165,
    /// Capped at 240 FPS.
    Fps240,
    /// No frame-rate cap.
    Unlimited,
}

impl FpsCap {
    /// Returns the numeric FPS limit, or `None` when [`FpsCap::Unlimited`].
    pub const fn as_u32(self) -> Option<u32> {
        match self {
            Self::Fps30 => Some(30),
            Self::Fps60 => Some(60),
            Self::Fps120 => Some(120),
            Self::Fps165 => Some(165),
            Self::Fps240 => Some(240),
            Self::Unlimited => None,
        }
    }
}

/// CPU core affinity strategy for the emulator process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CpuAffinityMode {
    /// Let the OS scheduler manage thread placement.
    #[default]
    Auto,
    /// Pin emulator threads to performance cores when available.
    PerformanceCoresOnly,
    /// Pin emulator threads to an explicit bitmask of logical processors.
    CustomMask(u64),
}

/// Spoofed Android device identity properties exposed to the guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProfile {
    /// Hardware manufacturer (e.g., `"ASUS"`, `"Google"`, `"Samsung"`).
    pub manufacturer: String,
    /// Device model name (e.g., `"ASUS_AI2401_A"`).
    pub model: String,
    /// Brand identifier (e.g., `"asus"`).
    pub brand: String,
    /// Codename / device identifier (e.g., `"husky"`).
    pub device: String,
    /// Reported OpenGL/Vulkan GPU renderer string.
    pub gpu_renderer: String,
    /// 16-character hexadecimal Android ID.
    pub android_id: String,
}

impl DeviceProfile {
    /// Generates a random 16-character lowercase hexadecimal Android ID.
    pub fn generate_android_id() -> String {
        let raw = Uuid::new_v4().as_u128();
        format!("{:016x}", (raw & 0xFFFF_FFFF_FFFF_FFFF) as u64)
    }

    /// Google Pixel 8 Pro device profile preset.
    pub fn pixel_8_pro() -> Self {
        Self {
            manufacturer: "Google".to_string(),
            model: "Pixel 8 Pro".to_string(),
            brand: "google".to_string(),
            device: "husky".to_string(),
            gpu_renderer: "Mali-G715".to_string(),
            android_id: Self::generate_android_id(),
        }
    }

    /// ASUS ROG Phone 8 gaming device profile preset.
    pub fn rog_phone_8() -> Self {
        Self {
            manufacturer: "ASUS".to_string(),
            model: "ASUS_AI2401_A".to_string(),
            brand: "asus".to_string(),
            device: "AI2401".to_string(),
            gpu_renderer: "Adreno (TM) 750".to_string(),
            android_id: Self::generate_android_id(),
        }
    }

    /// Samsung Galaxy S24 Ultra device profile preset.
    pub fn galaxy_s24_ultra() -> Self {
        Self {
            manufacturer: "Samsung".to_string(),
            model: "SM-S928B".to_string(),
            brand: "samsung".to_string(),
            device: "e3q".to_string(),
            gpu_renderer: "Adreno (TM) 750".to_string(),
            android_id: Self::generate_android_id(),
        }
    }

    /// Creates a custom device profile with a freshly generated Android ID.
    pub fn custom(
        manufacturer: impl Into<String>,
        model: impl Into<String>,
        brand: impl Into<String>,
        device: impl Into<String>,
        gpu_renderer: impl Into<String>,
    ) -> Self {
        Self {
            manufacturer: manufacturer.into(),
            model: model.into(),
            brand: brand.into(),
            device: device.into(),
            gpu_renderer: gpu_renderer.into(),
            android_id: Self::generate_android_id(),
        }
    }

    /// Returns all built-in named device profile presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("Pixel 8 Pro", Self::pixel_8_pro()),
            ("ROG Phone 8", Self::rog_phone_8()),
            ("Galaxy S24 Ultra", Self::galaxy_s24_ultra()),
            (
                "Custom",
                Self::custom("Generic", "AndroPlay", "generic", "androplay", "Adreno (TM) 750"),
            ),
        ]
    }
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self::rog_phone_8()
    }
}

/// Complete configuration for a single Android emulator instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Optional Google account ID associated with this instance.
    #[serde(default)]
    pub account_id: Option<Uuid>,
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

impl InstanceConfig {
    /// Creates a high-refresh-rate portrait gaming preset (1080x1920, 420 DPI,
    /// 6 cores, 8192 MB RAM, VulkanHost, 165 FPS, ROG Phone 8).
    pub fn create_preset_gaming_portrait(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            backend: BackendKind::QemuWhpx,
            cpu_cores: 6,
            cpu_affinity: CpuAffinityMode::PerformanceCoresOnly,
            high_priority: true,
            ram_mb: 8192,
            disk_gb: 64,
            width: 1080,
            height: 1920,
            dpi: 420,
            orientation: Orientation::Portrait,
            fps_cap: FpsCap::Fps165,
            vsync: false,
            gpu: GpuBackend::VulkanHost,
            arm_translation: true,
            root_enabled: false,
            play_store: true,
            device_profile: DeviceProfile::rog_phone_8(),
            avd_or_image_path: None,
            account_id: None,
            created_at: Utc::now(),
            last_used_at: None,
            total_runtime_secs: 0,
            notes: String::new(),
        }
    }

    /// Clones this instance configuration with a new UUID, creation timestamp,
    /// Android ID, and instance name, resetting usage statistics.
    pub fn clone_instance(&self, new_name: impl Into<String>) -> Self {
        let mut cloned = self.clone();
        cloned.id = Uuid::new_v4();
        cloned.name = new_name.into();
        cloned.created_at = Utc::now();
        cloned.last_used_at = None;
        cloned.total_runtime_secs = 0;
        cloned.device_profile.android_id = DeviceProfile::generate_android_id();
        cloned
    }
}

impl Default for InstanceConfig {
    fn default() -> Self {
        Self::create_preset_gaming_portrait("Default")
    }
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

/// Top-level application configuration persisted as TOML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    /// Name of the active UI theme preset or custom theme.
    pub active_theme_name: String,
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
    /// Configured Android instances.
    #[serde(default)]
    pub instances: Vec<InstanceConfig>,
}

impl AppConfig {
    /// Returns the default AndroPlay data directory (`%LOCALAPPDATA%\AndroPlay`).
    pub fn default_data_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir())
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

    /// Serializes `AppConfig` to TOML and writes it to `path`, creating parent
    /// directories as needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create config directory {}", parent.display())
            })?;
        }
        let encoded = toml::to_string_pretty(self).context("failed to serialize AppConfig")?;
        fs::write(path, encoded)
            .with_context(|| format!("failed to write config to {}", path.display()))?;
        Ok(())
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let data_dir = Self::default_data_dir();
        Self {
            active_theme_name: "Obsidian Neon".to_string(),
            instances_dir: data_dir.join("instances"),
            profiles_dir: data_dir.join("profiles"),
            data_dir,
            auto_boost_priority: true,
            close_to_tray: false,
            instances: Vec::new(),
        }
    }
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
        assert_eq!(loaded_missing.active_theme_name, "Obsidian Neon");
        assert!(loaded_missing.instances.is_empty());

        let mut cfg = AppConfig::default();
        cfg.instances
            .push(InstanceConfig::create_preset_gaming_portrait("Gaming 1"));
        cfg.close_to_tray = true;
        cfg.save(&config_path).unwrap();

        let reloaded = AppConfig::load_or_default(&config_path).unwrap();
        assert_eq!(cfg, reloaded);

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
}
