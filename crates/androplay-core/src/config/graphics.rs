//! Graphics backends, presets, and `AdvancedGraphicsConfig`.

use std::fmt;

use serde::{Deserialize, Serialize};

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

/// Host GPU power preference for adapter selection and driver scheduling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GpuPowerMode {
    /// Prefer maximum GPU clocks and discrete adapter selection.
    #[default]
    HighPerformance,
    /// Balance power consumption and frame-rate stability.
    Balanced,
    /// Prefer integrated graphics / low-power operation.
    PowerSaver,
}

impl fmt::Display for GpuPowerMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HighPerformance => write!(f, "High Performance"),
            Self::Balanced => write!(f, "Balanced"),
            Self::PowerSaver => write!(f, "Power Saver"),
        }
    }
}

/// ANGLE translation backend for OpenGL ES rendering on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AngleBackend {
    /// Automatically choose the best ANGLE backend.
    #[default]
    Auto,
    /// Direct3D 11 ANGLE backend.
    D3d11,
    /// Legacy Direct3D 9 ANGLE backend.
    D3d9,
    /// Vulkan ANGLE backend.
    Vulkan,
    /// CPU SwiftShader software fallback.
    SwiftShader,
}

impl fmt::Display for AngleBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => write!(f, "Auto"),
            Self::D3d11 => write!(f, "Direct3D 11"),
            Self::D3d9 => write!(f, "Direct3D 9"),
            Self::Vulkan => write!(f, "Vulkan"),
            Self::SwiftShader => write!(f, "SwiftShader (CPU)"),
        }
    }
}

/// ASTC texture decoding mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AstcMode {
    /// Decode ASTC textures on the host GPU when supported.
    #[default]
    GpuHardware,
    /// Decode ASTC textures on the CPU.
    Cpu,
    /// Disable ASTC decoding.
    Off,
}

impl fmt::Display for AstcMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GpuHardware => write!(f, "GPU Hardware"),
            Self::Cpu => write!(f, "CPU"),
            Self::Off => write!(f, "Off"),
        }
    }
}

/// Preferred guest-to-host texture compression format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextureCompressionMode {
    /// Automatically negotiate supported compression formats.
    #[default]
    Auto,
    /// Adaptive Scalable Texture Compression (ASTC).
    Astc,
    /// Block Compression 7 (BPTC / BC7).
    Bptc,
    /// Ericsson Texture Compression 2 (ETC2).
    Etc2,
}

impl fmt::Display for TextureCompressionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => write!(f, "Auto"),
            Self::Astc => write!(f, "ASTC"),
            Self::Bptc => write!(f, "BPTC (BC7)"),
            Self::Etc2 => write!(f, "ETC2"),
        }
    }
}

/// Target OpenGL ES feature level exposed to the Android guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GlEsVersion {
    /// Automatically expose the highest supported OpenGL ES version.
    #[default]
    Auto,
    /// OpenGL ES 3.0.
    Es30,
    /// OpenGL ES 3.1.
    Es31,
    /// OpenGL ES 3.2.
    Es32,
}

impl fmt::Display for GlEsVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => write!(f, "Auto"),
            Self::Es30 => write!(f, "OpenGL ES 3.0"),
            Self::Es31 => write!(f, "OpenGL ES 3.1"),
            Self::Es32 => write!(f, "OpenGL ES 3.2"),
        }
    }
}

/// High-level graphics preset profiles that configure GPU, FPS cap, and advanced graphics options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GraphicsPresetKind {
    /// Minimize input-to-photon latency with 240 FPS cap and no VSync.
    EsportsLowLatency,
    /// Maximize visual quality with 1.5x render scale, 4x MSAA, and 16x AF.
    MaxFidelity,
    /// Balanced 120 FPS preset with 1.0x render scale and light anti-aliasing.
    #[default]
    Balanced120Fps,
    /// Low-overhead 30 FPS preset optimized for running many concurrent instances.
    MultiInstanceLite,
}

impl fmt::Display for GraphicsPresetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EsportsLowLatency => write!(f, "Esports Low Latency"),
            Self::MaxFidelity => write!(f, "Max Fidelity"),
            Self::Balanced120Fps => write!(f, "Balanced 120 FPS"),
            Self::MultiInstanceLite => write!(f, "Multi-Instance Lite"),
        }
    }
}

/// Advanced GPU, rendering, presentation, and spoofing options for an instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedGraphicsConfig {
    /// Optional explicit DXGI GPU adapter index (`None` lets the runtime pick automatically).
    pub gpu_adapter_index: Option<u32>,
    /// Host GPU power preference.
    pub gpu_power_mode: GpuPowerMode,
    /// ANGLE translation backend when using D3D/ANGLE paths.
    pub angle_backend: AngleBackend,
    /// Enable Vulkan API passthrough / translation.
    pub vulkan_enabled: bool,
    /// OpenGL ES version exposed to guest applications.
    pub gl_es_version: GlEsVersion,
    /// Internal rendering resolution scale factor (clamped to `0.5..=2.0`).
    pub render_scale: f32,
    /// Multisample anti-aliasing sample count (`0`, `2`, `4`, or `8`).
    pub msaa_samples: u8,
    /// Anisotropic texture filtering level (`1`, `2`, `4`, `8`, or `16`).
    pub anisotropic_filtering: u8,
    /// ASTC texture decoding strategy.
    pub astc_decoding: AstcMode,
    /// Preferred texture compression mode.
    pub texture_compression: TextureCompressionMode,
    /// Enable triple buffering for smoother frame pacing when VSync is active.
    pub triple_buffering: bool,
    /// Enable low-latency swapchain presentation (e.g., DXGI waitable swapchain).
    pub low_latency_present: bool,
    /// Persist compiled host shaders on disk across launches.
    pub shader_cache: bool,
    /// Maximum on-disk GPU shader/pipeline cache size in megabytes.
    pub gpu_cache_size_mb: u32,
    /// Enable hardware-accelerated video decoding.
    pub hw_video_decode: bool,
}

impl Default for AdvancedGraphicsConfig {
    fn default() -> Self {
        Self {
            gpu_adapter_index: None,
            gpu_power_mode: GpuPowerMode::HighPerformance,
            angle_backend: AngleBackend::Auto,
            vulkan_enabled: true,
            gl_es_version: GlEsVersion::Auto,
            render_scale: 1.0,
            msaa_samples: 0,
            anisotropic_filtering: 4,
            astc_decoding: AstcMode::GpuHardware,
            texture_compression: TextureCompressionMode::Auto,
            triple_buffering: false,
            low_latency_present: true,
            shader_cache: true,
            gpu_cache_size_mb: 512,
            hw_video_decode: true,
        }
    }
}
