//! Autonomous BlissOS x86_64 GApps ISO discovery, verified download, QCOW2 provisioning,
//! and ready-to-launch `QemuWhpx` instance creation.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use androplay_core::{AppConfig, BackendKind, FpsCap, GpuBackend, InstanceConfig, Orientation};
use androplay_vmm::{discover_runtimes, RuntimeDiscovery};
use sha2::{Digest, Sha256};

use crate::error::{BootstrapError, Result, ResultExt};
use crate::{install_qemu_via_winget, sanitize_avd_name};

/// Official BlissOS 16 x86_64 GApps Generic RSS feed on SourceForge.
pub const BLISSOS_RSS_URL: &str =
    "https://sourceforge.net/projects/blissos-x86/rss?path=/Official/BlissOS16/Gapps/Generic";

/// Discovered BlissOS ISO release metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlissOsRelease {
    /// Clean `.iso` filename (e.g. `Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso`).
    pub filename: String,
    /// Direct HTTPS download URL for the `.iso`.
    pub iso_url: String,
    /// Optional HTTPS download URL for the `.iso.sha256` checksum file.
    pub sha256_url: Option<String>,
}

/// Progress update emitted during autonomous BlissOS provisioning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProvisionProgress {
    /// Human-readable phase message (e.g., installing QEMU, creating disk).
    Stage(String),
    /// ISO download progress `(downloaded_bytes, total_bytes)`.
    Downloading {
        filename: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    /// Verifying SHA-256 checksum of the downloaded ISO.
    Verifying(String),
}

/// Result of an autonomous BlissOS provisioning run.
#[derive(Debug, Clone)]
pub struct ProvisionedBlissOs {
    /// Ready-to-launch `QemuWhpx` [`InstanceConfig`] wired to the disk and ISO.
    pub instance: InstanceConfig,
    /// Path to the cached BlissOS `.iso` file.
    pub iso_path: PathBuf,
    /// Path to the sparse `.qcow2` virtual disk.
    pub disk_path: PathBuf,
    /// Whether the ISO was newly downloaded (`false` if reused from local cache).
    pub downloaded_iso: bool,
}

/// Parses a SourceForge BlissOS RSS XML feed and returns the newest x86_64 GApps `.iso` release.
pub fn parse_blissos_rss(xml: &str) -> Option<BlissOsRelease> {
    let mut iso_url: Option<String> = None;
    let mut filename: Option<String> = None;
    let mut sha_urls: Vec<String> = Vec::new();

    for segment in xml.split("<link>") {
        let Some((raw_link, _)) = segment.split_once("</link>") else {
            continue;
        };
        let link = raw_link.trim();
        if !link.starts_with("https://") {
            continue;
        }
        let lower = link.to_ascii_lowercase();
        if lower.contains(".iso.sha256") {
            sha_urls.push(link.to_string());
        } else if iso_url.is_none()
            && lower.contains(".iso")
            && !lower.contains(".sha256")
            && !lower.contains(".md5")
            && !lower.contains(".asc")
        {
            if let Some(name) = extract_iso_filename(link) {
                filename = Some(name);
                iso_url = Some(link.to_string());
            }
        }
    }

    let iso_url = iso_url?;
    let filename = filename?;
    let sha_needle = format!("{filename}.sha256").to_ascii_lowercase();
    let sha256_url = sha_urls
        .into_iter()
        .find(|u| u.to_ascii_lowercase().contains(&sha_needle));

    Some(BlissOsRelease {
        filename,
        iso_url,
        sha256_url,
    })
}

/// Extracts a safe `.iso` filename from a direct or SourceForge `/download` URL.
pub fn extract_iso_filename(url: &str) -> Option<String> {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let trimmed = without_query
        .strip_suffix("/download")
        .unwrap_or(without_query);
    let segment = trimmed.rsplit('/').next()?.trim();
    if segment.is_empty()
        || !segment.to_ascii_lowercase().ends_with(".iso")
        || segment.contains("..")
        || segment.contains('\\')
    {
        return None;
    }
    Some(segment.to_string())
}

