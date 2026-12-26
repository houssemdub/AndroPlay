//! Runtime bootstrapping helpers for AndroPlay (SDK paths, QEMU install, AVD creation).

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use androplay_core::InstanceConfig;
use anyhow::{bail, Context, Result};

use crate::backend::generate_avd_config_ini;
use crate::discovery::{default_avd_root, RuntimeDiscovery};

const WINGET_QEMU_ID: &str = "SoftwareFreedomConservancy.QEMU";

/// Returns the AndroPlay-managed Android SDK directory (`%LOCALAPPDATA%\AndroPlay\sdk`).
pub fn androplay_sdk_dir() -> PathBuf {
    let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    androplay_sdk_dir_from(local_app_data.as_deref())
}

/// Resolves the AndroPlay SDK directory from an optional `LOCALAPPDATA` base path.
pub(crate) fn androplay_sdk_dir_from(local_app_data: Option<&Path>) -> PathBuf {
    match local_app_data {
        Some(base) => base.join("AndroPlay").join("sdk"),
        None => PathBuf::from("AndroPlay").join("sdk"),
    }
}

/// Sanitizes an instance or AVD name so it only contains characters accepted by `avdmanager`
/// (`[A-Za-z0-9._-]`).
pub fn sanitize_avd_name(name: &str) -> String {
    let sanitized: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();

    if sanitized.is_empty() || sanitized.chars().all(|c| c == '.') {
        "AndroPlay_AVD".to_string()
    } else {
        sanitized
    }
}

/// Installs QEMU silently via `winget` and returns the command output on success.
pub fn install_qemu_via_winget() -> Result<String> {
    let output = Command::new("winget")
        .args([
            "install",
            "--id",
            WINGET_QEMU_ID,
            "-e",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--silent",
        ])
        .output()
        .context("failed to execute winget to install QEMU")?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let details = if !stderr.is_empty() { stderr } else { stdout };
        bail!("winget install failed ({}): {}", output.status, details);
    }

    Ok(if stdout.is_empty() {
        format!("Installed {WINGET_QEMU_ID} via winget.")
    } else {
        stdout
    })
}

/// Creates (if missing) and updates an AVD directory under `%USERPROFILE%\.android\avd\<name>.avd`,
/// writing `config.ini` from [`generate_avd_config_ini`].
///
/// Creating a new AVD requires `avdmanager.bat` in `discovery` and an installed Android system
/// image under `system-images`. Existing `.avd` directories have their `config.ini` updated
/// directly.
pub fn create_avd_if_missing(
    discovery: &RuntimeDiscovery,
    instance: &InstanceConfig,
) -> Result<PathBuf> {
    let raw_name = instance
        .avd_or_image_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&instance.name);
    let avd_name = sanitize_avd_name(raw_name);

    let avd_root = default_avd_root()
        .context("USERPROFILE environment variable is not set; cannot locate .android\\avd")?;
    let avd_dir = avd_root.join(format!("{avd_name}.avd"));

    if !avd_dir.exists() {
        let avdmanager = discovery.avdmanager_path.as_ref().context(
            "avdmanager.bat not found; install Android SDK command-line tools first",
        )?;

        let sdk_roots = candidate_sdk_roots(discovery);
        let system_image = find_installed_system_image(&sdk_roots).context(
            "no Android system image found under SDK system-images directory",
        )?;

        let mut child = Command::new(avdmanager)
            .args([
                "create",
                "avd",
                "-n",
                &avd_name,
                "-k",
                &system_image,
                "--force",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to spawn {}", avdmanager.display()))?;

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(b"no\n");
        }

        let output = child
            .wait_with_output()
            .context("failed waiting for avdmanager")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            bail!(
                "avdmanager create avd failed ({}): {}{}",
                output.status,
                stderr.trim(),
                if stderr.trim().is_empty() {
                    stdout.trim()
                } else {
                    ""
                }
            );
        }

        fs::create_dir_all(&avd_dir)
            .with_context(|| format!("failed to create AVD directory {}", avd_dir.display()))?;
    }

    let config_path = avd_dir.join("config.ini");
    let overrides = generate_avd_config_ini(instance);
    let final_ini = if config_path.is_file() {
        let existing = fs::read_to_string(&config_path).with_context(|| {
            format!(
                "failed to read existing config.ini in {}",
                avd_dir.display()
            )
        })?;
        merge_config_ini(&existing, &overrides)
    } else {
        overrides
    };

    fs::write(&config_path, final_ini).with_context(|| {
        format!(
            "failed to write config.ini in {}",
            avd_dir.display()
        )
    })?;

    Ok(avd_dir)
}

/// Merges `key=value` override lines from `overrides` into `existing` `config.ini` content,
/// preserving existing keys (such as `image.sysdir.1` and `abi.type`) that are not overridden.
pub fn merge_config_ini(existing: &str, overrides: &str) -> String {
    let mut override_entries: Vec<(&str, &str)> = Vec::new();
    let mut override_map: HashMap<&str, &str> = HashMap::new();

    for line in overrides.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((key, _)) = trimmed.split_once('=') {
            let key = key.trim();
            override_entries.push((key, trimmed));
            override_map.insert(key, trimmed);
        }
    }

    let mut seen: HashSet<&str> = HashSet::new();
    let mut result: Vec<String> = Vec::new();

    for line in existing.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with(';') {
            if let Some((key, _)) = trimmed.split_once('=') {
                let key = key.trim();
                if let Some(&new_line) = override_map.get(key) {
                    result.push(new_line.to_string());
                    seen.insert(key);
                    continue;
                }
            }
        }
        result.push(line.to_string());
    }

    for (key, new_line) in override_entries {
        if !seen.contains(key) {
            result.push(new_line.to_string());
        }
    }

    result.join("\n")
}

