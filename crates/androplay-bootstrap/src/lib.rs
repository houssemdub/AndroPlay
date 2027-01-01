//! Runtime bootstrapping helpers for AndroPlay (SDK paths, QEMU install, AVD creation).

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use androplay_core::InstanceConfig;
pub mod blissos;
pub mod error;

pub use blissos::{
    create_blank_qcow2, download_blissos_iso, extract_iso_filename, fetch_latest_blissos_release,
    find_qemu_img_exe, parse_blissos_rss, parse_sha256_hex, provision_blissos_instance,
    BlissOsRelease, ProvisionProgress, ProvisionedBlissOs, BLISSOS_RSS_URL,
};
pub use error::{BootstrapError, Result};

use error::ResultExt;

use androplay_vmm::{default_avd_root, generate_avd_config_ini, RuntimeDiscovery};

const WINGET_QEMU_ID: &str = "SoftwareFreedomConservancy.QEMU";
const WINGET_OPENVPN_ID: &str = "OpenVPNTechnologies.OpenVPN";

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

fn hide_console_window(command: &mut Command) {
    androplay_platform::apply_no_window(command);
}

fn install_winget_package(package_id: &str, label: &str) -> Result<String> {
    let mut cmd = Command::new("winget");
    cmd.args([
        "install",
        "--id",
        package_id,
        "-e",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--silent",
    ]);
    hide_console_window(&mut cmd);
    let output = cmd
        .output()
        .with_context(|| format!("failed to execute winget to install {label}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let details = if !stderr.is_empty() { stderr } else { stdout };
        return Err(BootstrapError::CommandFailed(format!(
            "winget install failed ({}): {}",
            output.status, details
        )));
    }

    Ok(if stdout.is_empty() {
        format!("Installed {package_id} via winget.")
    } else {
        stdout
    })
}

/// Installs QEMU silently via `winget` and returns the command output on success.
pub fn install_qemu_via_winget() -> Result<String> {
    install_winget_package(WINGET_QEMU_ID, "QEMU")
}

/// Installs OpenVPN TAP-Windows (`tapctl.exe`) silently via `winget`.
pub fn install_tap_driver_via_winget() -> Result<String> {
    install_winget_package(WINGET_OPENVPN_ID, "OpenVPN TAP-Windows")
}

/// Ensures a Windows TAP bridge adapter named `name` exists, installing OpenVPN TAP-Windows
/// via `winget` if `tapctl.exe` is not yet present, then creating the adapter (with UAC prompt).
pub fn ensure_tap_adapter(name: &str) -> Result<String> {
    let target = if name.trim().is_empty() {
        androplay_platform::DEFAULT_TAP_ADAPTER_NAME
    } else {
        androplay_platform::validate_adapter_name(name)?
    };

    if androplay_platform::enumerate_tap_adapters()
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(target))
    {
        return Ok(target.to_string());
    }

    if androplay_platform::find_tapctl_path().is_none() {
        install_tap_driver_via_winget()?;
    }

    Ok(androplay_platform::create_tap_adapter(target)?)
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
        let avdmanager = discovery
            .avdmanager_path
            .as_ref()
            .context("avdmanager.bat not found; install Android SDK command-line tools first")?;

        let sdk_roots = candidate_sdk_roots(discovery);
        let system_image = find_installed_system_image(&sdk_roots)
            .context("no Android system image found under SDK system-images directory")?;

        let mut cmd = Command::new(avdmanager);
        cmd.args([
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
        .stderr(Stdio::piped());
        hide_console_window(&mut cmd);
        let mut child = cmd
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
            return Err(BootstrapError::CommandFailed(format!(
                "avdmanager create avd failed ({}): {}{}",
                output.status,
                stderr.trim(),
                if stderr.trim().is_empty() {
                    stdout.trim()
                } else {
                    ""
                }
            )));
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

    fs::write(&config_path, final_ini)
        .with_context(|| format!("failed to write config.ini in {}", avd_dir.display()))?;

    Ok(avd_dir)
}

/// Clones an existing Android AVD directory and `.ini` descriptor to a new AVD name,
/// preserving installed apps, Google Play login, and userdata while skipping `.lock` files.
pub fn clone_avd_data(source_avd_name: &str, target_avd_name: &str) -> Result<PathBuf> {
    let avd_root = default_avd_root()
        .context("USERPROFILE environment variable is not set; cannot locate .android\\avd")?;
    clone_avd_data_in_root(&avd_root, source_avd_name, target_avd_name)
}

fn clone_avd_data_in_root(
    avd_root: &Path,
    source_avd_name: &str,
    target_avd_name: &str,
) -> Result<PathBuf> {
    let src_name = sanitize_avd_name(source_avd_name);
    let dst_name = sanitize_avd_name(target_avd_name);

    let src_dir = avd_root.join(format!("{src_name}.avd"));
    let dst_dir = avd_root.join(format!("{dst_name}.avd"));

    if !src_dir.is_dir() {
        return Err(BootstrapError::InvalidState(format!(
            "source AVD directory not found: {}",
            src_dir.display()
        )));
    }
    if dst_dir.exists() {
        return Err(BootstrapError::InvalidState(format!(
            "target AVD directory already exists: {}",
            dst_dir.display()
        )));
    }

    copy_dir_skipping_locks(&src_dir, &dst_dir)?;

    let src_ini = avd_root.join(format!("{src_name}.ini"));
    let dst_ini = avd_root.join(format!("{dst_name}.ini"));
    if src_ini.is_file() {
        let raw = fs::read_to_string(&src_ini)?;
        let updated = rewrite_avd_ini(&raw, &dst_dir, &dst_name);
        fs::write(&dst_ini, updated)?;
    } else {
        let ini_content = format!(
            "avd.ini.encoding=UTF-8\npath={}\npath.rel=avd\\{dst_name}.avd\ntarget=android-34\n",
            dst_dir.display()
        );
        fs::write(&dst_ini, ini_content)?;
    }

    let dst_cfg = dst_dir.join("config.ini");
    if dst_cfg.is_file() {
        let raw = fs::read_to_string(&dst_cfg)?;
        let merged = merge_config_ini(
            &raw,
            &format!("AvdId = {dst_name}\navd.ini.displayname = {dst_name}"),
        );
        fs::write(&dst_cfg, merged)?;
    }

    Ok(dst_dir)
}

fn copy_dir_skipping_locks(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.ends_with(".lock") {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        if src_path.is_dir() {
            copy_dir_skipping_locks(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn rewrite_avd_ini(raw: &str, dst_dir: &Path, dst_name: &str) -> String {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("path=") {
            out.push(format!("path={}", dst_dir.display()));
        } else if trimmed.starts_with("path.rel=") {
            out.push(format!("path.rel=avd\\{dst_name}.avd"));
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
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

/// Creates a linked QCOW2 overlay disk backed by `base_qcow2` using `qemu-img`.
///
/// Validates that `base_qcow2` exists, ensures `overlay_qcow2`'s parent directory exists,
/// and invokes `qemu-img create -f qcow2 -F qcow2 -b <base> <overlay>`.
pub fn create_linked_clone_qcow2(
    base_qcow2: &Path,
    overlay_qcow2: &Path,
    qemu_img_exe: Option<&Path>,
) -> Result<()> {
    if !base_qcow2.exists() {
        return Err(BootstrapError::InvalidState(format!(
            "base qcow2 image not found: {}",
            base_qcow2.display()
        )));
    }

    if let Some(parent) = overlay_qcow2.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!(
                    "failed to create overlay parent directory {}",
                    parent.display()
                )
            })?;
        }
    }

    let exe = qemu_img_exe
        .context("qemu-img.exe not found; install QEMU to create linked qcow2 clones")?;

    let mut cmd = Command::new(exe);
    cmd.arg("create")
        .arg("-f")
        .arg("qcow2")
        .arg("-F")
        .arg("qcow2")
        .arg("-b")
        .arg(base_qcow2)
        .arg(overlay_qcow2);
    hide_console_window(&mut cmd);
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
        assert_eq!(
            sanitize_avd_name("Pixel 8 Pro (API 34)"),
            "Pixel_8_Pro__API_34_"
        );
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

        let pkg = find_installed_system_image(std::slice::from_ref(&temp_dir));
        assert_eq!(
            pkg.as_deref(),
            Some("system-images;android-34;google_apis;x86_64")
        );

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

    #[test]
    fn clone_avd_data_in_root_copies_files_skips_locks_and_updates_ini() {
        let tmp = std::env::temp_dir().join(format!("androplay_avd_clone_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("Base_AVD.avd");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("userdata-qemu.img"), b"user-data").unwrap();
        fs::write(src_dir.join("hardware-qemu.ini.lock"), b"lock").unwrap();
        fs::write(
            src_dir.join("config.ini"),
            "AvdId=Base_AVD\nhw.cpu.ncore=6\n",
        )
        .unwrap();
        fs::write(
            tmp.join("Base_AVD.ini"),
            format!(
                "avd.ini.encoding=UTF-8\npath={}\npath.rel=avd\\Base_AVD.avd\n",
                src_dir.display()
            ),
        )
        .unwrap();

        let dst_dir = clone_avd_data_in_root(&tmp, "Base_AVD", "Cloned AVD").unwrap();
        assert!(dst_dir.join("userdata-qemu.img").is_file());
        assert!(!dst_dir.join("hardware-qemu.ini.lock").exists());

        let dst_ini = fs::read_to_string(tmp.join("Cloned_AVD.ini")).unwrap();
        assert!(dst_ini.contains("path.rel=avd\\Cloned_AVD.avd"));

        let dst_cfg = fs::read_to_string(dst_dir.join("config.ini")).unwrap();
        assert!(dst_cfg.contains("AvdId = Cloned_AVD"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn create_linked_clone_qcow2_errors_on_missing_base_or_qemu_img() {
        let tmp = env::temp_dir().join(format!("androplay_qcow2_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let missing_base = tmp.join("missing.qcow2");
        let overlay = tmp.join("nested").join("overlay.qcow2");

        let err_base = create_linked_clone_qcow2(&missing_base, &overlay, None).unwrap_err();
        assert!(err_base.to_string().contains("base qcow2 image not found"));

        let base = tmp.join("base.qcow2");
        fs::write(&base, b"qcow2-stub").unwrap();
        let err_exe = create_linked_clone_qcow2(&base, &overlay, None).unwrap_err();
        assert!(err_exe.to_string().contains("qemu-img.exe not found"));
        assert!(overlay.parent().unwrap().is_dir());

        let _ = fs::remove_dir_all(&tmp);
    }
}
