//! Host readiness diagnostics ("doctor") for AndroPlay virtualization and runtimes.

use std::env;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use androplay_platform::HostHardwareInfo;
use serde::{Deserialize, Serialize};
use sysinfo::Disks;

use crate::discovery::RuntimeDiscovery;

const MIN_DISCRETE_VRAM_MB: u64 = 2048;
const DISK_PASS_BYTES: u64 = 15 * 1024 * 1024 * 1024;
const DISK_WARN_BYTES: u64 = 5 * 1024 * 1024 * 1024;
const RAM_PASS_MB: u64 = 6144;
const RAM_WARN_MB: u64 = 2048;
const ADB_PORT_ADDR: &str = "127.0.0.1:5037";

/// Outcome severity of a single host diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStatus {
    /// Requirement is satisfied.
    Pass,
    /// Degraded or partial support; AndroPlay may still run with limitations.
    Warn,
    /// Critical requirement is missing or failing.
    Fail,
}

/// Result of a single host readiness check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheck {
    /// Stable machine-readable identifier (e.g., `"whpx"`, `"gpu_dxgi"`).
    pub id: String,
    /// Human-readable check title.
    pub title: String,
    /// Check outcome status.
    pub status: CheckStatus,
    /// Diagnostic detail describing what was observed.
    pub detail: String,
    /// Optional actionable remediation hint when status is not `Pass`.
    pub fix_hint: Option<String>,
}

/// Aggregated report of all host readiness checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    /// Ordered list of executed diagnostic checks.
    pub checks: Vec<DoctorCheck>,
    /// Number of checks with [`CheckStatus::Pass`].
    pub passed: usize,
    /// Number of checks with [`CheckStatus::Warn`].
    pub warned: usize,
    /// Number of checks with [`CheckStatus::Fail`].
    pub failed: usize,
}

impl DoctorReport {
    /// Builds a [`DoctorReport`] from a list of checks, computing summary counts.
    pub fn from_checks(checks: Vec<DoctorCheck>) -> Self {
        let mut passed = 0;
        let mut warned = 0;
        let mut failed = 0;
        for check in &checks {
            match check.status {
                CheckStatus::Pass => passed += 1,
                CheckStatus::Warn => warned += 1,
                CheckStatus::Fail => failed += 1,
            }
        }
        Self {
            checks,
            passed,
            warned,
            failed,
        }
    }

    /// Returns `true` when no checks failed (`self.failed == 0`).
    pub fn is_healthy(&self) -> bool {
        self.failed == 0
    }
}