/// Parses a `.sha256` file (`<64-hex>  <filename>`) and returns the lowercase hex digest.
pub fn parse_sha256_hex(content: &str) -> Option<String> {
    for token in content.split_whitespace() {
        let trimmed = token.trim();
        if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(trimmed.to_ascii_lowercase());
        }
    }
    None
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(120))
        .user_agent("AndroPlay/0.1 (Windows; +https://github.com/houssemdub/AndroPlay)")
        .build()
}

/// Fetches the latest official BlissOS 16 x86_64 GApps ISO metadata from SourceForge RSS.
pub fn fetch_latest_blissos_release() -> Result<BlissOsRelease> {
    let resp = http_agent()
        .get(BLISSOS_RSS_URL)
        .call()
        .map_err(|err| BootstrapError::CommandFailed(format!("failed to query BlissOS feed: {err}")))?;
    let xml = resp
        .into_string()
        .with_context(|| "failed to read BlissOS RSS response body".to_string())?;
    parse_blissos_rss(&xml).ok_or_else(|| {
        BootstrapError::InvalidState(
            "could not find a BlissOS x86_64 GApps .iso link in official SourceForge feed"
                .to_string(),
        )
    })
}

/// Locates `qemu-img.exe` next to `discovery.qemu_path`, in `C:\Program Files\qemu`, or on `PATH`.
pub fn find_qemu_img_exe(discovery: &RuntimeDiscovery) -> Option<PathBuf> {
    if let Some(qemu) = &discovery.qemu_path {
        if let Some(dir) = qemu.parent() {
            let candidate = dir.join("qemu-img.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let default = PathBuf::from(r"C:\Program Files\qemu\qemu-img.exe");
    if default.is_file() {
        return Some(default);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("qemu-img.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Creates a blank sparse QCOW2 virtual disk (`qemu-img create -f qcow2 <path> <size_gb>G`).
/// No-ops and returns `Ok(())` if `disk_path` already exists.
pub fn create_blank_qcow2(
    disk_path: &Path,
    size_gb: u32,
    qemu_img_exe: Option<&Path>,
) -> Result<()> {
    if disk_path.is_file() {
        return Ok(());
    }
    if let Some(parent) = disk_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create disk directory {}", parent.display())
            })?;
        }
    }
    let exe = qemu_img_exe
        .context("qemu-img.exe not found; install QEMU to create virtual disks")?;
    let size_arg = format!("{}G", size_gb.clamp(8, 512));

    let mut cmd = Command::new(exe);
    cmd.args(["create", "-f", "qcow2"])
        .arg(disk_path)
        .arg(&size_arg);
    androplay_platform::apply_no_window(&mut cmd);

    let output = cmd
        .output()
        .with_context(|| format!("failed to execute {}", exe.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(BootstrapError::CommandFailed(format!(
            "qemu-img create failed ({}): {}",
            output.status, detail
        )));
    }
    Ok(())
}

/// Downloads a BlissOS `.iso` into `iso_dir` (reusing cached file if already present),
/// verifies SHA-256 when `release.sha256_url` is available, and reports progress.
pub fn download_blissos_iso<F>(
    release: &BlissOsRelease,
    iso_dir: &Path,
    mut on_progress: F,
) -> Result<(PathBuf, bool)>
where
    F: FnMut(ProvisionProgress),
{
    if !release.iso_url.starts_with("https://") {
        return Err(BootstrapError::InvalidState(format!(
            "refusing non-HTTPS ISO URL: {}",
            release.iso_url
        )));
    }

    fs::create_dir_all(iso_dir)
        .with_context(|| format!("failed to create ISO cache directory {}", iso_dir.display()))?;

    let dest_path = iso_dir.join(&release.filename);
    if dest_path
        .metadata()
        .map(|m| m.is_file() && m.len() > 64 * 1024 * 1024)
        .unwrap_or(false)
    {
        return Ok((dest_path, false));
    }

    let agent = http_agent();
    let expected_sha = release.sha256_url.as_deref().and_then(|sha_url| {
        agent
            .get(sha_url)
            .call()
            .ok()
            .and_then(|r| r.into_string().ok())
            .and_then(|body| parse_sha256_hex(&body))
    });

    let resp = agent.get(&release.iso_url).call().map_err(|err| {
        BootstrapError::CommandFailed(format!("failed to download {}: {err}", release.iso_url))
    })?;
    let total_bytes = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());

    let part_path = iso_dir.join(format!("{}.part", release.filename));
    let mut file = File::create(&part_path)
        .with_context(|| format!("failed to create {}", part_path.display()))?;
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_report: u64 = 0;

    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => {
                let _ = fs::remove_file(&part_path);
                return Err(err)
                    .with_context(|| format!("download interrupted for {}", release.filename));
            }
        };
        if let Err(err) = file.write_all(&buf[..n]) {
            let _ = fs::remove_file(&part_path);
            return Err(err).with_context(|| format!("failed writing {}", part_path.display()));
        }
        hasher.update(&buf[..n]);
        downloaded += n as u64;

        if downloaded.saturating_sub(last_report) >= 2 * 1024 * 1024
            || total_bytes.is_some_and(|t| downloaded >= t)
        {
            last_report = downloaded;
            on_progress(ProvisionProgress::Downloading {
                filename: release.filename.clone(),
                downloaded_bytes: downloaded,
                total_bytes,
            });
        }
    }
    file.flush()
        .with_context(|| format!("failed flushing {}", part_path.display()))?;
    drop(file);

    if let Some(expected) = expected_sha {
        on_progress(ProvisionProgress::Verifying(release.filename.clone()));
        let actual = format!("{:x}", hasher.finalize());
        if actual != expected {
            let _ = fs::remove_file(&part_path);
            return Err(BootstrapError::InvalidState(format!(
                "SHA-256 mismatch for {} (expected {expected}, got {actual})",
                release.filename
            )));
        }
    }

    fs::rename(&part_path, &dest_path).with_context(|| {
        format!(
            "failed to commit downloaded ISO {} to {}",
            part_path.display(),
            dest_path.display()
        )
    })?;

    Ok((dest_path, true))
}

