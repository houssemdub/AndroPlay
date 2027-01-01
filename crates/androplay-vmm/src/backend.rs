//! Backend launch-plan generation and child-process lifecycle management.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::{OptionContext, Result, ResultExt, VmmError};
use androplay_core::{
    AngleBackend, BackendKind, CpuAffinityMode, GlEsVersion, GpuBackend, InstanceConfig,
    NetworkMode,
};
use androplay_platform::{
    apply_process_tuning, find_descendant_pids, find_descendant_processes,
    performance_cores_affinity_mask, primary_display_refresh_hz, set_background_efficiency,
    JobObjectGuard,
};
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
    /// Monotonic host instant when the process was started; `None` after deserialization.
    #[serde(skip)]
    pub started_instant: Option<std::time::Instant>,
    /// Forwarded host TCP port mapped to guest ADB `:5555` (for `QemuWhpx` NAT mode).
    #[serde(default)]
    pub adb_port: Option<u16>,
    /// Localhost QMP control TCP port (for graceful `system_powerdown` on `QemuWhpx`).
    #[serde(default)]
    pub qmp_port: Option<u16>,
}

fn pick_free_tcp_port() -> Option<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    listener.local_addr().ok().map(|a| a.port())
}

/// Sends a best-effort QMP `system_powerdown` command to a running QEMU instance.
fn qmp_system_powerdown(qmp_port: u16) -> std::io::Result<()> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let addr = SocketAddr::from(([127, 0, 0, 1], qmp_port));
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    writer.write_all(b"{\"execute\":\"qmp_capabilities\"}\r\n")?;
    writer.flush()?;
    line.clear();
    let _ = reader.read_line(&mut line);
    writer.write_all(b"{\"execute\":\"system_powerdown\"}\r\n")?;
    writer.flush()?;
    Ok(())
}

impl RunningInstance {
    /// Returns the elapsed runtime in whole seconds since this instance was started.
    ///
    /// Uses the monotonic instant when available (live process) and otherwise falls back to
    /// the serialized `started_at` timestamp (e.g. deserialized instances); `0` if unparseable.
    pub fn elapsed_secs(&self) -> u64 {
        if let Some(instant) = self.started_instant {
            return instant.elapsed().as_secs();
        }
        chrono::DateTime::parse_from_rfc3339(&self.started_at)
            .map(|started| {
                (Utc::now() - started.with_timezone(&Utc))
                    .num_seconds()
                    .max(0) as u64
            })
            .unwrap_or(0)
    }
}

struct ManagedProcess {
    child: Child,
    info: RunningInstance,
    /// RAII owner of the Windows Job Object; dropping it terminates the process tree.
    _job_object: Option<JobObjectGuard>,
    /// RAII 1ms timer resolution guard while the instance is running.
    _timer_guard: Option<androplay_platform::TimerResolutionGuard>,
    alive_flag: Arc<AtomicBool>,
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        self.alive_flag.store(false, Ordering::Release);
    }
}

/// Manages spawned emulator child processes and applies host process tuning.
#[derive(Default)]
pub struct InstanceManager {
    processes: HashMap<Uuid, ManagedProcess>,
    recently_exited: Vec<(Uuid, u64)>,
    recently_exited_detailed: Vec<(Uuid, u64, Option<i32>)>,
}

impl InstanceManager {
    /// Creates an empty [`InstanceManager`].
    pub fn new() -> Self {
        Self {
            processes: HashMap::new(),
            recently_exited: Vec::new(),
            recently_exited_detailed: Vec::new(),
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
            return Err(VmmError::AlreadyRunning(format!(
                "instance {} ({}) is already running",
                instance.name, instance.id
            )));
        }

        if instance.backend == BackendKind::QemuWhpx {
            if let NetworkMode::BridgedTap { interface_name, .. } = &instance.network_mode {
                let trimmed = interface_name.trim();
                if !trimmed.is_empty()
                    && !androplay_platform::enumerate_tap_adapters()
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(trimmed))
                {
                    return Err(VmmError::MissingNetworkAdapter(format!(
                        "TAP/Bridge adapter '{trimmed}' was not found on this PC. Create it via Settings -> Performance -> Create Bridge Adapter (or `androplay-cli create-bridge`), or switch Network to NAT (Default)."
                    )));
                }
            }
        }

