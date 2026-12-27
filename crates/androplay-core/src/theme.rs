//! UI theme configuration, built-in presets, and TOML/JSON serialization.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Preferred UI appearance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AppearanceMode {
    /// Follow the operating system light/dark preference.
    #[default]
    System,
    /// Always use the light theme.
    Light,
    /// Always use the dark theme.
    Dark,
}

/// Maps Windows `AppsUseLightTheme` registry DWORD (`Some(0)` => dark, `Some(1)` => light,
/// `None` => dark fallback) to a dark-mode boolean.
fn apps_use_light_theme_to_dark_mode(value: Option<u32>) -> bool {
    match value {
        Some(v) => v == 0,
        None => true,
    }
}

/// Detects whether Windows apps should use dark mode by reading
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
///
/// Returns `true` when `AppsUseLightTheme == 0`, `false` when `1`, and falls back to `true`
/// on registry read errors or non-Windows platforms.
#[cfg(windows)]
pub fn detect_windows_dark_mode() -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };

    let subkey: Vec<u16> =
        OsStr::new(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
    let value_name: Vec<u16> = OsStr::new("AppsUseLightTheme")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast::<core::ffi::c_void>(),
            &mut size,
        )
    };

    let read_val = if status == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    };
    apps_use_light_theme_to_dark_mode(read_val)
}

/// Non-Windows fallback for [`detect_windows_dark_mode`], defaulting to dark mode (`true`).
#[cfg(not(windows))]
pub fn detect_windows_dark_mode() -> bool {
    true
}

/// Visual theme and layout configuration for the AndroPlay UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeConfig {
    /// Display name of the theme.
    pub name: String,
    /// Whether the theme uses a dark palette.
    pub dark_mode: bool,
    /// Primary window background color (RGBA).
    pub bg_primary: [u8; 4],
    /// Secondary panel/sidebar background color (RGBA).
    pub bg_secondary: [u8; 4],
    /// Card / elevated surface background color (RGBA).
    pub bg_surface: [u8; 4],
    /// Primary accent color (RGBA).
    pub accent: [u8; 4],
    /// Hovered accent color (RGBA).
    pub accent_hover: [u8; 4],
    /// Primary foreground text color (RGBA).
    pub text_primary: [u8; 4],
    /// Muted / secondary text color (RGBA).
    pub text_muted: [u8; 4],
    /// Corner radius in logical pixels.
    pub border_radius: f32,
    /// Global UI font scale multiplier.
    pub font_scale: f32,
    /// Sidebar width in logical pixels.
    pub sidebar_width: f32,
    /// Compact spacing mode for dense layouts.
    pub compact_mode: bool,
    /// Show the live FPS / frame-time HUD overlay.
    pub show_fps_hud: bool,
}

impl ThemeConfig {
    /// Neutral graphite dark theme (default).
    pub fn graphite() -> Self {
        Self {
            name: "Graphite".to_string(),
            dark_mode: true,
            bg_primary: [0x1B, 0x1C, 0x1F, 255],
            bg_secondary: [0x25, 0x27, 0x2B, 255],
            bg_surface: [0x2F, 0x32, 0x37, 255],
            accent: [0xEC, 0xED, 0xEF, 255],
            accent_hover: [0xD6, 0xD9, 0xDF, 255],
            text_primary: [0xEC, 0xED, 0xEF, 255],
            text_muted: [0xA9, 0xAD, 0xB5, 255],
            border_radius: 8.0,
            font_scale: 1.0,
            sidebar_width: 240.0,
            compact_mode: false,
            show_fps_hud: false,
        }
    }

    /// Dark obsidian background with electric cyan-green neon accents.
    pub fn obsidian_neon() -> Self {
        Self {
            name: "Obsidian Neon".to_string(),
            dark_mode: true,
            bg_primary: [11, 13, 18, 255],
            bg_secondary: [17, 20, 28, 255],
            bg_surface: [25, 29, 40, 255],
            accent: [0, 229, 175, 255],
            accent_hover: [38, 245, 196, 255],
            text_primary: [240, 244, 248, 255],
            text_muted: [148, 163, 184, 255],
            border_radius: 10.0,
            font_scale: 1.0,
            sidebar_width: 240.0,
            compact_mode: false,
            show_fps_hud: true,
        }
    }

