//! Backend launch-plan generation and child-process lifecycle management.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command};

use androplay_core::{
    apply_process_tuning, BackendKind, CpuAffinityMode, GpuBackend, InstanceConfig,
};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use uuid::Uuid;

use crate::discovery::RuntimeDiscovery;

const WSA_DEFAULT_ADB_ENDPOINT: &str = "127.0.0.1:58526";

/// Resolved executable, CLI arguments, environment, and operational notes for launching an instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    /// Executable path to spawn.
    pub program: PathBuf,
    /// Command-line arguments passed to `program`.
    pub args: Vec<String>,
    /// Additional environment variables (`(KEY, VALUE)`).
    pub env: Vec<(String, String)>,
    /// Optional working directory for the spawned process.
    pub working_dir: Option<PathBuf>,
    /// Human-readable notes or follow-up commands associated with this launch plan.
    pub notes: Vec<String>,
}

/// Metadata describing an active, spawned emulator instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningInstance {
    /// Identifier of the [`InstanceConfig`] being executed.
    pub instance_id: Uuid,
    /// Host operating-system process ID.
    pub pid: u32,
    /// Backend used to run the instance.
    pub backend: BackendKind,
    /// RFC 3339 UTC timestamp when the process was started.
    pub started_at: String,
}

struct ManagedProcess {
    child: Child,
    info: RunningInstance,
}

/// Manages spawned emulator child processes and applies host process tuning.
#[derive(Default)]
pub struct InstanceManager {
    processes: HashMap<Uuid, ManagedProcess>,
}

impl InstanceManager {
    /// Creates an empty [`InstanceManager`].
    pub fn new() -> Self {
        Self {
            processes: HashMap::new(),
        }
    }

    /// Builds a [`LaunchPlan`], spawns the backend process, applies Windows CPU affinity
    /// and priority tuning, and registers the running instance.
    pub fn launch_instance(
        &mut self,
        instance: &InstanceConfig,
        discovery: &RuntimeDiscovery,
    ) -> Result<RunningInstance> {
        if self.is_running(instance.id) {
            bail!("instance {} ({}) is already running", instance.name, instance.id);
        }

        let plan = build_launch_plan(instance, discovery)?;
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args);
        for (key, value) in &plan.env {
            cmd.env(key, value);
        }
        if let Some(dir) = &plan.working_dir {
            cmd.current_dir(dir);
        }

        // Redirect child output to a per-instance log file and hide the Windows console window.
        let log_dir = androplay_core::AppConfig::default_data_dir().join("logs");
        if std::fs::create_dir_all(&log_dir).is_ok() {
            let log_path = log_dir.join(format!("{}.log", instance.id));
            if let Ok(out_file) = std::fs::File::create(&log_path) {
                if let Ok(err_file) = out_file.try_clone() {
                    cmd.stdout(std::process::Stdio::from(out_file));
                    cmd.stderr(std::process::Stdio::from(err_file));
                }
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn {} for instance {} ({})",
                plan.program.display(),
                instance.name,
                instance.id
            )
        })?;

        let pid = child.id();
        let affinity_mask = match instance.cpu_affinity {
            CpuAffinityMode::CustomMask(mask) => Some(mask),
            CpuAffinityMode::Auto | CpuAffinityMode::PerformanceCoresOnly => None,
        };

        if let Err(err) = apply_process_tuning(pid, affinity_mask, instance.high_priority) {
            warn!(
                instance_id = %instance.id,
                pid,
                error = %err,
                "failed to apply host process tuning"
            );
        } else {
            info!(
                instance_id = %instance.id,
                pid,
                high_priority = instance.high_priority,
                "spawned instance and applied process tuning"
            );
        }

        let info = RunningInstance {
            instance_id: instance.id,
            pid,
            backend: instance.backend,
            started_at: Utc::now().to_rfc3339(),
        };

        self.processes.insert(
            instance.id,
            ManagedProcess {
                child,
                info: info.clone(),
            },
        );

        Ok(info)
    }

    /// Terminates a running instance by ID and waits for process exit.
    pub fn stop_instance(&mut self, instance_id: Uuid) -> Result<()> {
        let Some(mut managed) = self.processes.remove(&instance_id) else {
            bail!("instance {instance_id} is not running");
        };

        if let Err(err) = managed.child.kill() {
            if err.kind() != std::io::ErrorKind::InvalidInput {
                return Err(err).with_context(|| {
                    format!("failed to kill process {} for instance {instance_id}", managed.info.pid)
                });
            }
        }

        let _ = managed.child.wait();
        info!(instance_id = %instance_id, pid = managed.info.pid, "stopped instance");
        Ok(())
    }

    /// Returns `true` if the given instance has a live child process; reaps exited processes.
    pub fn is_running(&mut self, instance_id: Uuid) -> bool {
        self.reap_exited();
        self.processes.contains_key(&instance_id)
    }

    /// Returns metadata for all currently running instances after reaping exited processes.
    pub fn active_instances(&mut self) -> Vec<RunningInstance> {
        self.reap_exited();
        self.processes.values().map(|p| p.info.clone()).collect()
    }

    fn reap_exited(&mut self) {
        self.processes
            .retain(|_, managed| matches!(managed.child.try_wait(), Ok(None)));
    }
}

