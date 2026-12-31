//! Device hardware profiles, display orientation, FPS caps, CPU affinity, and window bounds.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
                Self::custom(
                    "Generic",
                    "AndroPlay",
                    "generic",
                    "androplay",
                    "Adreno (TM) 750",
                ),
            ),
        ]
    }
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self::rog_phone_8()
    }
}

/// Persisted window geometry and presentation preferences for an instance viewport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindowBounds {
    /// Saved window X position in virtual screen coordinates, if known.
    pub x: Option<i32>,
    /// Saved window Y position in virtual screen coordinates, if known.
    pub y: Option<i32>,
    /// Saved client/window width in logical pixels.
    pub width: u32,
    /// Saved client/window height in logical pixels.
    pub height: u32,
    /// Whether the window was maximized when last closed.
    pub maximized: bool,
    /// Whether the window stays above other normal windows.
    pub always_on_top: bool,
    /// Whether the window uses borderless presentation.
    pub borderless: bool,
    /// Whether resizing preserves the guest display aspect ratio.
    pub aspect_locked: bool,
    /// User-selected viewport zoom/scale percentage (e.g., `100` for 100%).
    pub scale_percent: u16,
    /// Whether to resize the instance window to the full usable screen height on launch.
    #[serde(default)]
    pub full_height: bool,
}

impl Default for SavedWindowBounds {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 540,
            height: 960,
            maximized: false,
            always_on_top: false,
            borderless: false,
            aspect_locked: true,
            scale_percent: 100,
            full_height: false,
        }
    }
}
