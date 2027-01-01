//! Declarative Fleet-as-Code (`fleet.toml`) specification and conversion to [`InstanceConfig`].

use std::fs;
use std::path::Path;

use crate::error::{CoreError, Result, ResultExt};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{
    AdvancedGraphicsConfig, BackendKind, CpuAffinityMode, DeviceProfile, FpsCap, GpuBackend,
    InstanceConfig, NetworkMode, Orientation,
};

/// Top-level `[fleet]` metadata header in a `fleet.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetHeader {
    /// Human-readable name of the fleet (must be non-empty).
    pub name: String,
    /// Optional default system image or AVD identifier shared across the fleet.
    pub image: Option<String>,
}

/// Display geometry and refresh configuration in a `fleet.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetDisplay {
    /// Display width in pixels.
    pub width: u32,
    /// Display height in pixels.
    pub height: u32,
    /// Display pixel density (DPI).
    pub dpi: u32,
    /// Optional frame-rate cap in FPS.
    pub fps: Option<u32>,
    /// Optional initial screen orientation.
    pub orientation: Option<Orientation>,
}

/// Default settings inherited by all instances in a [`FleetSpec`] unless overridden.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetDefaults {
    /// Default virtual CPU core count.
    pub cpus: Option<u32>,
    /// Default guest RAM allocation in megabytes.
    pub memory_mb: Option<u32>,
    /// Default virtualization backend.
    pub backend: Option<BackendKind>,
    /// Default GPU acceleration backend.
    pub gpu: Option<GpuBackend>,
    /// Default display configuration.
    pub display: Option<FleetDisplay>,
}

/// Per-instance definition (`[[instance]]`) in a `fleet.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetInstanceDef {
    /// Unique instance name (must be non-empty).
    pub name: String,
    /// Optional guest locale tag (e.g., `"en-US"`, `"ja-JP"`).
    pub locale: Option<String>,
    /// Optional virtualization backend override.
    pub backend: Option<BackendKind>,
    /// Optional virtual CPU core count override.
    pub cpus: Option<u32>,
    /// Optional guest RAM allocation override in megabytes.
    pub memory_mb: Option<u32>,
    /// Optional display configuration override.
    pub display: Option<FleetDisplay>,
    /// Optional AVD name or image path override.
    pub avd_name: Option<String>,
}

/// Provisioning actions (`[provision]`) applied across fleet instances.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetProvision {
    /// APK file paths or URLs to install onto instances.
    #[serde(default)]
    pub install: Vec<String>,
    /// Android package names expected or installed on instances.
    #[serde(default)]
    pub packages: Vec<String>,
}

/// Complete declarative Fleet-as-Code specification parsed from `fleet.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetSpec {
    /// Fleet header metadata.
    pub fleet: FleetHeader,
    /// Default settings inherited by instances.
    #[serde(default)]
    pub defaults: FleetDefaults,
    /// List of instances belonging to this fleet.
    #[serde(default)]
    pub instance: Vec<FleetInstanceDef>,
    /// Provisioning configuration for the fleet.
    #[serde(default)]
    pub provision: FleetProvision,
}

impl FleetSpec {
    /// Parses a [`FleetSpec`] from a TOML string.
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        toml::from_str(raw).context("failed to parse fleet TOML specification")
    }

    /// Loads and parses a [`FleetSpec`] from a `fleet.toml` file on disk.
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read fleet file {}", path.display()))?;
        toml::from_str(&raw)
            .with_context(|| format!("failed to parse fleet file {}", path.display()))
    }

    /// Validates the fleet specification and expands it into [`InstanceConfig`] entries.
    pub fn to_instance_configs(&self) -> Result<Vec<InstanceConfig>> {
        if self.fleet.name.trim().is_empty() {
            return Err(CoreError::InvalidInput(
                "fleet.name must not be empty".to_string(),
            ));
        }

        let mut configs = Vec::with_capacity(self.instance.len());
        let now = Utc::now();

        for (idx, inst) in self.instance.iter().enumerate() {
            if inst.name.trim().is_empty() {
                return Err(CoreError::InvalidInput(format!(
                    "instance[{idx}].name must not be empty"
                )));
            }

            let display = inst.display.as_ref().or(self.defaults.display.as_ref());
            let (width, height, dpi, fps_cap, orientation) = match display {
                Some(d) => (
                    d.width,
                    d.height,
                    d.dpi,
                    d.fps.map(fps_u32_to_cap).unwrap_or(FpsCap::Fps60),
                    d.orientation.unwrap_or({
                        if d.width > d.height {
                            Orientation::Landscape
                        } else {
                            Orientation::Portrait
                        }
                    }),
                ),
                None => (1080, 1920, 420, FpsCap::Fps60, Orientation::Portrait),
            };

            let notes = match &inst.locale {
                Some(locale) if !locale.trim().is_empty() => {
                    format!("fleet={} locale={}", self.fleet.name, locale.trim())
                }
                _ => format!("fleet={}", self.fleet.name),
            };

            configs.push(InstanceConfig {
                id: Uuid::new_v4(),
                name: inst.name.clone(),
                backend: inst
                    .backend
                    .or(self.defaults.backend)
                    .unwrap_or(BackendKind::QemuWhpx),
                cpu_cores: inst.cpus.or(self.defaults.cpus).unwrap_or(4),
                cpu_affinity: CpuAffinityMode::Auto,
                high_priority: false,
                ram_mb: inst.memory_mb.or(self.defaults.memory_mb).unwrap_or(4096),
                disk_gb: 32,
                width,
                height,
                dpi,
                orientation,
                fps_cap,
                vsync: false,
                gpu: self.defaults.gpu.unwrap_or(GpuBackend::Auto),
                network_mode: NetworkMode::NatDefault,
                auto_optimize_network: true,
                cold_boot: false,
                graphics: AdvancedGraphicsConfig::default(),
                arm_translation: true,
                root_enabled: false,
                play_store: true,
                device_profile: DeviceProfile::default(),
                avd_or_image_path: inst.avd_name.clone().or_else(|| self.fleet.image.clone()),
                kernel_path: None,
                initrd_path: None,
                boot_iso_path: None,
                account_id: None,
                window_bounds: None,
                created_at: now,
                last_used_at: None,
                total_runtime_secs: 0,
                notes,
            });
        }

        Ok(configs)
    }
}