        let (allocated_adb_port, allocated_qmp_port) = if instance.backend == BackendKind::QemuWhpx
        {
            (pick_free_tcp_port(), pick_free_tcp_port())
        } else {
            (None, None)
        };
        let plan = if instance.backend == BackendKind::QemuWhpx {
            build_qemu_whpx_plan_with_ports(
                instance,
                discovery,
                allocated_adb_port,
                allocated_qmp_port,
            )?
        } else {
            build_launch_plan(instance, discovery)?
        };
        if let Err(err) = androplay_platform::gpu_tuning::set_windows_gpu_preference(
            &plan.program,
            instance.graphics.gpu_power_mode,
        ) {
            warn!(
                instance_id = %instance.id,
                program = %plan.program.display(),
                error = %err,
                "failed to set Windows GPU preference"
            );
        }
        if instance.backend == BackendKind::AndroidSdk {
            if let Some(emu_dir) = plan.program.parent() {
                let qemu_bin = emu_dir
                    .join("qemu")
                    .join("windows-x86_64")
                    .join("qemu-system-x86_64.exe");
                if qemu_bin.exists() {
                    let _ = androplay_platform::gpu_tuning::set_windows_gpu_preference(
                        &qemu_bin,
                        instance.graphics.gpu_power_mode,
                    );
                }
            }
        }

        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args);
        cmd.stdin(std::process::Stdio::null());
        for (key, value) in &plan.env {
            cmd.env(key, value);
        }
        if let Some(dir) = &plan.working_dir {
            cmd.current_dir(dir);
        }

        // Ensure shader cache directory exists when shader caching is enabled.
        if instance.graphics.shader_cache {
            let shader_dir = androplay_core::AppConfig::default_data_dir()
                .join("cache")
                .join("shaders");
            let _ = std::fs::create_dir_all(&shader_dir);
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
        androplay_platform::apply_no_window(&mut cmd);

        let child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn {} for instance {} ({})",
                plan.program.display(),
                instance.name,
                instance.id
            )
        })?;

        let pid = child.id();
        let affinity_mask = instance_affinity_mask(instance);
        let high_priority = instance.high_priority;
        // Skip t=0 affinity/priority pinning on QemuWhpx: pinning 8+ WHPX vCPUs + SDL/VirGL
        // onto P-cores at ABOVE_NORMAL during early Linux 6.x SMP/userspace-APIC bringup
        // can starve QEMU's main/SDL thread and trigger "QEMU (Not Responding)".
        if instance.backend != BackendKind::QemuWhpx {
            let tuned = apply_tuning_to_pid_tree_raw(instance.id, pid, affinity_mask, high_priority);
            if tuned > 0 {
                info!(
                    instance_id = %instance.id,
                    pid,
                    tuned_processes = tuned,
                    high_priority,
                    "spawned instance and applied process tuning"
                );
            }
        }

        // Emulators like Android SDK `emulator.exe` spawn child QEMU processes asynchronously
        // after initial launch; re-apply tuning shortly after spawn so child VMs inherit priority/affinity.
        // Direct hypervisor backends (QemuWhpx/Crosvm) have no async child VM to re-tune, and
        // re-applying affinity/priority at t=1.5s can stall WHPX/VirGL early kernel bringup.
        let alive_flag = Arc::new(AtomicBool::new(true));
        if instance.backend == BackendKind::AndroidSdk {
            let instance_id = instance.id;
            let flag_clone = Arc::clone(&alive_flag);
            let _ = std::thread::Builder::new()
                .name("androplay-postlaunch-tune".to_string())
                .spawn(move || {
                    for delay_ms in [1500u64, 2500u64] {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                        if !flag_clone.load(Ordering::Acquire) {
                            break;
                        }
                        if apply_tuning_to_pid_tree_raw(
                            instance_id,
                            pid,
                            affinity_mask,
                            high_priority,
                        ) == 0
                        {
                            break;
                        }
                    }
                });
        }

        if let Some(adb_path) = discovery.adb_path.clone() {
            if instance.backend == BackendKind::QemuWhpx {
                let flag_hook = Arc::clone(&alive_flag);
                let flag_worker = Arc::clone(&alive_flag);
                let clip_adb_path = adb_path.clone();
                let clip_endpoint = allocated_adb_port.map(|p| format!("127.0.0.1:{p}"));
                let clip_instance_id = instance.id;
                let (paste_tx, paste_rx) = std::sync::mpsc::channel::<bool>();

                // Worker thread executes ADB paste off the low-level keyboard hook thread.
                let _ = std::thread::Builder::new()
                    .name("androplay-clipboard-worker".to_string())
                    .spawn(move || {
                        let adb = androplay_adb::AdbClient::new(clip_adb_path);
                        let mut last_pasted_seq: u32 = 0;
                        while flag_worker.load(Ordering::Acquire) {
                            let force_paste = match paste_rx
                                .recv_timeout(std::time::Duration::from_millis(250))
                            {
                                Ok(force) => force,
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            };
                            let seq = androplay_platform::clipboard_sequence_number();
                            if !force_paste && seq == last_pasted_seq {
                                continue;
                            }
                            // Wait briefly for physical Ctrl/Alt/V release so Android's
                            // InputManager does not merge held modifiers into `input text`.
                            std::thread::sleep(std::time::Duration::from_millis(180));
                            let Some(text) =
                                androplay_platform::read_clipboard_text().filter(|t| !t.is_empty())
                            else {
                                continue;
                            };
                            let serial = clip_endpoint.clone().or_else(|| {
                                adb.devices().ok().and_then(|devs| {
                                    devs.into_iter()
                                        .find(|d| d.state == "device")
                                        .map(|d| d.serial)
                                })
                            });
                            let Some(serial) = serial else {
                                continue;
                            };
                            let res = adb.paste_text(&serial, &text).or_else(|_| {
                                // Reconnect dynamic QEMU ADB port once if dropped, then retry.
                                let _ = adb.run_adb(&["connect", &serial]);
                                adb.paste_text(&serial, &text)
                            });
                            match res {
                                Ok(()) => {
                                    last_pasted_seq = seq;
                                    info!(
                                        instance_id = %clip_instance_id,
                                        serial = %serial,
                                        chars = text.chars().count(),
                                        "pasted host clipboard into QEMU guest"
                                    );
                                }
                                Err(err) => warn!(
                                    instance_id = %clip_instance_id,
                                    serial = %serial,
                                    error = %err,
                                    "host clipboard paste failed"
                                ),
                            }
                        }
                    });

                // Install WH_KEYBOARD_LL hook 1.5s after spawn so it sits ahead of QEMU's SDL hook.
                let _ = std::thread::Builder::new()
                    .name("androplay-clipboard-hook".to_string())
                    .spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        if !flag_hook.load(Ordering::Acquire) {
                            return;
                        }
                        androplay_platform::run_paste_hotkey_hook(pid, flag_hook, move |force| {
                            let _ = paste_tx.send(force);
                        });
                    });
            }

            let flag_net = Arc::clone(&alive_flag);
            let instance_id = instance.id;
            let auto_opt_net = instance.auto_optimize_network;
            let fps_cap = instance.fps_cap;
            let vsync = instance.vsync;
            let graphics = instance.graphics.clone();
            let qemu_adb_endpoint = allocated_adb_port.map(|p| format!("127.0.0.1:{p}"));
            let _ = std::thread::Builder::new()
                .name("androplay-boot-tune".to_string())
                .spawn(move || {
                    let adb = androplay_adb::AdbClient::new(adb_path);
                    // Wait for early kernel/VirGL init before probing ADB so we don't leave
                    // stale offline transports on QEMU SLiRP during the first few seconds.
                    if qemu_adb_endpoint.is_some() {
                        for _ in 0..8 {
                            std::thread::sleep(std::time::Duration::from_secs(1));
                            if !flag_net.load(Ordering::Acquire) {
                                return;
                            }
                        }
                    }
                    for _ in 0..45 {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        if !flag_net.load(Ordering::Acquire) {
                            break;
                        }
                        if let Some(ref endpoint) = qemu_adb_endpoint {
                            let _ = adb.run_adb(&["connect", endpoint]);
                        }
                        if let Ok(devices) = adb.devices() {
                            let target_dev = if let Some(ref endpoint) = qemu_adb_endpoint {
                                devices
                                    .into_iter()
                                    .find(|d| d.state == "device" && &d.serial == endpoint)
                            } else {
                                devices.into_iter().find(|d| d.state == "device")
                            };
                            if let Some(dev) = target_dev {
                                if !adb.is_boot_completed(&dev.serial) {
                                    continue;
                                }
                                if auto_opt_net {
                                    match adb.optimize_guest_network(&dev.serial) {
                                        Ok(msg) => info!(
                                            instance_id = %instance_id,
                                            serial = %dev.serial,
                                            "{msg}"
                                        ),
                                        Err(err) => warn!(
                                            instance_id = %instance_id,
                                            serial = %dev.serial,
                                            error = %err,
                                            "auto network optimization failed"
                                        ),
                                    }
                                }
                                if high_priority {
                                    match adb.optimize_guest_performance(&dev.serial) {
                                        Ok(msg) => info!(
                                            instance_id = %instance_id,
                                            serial = %dev.serial,
                                            "{msg}"
                                        ),
                                        Err(err) => warn!(
                                            instance_id = %instance_id,
                                            serial = %dev.serial,
                                            error = %err,
                                            "guest performance optimization failed"
                                        ),
                                    }
                                }
                                if let Err(err) = adb.apply_graphics_tweaks(&dev.serial, &graphics)
                                {
                                    warn!(
                                        instance_id = %instance_id,
                                        serial = %dev.serial,
                                        error = %err,
                                        "boot graphics tweaks failed"
                                    );
                                }
                                if let Err(err) = adb.apply_fps_tweaks(&dev.serial, fps_cap, vsync)
                                {
                                    warn!(
                                        instance_id = %instance_id,
                                        serial = %dev.serial,
                                        error = %err,
                                        "boot fps tweaks failed"
                                    );
                                }
                                break;
                            }
                        }
                    }
                });
        }

        let job_object = match JobObjectGuard::new_for_instance(None, false) {
            Ok(guard) => {
                if let Err(err) = guard.assign_pid(pid) {
                    warn!(
                        instance_id = %instance.id,
                        pid,
                        error = %err,
                        "failed to assign process to Windows Job Object"
                    );
                    None
                } else {
                    Some(guard)
                }
            }
            Err(err) => {
                warn!(
                    instance_id = %instance.id,
                    pid,
                    error = %err,
                    "failed to create Windows Job Object for instance"
                );
                None
            }
        };

        let info = RunningInstance {
            instance_id: instance.id,
            pid,
            backend: instance.backend,
            started_at: Utc::now().to_rfc3339(),
            started_instant: Some(std::time::Instant::now()),
            adb_port: allocated_adb_port,
            qmp_port: allocated_qmp_port,
        };

        // Only enable 1ms Windows multimedia timer resolution for AndroidSdk; on QemuWhpx
        // with `kernel-irqchip=off`, 1ms host ticks flood QEMU's userspace APIC/BQL during
        // early Linux 6.x boot and can stall or deadlock the SDL main thread.
        let timer_guard = if instance.backend == BackendKind::QemuWhpx {
            None
        } else {
            androplay_platform::TimerResolutionGuard::new(1).ok()
        };

        self.processes.insert(
            instance.id,
            ManagedProcess {
                child,
                info: info.clone(),
                _job_object: job_object,
                _timer_guard: timer_guard,
                alive_flag,
            },
        );

        Ok(info)
    }

    /// Terminates a running instance by ID, waits for process exit, and returns
    /// the elapsed session runtime in seconds.
    pub fn stop_instance(&mut self, instance_id: Uuid) -> Result<u64> {
        let Some(mut managed) = self.processes.remove(&instance_id) else {
            return Err(VmmError::NotRunning(instance_id));
        };
        managed.alive_flag.store(false, Ordering::Release);

        // Attempt graceful QEMU QMP `system_powerdown` before force-killing.
        if let Some(qmp_port) = managed.info.qmp_port {
            if let Err(err) = qmp_system_powerdown(qmp_port) {
                warn!(instance_id = %instance_id, qmp_port, error = %err, "QMP powerdown failed");
            } else {
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
                while std::time::Instant::now() < deadline {
                    if let Ok(Some(_)) = managed.child.try_wait() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(120));
                }
            }
        }

        #[cfg(windows)]
        {
            if !matches!(managed.child.try_wait(), Ok(Some(_))) {
                let _ = androplay_platform::no_window_command("taskkill")
                    .args(["/F", "/T", "/PID", &managed.info.pid.to_string()])
                    .output();
            }
        }

        if let Err(err) = managed.child.kill() {
            if err.kind() != std::io::ErrorKind::InvalidInput {
                return Err(err).with_context(|| {
                    format!(
                        "failed to kill process {} for instance {instance_id}",
                        managed.info.pid
                    )
                });
            }
        }

        let _ = managed.child.wait();
        let elapsed = managed.info.elapsed_secs();
        info!(instance_id = %instance_id, pid = managed.info.pid, elapsed_secs = elapsed, "stopped instance");
        Ok(elapsed)
    }

    /// Stops all currently tracked running instances and returns each instance's result.
    pub fn stop_all(&mut self) -> Vec<(Uuid, Result<u64>)> {
        let ids: Vec<Uuid> = self.processes.keys().copied().collect();
        ids.into_iter()
            .map(|id| {
                let res = self.stop_instance(id);
                (id, res)
            })
            .collect()
    }

    /// Returns `true` if the given instance has a live child process; reaps exited processes.
    pub fn is_running(&mut self, instance_id: Uuid) -> bool {
        self.reap_exited();
        self.processes.contains_key(&instance_id)
    }

    /// Returns metadata for a specific running instance after reaping exited processes.
    pub fn running_info(&mut self, id: Uuid) -> Option<RunningInstance> {
        self.reap_exited();
        self.processes.get(&id).map(|p| p.info.clone())
    }

    /// Returns metadata for all currently running instances after reaping exited processes.
    pub fn active_instances(&mut self) -> Vec<RunningInstance> {
        self.reap_exited();
        self.processes.values().map(|p| p.info.clone()).collect()
    }

    /// Applies CPU affinity and priority tuning to a running instance and all of its descendant processes.
    ///
    /// Returns the number of processes in the tree that were successfully tuned.
    pub fn tune_running_instance_tree(&self, id: Uuid, instance: &InstanceConfig) -> usize {
        let Some(managed) = self.processes.get(&id) else {
            return 0;
        };
        apply_tuning_to_pid_tree(id, managed.info.pid, instance)
    }

    /// Toggles Windows background efficiency mode (idle vs normal priority) for a running instance
    /// and all of its descendant processes.
    pub fn set_instance_efficiency_mode(&self, id: Uuid, enabled: bool) -> Result<()> {
        let Some(managed) = self.processes.get(&id) else {
            return Err(VmmError::NotRunning(id));
        };
        set_background_efficiency(managed.info.pid, enabled)?;
        for child_pid in find_descendant_pids(managed.info.pid) {
            if let Err(err) = set_background_efficiency(child_pid, enabled) {
                warn!(
                    instance_id = %id,
                    pid = child_pid,
                    enabled,
                    error = %err,
                    "failed to toggle background efficiency on descendant process"
                );
            }
        }
        Ok(())
    }

    /// Reaps any exited child processes and returns `(instance_id, elapsed_secs)` for each
    /// process that exited since the last call.
    pub fn take_recently_exited(&mut self) -> Vec<(Uuid, u64)> {
        self.reap_exited();
        self.recently_exited_detailed.clear();
        std::mem::take(&mut self.recently_exited)
    }

    /// Reaps any exited child processes and returns `(instance_id, elapsed_secs, exit_code)`
    /// for each process that exited since the last call.
    pub fn take_recently_exited_detailed(&mut self) -> Vec<(Uuid, u64, Option<i32>)> {
        self.reap_exited();
        self.recently_exited.clear();
        std::mem::take(&mut self.recently_exited_detailed)
    }

    fn reap_exited(&mut self) {
        let mut exited = Vec::new();
        let mut detailed = Vec::new();
        self.processes
            .retain(|id, managed| match managed.child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    let elapsed = managed.info.elapsed_secs();
                    exited.push((*id, elapsed));
                    detailed.push((*id, elapsed, status.code()));
                    false
                }
                Err(_) => {
                    let elapsed = managed.info.elapsed_secs();
                    exited.push((*id, elapsed));
                    detailed.push((*id, elapsed, None));
                    false
                }
            });
        self.recently_exited.extend(exited);
        self.recently_exited_detailed.extend(detailed);
    }
}

