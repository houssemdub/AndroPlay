//! Application self-update checking, download, SHA-256 verification, and MSI launch.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod error;

pub use error::{Result, UpdaterError};

use error::ResultExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use androplay_core::AppConfig;

/// Current AndroPlay application version from Cargo package metadata.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// GitHub repository slug (`owner/repo`) hosting AndroPlay releases.
pub const GITHUB_REPO: &str = "houssemdub/AndroPlay";

/// GitHub REST API endpoint for the latest AndroPlay release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/houssemdub/AndroPlay/releases/latest";

const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const CHECK_TIMEOUT_SECS: u64 = 10;
const DOWNLOAD_TIMEOUT_SECS: u64 = 300;

/// Downloadable release asset metadata from GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    /// Asset filename (e.g., `AndroPlay-0.2.0-x86_64.msi`).
    pub name: String,
    /// Direct browser download URL for the asset.
    pub download_url: String,
    /// Asset size in bytes reported by GitHub.
    pub size_bytes: u64,
}

/// Parsed metadata for a GitHub release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    /// Raw git tag name (e.g., `v0.2.0`).
    pub tag_name: String,
    /// Normalized version string without leading `v`/`V` (e.g., `0.2.0`).
    pub version: String,
    /// Human-readable release title.
    pub name: String,
    /// Release notes body (Markdown).
    pub body: String,
    /// Web URL of the release page on GitHub.
    pub html_url: String,
    /// ISO-8601 publication timestamp.
    pub published_at: String,
    /// Selected Windows `.msi` installer asset, if present.
    pub msi_asset: Option<ReleaseAsset>,
    /// Selected `SHA256SUMS.txt` checksum manifest asset, if present.
    pub sha256sums_asset: Option<ReleaseAsset>,
}

/// Result of comparing the running application version against the latest release.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateCheckResult {
    /// Running version is already up to date (or newer than the latest release).
    UpToDate {
        /// Currently running version string.
        current: String,
        /// Latest release version string.
        latest: String,
    },
    /// A newer release is available for download.
    UpdateAvailable {
        /// Currently running version string.
        current: String,
        /// Metadata for the newer release.
        release: ReleaseInfo,
    },
}

/// Incremental download progress emitted while fetching an update installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDownloadProgress {
    /// Total bytes written to disk so far.
    pub downloaded_bytes: u64,
    /// Expected total bytes from `Content-Length` or release metadata, if known.
    pub total_bytes: Option<u64>,
}

