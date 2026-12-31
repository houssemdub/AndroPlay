//! Streaming package downloader, SHA-256 verifier, and APK/XAPK ADB installer.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::{bail, Result, ResultExt};
use androplay_adb::AdbClient;
use sha2::{Digest, Sha256};
use tracing::{debug, info};
use uuid::Uuid;
use zip::ZipArchive;

const USER_AGENT: &str = "AndroPlay/0.1";
const CHUNK_SIZE: usize = 64 * 1024;
const MAX_XAPK_ENTRY_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB per entry
const MAX_XAPK_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024; // 8 GiB total

fn build_http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30))
        .build()
}

fn validate_http_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("unsupported URL scheme (expected http:// or https://): {url}");
    }
    Ok(())
}

/// Progress snapshot emitted during a streaming file download.
#[derive(Debug, Clone, Copy)]
pub struct DownloadProgress {
    /// Total bytes written to disk so far.
    pub downloaded_bytes: u64,
    /// Expected total bytes from `Content-Length`, if provided by the server.
    pub total_bytes: Option<u64>,
    /// Current average transfer rate in megabytes per second (MiB/s).
    pub speed_mb_s: f64,
}

/// Extracted contents of an `.xapk`, `.apkm`, or `.zip` Android bundle.
#[derive(Debug, Clone)]
pub struct ExtractedBundle {
    /// All `.apk` files found inside the archive.
    pub apks: Vec<PathBuf>,
    /// OBB data files paired with their target device path (`/sdcard/Android/obb/...`).
    pub obb_files: Vec<(PathBuf, String)>,
}

/// Downloads `url` to `dest_path` in 64 KiB chunks, reporting progress and honoring `cancel`.
pub fn download_file_with_progress<F>(
    url: &str,
    dest_path: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(DownloadProgress),
{
    if cancel.load(Ordering::Relaxed) {
        bail!("download cancelled before start");
    }
    validate_http_url(url)?;

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create download directory {}", parent.display()))?;
    }

    let part_path = dest_path.with_extension(format!(
        "{}.part",
        dest_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("tmp")
    ));

    debug!(url = %url, dest = %dest_path.display(), "starting download");
    let response = build_http_agent()
        .get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("failed to GET {url}"))?;

    let total_bytes = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());

    let mut reader = response.into_reader();
    let file = File::create(&part_path)
        .with_context(|| format!("failed to create temp file {}", part_path.display()))?;
    let mut writer = BufWriter::with_capacity(CHUNK_SIZE, file);

    let start = Instant::now();
    let mut downloaded_bytes: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE];

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            let _ = fs::remove_file(&part_path);
            bail!("download cancelled");
        }

        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => {
                drop(writer);
                let _ = fs::remove_file(&part_path);
                return Err(err).with_context(|| format!("error reading stream from {url}"));
            }
        };

        if let Err(err) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = fs::remove_file(&part_path);
            return Err(err).with_context(|| format!("error writing to {}", part_path.display()));
        }

        downloaded_bytes += n as u64;
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        let speed_mb_s = (downloaded_bytes as f64 / (1024.0 * 1024.0)) / elapsed;

        on_progress(DownloadProgress {
            downloaded_bytes,
            total_bytes,
            speed_mb_s,
        });
    }

    if let Err(err) = writer.flush() {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(err).with_context(|| format!("failed to flush {}", part_path.display()));
    }
    drop(writer);
    fs::rename(&part_path, dest_path).with_context(|| {
        let _ = fs::remove_file(&part_path);
        format!(
            "failed to move {} into {}",
            part_path.display(),
            dest_path.display()
        )
    })?;
    info!(bytes = downloaded_bytes, dest = %dest_path.display(), "download complete");
    Ok(dest_path.to_path_buf())
}