fn instance_affinity_mask(instance: &InstanceConfig) -> Option<u64> {
    match instance.cpu_affinity {
        CpuAffinityMode::CustomMask(mask) => Some(mask),
        CpuAffinityMode::PerformanceCoresOnly => performance_cores_affinity_mask(),
        CpuAffinityMode::Auto => None,
    }
}

fn apply_tuning_to_pid_tree(instance_id: Uuid, root_pid: u32, instance: &InstanceConfig) -> usize {
    apply_tuning_to_pid_tree_raw(
        instance_id,
        root_pid,
        instance_affinity_mask(instance),
        instance.high_priority,
    )
}

/// Returns `true` for auxiliary background helper processes (`netsimd`, `adb`, crash handlers)
/// that should stay unpinned and at normal priority so they don't compete with VM vCPUs on P-cores.
pub fn is_auxiliary_helper_process(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("netsimd")
        || lower == "adb"
        || lower == "adb.exe"
        || lower.contains("crashpad")
}

fn apply_tuning_to_pid_tree_raw(
    instance_id: Uuid,
    root_pid: u32,
    affinity_mask: Option<u64>,
    high_priority: bool,
) -> usize {
    let mut pids = vec![root_pid];
    for (desc_pid, desc_name) in find_descendant_processes(root_pid) {
        if !is_auxiliary_helper_process(&desc_name) {
            pids.push(desc_pid);
        }
    }

    let mut tuned = 0usize;
    for target_pid in pids {
        if let Err(err) = apply_process_tuning(target_pid, affinity_mask, high_priority) {
            warn!(
                instance_id = %instance_id,
                pid = target_pid,
                error = %err,
                "failed to apply host process tuning"
            );
        } else {
            tuned += 1;
        }
    }
    tuned
}