/// Parses a `major.minor.patch` semantic version triplet, stripping any leading
/// `v`/`V` and ignoring `-pre` or `+build` suffixes.
pub fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = without_v.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` when `latest` parses to a strictly higher `(major, minor, patch)`
/// triplet than `current` (or upgrades a `-prerelease` to the matching stable release).
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let cur_is_pre = current
        .trim()
        .split('+')
        .next()
        .is_some_and(|s| s.contains('-'));
    let lat_is_pre = latest
        .trim()
        .split('+')
        .next()
        .is_some_and(|s| s.contains('-'));
    match (parse_semver_triplet(current), parse_semver_triplet(latest)) {
        (Some(cur), Some(lat)) => (lat, !lat_is_pre) > (cur, !cur_is_pre),
        _ => false,
    }
}

/// Parses a GitHub `/releases/latest` JSON payload into a [`ReleaseInfo`],
/// selecting the `.msi` asset (preferring `x86_64`) and `SHA256SUMS.txt`.
pub fn parse_github_release_json(json_str: &str) -> Result<ReleaseInfo> {
    let root: Value =
        serde_json::from_str(json_str).context("failed to parse GitHub release JSON")?;
    if root.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return Err(UpdaterError::Verification(
            "GitHub release is a draft and cannot be installed".to_string(),
        ));
    }
    let tag_name = root
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("GitHub release JSON missing non-empty 'tag_name'")?
        .to_string();

    let version = tag_name
        .strip_prefix('v')
        .or_else(|| tag_name.strip_prefix('V'))
        .unwrap_or(&tag_name)
        .to_string();

    let name = root
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&tag_name)
        .to_string();
    let body = root
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let html_url = root
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let published_at = root
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut msi_fallback: Option<ReleaseAsset> = None;
    let mut msi_x86_64: Option<ReleaseAsset> = None;
    let mut sha256sums_asset: Option<ReleaseAsset> = None;

    if let Some(assets) = root.get("assets").and_then(Value::as_array) {
        for entry in assets {
            let Some(asset_name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(download_url) = entry.get("browser_download_url").and_then(Value::as_str)
            else {
                continue;
            };
            let size_bytes = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
            let asset = ReleaseAsset {
                name: asset_name.to_string(),
                download_url: download_url.to_string(),
                size_bytes,
            };

            let lower = asset_name.to_ascii_lowercase();
            if lower == "sha256sums.txt" && sha256sums_asset.is_none() {
                sha256sums_asset = Some(asset);
            } else if lower.ends_with(".msi") {
                if lower.contains("x86_64") && msi_x86_64.is_none() {
                    msi_x86_64 = Some(asset);
                } else if msi_fallback.is_none() {
                    msi_fallback = Some(asset);
                }
            }
        }
    }

    Ok(ReleaseInfo {
        tag_name,
        version,
        name,
        body,
        html_url,
        published_at,
        msi_asset: msi_x86_64.or(msi_fallback),
        sha256sums_asset,
    })
}

/// Parses a `SHA256SUMS.txt` manifest (`<64-hex>  <filename>`) and returns the
/// lowercase 64-character SHA-256 hex digest matching `filename` case-insensitively.
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    let target = filename.trim();
    if target.is_empty() {
        return None;
    }

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((hash_part, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        if hash_part.len() != 64 || !hash_part.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let entry_name = rest.trim_start().trim_start_matches('*').trim();
        if entry_name.eq_ignore_ascii_case(target) {
            return Some(hash_part.to_ascii_lowercase());
        }
    }

    None
}

/// Queries `endpoint_url` for the latest release and compares it against `current_version`.
pub fn check_latest_release_for(
    current_version: &str,
    endpoint_url: &str,
) -> Result<UpdateCheckResult> {
    let response = ureq::get(endpoint_url)
        .set("User-Agent", &format!("AndroPlay/{APP_VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(CHECK_TIMEOUT_SECS))
        .call()
        .with_context(|| format!("failed to query release endpoint {endpoint_url}"))?;

    let body = response
        .into_string()
        .context("failed to read GitHub release response body")?;
    let release = parse_github_release_json(&body)?;

    if is_newer_version(current_version, &release.version) {
        Ok(UpdateCheckResult::UpdateAvailable {
            current: current_version.to_string(),
            release,
        })
    } else {
        Ok(UpdateCheckResult::UpToDate {
            current: current_version.to_string(),
            latest: release.version,
        })
    }
}

/// Queries [`GITHUB_LATEST_RELEASE_URL`] for the latest release compared to [`APP_VERSION`].
pub fn check_latest_release() -> Result<UpdateCheckResult> {
    check_latest_release_for(APP_VERSION, GITHUB_LATEST_RELEASE_URL)
}

/// Returns the staging directory for downloaded updates (`%LOCALAPPDATA%\AndroPlay\updates`).
pub fn updates_staging_dir() -> PathBuf {
    AppConfig::default_data_dir().join("updates")
}

/// Computes the SHA-256 digest of `path` and verifies it matches `expected_hex`
/// case-insensitively.
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(UpdaterError::Verification(format!(
            "invalid expected SHA-256 hex digest: '{expected_hex}'"
        )));
    }

    let mut file = File::open(path)
        .with_context(|| format!("failed to open {} for SHA-256 verification", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; DOWNLOAD_CHUNK_BYTES];
    loop {
        let read = file
            .read(&mut buf)
            .with_context(|| format!("failed to read {} during verification", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    let actual = format_sha256_hex(&hasher.finalize());
    if actual != expected {
        return Err(UpdaterError::Verification(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        )));
    }
    Ok(())
}

fn format_sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Downloads the release's `.msi` installer into `dest_dir` in 64 KB chunks,
/// emitting progress updates, and verifies its SHA-256 against `SHA256SUMS.txt`
/// when available. Deletes the downloaded file if verification fails.
pub fn download_and_verify_update(
    release: &ReleaseInfo,
    dest_dir: &Path,
    mut on_progress: impl FnMut(UpdateDownloadProgress),
) -> Result<PathBuf> {
    let msi = release
        .msi_asset
        .as_ref()
        .context("release does not contain an .msi installer asset")?;

    let file_name = Path::new(&msi.name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .context("release .msi asset has an invalid filename")?;

    fs::create_dir_all(dest_dir)
        .with_context(|| format!("failed to create update staging dir {}", dest_dir.display()))?;
    let dest_path = dest_dir.join(file_name);

    if !msi
        .download_url
        .to_ascii_lowercase()
        .starts_with("https://")
    {
        return Err(UpdaterError::Verification(format!(
            "refusing to download update over non-HTTPS URL: {}",
            msi.download_url
        )));
    }

    let response = ureq::get(&msi.download_url)
        .set("User-Agent", &format!("AndroPlay/{APP_VERSION}"))
        .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECS))
        .call()
        .with_context(|| format!("failed to download update from {}", msi.download_url))?;

    let total_bytes = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| (msi.size_bytes > 0).then_some(msi.size_bytes));

    let download_res = (|| -> Result<()> {
        let mut reader = response.into_reader();
        let file = File::create(&dest_path)
            .with_context(|| format!("failed to create {}", dest_path.display()))?;
        let mut writer = BufWriter::new(file);
        let mut buf = [0u8; DOWNLOAD_CHUNK_BYTES];
        let mut downloaded_bytes: u64 = 0;

        loop {
            let read = reader
                .read(&mut buf)
                .context("failed while streaming update installer")?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buf[..read])
                .with_context(|| format!("failed to write to {}", dest_path.display()))?;
            downloaded_bytes += read as u64;
            on_progress(UpdateDownloadProgress {
                downloaded_bytes,
                total_bytes,
            });
        }
        writer
            .flush()
            .with_context(|| format!("failed to flush {}", dest_path.display()))?;
        Ok(())
    })();

    if let Err(err) = download_res {
        let _ = fs::remove_file(&dest_path);
        return Err(err);
    }

    if let Some(sums_asset) = &release.sha256sums_asset {
        let verify_res = (|| -> Result<()> {
            let sums_resp = ureq::get(&sums_asset.download_url)
                .set("User-Agent", &format!("AndroPlay/{APP_VERSION}"))
                .timeout(Duration::from_secs(CHECK_TIMEOUT_SECS))
                .call()
                .with_context(|| {
                    format!(
                        "failed to download checksums from {}",
                        sums_asset.download_url
                    )
                })?;
            let sums_text = sums_resp
                .into_string()
                .context("failed to read SHA256SUMS.txt")?;
            let expected = parse_sha256sums(&sums_text, file_name).with_context(|| {
                format!("checksum for '{file_name}' not found in SHA256SUMS.txt")
            })?;
            verify_file_sha256(&dest_path, &expected)
        })();

        if let Err(err) = verify_res {
            let _ = fs::remove_file(&dest_path);
            return Err(err);
        }
    }

    Ok(dest_path)
}

/// Spawns `msiexec.exe /i "<msi_path>" /passive /norestart` on Windows to install
/// the downloaded update.
pub fn launch_msi_installer(msi_path: &Path) -> Result<()> {
    if !msi_path.exists() {
        return Err(UpdaterError::MissingMetadata(format!(
            "MSI installer not found at {}",
            msi_path.display()
        )));
    }

    #[cfg(windows)]
    {
        std::process::Command::new("msiexec.exe")
            .arg("/i")
            .arg(msi_path)
            .arg("/passive")
            .arg("/norestart")
            .spawn()
            .with_context(|| format!("failed to launch msiexec.exe for {}", msi_path.display()))?;
        Ok(())
    }

    #[cfg(not(windows))]
    {
        return Err(UpdaterError::Unsupported(
            "MSI installer launch is only supported on Windows".to_string(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn parse_semver_triplet_handles_prefixes_and_suffixes() {
        assert_eq!(parse_semver_triplet("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver_triplet("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver_triplet("V12.34.56"), Some((12, 34, 56)));
        assert_eq!(parse_semver_triplet("  v2.0.1-rc.1  "), Some((2, 0, 1)));
        assert_eq!(parse_semver_triplet("3.4.5+build.42"), Some((3, 4, 5)));
        assert_eq!(
            parse_semver_triplet("v1.0.0-alpha.1+exp.sha"),
            Some((1, 0, 0))
        );

        assert_eq!(parse_semver_triplet(""), None);
        assert_eq!(parse_semver_triplet("1.2"), None);
        assert_eq!(parse_semver_triplet("1.2.3.4"), None);
        assert_eq!(parse_semver_triplet("v1.two.3"), None);
    }

    #[test]
    fn is_newer_version_compares_triplets_accurately() {
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(is_newer_version("1.2.3", "V1.2.4-rc1"));
        assert!(is_newer_version("0.2.0-rc.1", "0.2.0"));

        assert!(!is_newer_version("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("v0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
        assert!(!is_newer_version("1.0.0", "invalid"));
        assert!(!is_newer_version("invalid", "1.0.0"));
    }

    #[test]
    fn parse_github_release_json_prefers_x86_64_msi_and_extracts_checksums() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "name": "AndroPlay v0.2.0",
            "body": "Bug fixes and performance improvements.",
            "html_url": "https://github.com/houssemdub/AndroPlay/releases/tag/v0.2.0",
            "published_at": "2026-12-27T12:00:00Z",
            "assets": [
                {
                    "name": "AndroPlay-0.2.0-arm64.msi",
                    "browser_download_url": "https://example.com/arm64.msi",
                    "size": 1000
                },
                {
                    "name": "AndroPlay-0.2.0-x86_64.msi",
                    "browser_download_url": "https://example.com/x86_64.msi",
                    "size": 2048
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://example.com/SHA256SUMS.txt",
                    "size": 128
                }
            ]
        }"#;

        let info = parse_github_release_json(json).unwrap();
        assert_eq!(info.tag_name, "v0.2.0");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.name, "AndroPlay v0.2.0");
        assert_eq!(info.body, "Bug fixes and performance improvements.");
        assert_eq!(
            info.html_url,
            "https://github.com/houssemdub/AndroPlay/releases/tag/v0.2.0"
        );
        assert_eq!(info.published_at, "2026-12-27T12:00:00Z");

        let msi = info.msi_asset.expect("expected msi asset");
        assert_eq!(msi.name, "AndroPlay-0.2.0-x86_64.msi");
        assert_eq!(msi.download_url, "https://example.com/x86_64.msi");
        assert_eq!(msi.size_bytes, 2048);

        let sums = info.sha256sums_asset.expect("expected SHA256SUMS.txt");
        assert_eq!(sums.name, "SHA256SUMS.txt");
        assert_eq!(sums.size_bytes, 128);
    }

    #[test]
    fn parse_github_release_json_falls_back_to_generic_msi_and_rejects_missing_tag() {
        let json = r#"{
            "tag_name": "V0.3.0",
            "assets": [
                {
                    "name": "AndroPlay-setup.msi",
                    "browser_download_url": "https://example.com/setup.msi",
                    "size": 4096
                }
            ]
        }"#;
        let info = parse_github_release_json(json).unwrap();
        assert_eq!(info.version, "0.3.0");
        assert_eq!(info.name, "V0.3.0");
        assert_eq!(
            info.msi_asset.as_ref().map(|a| a.name.as_str()),
            Some("AndroPlay-setup.msi")
        );
        assert!(info.sha256sums_asset.is_none());

        assert!(parse_github_release_json("{}").is_err());
    }

    #[test]
    fn parse_sha256sums_matches_case_insensitively() {
        let manifest = "\
# Checksums
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  AndroPlay-0.2.0-x86_64.msi
ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789 *other.zip
short  bad.msi
";
        assert_eq!(
            parse_sha256sums(manifest, "androplay-0.2.0-x86_64.MSI"),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string())
        );
        assert_eq!(
            parse_sha256sums(manifest, "other.zip"),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string())
        );
        assert_eq!(parse_sha256sums(manifest, "bad.msi"), None);
        assert_eq!(parse_sha256sums(manifest, "missing.msi"), None);
    }

    #[test]
    fn verify_file_sha256_validates_and_rejects_mismatch() {
        let temp_dir = std::env::temp_dir().join(format!("androplay_sha256_{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();
        let file_path = temp_dir.join("payload.bin");
        fs::write(&file_path, b"abc").unwrap();

        // Standard NIST SHA-256("abc") test vector (uppercase to test case-insensitivity).
        let expected_upper = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        verify_file_sha256(&file_path, expected_upper).unwrap();

        let bad_hash = "0".repeat(64);
        assert!(verify_file_sha256(&file_path, &bad_hash).is_err());
        assert!(verify_file_sha256(&file_path, "not-a-hex").is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn launch_msi_installer_errors_when_file_missing() {
        let missing = std::env::temp_dir().join(format!("missing_{}.msi", Uuid::new_v4()));
        assert!(launch_msi_installer(&missing).is_err());
    }
}
