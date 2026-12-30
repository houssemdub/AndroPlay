//! Self-update orchestration.

use std::path::PathBuf;

use androplay_updater::{
    check_latest_release, download_and_verify_update, launch_msi_installer, updates_staging_dir,
    ReleaseInfo, UpdateCheckResult, UpdateDownloadProgress,
};
use anyhow::Result;

/// Checks GitHub Releases for a newer version.
pub fn check() -> Result<UpdateCheckResult> {
    Ok(check_latest_release()?)
}

/// Downloads and SHA-256-verifies the release MSI into the staging directory.
pub fn download(
    release: &ReleaseInfo,
    on_progress: impl FnMut(UpdateDownloadProgress),
) -> Result<PathBuf> {
    Ok(download_and_verify_update(
        release,
        &updates_staging_dir(),
        on_progress,
    )?)
}

/// Launches a previously downloaded MSI installer.
pub fn launch(msi_path: &std::path::Path) -> Result<()> {
    Ok(launch_msi_installer(msi_path)?)
}

/// Formats a byte count as megabytes, e.g. `"12.3 MB"`.
pub fn format_size_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_formats_as_megabytes() {
        assert_eq!(format_size_mb(1024 * 1024), "1.0 MB");
        assert_eq!(format_size_mb(0), "0.0 MB");
    }
}