/// Resolves the guest SurfaceFlinger VSync rate in Hz, avoiding beat-frequency judder
/// against the host monitor's refresh rate (e.g. 144 Hz guest on a 60 Hz display).
pub fn resolve_guest_vsync_hz(instance: &InstanceConfig, host_refresh_hz: u32) -> u32 {
    if let Some(fps) = instance.fps_cap.as_u32() {
        return fps.clamp(30, 240);
    }
    let host_hz = host_refresh_hz.clamp(60, 240);
    if instance.vsync {
        host_hz
    } else {
        (host_hz.saturating_mul(2)).min(240)
    }
}

/// Computes the effective guest render `(width, height, dpi)` after applying `render_scale`.
pub fn resolve_render_dimensions(instance: &InstanceConfig) -> (u32, u32, u32) {
    let scale = instance.graphics.render_scale.clamp(0.5, 2.0);
    if (scale - 1.0).abs() < 0.01 {
        return (instance.width, instance.height, instance.dpi);
    }
    let round_even = |v: f32| -> u32 {
        let rounded = (v.round() as u32).max(320);
        rounded & !1
    };
    let w = round_even(instance.width as f32 * scale);
    let h = round_even(instance.height as f32 * scale);
    let dpi = ((instance.dpi as f32 * scale).round() as u32).clamp(120, 640);
    (w, h, dpi)
}

