//! Runtime and hypervisor tool discovery on Windows hosts.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const WSA_PACKAGE_PREFIX: &str = "microsoftcorporationii.windowssubsystemforandroid";

/// Discovered paths and availability flags for supported Android backends and tools.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RuntimeDiscovery {
    /// Path to `adb.exe` (Android Debug Bridge), if found.
    pub adb_path: Option<PathBuf>,
    /// Path to Android SDK `emulator.exe`, if found.
    pub android_emulator_path: Option<PathBuf>,
    /// Path to Android SDK `sdkmanager.bat`, if found.
    pub sdkmanager_path: Option<PathBuf>,
    /// Path to Android SDK `avdmanager.bat`, if found.
    pub avdmanager_path: Option<PathBuf>,
    /// Path to `qemu-system-x86_64.exe`, if found.
    pub qemu_path: Option<PathBuf>,
    /// Path to `crosvm.exe`, if found.
    pub crosvm_path: Option<PathBuf>,
    /// Whether Windows Subsystem for Android (WSA) is installed.
    pub wsa_installed: bool,
}

impl RuntimeDiscovery {
    /// Lists available Android Virtual Device (AVD) names under `%USERPROFILE%\.android\avd`.
    pub fn list_avds(&self) -> Vec<String> {
        let Some(avd_root) = default_avd_root() else {
            return Vec::new();
        };
        list_avds_in_dir(&avd_root)
    }
}

/// Returns `%USERPROFILE%\.android\avd` when `USERPROFILE` is set.
pub fn default_avd_root() -> Option<PathBuf> {
    env::var_os("USERPROFILE").map(|profile| PathBuf::from(profile).join(".android").join("avd"))
}

/// Lists `.avd` directory names (without the `.avd` suffix) inside `avd_root`.
fn list_avds_in_dir(avd_root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(avd_root) else {
        return Vec::new();
    };

    let mut avds: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.to_ascii_lowercase().ends_with(".avd") && file_name.len() > 4 {
                Some(file_name[..file_name.len() - 4].to_string())
            } else {
                None
            }
        })
        .collect();

    avds.sort();
    avds
}

/// Scans `PATH` and standard Windows installation directories for emulator runtimes.
pub fn discover_runtimes() -> RuntimeDiscovery {
    let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    discover_runtimes_with_local_app_data(local_app_data.as_deref())
}

fn discover_runtimes_with_local_app_data(local_app_data: Option<&Path>) -> RuntimeDiscovery {
    let mut adb_candidates = Vec::new();
    let mut emulator_candidates = Vec::new();
    let mut sdkmanager_candidates = Vec::new();
    let mut avdmanager_candidates = Vec::new();
    let mut crosvm_candidates = Vec::new();

    if let Some(local) = local_app_data {
        let androplay_dir = local.join("AndroPlay");
        let androplay_sdk = androplay_dir.join("sdk");
        let android_sdk = local.join("Android").join("Sdk");

        crosvm_candidates.push(androplay_dir.join("crosvm.exe"));
        crosvm_candidates.push(
            local
                .join("Google")
                .join("Play Games")
                .join("current")
                .join("emulator")
                .join("crosvm.exe"),
        );

        adb_candidates.push(androplay_sdk.join("platform-tools").join("adb.exe"));
        adb_candidates.push(android_sdk.join("platform-tools").join("adb.exe"));

        emulator_candidates.push(androplay_sdk.join("emulator").join("emulator.exe"));
        emulator_candidates.push(android_sdk.join("emulator").join("emulator.exe"));

        sdkmanager_candidates.push(
            androplay_sdk
                .join("cmdline-tools")
                .join("latest")
                .join("bin")
                .join("sdkmanager.bat"),
        );
        sdkmanager_candidates.push(
            android_sdk
                .join("cmdline-tools")
                .join("latest")
                .join("bin")
                .join("sdkmanager.bat"),
        );

        avdmanager_candidates.push(
            androplay_sdk
                .join("cmdline-tools")
                .join("latest")
                .join("bin")
                .join("avdmanager.bat"),
        );
        avdmanager_candidates.push(
            android_sdk
                .join("cmdline-tools")
                .join("latest")
                .join("bin")
                .join("avdmanager.bat"),
        );
    }
    adb_candidates.push(PathBuf::from(
        r"C:\Program Files\Google\Play Games\current\emulator\adb.exe",
    ));
    crosvm_candidates.push(PathBuf::from(
        r"C:\Program Files\Google\Play Games\current\emulator\crosvm.exe",
    ));

    let qemu_candidates = vec![PathBuf::from(
        r"C:\Program Files\qemu\qemu-system-x86_64.exe",
    )];

    let adb_path = find_executable("adb.exe", &adb_candidates);
    let android_emulator_path = find_executable("emulator.exe", &emulator_candidates);
    let sdkmanager_path = find_executable("sdkmanager.bat", &sdkmanager_candidates);
    let avdmanager_path = find_executable("avdmanager.bat", &avdmanager_candidates);
    let qemu_path = find_executable("qemu-system-x86_64.exe", &qemu_candidates);
    let crosvm_path = find_executable("crosvm.exe", &crosvm_candidates);
    let wsa_installed = local_app_data
        .map(|local| detect_wsa_in_packages(&local.join("Packages")))
        .unwrap_or(false);

    RuntimeDiscovery {
        adb_path,
        android_emulator_path,
        sdkmanager_path,
        avdmanager_path,
        qemu_path,
        crosvm_path,
        wsa_installed,
    }
}