/// Runs the full suite of host readiness checks against hardware and runtime discovery state.
pub fn run_doctor(hw: &HostHardwareInfo, runtimes: &RuntimeDiscovery) -> DoctorReport {
    let disks = Disks::new_with_refreshed_list();
    let local_app_data = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from(r"C:\"));

    let checks = vec![
        check_whpx(hw),
        check_gpu_dxgi(hw),
        check_disk_space(&local_app_data, &disks),
        check_runtimes(runtimes),
        check_adb_port(),
        check_ram_headroom(hw),
        check_avd_smoothness(hw),
    ];

    DoctorReport::from_checks(checks)
}

fn check_avd_smoothness(hw: &HostHardwareInfo) -> DoctorCheck {
    let Some(avd_root) = crate::discovery::default_avd_root() else {
        return DoctorCheck {
            id: "avd_smoothness".to_string(),
            title: "AVD Graphics & VSync Tuning".to_string(),
            status: CheckStatus::Pass,
            detail: "No AVD directory configured yet.".to_string(),
            fix_hint: None,
        };
    };
    check_avd_smoothness_in_dir(&avd_root, hw.primary_refresh_hz)
}

pub(crate) fn check_avd_smoothness_in_dir(avd_root: &Path, host_refresh_hz: u32) -> DoctorCheck {
    let mut legacy_pipe = Vec::new();
    let mut vsync_mismatch = Vec::new();
    let mut scanned = 0usize;

    if let Ok(entries) = std::fs::read_dir(avd_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !path.is_dir() || !name.to_ascii_lowercase().ends_with(".avd") {
                continue;
            }
            let ini_path = path.join("config.ini");
            let Ok(content) = std::fs::read_to_string(&ini_path) else {
                continue;
            };
            scanned += 1;
            let avd_label = &name[..name.len() - 4];
            for line in content.lines() {
                let trimmed = line.trim();
                if let Some((k, v)) = trimmed.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    if key == "hw.gltransport" && val.eq_ignore_ascii_case("asg") {
                        legacy_pipe.push(avd_label.to_string());
                    } else if key == "hw.lcd.vsync" && host_refresh_hz > 0 {
                        if let Ok(vsync) = val.parse::<u32>() {
                            let aligned = vsync == host_refresh_hz
                                || (vsync > host_refresh_hz && vsync.is_multiple_of(host_refresh_hz))
                                || (host_refresh_hz > vsync && host_refresh_hz.is_multiple_of(vsync));
                            if !aligned {
                                vsync_mismatch.push(format!("{avd_label} ({vsync}Hz vs {host_refresh_hz}Hz)"));
                            }
                        }
                    }
                }
            }
        }
    }

    if scanned == 0 {
        return DoctorCheck {
            id: "avd_smoothness".to_string(),
            title: "AVD Graphics & VSync Tuning".to_string(),
            status: CheckStatus::Pass,
            detail: "No local AVDs found to audit.".to_string(),
            fix_hint: None,
        };
    }

    let mut issues = Vec::new();
    if !legacy_pipe.is_empty() {
        issues.push(format!(
            "unstable gltransport=asg on {} (stalls Unity loads on WHPX)",
            legacy_pipe.join(", ")
        ));
    }
    if !vsync_mismatch.is_empty() {
        issues.push(format!(
            "VSync beat-frequency mismatch on {}",
            vsync_mismatch.join(", ")
        ));
    }

    if issues.is_empty() {
        DoctorCheck {
            id: "avd_smoothness".to_string(),
            title: "AVD Graphics & VSync Tuning".to_string(),
            status: CheckStatus::Pass,
            detail: format!("Audited {scanned} AVD(s): GL transport & host-aligned VSync OK."),
            fix_hint: None,
        }
    } else {
        DoctorCheck {
            id: "avd_smoothness".to_string(),
            title: "AVD Graphics & VSync Tuning".to_string(),
            status: CheckStatus::Warn,
            detail: issues.join("; "),
            fix_hint: Some(
                "Relaunch the instance via AndroPlay to auto-apply hw.gltransport=pipe and host-aligned VSync."
                    .to_string(),
            ),
        }
    }
}

fn check_whpx(hw: &HostHardwareInfo) -> DoctorCheck {
    if hw.whpx_supported {
        DoctorCheck {
            id: "whpx".to_string(),
            title: "WHPX / Virtualization".to_string(),
            status: CheckStatus::Pass,
            detail: "Windows Hypervisor Platform (WinHvPlatform.dll) is available.".to_string(),
            fix_hint: None,
        }
    } else {
        DoctorCheck {
            id: "whpx".to_string(),
            title: "WHPX / Virtualization".to_string(),
            status: CheckStatus::Fail,
            detail: "Windows Hypervisor Platform is not enabled or unavailable.".to_string(),
            fix_hint: Some("Enable Windows Hypervisor Platform".to_string()),
        }
    }
}

fn check_gpu_dxgi(hw: &HostHardwareInfo) -> DoctorCheck {
    let best_discrete = hw
        .gpu_adapters
        .iter()
        .filter(|a| a.is_discrete && a.dedicated_vram_mb >= MIN_DISCRETE_VRAM_MB)
        .max_by_key(|a| a.dedicated_vram_mb);

    if let Some(gpu) = best_discrete {
        DoctorCheck {
            id: "gpu_dxgi".to_string(),
            title: "Discrete GPU & VRAM".to_string(),
            status: CheckStatus::Pass,
            detail: format!("{} ({} MB dedicated VRAM)", gpu.name, gpu.dedicated_vram_mb),
            fix_hint: None,
        }
    } else {
        let summary = if hw.gpu_adapters.is_empty() {
            "No DXGI GPU adapters detected.".to_string()
        } else {
            let names: Vec<&str> = hw.gpu_adapters.iter().map(|a| a.name.as_str()).collect();
            format!(
                "Only integrated or software GPU adapters detected ({}).",
                names.join(", ")
            )
        };
        DoctorCheck {
            id: "gpu_dxgi".to_string(),
            title: "Discrete GPU & VRAM".to_string(),
            status: CheckStatus::Warn,
            detail: summary,
            fix_hint: Some(
                "A discrete GPU with at least 2048 MB dedicated VRAM is recommended for 3D gaming."
                    .to_string(),
            ),
        }
    }
}