fn resolve_android_sdk_cores(instance: &InstanceConfig) -> u32 {
    instance.cpu_cores.clamp(1, 6)
}

fn resolve_android_gpu_mode(instance: &InstanceConfig) -> &'static str {
    if instance.graphics.angle_backend == AngleBackend::SwiftShader {
        return "swiftshader_indirect";
    }
    match instance.gpu {
        GpuBackend::AngleD3d11 => "angle_indirect",
        GpuBackend::VulkanHost | GpuBackend::OpenGlHost | GpuBackend::VirtioGpu => "host",
        // Empirical Windows WHPX benchmarks on Unity GLES titles show ANGLE D3D11 beats
        // legacy host OpenGL translator by ~20% FPS with tighter frame pacing.
        GpuBackend::Auto => {
            if cfg!(windows) {
                "angle_indirect"
            } else {
                "auto"
            }
        }
    }
}

fn should_enable_vulkan(instance: &InstanceConfig) -> bool {
    instance.graphics.vulkan_enabled
        && resolve_android_gpu_mode(instance) != "angle_indirect"
        && instance.graphics.angle_backend != AngleBackend::SwiftShader
}

/// Generates clean Android AVD `config.ini` overrides for CPU, RAM, display, and GPU settings.
pub fn generate_avd_config_ini(instance: &InstanceConfig) -> String {
    generate_avd_config_ini_with_host_hz(instance, primary_display_refresh_hz())
}