/// Generates clean Android AVD `config.ini` overrides for CPU, RAM, display, and GPU settings.
pub fn generate_avd_config_ini(instance: &InstanceConfig) -> String {
    let gpu_mode = match instance.gpu {
        GpuBackend::AngleD3d11 => "angle_indirect",
        GpuBackend::VulkanHost | GpuBackend::OpenGlHost | GpuBackend::VirtioGpu | GpuBackend::Auto => {
            "host"
        }
    };

    [
        format!("hw.cpu.ncore={}", instance.cpu_cores),
        format!("hw.ramSize={}", instance.ram_mb),
        format!("hw.lcd.width={}", instance.width),
        format!("hw.lcd.height={}", instance.height),
        format!("hw.lcd.density={}", instance.dpi),
        "hw.gpu.enabled=yes".to_string(),
        format!("hw.gpu.mode={gpu_mode}"),
        "hw.keyboard=yes".to_string(),
        "hw.keyboard.lid=no".to_string(),
    ]
    .join("\n")
}

/// Builds a backend-specific [`LaunchPlan`] for the given [`InstanceConfig`] and discovered tools.
pub fn build_launch_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    match instance.backend {
        BackendKind::AndroidSdk => build_android_sdk_plan(instance, discovery),
        BackendKind::QemuWhpx => build_qemu_whpx_plan(instance, discovery),
        BackendKind::WsaAdb => build_wsa_adb_plan(instance, discovery),
        BackendKind::CrosvmCustom => build_crosvm_plan(instance, discovery),
    }
}

fn build_android_sdk_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    let program = discovery
        .android_emulator_path
        .clone()
        .context("Android SDK emulator.exe not found; install Android SDK or add it to PATH")?;

    let avd_name = instance
        .avd_or_image_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&instance.name);

    let gpu_flag = match instance.gpu {
        GpuBackend::AngleD3d11 => "angle_indirect",
        GpuBackend::VulkanHost | GpuBackend::OpenGlHost | GpuBackend::VirtioGpu | GpuBackend::Auto => {
            "host"
        }
    };

    let mut args = vec![
        "-avd".to_string(),
        avd_name.to_string(),
        "-cores".to_string(),
        instance.cpu_cores.to_string(),
        "-memory".to_string(),
        instance.ram_mb.to_string(),
        "-gpu".to_string(),
        gpu_flag.to_string(),
    ];

    if matches!(instance.gpu, GpuBackend::VulkanHost | GpuBackend::Auto) {
        args.push("-feature".to_string());
        args.push("Vulkan".to_string());
    }

    args.push("-netspeed".to_string());
    args.push("full".to_string());
    args.push("-netdelay".to_string());
    args.push("none".to_string());
    args.push("-dns-server".to_string());
    args.push("1.1.1.1,8.8.8.8".to_string());
    args.push("-no-boot-anim".to_string());
    args.push("-skin".to_string());
    args.push(format!("{}x{}", instance.width, instance.height));

    let mut env = Vec::new();
    if let Some(sdk_root) = program.parent().and_then(|p| p.parent()) {
        let sdk_str = sdk_root.to_string_lossy().into_owned();
        env.push(("ANDROID_SDK_ROOT".to_string(), sdk_str.clone()));
        env.push(("ANDROID_HOME".to_string(), sdk_str));
    }

    Ok(LaunchPlan {
        program,
        args,
        env,
        working_dir: None,
        notes: vec![format!(
            "Apply AVD config.ini overrides before boot for {} ({}x{} @ {} DPI)",
            avd_name, instance.width, instance.height, instance.dpi
        )],
    })
}