fn check_disk_space(target_path: &Path, disks: &Disks) -> DoctorCheck {
    let best_disk = disks
        .list()
        .iter()
        .filter(|d| target_path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len());

    let Some(disk) = best_disk else {
        return DoctorCheck {
            id: "disk_space".to_string(),
            title: "Free Disk Space".to_string(),
            status: CheckStatus::Warn,
            detail: format!(
                "Could not determine free disk space for {}.",
                target_path.display()
            ),
            fix_hint: Some(
                "Ensure at least 15 GB of free space is available on %LOCALAPPDATA%.".to_string(),
            ),
        };
    };

    let avail_bytes = disk.available_space();
    let avail_gb = avail_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mount = disk.mount_point().display();

    if avail_bytes >= DISK_PASS_BYTES {
        DoctorCheck {
            id: "disk_space".to_string(),
            title: "Free Disk Space".to_string(),
            status: CheckStatus::Pass,
            detail: format!("{avail_gb:.1} GB free on {mount}"),
            fix_hint: None,
        }
    } else if avail_bytes >= DISK_WARN_BYTES {
        DoctorCheck {
            id: "disk_space".to_string(),
            title: "Free Disk Space".to_string(),
            status: CheckStatus::Warn,
            detail: format!("{avail_gb:.1} GB free on {mount} (5-15 GB)"),
            fix_hint: Some(
                "Free up additional disk space (15+ GB recommended for AVD images).".to_string(),
            ),
        }
    } else {
        DoctorCheck {
            id: "disk_space".to_string(),
            title: "Free Disk Space".to_string(),
            status: CheckStatus::Fail,
            detail: format!("{avail_gb:.1} GB free on {mount} (< 5 GB)"),
            fix_hint: Some(
                "Free up at least 5 GB of disk space before creating or launching instances."
                    .to_string(),
            ),
        }
    }
}

fn check_runtimes(runtimes: &RuntimeDiscovery) -> DoctorCheck {
    let has_adb = runtimes.adb_path.is_some();
    let has_vm = runtimes.android_emulator_path.is_some()
        || runtimes.qemu_path.is_some()
        || runtimes.crosvm_path.is_some();

    match (has_adb, has_vm) {
        (true, true) => {
            let mut found = vec!["adb.exe"];
            if runtimes.android_emulator_path.is_some() {
                found.push("emulator.exe");
            }
            if runtimes.qemu_path.is_some() {
                found.push("qemu-system-x86_64.exe");
            }
            if runtimes.crosvm_path.is_some() {
                found.push("crosvm.exe");
            }
            DoctorCheck {
                id: "runtimes".to_string(),
                title: "Runtime Binaries".to_string(),
                status: CheckStatus::Pass,
                detail: format!("Detected: {}", found.join(", ")),
                fix_hint: None,
            }
        }
        (true, false) => DoctorCheck {
            id: "runtimes".to_string(),
            title: "Runtime Binaries".to_string(),
            status: CheckStatus::Warn,
            detail: "Found adb.exe, but no VM binary (emulator.exe / qemu-system-x86_64.exe / crosvm.exe).".to_string(),
            fix_hint: Some("Install Android SDK Emulator or QEMU to launch local instances.".to_string()),
        },
        (false, true) => DoctorCheck {
            id: "runtimes".to_string(),
            title: "Runtime Binaries".to_string(),
            status: CheckStatus::Warn,
            detail: "Found VM binary, but adb.exe is missing.".to_string(),
            fix_hint: Some("Install Android SDK Platform-Tools so ADB bridge features work.".to_string()),
        },
        (false, false) => DoctorCheck {
            id: "runtimes".to_string(),
            title: "Runtime Binaries".to_string(),
            status: CheckStatus::Fail,
            detail: "No ADB or VM runtime binaries found.".to_string(),
            fix_hint: Some("Install Android SDK (Platform-Tools + Emulator) or QEMU.".to_string()),
        },
    }
}