/// Searches `PATH` first, then falls back to `extra_candidates` for an existing file.
fn find_executable(exe_name: &str, extra_candidates: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    extra_candidates.iter().find(|p| p.is_file()).cloned()
}

/// Checks whether a WSA package directory exists under the given `Packages` folder.
fn detect_wsa_in_packages(packages_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(packages_dir) else {
        return false;
    };

    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .map(|name| name.to_ascii_lowercase().starts_with(WSA_PACKAGE_PREFIX))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_wsa_matches_case_insensitively() {
        let temp_dir = env::temp_dir().join(format!("androplay_wsa_test_{}", uuid::Uuid::new_v4()));
        let packages = temp_dir.join("Packages");
        fs::create_dir_all(
            packages.join("MicrosoftCorporationII.WindowsSubsystemForAndroid_8wekyb3d8bbwe"),
        )
        .unwrap();

        assert!(detect_wsa_in_packages(&packages));
        assert!(!detect_wsa_in_packages(&temp_dir.join("Missing")));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn find_executable_returns_extra_candidate_when_present() {
        let temp_dir = env::temp_dir().join(format!("androplay_exe_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();
        let fake_exe = temp_dir.join("custom_tool_not_on_path.exe");
        fs::write(&fake_exe, b"").unwrap();

        let found = find_executable(
            "nonexistent_androplay_tool_xyz.exe",
            std::slice::from_ref(&fake_exe),
        );
        assert_eq!(found, Some(fake_exe));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn list_avds_in_dir_returns_sorted_avd_names() {
        let temp_dir = env::temp_dir().join(format!("androplay_avd_list_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(temp_dir.join("Pixel_8.avd")).unwrap();
        fs::create_dir_all(temp_dir.join("AndroPlay_Gaming.avd")).unwrap();
        fs::write(temp_dir.join("Pixel_8.ini"), b"").unwrap();
        fs::create_dir_all(temp_dir.join("unrelated_dir")).unwrap();

        let avds = list_avds_in_dir(&temp_dir);
        assert_eq!(avds, vec!["AndroPlay_Gaming", "Pixel_8"]);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn discover_runtimes_checks_androplay_sdk_dirs() {
        let temp_dir = env::temp_dir().join(format!("androplay_sdk_disc_{}", uuid::Uuid::new_v4()));
        let sdk = temp_dir.join("AndroPlay").join("sdk");
        let cmd_bin = sdk.join("cmdline-tools").join("latest").join("bin");
        fs::create_dir_all(&cmd_bin).unwrap();
        let sdkmanager = cmd_bin.join("sdkmanager.bat");
        let avdmanager = cmd_bin.join("avdmanager.bat");
        fs::write(&sdkmanager, b"").unwrap();
        fs::write(&avdmanager, b"").unwrap();

        let rt = discover_runtimes_with_local_app_data(Some(&temp_dir));
        assert_eq!(rt.sdkmanager_path, Some(sdkmanager));
        assert_eq!(rt.avdmanager_path, Some(avdmanager));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn discover_runtimes_finds_standalone_crosvm_in_androplay_dir() {
        let temp_dir =
            env::temp_dir().join(format!("androplay_crosvm_disc_{}", uuid::Uuid::new_v4()));
        let androplay_dir = temp_dir.join("AndroPlay");
        fs::create_dir_all(&androplay_dir).unwrap();
        let crosvm = androplay_dir.join("crosvm.exe");
        fs::write(&crosvm, b"").unwrap();

        let rt = discover_runtimes_with_local_app_data(Some(&temp_dir));
        assert_eq!(rt.crosvm_path, Some(crosvm));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