    /// High-contrast dark theme with crimson gaming accents.
    pub fn cyber_crimson() -> Self {
        Self {
            name: "Cyber Crimson".to_string(),
            dark_mode: true,
            bg_primary: [14, 11, 15, 255],
            bg_secondary: [22, 16, 22, 255],
            bg_surface: [33, 24, 32, 255],
            accent: [239, 54, 92, 255],
            accent_hover: [255, 82, 118, 255],
            text_primary: [245, 240, 242, 255],
            text_muted: [168, 148, 158, 255],
            border_radius: 8.0,
            font_scale: 1.0,
            sidebar_width: 240.0,
            compact_mode: false,
            show_fps_hud: true,
        }
    }

    /// Neutral slate dark theme tuned for distraction-free use.
    pub fn minimal_slate() -> Self {
        Self {
            name: "Minimal Slate".to_string(),
            dark_mode: true,
            bg_primary: [20, 23, 28, 255],
            bg_secondary: [28, 32, 39, 255],
            bg_surface: [38, 43, 52, 255],
            accent: [99, 140, 245, 255],
            accent_hover: [125, 160, 250, 255],
            text_primary: [235, 238, 245, 255],
            text_muted: [140, 150, 168, 255],
            border_radius: 6.0,
            font_scale: 1.0,
            sidebar_width: 220.0,
            compact_mode: true,
            show_fps_hud: false,
        }
    }

    /// Crisp light theme for bright environments.
    pub fn clean_light() -> Self {
        Self {
            name: "Clean Light".to_string(),
            dark_mode: false,
            bg_primary: [246, 248, 251, 255],
            bg_secondary: [235, 239, 245, 255],
            bg_surface: [255, 255, 255, 255],
            accent: [37, 99, 235, 255],
            accent_hover: [59, 120, 246, 255],
            text_primary: [17, 24, 39, 255],
            text_muted: [100, 116, 139, 255],
            border_radius: 8.0,
            font_scale: 1.0,
            sidebar_width: 230.0,
            compact_mode: false,
            show_fps_hud: false,
        }
    }

    /// Returns all built-in theme presets.
    pub fn presets() -> Vec<Self> {
        vec![
            Self::graphite(),
            Self::obsidian_neon(),
            Self::cyber_crimson(),
            Self::minimal_slate(),
            Self::clean_light(),
        ]
    }

    /// Looks up a built-in preset by case-insensitive name.
    pub fn by_name(name: &str) -> Option<Self> {
        Self::presets()
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Exports this theme as a pretty-printed TOML string.
    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).context("failed to serialize ThemeConfig to TOML")
    }

    /// Imports a theme from a TOML string.
    pub fn from_toml(raw: &str) -> Result<Self> {
        toml::from_str(raw).context("failed to parse ThemeConfig from TOML")
    }

    /// Exports this theme as a pretty-printed JSON string.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("failed to serialize ThemeConfig to JSON")
    }

    /// Imports a theme from a JSON string.
    pub fn from_json(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).context("failed to parse ThemeConfig from JSON")
    }
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self::graphite()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_presets_exist_and_lookup() {
        let presets = ThemeConfig::presets();
        assert_eq!(presets.len(), 5);
        assert_eq!(ThemeConfig::default(), ThemeConfig::graphite());
        assert_eq!(AppearanceMode::default(), AppearanceMode::System);
        assert!(ThemeConfig::by_name("graphite").unwrap().dark_mode);
        assert!(ThemeConfig::by_name("obsidian neon").unwrap().dark_mode);
        assert!(ThemeConfig::by_name("Cyber Crimson").unwrap().dark_mode);
        assert!(ThemeConfig::by_name("Minimal Slate").unwrap().dark_mode);
        assert!(!ThemeConfig::by_name("Clean Light").unwrap().dark_mode);
        assert!(ThemeConfig::by_name("NonExistent").is_none());
    }

    #[test]
    fn theme_toml_and_json_roundtrip() {
        for preset in ThemeConfig::presets() {
            let toml_str = preset.to_toml().unwrap();
            let from_toml = ThemeConfig::from_toml(&toml_str).unwrap();
            assert_eq!(preset, from_toml);

            let json_str = preset.to_json().unwrap();
            let from_json = ThemeConfig::from_json(&json_str).unwrap();
            assert_eq!(preset, from_json);
        }
    }

    #[test]
    fn detect_windows_dark_mode_maps_dword_and_falls_back_cleanly() {
        assert!(apps_use_light_theme_to_dark_mode(Some(0)));
        assert!(!apps_use_light_theme_to_dark_mode(Some(1)));
        assert!(apps_use_light_theme_to_dark_mode(None));
        // Ensure live registry probe runs without panicking.
        let _ = detect_windows_dark_mode();
    }
}