/// Autonomously provisions everything required to run BlissOS on `QemuWhpx`:
/// 1. Ensures QEMU (`qemu-system-x86_64.exe` + `qemu-img.exe`) is installed (via `winget` if absent).
/// 2. Downloads & SHA-256 verifies the latest official BlissOS 16 x86_64 GApps `.iso` (or uses `iso_override_url`).
/// 3. Creates a sparse `disk_gb` QCOW2 virtual disk.
/// 4. Returns a ready-to-launch `QemuWhpx` [`InstanceConfig`].
pub fn provision_blissos_instance<F>(
    name: &str,
    disk_gb: u32,
    iso_override_url: Option<&str>,
    mut on_progress: F,
) -> Result<ProvisionedBlissOs>
where
    F: FnMut(ProvisionProgress),
{
    let clean_name = if name.trim().is_empty() {
        "BlissOS 16"
    } else {
        name.trim()
    };

    on_progress(ProvisionProgress::Stage(
        "Checking QEMU WHPX runtime...".to_string(),
    ));
    let mut discovery = discover_runtimes();
    if discovery.qemu_path.is_none() || find_qemu_img_exe(&discovery).is_none() {
        on_progress(ProvisionProgress::Stage(
            "Installing QEMU via winget...".to_string(),
        ));
        install_qemu_via_winget()?;
        discovery = discover_runtimes();
    }
    let qemu_img = find_qemu_img_exe(&discovery)
        .context("qemu-img.exe was not found even after QEMU installation")?;

    let release = match iso_override_url.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => {
            let filename = extract_iso_filename(url).ok_or_else(|| {
                BootstrapError::InvalidState(format!(
                    "ISO override URL must end with a valid .iso filename: {url}"
                ))
            })?;
            BlissOsRelease {
                filename,
                iso_url: url.to_string(),
                sha256_url: None,
            }
        }
        None => {
            on_progress(ProvisionProgress::Stage(
                "Discovering latest BlissOS 16 GApps ISO...".to_string(),
            ));
            fetch_latest_blissos_release()?
        }
    };

    let data_dir = AppConfig::default_data_dir();
    let iso_dir = data_dir.join("cache").join("isos");
    on_progress(ProvisionProgress::Stage(format!(
        "Preparing {}...",
        release.filename
    )));
    let (iso_path, downloaded_iso) = download_blissos_iso(&release, &iso_dir, &mut on_progress)?;

    let disk_name = sanitize_avd_name(clean_name).to_ascii_lowercase();
    let disk_path = data_dir
        .join("instances")
        .join(format!("{disk_name}.qcow2"));
    on_progress(ProvisionProgress::Stage(format!(
        "Creating {} GB sparse QCOW2 disk...",
        disk_gb.clamp(8, 512)
    )));
    create_blank_qcow2(&disk_path, disk_gb, Some(&qemu_img))?;

    let mut instance = InstanceConfig::create_preset_gaming_portrait(clean_name);
    instance.backend = BackendKind::QemuWhpx;
    instance.gpu = GpuBackend::VirtioGpu;
    instance.width = 1600;
    instance.height = 900;
    instance.dpi = 240;
    instance.orientation = Orientation::Landscape;
    instance.cpu_cores = 6;
    instance.ram_mb = 8192;
    instance.disk_gb = disk_gb.clamp(8, 512);
    instance.fps_cap = FpsCap::Fps60;
    instance.vsync = true;
    instance.avd_or_image_path = Some(disk_path.to_string_lossy().into_owned());
    instance.boot_iso_path = Some(iso_path.to_string_lossy().into_owned());

    Ok(ProvisionedBlissOs {
        instance,
        iso_path,
        disk_path,
        downloaded_iso,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_blissos_rss_extracts_iso_and_matching_sha256() {
        let sample = r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0"><channel>
  <item>
    <title>Changelog</title>
    <link>https://sourceforge.net/projects/blissos-x86/files/Official/BlissOS16/Gapps/Generic/Changelog-Bliss-v16.9.7.txt/download</link>
  </item>
  <item>
    <title>SHA256</title>
    <link>https://sourceforge.net/projects/blissos-x86/files/Official/BlissOS16/Gapps/Generic/Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso.sha256/download</link>
  </item>
  <item>
    <title>ISO</title>
    <link>https://sourceforge.net/projects/blissos-x86/files/Official/BlissOS16/Gapps/Generic/Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso/download</link>
  </item>
</channel></rss>"#;

        let rel = parse_blissos_rss(sample).expect("should parse BlissOS release");
        assert_eq!(
            rel.filename,
            "Bliss-v16.9.7-x86_64-OFFICIAL-gapps-20241011.iso"
        );
        assert!(rel.iso_url.ends_with(".iso/download"));
        assert!(rel
            .sha256_url
            .as_deref()
            .unwrap()
            .ends_with(".iso.sha256/download"));
    }

    #[test]
    fn extract_iso_filename_rejects_traversal_and_non_iso() {
        assert_eq!(
            extract_iso_filename("https://example.com/files/Bliss-16.iso/download").as_deref(),
            Some("Bliss-16.iso")
        );
        assert_eq!(
            extract_iso_filename("https://example.com/files/Bliss-16.iso?v=1").as_deref(),
            Some("Bliss-16.iso")
        );
        assert_eq!(extract_iso_filename("https://example.com/files/readme.txt"), None);
        assert_eq!(extract_iso_filename("https://example.com/..evil.iso"), None);
    }

    #[test]
    fn parse_sha256_hex_extracts_64_hex_digest() {
        let digest = "a".repeat(64);
        assert_eq!(
            parse_sha256_hex(&format!("{digest}  Bliss-16.iso\n")).as_deref(),
            Some(digest.as_str())
        );
        assert_eq!(parse_sha256_hex("not-a-hash"), None);
    }

    #[test]
    fn create_blank_qcow2_skips_existing_and_errors_without_qemu_img() {
        let tmp = std::env::temp_dir().join(format!("androplay_blank_qcow2_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let existing = tmp.join("existing.qcow2");
        fs::write(&existing, b"already-here").unwrap();
        create_blank_qcow2(&existing, 64, None).unwrap();

        let missing = tmp.join("new.qcow2");
        let err = create_blank_qcow2(&missing, 64, None).unwrap_err();
        assert!(err.to_string().contains("qemu-img.exe not found"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