/// Collects candidate SDK root directories to search for installed system images.
fn candidate_sdk_roots(discovery: &RuntimeDiscovery) -> Vec<PathBuf> {
    let mut roots = vec![androplay_sdk_dir()];
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        roots.push(local.join("Android").join("Sdk"));
    }
    if let Some(avdmanager) = &discovery.avdmanager_path {
        // Typical layout: <sdk>/cmdline-tools/latest/bin/avdmanager.bat
        if let Some(sdk_root) = avdmanager
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
        {
            roots.push(sdk_root.to_path_buf());
        }
    }
    roots
}

/// Finds the first installed `system-images;<api>;<tag>;<abi>` package across `sdk_roots`.
fn find_installed_system_image(sdk_roots: &[PathBuf]) -> Option<String> {
    for root in sdk_roots {
        let sys_img_dir = root.join("system-images");
        let Ok(apis) = fs::read_dir(&sys_img_dir) else {
            continue;
        };
        for api in apis.flatten() {
            if !api.path().is_dir() {
                continue;
            }
            let Ok(tags) = fs::read_dir(api.path()) else {
                continue;
            };
            for tag in tags.flatten() {
                if !tag.path().is_dir() {
                    continue;
                }
                let Ok(abis) = fs::read_dir(tag.path()) else {
                    continue;
                };
                for abi in abis.flatten() {
                    let abi_path = abi.path();
                    if abi_path.is_dir()
                        && (abi_path.join("system.img").is_file()
                            || abi_path.join("source.properties").is_file())
                    {
                        return Some(format!(
                            "system-images;{};{};{}",
                            api.file_name().to_string_lossy(),
                            tag.file_name().to_string_lossy(),
                            abi.file_name().to_string_lossy()
                        ));
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn androplay_sdk_dir_uses_local_app_data() {
        let base = PathBuf::from(r"C:\Users\Tester\AppData\Local");
        assert_eq!(
            androplay_sdk_dir_from(Some(&base)),
            PathBuf::from(r"C:\Users\Tester\AppData\Local\AndroPlay\sdk")
        );
        assert_eq!(
            androplay_sdk_dir_from(None),
            PathBuf::from("AndroPlay").join("sdk")
        );

        let resolved = androplay_sdk_dir();
        assert!(resolved.ends_with(Path::new("AndroPlay").join("sdk")));
    }

    #[test]
    fn sanitize_avd_name_replaces_disallowed_characters() {
        assert_eq!(sanitize_avd_name("Pixel 8 Pro (API 34)"), "Pixel_8_Pro__API_34_");
        assert_eq!(sanitize_avd_name("  My-Game.AVD_01 "), "My-Game.AVD_01");
        assert_eq!(sanitize_avd_name("   "), "AndroPlay_AVD");
        assert_eq!(sanitize_avd_name("..."), "AndroPlay_AVD");
    }

    #[test]
    fn find_installed_system_image_detects_package_id() {
        let temp_dir = env::temp_dir().join(format!("androplay_sysimg_{}", uuid::Uuid::new_v4()));
        let abi_dir = temp_dir
            .join("system-images")
            .join("android-34")
            .join("google_apis")
            .join("x86_64");
        fs::create_dir_all(&abi_dir).unwrap();
        fs::write(abi_dir.join("system.img"), b"").unwrap();

        let pkg = find_installed_system_image(&[temp_dir.clone()]);
        assert_eq!(pkg.as_deref(), Some("system-images;android-34;google_apis;x86_64"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn merge_config_ini_preserves_existing_keys_and_updates_overrides() {
        let existing = "\
AvdId=Pixel_8_Pro_API_34
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=2
hw.ramSize=2048
image.sysdir.1=system-images\\android-34\\google_apis\\x86_64\\
disk.dataPartition.size=6442450944";

        let mut instance = InstanceConfig::create_preset_gaming_portrait("PixelGaming");
        instance.cpu_cores = 6;
        instance.ram_mb = 8192;
        let overrides = generate_avd_config_ini(&instance);

        let merged = merge_config_ini(existing, &overrides);
        assert!(merged.contains("image.sysdir.1=system-images\\android-34\\google_apis\\x86_64\\"));
        assert!(merged.contains("abi.type=x86_64"));
        assert!(merged.contains("hw.cpu.arch=x86_64"));
        assert!(merged.contains("disk.dataPartition.size=6442450944"));
        assert!(merged.contains("hw.cpu.ncore=6"));
        assert!(merged.contains("hw.ramSize=8192"));
        assert!(merged.contains("hw.keyboard=yes"));
        assert!(!merged.contains("hw.cpu.ncore=2"));
        assert!(!merged.contains("hw.ramSize=2048"));
    }
}
