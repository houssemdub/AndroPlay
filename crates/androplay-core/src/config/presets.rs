//! Built-in `InstanceConfig` and graphics presets.

use uuid::Uuid;

use super::*;

impl InstanceConfig {
    /// Creates a high-refresh-rate portrait gaming preset (1080x1920, 420 DPI,
    /// 6 cores, 8192 MB RAM, VulkanHost, 165 FPS, ROG Phone 8).
    pub fn create_preset_gaming_portrait(name: impl Into<String>) -> Self {
        let graphics = AdvancedGraphicsConfig {
            gpu_cache_size_mb: 1024,
            ..Default::default()
        };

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
            network_mode: NetworkMode::NatDefault,
            auto_optimize_network: true,
            cold_boot: false,
            graphics,
            arm_translation: true,
            root_enabled: false,
            play_store: true,
            device_profile: DeviceProfile::rog_phone_8(),
            avd_or_image_path: None,
            kernel_path: None,
            initrd_path: None,
            boot_iso_path: None,
            account_id: None,
            window_bounds: None,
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
        if let Some(bounds) = &mut cloned.window_bounds {
            bounds.x = None;
            bounds.y = None;
        }
        cloned
    }
}

/// Applies a high-level [`GraphicsPresetKind`] to an [`InstanceConfig`],
/// coherently updating `gpu`, `fps_cap`, `vsync`, and `graphics` while
/// preserving user-selected adapter index.
pub fn apply_graphics_preset(instance: &mut InstanceConfig, preset: GraphicsPresetKind) {
    let adapter_index = instance.graphics.gpu_adapter_index;

    match preset {
        GraphicsPresetKind::EsportsLowLatency => {
            instance.gpu = GpuBackend::VulkanHost;
            instance.fps_cap = FpsCap::Fps240;
            instance.vsync = false;
            instance.graphics = AdvancedGraphicsConfig {
                gpu_adapter_index: adapter_index,
                gpu_power_mode: GpuPowerMode::HighPerformance,
                angle_backend: AngleBackend::D3d11,
                vulkan_enabled: true,
                gl_es_version: GlEsVersion::Es32,
                render_scale: 1.0,
                msaa_samples: 0,
                anisotropic_filtering: 2,
                astc_decoding: AstcMode::GpuHardware,
                texture_compression: TextureCompressionMode::Auto,
                triple_buffering: false,
                low_latency_present: true,
                shader_cache: true,
                gpu_cache_size_mb: 512,
                hw_video_decode: true,
            };
        }
        GraphicsPresetKind::MaxFidelity => {
            instance.gpu = GpuBackend::VulkanHost;
            instance.fps_cap = FpsCap::Fps120;
            instance.vsync = false;
            instance.graphics = AdvancedGraphicsConfig {
                gpu_adapter_index: adapter_index,
                gpu_power_mode: GpuPowerMode::HighPerformance,
                angle_backend: AngleBackend::Vulkan,
                vulkan_enabled: true,
                gl_es_version: GlEsVersion::Es32,
                render_scale: 1.5,
                msaa_samples: 4,
                anisotropic_filtering: 16,
                astc_decoding: AstcMode::GpuHardware,
                texture_compression: TextureCompressionMode::Astc,
                triple_buffering: true,
                low_latency_present: false,
                shader_cache: true,
                gpu_cache_size_mb: 1024,
                hw_video_decode: true,
            };
        }
        GraphicsPresetKind::Balanced120Fps => {
            instance.gpu = GpuBackend::Auto;
            instance.fps_cap = FpsCap::Fps120;
            instance.vsync = false;
            instance.graphics = AdvancedGraphicsConfig {
                gpu_adapter_index: adapter_index,
                gpu_power_mode: GpuPowerMode::Balanced,
                angle_backend: AngleBackend::Auto,
                vulkan_enabled: true,
                gl_es_version: GlEsVersion::Auto,
                render_scale: 1.0,
                msaa_samples: 2,
                anisotropic_filtering: 4,
                astc_decoding: AstcMode::GpuHardware,
                texture_compression: TextureCompressionMode::Auto,
                triple_buffering: false,
                low_latency_present: true,
                shader_cache: true,
                gpu_cache_size_mb: 512,
                hw_video_decode: true,
            };
        }
        GraphicsPresetKind::MultiInstanceLite => {
            instance.gpu = GpuBackend::AngleD3d11;
            instance.fps_cap = FpsCap::Fps30;
            instance.vsync = true;
            instance.graphics = AdvancedGraphicsConfig {
                gpu_adapter_index: adapter_index,
                gpu_power_mode: GpuPowerMode::PowerSaver,
                angle_backend: AngleBackend::D3d11,
                vulkan_enabled: false,
                gl_es_version: GlEsVersion::Es30,
                render_scale: 0.75,
                msaa_samples: 0,
                anisotropic_filtering: 1,
                astc_decoding: AstcMode::Cpu,
                texture_compression: TextureCompressionMode::Etc2,
                triple_buffering: false,
                low_latency_present: false,
                shader_cache: true,
                gpu_cache_size_mb: 256,
                hw_video_decode: false,
            };
        }
    }
    instance.graphics.render_scale = instance.graphics.render_scale.clamp(0.5, 2.0);
}

impl Default for InstanceConfig {
    fn default() -> Self {
        Self::create_preset_gaming_portrait("Default")
    }
}
