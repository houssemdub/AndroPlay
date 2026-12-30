//! Keymap profile export.

use std::fs;
use std::path::Path;

use androplay_input::GameInputProfile;
use anyhow::{Context, Result};

/// Serialization format chosen from the output path extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// JSON (`.json`).
    Json,
    /// TOML (anything else).
    Toml,
}

/// Picks the export format from `path` (`.json` => JSON, otherwise TOML).
pub fn format_for_path(path: &Path) -> ExportFormat {
    let is_json = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("json"))
        .unwrap_or(false);
    if is_json {
        ExportFormat::Json
    } else {
        ExportFormat::Toml
    }
}

/// Writes `profile` to `path`, creating parent directories, and returns the format used.
pub fn export_profile(profile: &GameInputProfile, path: &Path) -> Result<ExportFormat> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create output directory {}", parent.display())
            })?;
        }
    }
    let format = format_for_path(path);
    match format {
        ExportFormat::Json => profile.save_json(path)?,
        ExportFormat::Toml => profile.save_toml(path)?,
    }
    Ok(format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_follows_extension() {
        assert_eq!(format_for_path(Path::new("a.JSON")), ExportFormat::Json);
        assert_eq!(format_for_path(Path::new("a.toml")), ExportFormat::Toml);
        assert_eq!(format_for_path(Path::new("a")), ExportFormat::Toml);
    }

    #[test]
    fn export_creates_parent_dirs_and_writes() {
        let dir = std::env::temp_dir().join(format!("androplay_app_kx_{}", std::process::id()));
        let path = dir.join("nested").join("p.json");
        let profile = androplay_input::archero2_default_profile();
        assert_eq!(export_profile(&profile, &path).unwrap(), ExportFormat::Json);
        assert!(path.is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