/// Generates Android AVD `config.ini` overrides using an explicit host refresh rate in Hz.
pub fn generate_avd_config_ini_with_host_hz(
    instance: &InstanceConfig,
    host_refresh_hz: u32,
) -> String {
    let gpu_mode = resolve_android_gpu_mode(instance);
    let cache_mb = instance.graphics.gpu_cache_size_mb.max(64);
    let heap_mb = if instance.ram_mb >= 8192 { 512 } else { 256 };
    let vsync_hz = resolve_guest_vsync_hz(instance, host_refresh_hz);
    let cores = resolve_android_sdk_cores(instance);
    let (render_w, render_h, render_dpi) = resolve_render_dimensions(instance);

    [
        format!("hw.cpu.ncore={cores}"),
        format!("hw.ramSize={}", instance.ram_mb),
        format!("vm.heapSize={heap_mb}M"),
        format!("hw.lcd.width={render_w}"),
        format!("hw.lcd.height={render_h}"),
        format!("hw.lcd.density={render_dpi}"),
        format!("hw.lcd.vsync={vsync_hz}"),
        "hw.gpu.enabled=yes".to_string(),
        format!("hw.gpu.mode={gpu_mode}"),
        "hw.gpu.blacklisted=no".to_string(),
        // Keep goldfish `pipe` on Windows WHPX: `asg` thrashes `writeFully` with 60k+ tiny
        // notifications during large Unity asset/shader uploads and stalls game loading.
        "hw.gltransport=pipe".to_string(),
        "hw.gltransport.asg.dataRingSize=131072".to_string(),
        "hw.gltransport.asg.writeBufferSize=4194304".to_string(),
        format!("disk.cachePartition.size={cache_mb}M"),
        "hw.keyboard=yes".to_string(),
        "hw.keyboard.lid=no".to_string(),
        // Disable unused Qt bezel and environmental sensors for lower gaming overhead.
        "showDeviceFrame=no".to_string(),
        "hw.camera.back=none".to_string(),
        "hw.camera.front=none".to_string(),
        "hw.gps=no".to_string(),
        "hw.sensors.humidity=no".to_string(),
        "hw.sensors.pressure=no".to_string(),
        "hw.sensors.temperature=no".to_string(),
        "hw.sensors.light=no".to_string(),
        "hw.sensors.magnetic_field=no".to_string(),
        "hw.sensors.magnetic_field_uncalibrated=no".to_string(),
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
    build_android_sdk_plan_with_host_hz(instance, discovery, primary_display_refresh_hz())
}

/// Builds an Android SDK `emulator.exe` [`LaunchPlan`] using an explicit host refresh rate in Hz.
pub fn build_android_sdk_plan_with_host_hz(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
    host_refresh_hz: u32,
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

    let gpu_flag = resolve_android_gpu_mode(instance);
    let use_vulkan = should_enable_vulkan(instance);
    let cores = resolve_android_sdk_cores(instance);
    let (render_w, render_h, _) = resolve_render_dimensions(instance);

    let mut args = vec![
        "-avd".to_string(),
        avd_name.to_string(),
        "-cores".to_string(),
        cores.to_string(),
        "-memory".to_string(),
        instance.ram_mb.to_string(),
        "-gpu".to_string(),
        gpu_flag.to_string(),
        // Eliminate per-GL-call host/guest checksum hashing overhead during gameplay.
        "-feature".to_string(),
        "-GLPipeChecksum".to_string(),
    ];

    if use_vulkan {
        args.push("-feature".to_string());
        args.push("Vulkan".to_string());
        args.push("-feature".to_string());
        args.push("VulkanBatchedDescriptorSetUpdate".to_string());
        args.push("-feature".to_string());
        args.push("VulkanQueueSubmitWithCommands".to_string());
    }
    if instance.graphics.angle_backend != AngleBackend::SwiftShader {
        args.push("-feature".to_string());
        args.push("GLDirectMem".to_string());
    }
    if instance.graphics.gl_es_version != GlEsVersion::Auto || use_vulkan {
        args.push("-feature".to_string());
        args.push("GLESDynamicVersion".to_string());
    }

    // Android SDK emulator.exe on Windows does not support `-wifi-tap` with Windows TAP-Windows6
    // (passing `-wifi-tap` causes emulator.exe to exit 1 after netsim startup). Use NAT on Windows
    // AndroidSdk; BridgedTap remains active on QEMU WHPX and non-Windows AndroidSdk.
    let mut use_fast_netsim = false;
    match &instance.network_mode {
        NetworkMode::BridgedTap {
            interface_name,
            mac_address,
        } if !interface_name.trim().is_empty() && !cfg!(windows) => {
            args.push("-wifi-tap".to_string());
            args.push(interface_name.trim().to_string());
            if let Some(mac) = mac_address
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
            {
                args.push("-wifi-mac-address".to_string());
                args.push(mac.to_string());
            }
        }
        NetworkMode::BridgedTap { interface_name, .. }
            if !interface_name.trim().is_empty() && cfg!(windows) =>
        {
            warn!(
                instance_id = %instance.id,
                adapter = %interface_name.trim(),
                "Android SDK emulator.exe on Windows does not support -wifi-tap; falling back to NAT"
            );
            args.push("-netspeed".to_string());
            args.push("full".to_string());
            args.push("-netdelay".to_string());
            args.push("none".to_string());
            args.push("-netfast".to_string());
            use_fast_netsim = true;
        }
        _ => {
            args.push("-netspeed".to_string());
            args.push("full".to_string());
            args.push("-netdelay".to_string());
            args.push("none".to_string());
            args.push("-netfast".to_string());
            use_fast_netsim = true;
        }
    }

    // Match guest SurfaceFlinger vsync rate to the configured FPS cap or host monitor refresh
    // rate so frame pacing avoids beat-frequency judder (e.g. 144 Hz guest on a 60 Hz display).
    let vsync_rate = resolve_guest_vsync_hz(instance, host_refresh_hz);
    args.push("-vsync-rate".to_string());
    args.push(vsync_rate.to_string());

    if instance.cold_boot {
        args.push("-no-snapshot-load".to_string());
        args.push("-no-snapshot-save".to_string());
    }

    args.push("-dns-server".to_string());
    args.push("1.1.1.1,8.8.8.8".to_string());
    args.push("-no-boot-anim".to_string());
    args.push("-no-metrics".to_string());
    args.push("-skin".to_string());
    args.push(format!("{render_w}x{render_h}"));

    // Place `-netsim-args` at the very end as a single space-separated string per
    // `emulator -help-netsim-args`. Keep legacy libslirp (default) because `netsimd 1.0.29`'s
    // `--slirp-native` stalls guest Wi-Fi DHCP on "Obtaining IP address..." on Windows.
    if use_fast_netsim {
        args.push("-netsim-args".to_string());
        args.push("--no-test-beacons".to_string());
    }

    let mut env = Vec::new();
    if let Some(sdk_root) = program.parent().and_then(|p| p.parent()) {
        let sdk_str = sdk_root.to_string_lossy().into_owned();
        env.push(("ANDROID_SDK_ROOT".to_string(), sdk_str.clone()));
        env.push(("ANDROID_HOME".to_string(), sdk_str));
    }
    env.push((
        "MESA_SHADER_CACHE_DISABLE".to_string(),
        if instance.graphics.shader_cache {
            "0".to_string()
        } else {
            "1".to_string()
        },
    ));
    env.push((
        "MESA_SHADER_CACHE_MAX_SIZE".to_string(),
        format!("{}M", instance.graphics.gpu_cache_size_mb),
    ));
    // Windows NVIDIA/OpenGL persistent shader cache (MESA_* vars are Linux-only).
    if instance.graphics.shader_cache {
        let cache_bytes = u64::from(instance.graphics.gpu_cache_size_mb.max(64)) * 1024 * 1024;
        let shader_dir = androplay_core::AppConfig::default_data_dir()
            .join("cache")
            .join("shaders");
        env.push(("__GL_SHADER_DISK_CACHE".to_string(), "1".to_string()));
        env.push((
            "__GL_SHADER_DISK_CACHE_SKIP_CLEANUP".to_string(),
            "1".to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_SIZE".to_string(),
            cache_bytes.to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_PATH".to_string(),
            shader_dir.to_string_lossy().into_owned(),
        ));
    } else {
        env.push(("__GL_SHADER_DISK_CACHE".to_string(), "0".to_string()));
    }
    env.push((
        "ANDROID_EMULATOR_WAIT_TIME_BEFORE_KILL".to_string(),
        "5".to_string(),
    ));
    env.push(("QEMU_AUDIO_DAC_FIXED_FREQ".to_string(), "48000".to_string()));
    env.push((
        "ANDROID_EMU_ENABLE_VULKAN".to_string(),
        if use_vulkan {
            "1".to_string()
        } else {
            "0".to_string()
        },
    ));
    match instance.graphics.angle_backend {
        AngleBackend::D3d11 => {
            env.push(("ANGLE_DEFAULT_PLATFORM".to_string(), "d3d11".to_string()))
        }
        AngleBackend::D3d9 => env.push(("ANGLE_DEFAULT_PLATFORM".to_string(), "d3d9".to_string())),
        AngleBackend::Vulkan => {
            env.push(("ANGLE_DEFAULT_PLATFORM".to_string(), "vulkan".to_string()))
        }
        AngleBackend::Auto if gpu_flag == "angle_indirect" => {
            env.push(("ANGLE_DEFAULT_PLATFORM".to_string(), "d3d11".to_string()))
        }
        AngleBackend::Auto | AngleBackend::SwiftShader => {}
    }

    let adapter_note = match instance.graphics.gpu_adapter_index {
        Some(idx) => format!("adapter #{idx}"),
        None => "auto adapter".to_string(),
    };

    Ok(LaunchPlan {
        program,
        args,
        env,
        working_dir: None,
        notes: vec![
            format!(
                "Apply AVD config.ini overrides before boot for {} ({}x{} @ {} DPI)",
                avd_name, instance.width, instance.height, instance.dpi
            ),
            format!(
                "Graphics: -gpu {gpu_flag}, power={}, {adapter_note}, vulkan={use_vulkan}, cache={}MB",
                instance.graphics.gpu_power_mode, instance.graphics.gpu_cache_size_mb
            ),
        ],
    })
}

fn build_qemu_whpx_plan(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
) -> Result<LaunchPlan> {
    build_qemu_whpx_plan_with_ports(instance, discovery, Some(5555), None)
}

fn build_qemu_whpx_plan_with_ports(
    instance: &InstanceConfig,
    discovery: &RuntimeDiscovery,
    adb_port: Option<u16>,
    qmp_port: Option<u16>,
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

    let lower_disk = disk_image.to_ascii_lowercase();
    let format = if lower_disk.ends_with(".img") || lower_disk.ends_with(".raw") {
        "raw"
    } else {
        "qcow2"
    };

    let gl_gpu = instance.graphics.vulkan_enabled
        || matches!(instance.gpu, GpuBackend::VirtioGpu | GpuBackend::VulkanHost);
    let (render_w, render_h, _) = resolve_render_dimensions(instance);

    let mut args = vec![
        // Use `kernel-irqchip=off` on WHPX to avoid QEMU's "Ignoring request for interrupt
        // vector 0" APIC/MSI-X deadlock on Linux 6.x guests (BlissOS 16) during early boot.
        "-machine".to_string(),
        "q35,accel=whpx,kernel-irqchip=off".to_string(),
        "-cpu".to_string(),
        "host".to_string(),
        "-smp".to_string(),
        instance.cpu_cores.to_string(),
        "-m".to_string(),
        instance.ram_mb.to_string(),
        "-device".to_string(),
        "qemu-xhci".to_string(),
        "-device".to_string(),
        "usb-tablet".to_string(),
        "-device".to_string(),
        "virtio-keyboard-pci".to_string(),
        "-audiodev".to_string(),
        "dsound,id=snd0,out.buffer-length=20000,timer-period=5000".to_string(),
        "-device".to_string(),
        "ich9-intel-hda".to_string(),
        "-device".to_string(),
        "hda-output,audiodev=snd0".to_string(),
        "-vga".to_string(),
        if gl_gpu { "none" } else { "virtio" }.to_string(),
        "-display".to_string(),
        "sdl,gl=on".to_string(),
        // Host clock RTC avoids guest timer drift/catch-up stutter.
        // Note: omit `-object iothread` on Windows WHPX + `kernel-irqchip=off`; without
        // KVM `ioeventfd`/`irqfd`, a separate iothread contends for QEMU's BQL with
        // userspace APIC/vCPUs during early Linux 6.x boot and can deadlock the SDL thread.
        "-rtc".to_string(),
        "base=utc,clock=host".to_string(),
    ];

    if gl_gpu {
        // Use `virtio-vga-gl` (not `virtio-gpu-gl-pci`) so SeaBIOS/GRUB has a VGA framebuffer
        // before handing off to VirGL hardware-accelerated OpenGL ES 3.2 in BlissOS/Android-x86.
        args.push("-device".to_string());
        args.push(format!("virtio-vga-gl,xres={render_w},yres={render_h}"));
    }

    if let Some(iso) = instance
        .boot_iso_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-cdrom".to_string());
        args.push(iso.to_string());
        args.push("-boot".to_string());
        args.push("d".to_string());
    }

    if let Some(kernel) = instance
        .kernel_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-kernel".to_string());
        args.push(kernel.to_string());
        if let Some(initrd) = instance
            .initrd_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            args.push("-initrd".to_string());
            args.push(initrd.to_string());
        }
        args.push("-append".to_string());
        args.push(
            "root=/dev/ram0 androidboot.hardware=android_x86_64 androidboot.selinux=permissive"
                .to_string(),
        );
    }

    if let Some(qmp) = qmp_port {
        args.push("-qmp".to_string());
        args.push(format!("tcp:127.0.0.1:{qmp},server=on,wait=off"));
    }

    let (netdev_arg, net_device_arg) = match &instance.network_mode {
        NetworkMode::BridgedTap {
            interface_name,
            mac_address,
        } if !interface_name.trim().is_empty() => {
            let escaped_ifname = interface_name.trim().replace(',', ",,");
            let netdev = format!("tap,id=net0,ifname={escaped_ifname},script=no,downscript=no");
            let dev = match mac_address
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
            {
                Some(mac) => format!("virtio-net-pci,netdev=net0,mac={mac}"),
                None => "virtio-net-pci,netdev=net0".to_string(),
            };
            (netdev, dev)
        }
        _ => {
            let port = adb_port.unwrap_or(5555);
            (
                format!("user,id=net0,hostfwd=tcp:127.0.0.1:{port}-:5555"),
                "virtio-net-pci,netdev=net0".to_string(),
            )
        }
    };

    let escaped_disk = disk_image.replace(',', ",,");
    args.extend([
        "-netdev".to_string(),
        netdev_arg,
        "-device".to_string(),
        net_device_arg,
        "-drive".to_string(),
        format!("file={escaped_disk},if=none,id=disk0,format={format},cache=writeback,aio=threads,discard=unmap,detect-zeroes=unmap"),
        "-device".to_string(),
        "virtio-blk-pci,drive=disk0".to_string(),
    ]);

    let adapter_note = match instance.graphics.gpu_adapter_index {
        Some(idx) => format!("adapter #{idx}"),
        None => "auto adapter".to_string(),
    };

    let mut env = vec![
        // Ask SDL2 to center the QEMU window on spawn and on framebuffer resizes.
        ("SDL_VIDEO_CENTERED".to_string(), "1".to_string()),
    ];
    if instance.graphics.shader_cache {
        let cache_bytes = u64::from(instance.graphics.gpu_cache_size_mb.max(64)) * 1024 * 1024;
        let shader_dir = androplay_core::AppConfig::default_data_dir()
            .join("cache")
            .join("shaders");
        env.push(("__GL_SHADER_DISK_CACHE".to_string(), "1".to_string()));
        env.push((
            "__GL_SHADER_DISK_CACHE_SKIP_CLEANUP".to_string(),
            "1".to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_SIZE".to_string(),
            cache_bytes.to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_PATH".to_string(),
            shader_dir.to_string_lossy().into_owned(),
        ));
    }

    Ok(LaunchPlan {
        program,
        args,
        env,
        working_dir: None,
        notes: vec![
            format!(
                "Target guest display: {}x{} @ {} DPI (GPU: {})",
                render_w, render_h, instance.dpi, instance.gpu
            ),
            format!(
                "QEMU GPU tuning: power={}, {adapter_note}, vulkan={}",
                instance.graphics.gpu_power_mode, instance.graphics.vulkan_enabled
            ),
        ],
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
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("userdata.img");

    let (render_w, render_h, _) = resolve_render_dimensions(instance);
    let use_vulkan = instance.graphics.vulkan_enabled
        && instance.graphics.angle_backend != AngleBackend::SwiftShader;
    let use_angle = matches!(
        instance.gpu,
        GpuBackend::AngleD3d11 | GpuBackend::Auto
    ) || matches!(
        instance.graphics.angle_backend,
        AngleBackend::D3d11 | AngleBackend::Vulkan
    );

    let gpu_arg = format!(
        "backend=gfxstream,vulkan={use_vulkan},angle={use_angle},wsi=vk,width={render_w},height={render_h}"
    );

    let mut args = vec![
        "run".to_string(),
        "--hypervisor".to_string(),
        "whpx".to_string(),
        "--cpus".to_string(),
        instance.cpu_cores.to_string(),
        "--mem".to_string(),
        instance.ram_mb.to_string(),
        "--no-balloon".to_string(),
        "--gpu".to_string(),
        gpu_arg,
        "--display-window-keyboard".to_string(),
        "--display-window-mouse".to_string(),
        "--virtio-snd".to_string(),
        "--block".to_string(),
        format!("path={image_path},ro=false"),
    ];

    if instance.cpu_cores >= 4 {
        args.push("--host-cpu-topology".to_string());
    }

    if let Some(initrd) = instance
        .initrd_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-i".to_string());
        args.push(initrd.to_string());
    }

    let mut notes = vec![format!(
        "crosvm gfxstream VM configured for {}x{} @ {} DPI (vulkan={use_vulkan}, angle={use_angle})",
        render_w, render_h, instance.dpi
    )];

    if let Some(kernel) = instance
        .kernel_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-p".to_string());
        args.push(
            "console=ttyS0 androidboot.hardware=ranchu androidboot.selinux=permissive".to_string(),
        );
        args.push(kernel.to_string());
    } else {
        notes.push(
            "Tip: set Kernel Path (bzImage / kernel-ranchu) and optional Initrd Path in Instance Settings -> Device to boot Android directly under crosvm."
                .to_string(),
        );
    }

    let mut env = vec![
        // Ask SDL2 to center the QEMU window on spawn and on framebuffer resizes.
        ("SDL_VIDEO_CENTERED".to_string(), "1".to_string()),
    ];
    if instance.graphics.shader_cache {
        let cache_bytes = u64::from(instance.graphics.gpu_cache_size_mb.max(64)) * 1024 * 1024;
        let shader_dir = androplay_core::AppConfig::default_data_dir()
            .join("cache")
            .join("shaders");
        env.push(("__GL_SHADER_DISK_CACHE".to_string(), "1".to_string()));
        env.push((
            "__GL_SHADER_DISK_CACHE_SKIP_CLEANUP".to_string(),
            "1".to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_SIZE".to_string(),
            cache_bytes.to_string(),
        ));
        env.push((
            "__GL_SHADER_DISK_CACHE_PATH".to_string(),
            shader_dir.to_string_lossy().into_owned(),
        ));
    }

    Ok(LaunchPlan {
        program,
        args,
        env,
        working_dir: None,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialized_instance_uses_started_at_for_elapsed() {
        let started = Utc::now() - chrono::Duration::seconds(90);
        let info = RunningInstance {
            instance_id: Uuid::new_v4(),
            pid: 1,
            backend: BackendKind::QemuWhpx,
            started_at: started.to_rfc3339(),
            started_instant: None,
            adb_port: None,
            qmp_port: None,
        };
        let json = serde_json::to_string(&info).unwrap();
        let back: RunningInstance = serde_json::from_str(&json).unwrap();
        assert!(back.started_instant.is_none());
        assert!((90..95).contains(&back.elapsed_secs()));
    }

    #[test]
    fn running_instance_elapsed_secs_is_non_negative() {
        let info = RunningInstance {
            instance_id: Uuid::new_v4(),
            pid: 1234,
            backend: BackendKind::QemuWhpx,
            started_at: Utc::now().to_rfc3339(),
            started_instant: Some(std::time::Instant::now()),
            adb_port: None,
            qmp_port: None,
        };
        assert!(info.elapsed_secs() < 5);
    }

    #[test]
    fn instance_manager_take_recently_exited_drains_queue() {
        let mut manager = InstanceManager::new();
        let id = Uuid::new_v4();
        manager.recently_exited.push((id, 42));

        let drained = manager.take_recently_exited();
        assert_eq!(drained, vec![(id, 42)]);
        assert!(manager.take_recently_exited().is_empty());
    }

    #[test]
    fn set_instance_efficiency_mode_errors_when_not_running() {
        let manager = InstanceManager::new();
        let err = manager
            .set_instance_efficiency_mode(Uuid::new_v4(), true)
            .unwrap_err();
        assert!(err.to_string().contains("is not running"));
    }

    #[test]
    fn launch_instance_rejects_missing_bridged_tap_adapter_on_qemu() {
        let mut mgr = InstanceManager::new();
        let inst = InstanceConfig {
            backend: BackendKind::QemuWhpx,
            network_mode: NetworkMode::BridgedTap {
                interface_name: "NonExistent_AndroPlay_TAP_999".to_string(),
                mac_address: None,
            },
            ..Default::default()
        };
        let err = mgr
            .launch_instance(&inst, &RuntimeDiscovery::default())
            .unwrap_err();
        assert!(matches!(err, VmmError::MissingNetworkAdapter(_)));
    }

    #[test]
    fn tune_running_instance_tree_returns_zero_when_not_running() {
        let manager = InstanceManager::new();
        let instance = InstanceConfig::default();
        assert_eq!(
            manager.tune_running_instance_tree(Uuid::new_v4(), &instance),
            0
        );
    }
}