/// Verifies that the SHA-256 digest of `path` matches `expected_hex` (case-insensitive).
pub fn verify_sha256(path: &Path, expected_hex: &str) -> Result<()> {
    let expected_norm = expected_hex.trim().to_ascii_lowercase();
    if expected_norm.len() != 64 || !expected_norm.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid expected SHA-256 hex digest: '{expected_hex}'");
    }

    let mut file = File::open(path)
        .with_context(|| format!("failed to open {} for SHA-256 verification", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; CHUNK_SIZE];

    loop {
        let n = file
            .read(&mut buf)
            .with_context(|| format!("failed to read {} for SHA-256", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }

    let digest = hasher.finalize();
    let actual_hex = format!("{digest:x}");

    if actual_hex != expected_norm {
        bail!(
            "SHA-256 mismatch for {}: expected {expected_norm}, got {actual_hex}",
            path.display()
        );
    }

    Ok(())
}

/// Extracts `.apk` files and `Android/obb/` assets from an `.xapk`/`.apkm`/`.zip` archive into `extract_dir`.
pub fn extract_xapk_bundle(bundle_path: &Path, extract_dir: &Path) -> Result<ExtractedBundle> {
    let file = File::open(bundle_path)
        .with_context(|| format!("failed to open bundle {}", bundle_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("failed to read zip archive {}", bundle_path.display()))?;

    fs::create_dir_all(extract_dir).with_context(|| {
        format!(
            "failed to create extraction directory {}",
            extract_dir.display()
        )
    })?;

    let mut apks = Vec::new();
    let mut obb_files = Vec::new();
    let mut total_extracted: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .with_context(|| format!("failed to read zip entry #{idx}"))?;
        let Some(rel_path) = entry.enclosed_name() else {
            bail!(
                "unsafe archive entry path in {} at index #{idx}",
                bundle_path.display()
            );
        };

        let out_path = extract_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out_file = File::create(&out_path)
            .with_context(|| format!("failed to create extracted file {}", out_path.display()))?;
        let copied = io::copy(
            &mut entry.by_ref().take(MAX_XAPK_ENTRY_BYTES + 1),
            &mut out_file,
        )
        .with_context(|| format!("failed to extract {}", rel_path.display()))?;
        if copied > MAX_XAPK_ENTRY_BYTES {
            bail!(
                "archive entry {} exceeds maximum allowed size ({} bytes)",
                rel_path.display(),
                MAX_XAPK_ENTRY_BYTES
            );
        }
        total_extracted = total_extracted.saturating_add(copied);
        if total_extracted > MAX_XAPK_TOTAL_BYTES {
            bail!(
                "extracted bundle {} exceeds maximum total size ({} bytes)",
                bundle_path.display(),
                MAX_XAPK_TOTAL_BYTES
            );
        }

        let rel_norm = rel_path.to_string_lossy().replace('\\', "/");
        let lower_norm = rel_norm.to_ascii_lowercase();

        if lower_norm.ends_with(".apk") {
            apks.push(out_path);
        } else if lower_norm.starts_with("android/obb/") {
            let remote = format!("/sdcard/{rel_norm}");
            obb_files.push((out_path, remote));
        }
    }

    Ok(ExtractedBundle { apks, obb_files })
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Installs an `.apk`, `.xapk`, `.apkm`, or `.zip` bundle onto an Android device via `adb`.
pub fn install_bundle_via_adb(
    client: &AdbClient,
    serial: &str,
    bundle_path: &Path,
) -> Result<String> {
    let ext = bundle_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match ext.as_str() {
        "apk" => client.install_apk(serial, bundle_path).map_err(Into::into),
        "xapk" | "apkm" | "zip" => {
            let temp_dir = std::env::temp_dir().join(format!(
                "androplay_xapk_{}_{}",
                std::process::id(),
                Uuid::new_v4()
            ));
            let _guard = TempDirGuard(temp_dir.clone());

            let extracted = extract_xapk_bundle(bundle_path, &temp_dir)?;
            if extracted.apks.is_empty() {
                bail!(
                    "no .apk files found inside bundle {}",
                    bundle_path.display()
                );
            }

            let mut output = client.install_multiple_apks(serial, &extracted.apks)?;
            for (local_obb, remote_obb) in &extracted.obb_files {
                if let Some((parent, _)) = remote_obb.rsplit_once('/') {
                    if !parent.is_empty() && !parent.contains('\'') {
                        let _ = client.shell(serial, &format!("mkdir -p '{parent}'"));
                    }
                }
                let push_out = client.push_path(serial, local_obb, remote_obb)?;
                if !push_out.is_empty() {
                    output.push('\n');
                    output.push_str(&push_out);
                }
            }

            Ok(output)
        }
        other => bail!(
            "unsupported bundle extension '.{other}' for {}",
            bundle_path.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn unique_temp_path(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "androplay_test_{}_{}_{}",
            std::process::id(),
            nanos,
            name
        ))
    }

    #[test]
    fn verify_sha256_valid_and_mismatch() {
        let path = unique_temp_path("sha_test.bin");
        fs::write(&path, b"hello androplay").expect("write temp file");

        // echo -n "hello androplay" | sha256sum
        let mut hasher = Sha256::new();
        hasher.update(b"hello androplay");
        let expected = format!("{:x}", hasher.finalize());

        assert!(verify_sha256(&path, &expected).is_ok());
        assert!(verify_sha256(&path, &expected.to_ascii_uppercase()).is_ok());
        assert!(verify_sha256(
            &path,
            "0000000000000000000000000000000000000000000000000000000000000000"
        )
        .is_err());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn extract_xapk_bundle_extracts_apks_and_obb() {
        let zip_path = unique_temp_path("bundle.xapk");
        let extract_dir = unique_temp_path("extract_out");

        {
            let file = File::create(&zip_path).expect("create zip");
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default();

            zip.start_file("base.apk", options).expect("start base.apk");
            zip.write_all(b"dummy-base-apk").expect("write base.apk");

            zip.start_file("config.arm64_v8a.apk", options)
                .expect("start split.apk");
            zip.write_all(b"dummy-split-apk").expect("write split.apk");

            zip.start_file(
                "Android/obb/com.example.game/main.1.com.example.game.obb",
                options,
            )
            .expect("start obb");
            zip.write_all(b"dummy-obb-data").expect("write obb");

            zip.finish().expect("finish zip");
        }

        let extracted = extract_xapk_bundle(&zip_path, &extract_dir).expect("extract xapk");
        assert_eq!(extracted.apks.len(), 2);
        assert!(extracted.apks.iter().all(|p| p.exists()));
        assert_eq!(extracted.obb_files.len(), 1);
        assert_eq!(
            extracted.obb_files[0].1,
            "/sdcard/Android/obb/com.example.game/main.1.com.example.game.obb"
        );
        assert!(extracted.obb_files[0].0.exists());

        let _ = fs::remove_file(&zip_path);
        let _ = fs::remove_dir_all(&extract_dir);
    }
}