fn check_adb_port() -> DoctorCheck {
    let addr: SocketAddr = ADB_PORT_ADDR.parse().expect("valid static socket address");
    if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
        return DoctorCheck {
            id: "adb_port".to_string(),
            title: "ADB Server Port".to_string(),
            status: CheckStatus::Pass,
            detail: format!("ADB port {ADB_PORT_ADDR} is active and responding."),
            fix_hint: None,
        };
    }

    match TcpListener::bind(addr) {
        Ok(_listener) => DoctorCheck {
            id: "adb_port".to_string(),
            title: "ADB Server Port".to_string(),
            status: CheckStatus::Pass,
            detail: format!("ADB port {ADB_PORT_ADDR} is free and available."),
            fix_hint: None,
        },
        Err(err) => DoctorCheck {
            id: "adb_port".to_string(),
            title: "ADB Server Port".to_string(),
            status: CheckStatus::Warn,
            detail: format!("Probe on {ADB_PORT_ADDR} encountered an unexpected conflict: {err}"),
            fix_hint: Some("Check if another process is blocking port 5037 or restart ADB (`adb kill-server`).".to_string()),
        },
    }
}

fn check_ram_headroom(hw: &HostHardwareInfo) -> DoctorCheck {
    let avail = hw.available_ram_mb;
    if avail >= RAM_PASS_MB {
        DoctorCheck {
            id: "ram_headroom".to_string(),
            title: "Host Memory Headroom".to_string(),
            status: CheckStatus::Pass,
            detail: format!("{avail} MB available RAM (recommended >= {RAM_PASS_MB} MB)"),
            fix_hint: None,
        }
    } else if avail >= RAM_WARN_MB {
        DoctorCheck {
            id: "ram_headroom".to_string(),
            title: "Host Memory Headroom".to_string(),
            status: CheckStatus::Warn,
            detail: format!("{avail} MB available RAM (2048-6144 MB)"),
            fix_hint: Some(
                "Close background applications before running high-RAM instances.".to_string(),
            ),
        }
    } else {
        DoctorCheck {
            id: "ram_headroom".to_string(),
            title: "Host Memory Headroom".to_string(),
            status: CheckStatus::Fail,
            detail: format!("{avail} MB available RAM (< {RAM_WARN_MB} MB)"),
            fix_hint: Some(
                "Free up system memory; less than 2048 MB available will cause heavy swapping."
                    .to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use androplay_platform::GpuAdapterInfo;

    use super::*;

    fn healthy_hw() -> HostHardwareInfo {
        HostHardwareInfo {
            cpu_brand: "AMD Ryzen 9 7950X".to_string(),
            physical_cores: 16,
            logical_cores: 32,
            total_ram_mb: 32768,
            available_ram_mb: 16384,
            gpu_names: vec!["NVIDIA GeForce RTX 4080".to_string()],
            gpu_adapters: vec![GpuAdapterInfo {
                index: 0,
                name: "NVIDIA GeForce RTX 4080".to_string(),
                vendor_id: 0x10DE,
                dedicated_vram_mb: 16384,
                shared_system_memory_mb: 16384,
                is_software: false,
                is_discrete: true,
            }],
            primary_refresh_hz: 144,
            whpx_supported: true,
        }
    }

    fn healthy_runtimes() -> RuntimeDiscovery {
        RuntimeDiscovery {
            adb_path: Some(PathBuf::from(r"C:\Android\Sdk\platform-tools\adb.exe")),
            android_emulator_path: Some(PathBuf::from(r"C:\Android\Sdk\emulator\emulator.exe")),
            qemu_path: Some(PathBuf::from(
                r"C:\Program Files\qemu\qemu-system-x86_64.exe",
            )),
            ..RuntimeDiscovery::default()
        }
    }

    #[test]
    fn run_doctor_reports_healthy_for_capable_host() {
        let report = run_doctor(&healthy_hw(), &healthy_runtimes());
        assert_eq!(report.checks.len(), 7);
        assert!(report.is_healthy());
        assert_eq!(report.failed, 0);

        let whpx = report.checks.iter().find(|c| c.id == "whpx").unwrap();
        assert_eq!(whpx.status, CheckStatus::Pass);

        let gpu = report.checks.iter().find(|c| c.id == "gpu_dxgi").unwrap();
        assert_eq!(gpu.status, CheckStatus::Pass);

        let runtimes = report.checks.iter().find(|c| c.id == "runtimes").unwrap();
        assert_eq!(runtimes.status, CheckStatus::Pass);

        let ram = report
            .checks
            .iter()
            .find(|c| c.id == "ram_headroom")
            .unwrap();
        assert_eq!(ram.status, CheckStatus::Pass);
    }

    #[test]
    fn run_doctor_reports_failures_and_warnings_for_degraded_host() {
        let mut hw = healthy_hw();
        hw.whpx_supported = false;
        hw.available_ram_mb = 1024;
        hw.gpu_adapters = vec![GpuAdapterInfo {
            index: 0,
            name: "Microsoft Basic Render Driver".to_string(),
            vendor_id: 0x1414,
            dedicated_vram_mb: 0,
            shared_system_memory_mb: 4096,
            is_software: true,
            is_discrete: false,
        }];

        let runtimes = RuntimeDiscovery::default();
        let report = run_doctor(&hw, &runtimes);

        assert!(!report.is_healthy());
        assert!(report.failed >= 3);
        assert_eq!(
            report.passed + report.warned + report.failed,
            report.checks.len()
        );

        let whpx = report.checks.iter().find(|c| c.id == "whpx").unwrap();
        assert_eq!(whpx.status, CheckStatus::Fail);
        assert!(whpx
            .fix_hint
            .as_deref()
            .unwrap_or_default()
            .contains("Enable Windows Hypervisor Platform"));

        let gpu = report.checks.iter().find(|c| c.id == "gpu_dxgi").unwrap();
        assert_eq!(gpu.status, CheckStatus::Warn);

        let rt = report.checks.iter().find(|c| c.id == "runtimes").unwrap();
        assert_eq!(rt.status, CheckStatus::Fail);

        let ram = report
            .checks
            .iter()
            .find(|c| c.id == "ram_headroom")
            .unwrap();
        assert_eq!(ram.status, CheckStatus::Fail);
    }

    #[test]
    fn doctor_report_counts_match_statuses() {
        let checks = vec![
            DoctorCheck {
                id: "a".into(),
                title: "A".into(),
                status: CheckStatus::Pass,
                detail: "ok".into(),
                fix_hint: None,
            },
            DoctorCheck {
                id: "b".into(),
                title: "B".into(),
                status: CheckStatus::Warn,
                detail: "warn".into(),
                fix_hint: Some("fix b".into()),
            },
            DoctorCheck {
                id: "c".into(),
                title: "C".into(),
                status: CheckStatus::Fail,
                detail: "fail".into(),
                fix_hint: Some("fix c".into()),
            },
        ];

        let report = DoctorReport::from_checks(checks);
        assert_eq!(report.passed, 1);
        assert_eq!(report.warned, 1);
        assert_eq!(report.failed, 1);
        assert!(!report.is_healthy());
    }

    #[test]
    fn avd_smoothness_check_flags_asg_and_vsync_mismatch() {
        let tmp = env::temp_dir().join(format!("androplay_doc_avd_{}", uuid::Uuid::new_v4()));
        let avd = tmp.join("TestGame.avd");
        std::fs::create_dir_all(&avd).unwrap();
        std::fs::write(
            avd.join("config.ini"),
            "hw.gltransport=asg\nhw.lcd.vsync=144\n",
        )
        .unwrap();

        let warn_check = check_avd_smoothness_in_dir(&tmp, 60);
        assert_eq!(warn_check.status, CheckStatus::Warn);
        assert!(warn_check.detail.contains("gltransport=asg"));
        assert!(warn_check.detail.contains("144Hz vs 60Hz"));

        std::fs::write(
            avd.join("config.ini"),
            "hw.gltransport=pipe\nhw.lcd.vsync=60\n",
        )
        .unwrap();
        let pass_check = check_avd_smoothness_in_dir(&tmp, 60);
        assert_eq!(pass_check.status, CheckStatus::Pass);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