fn build_qemu_whpx_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    let program = discovery
        .qemu_path
        .clone()
        .context("qemu-system-x86_64.exe not found; install QEMU or add it to PATH")?;

    let disk_image = instance
        .avd_or_image_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("android.qcow2");

    let format = if disk_image.ends_with(".img") || disk_image.ends_with(".raw") {
        "raw"
    } else {
        "qcow2"
    };

    let args = vec![
        "-accel".to_string(),
        "whpx".to_string(),
        "-smp".to_string(),
        instance.cpu_cores.to_string(),
        "-m".to_string(),
        instance.ram_mb.to_string(),
        "-vga".to_string(),
        "virtio".to_string(),
        "-display".to_string(),
        "sdl,gl=on".to_string(),
        "-netdev".to_string(),
        "user,id=net0".to_string(),
        "-device".to_string(),
        "virtio-net-pci,netdev=net0".to_string(),
        "-drive".to_string(),
        format!("file={disk_image},if=virtio,format={format}"),
    ];

    Ok(LaunchPlan {
        program,
        args,
        env: Vec::new(),
        working_dir: None,
        notes: vec![format!(
            "Target guest display: {}x{} @ {} DPI (GPU: {})",
            instance.width, instance.height, instance.dpi, instance.gpu
        )],
    })
}

fn build_wsa_adb_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    let program = discovery
        .adb_path
        .clone()
        .context("adb.exe not found; required for WSA ADB backend")?;

    let endpoint = instance
        .avd_or_image_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(WSA_DEFAULT_ADB_ENDPOINT);

    let mut notes = vec![
        format!(
            "Post-connect display command: adb -s {endpoint} shell wm size {}x{}",
            instance.width, instance.height
        ),
        format!(
            "Post-connect density command: adb -s {endpoint} shell wm density {}",
            instance.dpi
        ),
    ];

    if !discovery.wsa_installed {
        notes.push(
            "Warning: Windows Subsystem for Android package was not detected in %LOCALAPPDATA%\\Packages"
                .to_string(),
        );
    }

    Ok(LaunchPlan {
        program,
        args: vec!["connect".to_string(), endpoint.to_string()],
        env: Vec::new(),
        working_dir: None,
        notes,
    })
}

fn build_crosvm_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    let program = discovery
        .crosvm_path
        .clone()
        .context("crosvm.exe not found; install Google Play Games or provide crosvm on PATH")?;

    let image_path = instance
        .avd_or_image_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("userdata.img");

    let args = vec![
        "run".to_string(),
        "--cpus".to_string(),
        instance.cpu_cores.to_string(),
        "--mem".to_string(),
        instance.ram_mb.to_string(),
        "--gpu".to_string(),
        "backend=gfxstream".to_string(),
        "--rwdisk".to_string(),
        image_path.to_string(),
    ];

    Ok(LaunchPlan {
        program,
        args,
        env: Vec::new(),
        working_dir: None,
        notes: vec![format!(
            "crosvm gfxstream VM configured for {}x{} @ {} DPI",
            instance.width, instance.height, instance.dpi
        )],
    })
}