fn fps_u32_to_cap(fps: u32) -> FpsCap {
    match fps {
        0 => FpsCap::Unlimited,
        1..=30 => FpsCap::Fps30,
        31..=60 => FpsCap::Fps60,
        61..=120 => FpsCap::Fps120,
        121..=165 => FpsCap::Fps165,
        166..=240 => FpsCap::Fps240,
        _ => FpsCap::Unlimited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fleet_toml_and_inherit_defaults() {
        let raw = r#"
[fleet]
name = "qa-farm"
image = "android-14-x86_64"

[defaults]
cpus = 4
memory_mb = 4096
backend = "QemuWhpx"
gpu = "VulkanHost"

[defaults.display]
width = 1080
height = 1920
dpi = 420
fps = 120
orientation = "Portrait"

[[instance]]
name = "worker-1"
locale = "en-US"

[[instance]]
name = "worker-2"
cpus = 8
memory_mb = 8192
backend = "AndroidSdk"
avd_name = "Pixel_8_API_34"

[instance.display]
width = 1920
height = 1080
dpi = 320
fps = 240
orientation = "Landscape"

[provision]
install = ["app-release.apk"]
packages = ["com.example.game"]
"#;

        let spec = FleetSpec::from_toml_str(raw).expect("valid fleet TOML should parse");
        assert_eq!(spec.fleet.name, "qa-farm");
        assert_eq!(spec.provision.install, vec!["app-release.apk"]);
        assert_eq!(spec.provision.packages, vec!["com.example.game"]);

        let instances = spec
            .to_instance_configs()
            .expect("valid spec should convert to instances");
        assert_eq!(instances.len(), 2);

        let first = &instances[0];
        assert_eq!(first.name, "worker-1");
        assert_eq!(first.backend, BackendKind::QemuWhpx);
        assert_eq!(first.cpu_cores, 4);
        assert_eq!(first.ram_mb, 4096);
        assert_eq!(first.gpu, GpuBackend::VulkanHost);
        assert_eq!(first.width, 1080);
        assert_eq!(first.height, 1920);
        assert_eq!(first.dpi, 420);
        assert_eq!(first.fps_cap, FpsCap::Fps120);
        assert_eq!(first.orientation, Orientation::Portrait);
        assert_eq!(
            first.avd_or_image_path.as_deref(),
            Some("android-14-x86_64")
        );
        assert!(first.notes.contains("locale=en-US"));

        let second = &instances[1];
        assert_eq!(second.name, "worker-2");
        assert_eq!(second.backend, BackendKind::AndroidSdk);
        assert_eq!(second.cpu_cores, 8);
        assert_eq!(second.ram_mb, 8192);
        assert_eq!(second.gpu, GpuBackend::VulkanHost);
        assert_eq!(second.width, 1920);
        assert_eq!(second.height, 1080);
        assert_eq!(second.dpi, 320);
        assert_eq!(second.fps_cap, FpsCap::Fps240);
        assert_eq!(second.orientation, Orientation::Landscape);
        assert_eq!(second.avd_or_image_path.as_deref(), Some("Pixel_8_API_34"));
    }

    #[test]
    fn to_instance_configs_rejects_empty_fleet_name() {
        let raw = r#"
[fleet]
name = "   "

[[instance]]
name = "worker-1"
"#;
        let spec = FleetSpec::from_toml_str(raw).unwrap();
        let err = spec.to_instance_configs().unwrap_err();
        assert!(err.to_string().contains("fleet.name"));
    }

    #[test]
    fn to_instance_configs_rejects_empty_instance_name() {
        let raw = r#"
[fleet]
name = "qa-farm"

[[instance]]
name = ""
"#;
        let spec = FleetSpec::from_toml_str(raw).unwrap();
        let err = spec.to_instance_configs().unwrap_err();
        assert!(err.to_string().contains("instance[0].name"));
    }

    #[test]
    fn load_from_file_reads_and_parses_manifest() {
        let temp_path =
            std::env::temp_dir().join(format!("androplay_fleet_test_{}.toml", Uuid::new_v4()));
        let raw = r#"
[fleet]
name = "disk-fleet"

[[instance]]
name = "node-a"
"#;
        fs::write(&temp_path, raw).unwrap();
        let spec = FleetSpec::load_from_file(&temp_path).unwrap();
        let _ = fs::remove_file(&temp_path);

        assert_eq!(spec.fleet.name, "disk-fleet");
        assert_eq!(spec.instance.len(), 1);
        assert_eq!(spec.instance[0].name, "node-a");
    }
}
