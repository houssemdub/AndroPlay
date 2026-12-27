//! Command-line interface for AndroPlay VM management, probing, APK install, and keymap export.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::AtomicBool;

use androplay_core::{
    check_latest_release, download_and_verify_update, estimate_admission, launch_msi_installer,
    probe_host_hardware, updates_staging_dir, AppConfig, BackendKind, FleetSpec, FpsCap,
    GpuBackend, HostHardwareInfo, InstanceConfig, Orientation, UpdateCheckResult,
};
use androplay_input::archero2_default_profile;
use androplay_store::{
    download_file_with_progress, fetch_repo_entries, install_bundle_via_adb, load_cached_entries,
    search_entries, verify_sha256, RepoConfig, RepoKind, RepoSource, StoreEntry,
};
use androplay_vmm::{
    build_launch_plan, delete_avd_snapshot, discover_runtimes, generate_avd_config_ini,
    list_avd_snapshots, load_avd_snapshot, run_doctor, save_avd_snapshot, AdbClient, CheckStatus,
    InstanceManager, RuntimeDiscovery,
};
use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

/// Top-level CLI entry point for AndroPlay.
#[derive(Debug, Parser)]
#[command(
    name = "androplay-cli",
    version,
    about = "AndroPlay Android emulator & gaming runtime CLI"
)]
pub struct Cli {
    /// Optional path to `config.toml` (defaults to `%LOCALAPPDATA%\\AndroPlay\\config.toml`).
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Commands,
}

/// Supported CLI subcommands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Probe host CPU, RAM, GPU, display refresh rate, WHPX, and emulator runtimes.
    Probe(ProbeArgs),
    /// Run host readiness diagnostics and report pass/warn/fail checks.
    Doctor {
        /// Output diagnostic report as formatted JSON.
        #[arg(long)]
        json: bool,
    },
    /// List configured Android instances from AppConfig.
    List {
        /// Output configured instances as formatted JSON.
        #[arg(long)]
        json: bool,
    },
    /// List currently connected/running ADB devices and emulators.
    Ps {
        /// Output connected devices as formatted JSON.
        #[arg(long)]
        json: bool,
    },
    /// Create a new Android instance and save it to AppConfig.
    Create(CreateArgs),
    /// Clone an existing instance to a new name.
    Clone(CloneArgs),
    /// Print the resolved LaunchPlan and generated AVD config.ini without launching.
    Plan(TargetArgs),
    /// Launch a configured instance via InstanceManager.
    Start(TargetArgs),
    /// Stop a running emulator instance by name, UUID, serial, or `all`.
    Stop {
        /// Target instance name, UUID, ADB serial, or `all`.
        target: String,
    },
    /// Manage AVD snapshots on a running emulator via ADB.
    Snapshot {
        /// Snapshot subcommand to execute.
        #[command(subcommand)]
        action: SnapshotAction,
    },
    /// Provision fleet instances from a `fleet.toml` file into AppConfig.
    Up {
        /// Path to the `fleet.toml` specification file.
        file: PathBuf,
    },
    /// Remove fleet instances defined in a `fleet.toml` file from AppConfig.
    Down {
        /// Path to the `fleet.toml` specification file.
        file: PathBuf,
    },
    /// Install an APK onto a running device or emulator via ADB.
    InstallApk(InstallApkArgs),
    /// Export a built-in game keymap profile to TOML or JSON.
    KeymapExport(KeymapExportArgs),
    /// Manage application repositories, search packages, and install via ADB.
    Store {
        /// Store subcommand to execute.
        #[command(subcommand)]
        action: StoreAction,
    },
    /// Check for or install AndroPlay application updates.
    Update {
        /// Update subcommand to execute.
        #[command(subcommand)]
        action: UpdateAction,
    },
}

/// Arguments for the `probe` subcommand.
#[derive(Debug, Args)]
pub struct ProbeArgs {
    /// Output probe results as formatted JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for the `create` subcommand.
#[derive(Debug, Args)]
pub struct CreateArgs {
    /// Human-readable name for the new instance.
    pub name: String,
    /// Display width in pixels.
    #[arg(long)]
    pub width: Option<u32>,
    /// Display height in pixels.
    #[arg(long)]
    pub height: Option<u32>,
    /// Display pixel density (DPI).
    #[arg(long)]
    pub dpi: Option<u32>,
    /// Number of virtual CPU cores.
    #[arg(long)]
    pub cores: Option<u32>,
    /// Guest RAM allocation in megabytes.
    #[arg(long)]
    pub ram: Option<u32>,
    /// Frame-rate cap (30, 60, 120, 165, 240, or unlimited).
    #[arg(long, value_parser = parse_fps_cap)]
    pub fps: Option<FpsCap>,
    /// Virtualization or bridge backend.
    #[arg(long, value_enum)]
    pub backend: Option<CliBackend>,
    /// Host/guest GPU acceleration backend.
    #[arg(long, value_enum)]
    pub gpu: Option<CliGpu>,
}

/// Arguments for the `clone` subcommand.
#[derive(Debug, Args)]
pub struct CloneArgs {
    /// Source instance name or UUID.
    pub source_name_or_id: String,
    /// Name for the cloned instance.
    pub new_name: String,
}

/// Arguments for subcommands targeting a single instance (`plan`, `start`).
#[derive(Debug, Args)]
pub struct TargetArgs {
    /// Target instance name or UUID.
    pub name_or_id: String,
}

/// Arguments for the `install-apk` subcommand.
#[derive(Debug, Args)]
pub struct InstallApkArgs {
    /// Path to the `.apk` file to install.
    pub apk_path: PathBuf,
    /// Optional ADB device serial (auto-selected if exactly one online device is attached).
    #[arg(long)]
    pub serial: Option<String>,
}

/// Arguments for the `keymap-export` subcommand.
#[derive(Debug, Args)]
pub struct KeymapExportArgs {
    /// Output file path (`.json` for JSON, otherwise TOML).
    pub output_path: PathBuf,
    /// Built-in game profile to export.
    #[arg(long, value_enum, default_value_t = CliGame::Archero2)]
    pub game: CliGame,
}

/// CLI-friendly backend selector mapped to [`BackendKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliBackend {
    /// Official Android SDK emulator (`emulator.exe`).
    #[value(name = "android-sdk", alias = "android")]
    AndroidSdk,
    /// QEMU with Windows Hypervisor Platform (WHPX).
    #[value(name = "qemu-whpx", alias = "qemu")]
    QemuWhpx,
    /// Windows Subsystem for Android over ADB.
    #[value(name = "wsa-adb", alias = "wsa")]
    WsaAdb,
    /// Custom crosvm-based lightweight VM.
    #[value(name = "crosvm-custom", alias = "crosvm")]
    CrosvmCustom,
}

impl From<CliBackend> for BackendKind {
    fn from(value: CliBackend) -> Self {
        match value {
            CliBackend::AndroidSdk => Self::AndroidSdk,
            CliBackend::QemuWhpx => Self::QemuWhpx,
            CliBackend::WsaAdb => Self::WsaAdb,
            CliBackend::CrosvmCustom => Self::CrosvmCustom,
        }
    }
}

/// CLI-friendly GPU backend selector mapped to [`GpuBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliGpu {
    /// Host Vulkan passthrough.
    #[value(name = "vulkan-host", alias = "vulkan")]
    VulkanHost,
    /// ANGLE translating OpenGL ES to Direct3D 11.
    #[value(name = "angle-d3d11", alias = "angle")]
    AngleD3d11,
    /// Native host OpenGL driver.
    #[value(name = "opengl-host", alias = "opengl")]
    OpenGlHost,
    /// VirtIO-GPU paravirtualized device.
    #[value(name = "virtio-gpu", alias = "virtio")]
    VirtioGpu,
    /// Automatically select the best backend.
    Auto,
}

impl From<CliGpu> for GpuBackend {
    fn from(value: CliGpu) -> Self {
        match value {
            CliGpu::VulkanHost => Self::VulkanHost,
            CliGpu::AngleD3d11 => Self::AngleD3d11,
            CliGpu::OpenGlHost => Self::OpenGlHost,
            CliGpu::VirtioGpu => Self::VirtioGpu,
            CliGpu::Auto => Self::Auto,
        }
    }
}

/// Built-in game keymap presets supported by `keymap-export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliGame {
    /// Archero 2 (`com.xq.archeroii`).
    Archero2,
}

/// Subcommands for `snapshot`.
#[derive(Debug, Subcommand)]
pub enum SnapshotAction {
    /// List available AVD snapshots on the target emulator.
    List {
        /// Optional ADB device serial (auto-selected if exactly one online device is attached).
        #[arg(long)]
        serial: Option<String>,
    },
    /// Save the current emulator state to a named AVD snapshot.
    Save {
        /// Snapshot name.
        name: String,
        /// Optional ADB device serial (auto-selected if exactly one online device is attached).
        #[arg(long)]
        serial: Option<String>,
    },
    /// Load a named AVD snapshot on the target emulator.
    Load {
        /// Snapshot name.
        name: String,
        /// Optional ADB device serial (auto-selected if exactly one online device is attached).
        #[arg(long)]
        serial: Option<String>,
    },
    /// Delete a named AVD snapshot from the target emulator.
    Delete {
        /// Snapshot name.
        name: String,
        /// Optional ADB device serial (auto-selected if exactly one online device is attached).
        #[arg(long)]
        serial: Option<String>,
    },
}

/// Subcommands for `store`.
#[derive(Debug, Subcommand)]
pub enum StoreAction {
    /// List configured application repositories.
    #[command(name = "list-repos")]
    ListRepos,
    /// Add a new application repository and save `repos.toml`.
    #[command(name = "add-repo")]
    AddRepo {
        /// Human-readable repository name.
        name: String,
        /// Repository index format (`fdroid`, `github`, or `json`).
        #[arg(value_enum)]
        kind: CliRepoKind,
        /// Index or API endpoint URL.
        url: String,
    },
    /// Search cached (or freshly fetched) repository entries.
    Search {
        /// Search query matching package name, title, summary, or category.
        query: String,
        /// Refresh repository indexes from remote URLs before searching.
        #[arg(long)]
        refresh: bool,
    },
    /// Download and install an app by URL, package name, or title via ADB.
    Install {
        /// Direct HTTP(S) URL, package name, or application title.
        target: String,
        /// Optional ADB device serial (auto-selected if exactly one online device is attached).
        #[arg(long)]
        serial: Option<String>,
    },
}

/// Subcommands for `update`.
#[derive(Debug, Subcommand)]
pub enum UpdateAction {
    /// Check GitHub Releases for a newer version of AndroPlay.
    Check {
        /// Output update check result as formatted JSON.
        #[arg(long)]
        json: bool,
    },
    /// Download, verify, and install the latest AndroPlay release.
    Install {
        /// Skip interactive confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
}

/// CLI-friendly repository format selector mapped to [`RepoKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliRepoKind {
    /// F-Droid compatible repository (`index-v1.json` or `index-v2.json`).
    #[value(name = "fdroid")]
    Fdroid,
    /// GitHub Releases API endpoint.
    #[value(name = "github")]
    Github,
    /// Custom JSON catalog.
    #[value(name = "json")]
    Json,
}

impl From<CliRepoKind> for RepoKind {
    fn from(value: CliRepoKind) -> Self {
        match value {
            CliRepoKind::Fdroid => Self::FDroidIndex,
            CliRepoKind::Github => Self::GitHubReleases,
            CliRepoKind::Json => Self::CustomJson,
        }
    }
}

fn parse_fps_cap(raw: &str) -> std::result::Result<FpsCap, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "30" => Ok(FpsCap::Fps30),
        "60" => Ok(FpsCap::Fps60),
        "120" => Ok(FpsCap::Fps120),
        "165" => Ok(FpsCap::Fps165),
        "240" => Ok(FpsCap::Fps240),
        "unlimited" | "0" => Ok(FpsCap::Unlimited),
        _ => Err(format!(
            "invalid FPS cap '{raw}'; expected 30, 60, 120, 165, 240, or unlimited"
        )),
    }
}

fn main() -> Result<()> {
    init_tracing();
    let cli = Cli::parse();
    let config_path = cli
        .config
        .unwrap_or_else(AppConfig::default_config_path);

    match cli.command {
        Commands::Probe(args) => cmd_probe(&args),
        Commands::Doctor { json } => cmd_doctor(json),
        Commands::List { json } => cmd_list(&config_path, json),
        Commands::Ps { json } => cmd_ps(json),
        Commands::Create(args) => cmd_create(&config_path, &args),
        Commands::Clone(args) => cmd_clone(&config_path, &args),
        Commands::Plan(args) => cmd_plan(&config_path, &args),
        Commands::Start(args) => cmd_start(&config_path, &args),
        Commands::Stop { target } => cmd_stop(&config_path, &target),
        Commands::Snapshot { action } => cmd_snapshot(&action),
        Commands::Up { file } => cmd_up(&config_path, &file),
        Commands::Down { file } => cmd_down(&config_path, &file),
        Commands::InstallApk(args) => cmd_install_apk(&args),
        Commands::KeymapExport(args) => cmd_keymap_export(&args),
        Commands::Store { action } => cmd_store(&action),
        Commands::Update { action } => cmd_update(action),
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn cmd_probe(args: &ProbeArgs) -> Result<()> {
    let hardware = probe_host_hardware();
    let runtimes = discover_runtimes();

    if args.json {
        let payload = serde_json::json!({
            "hardware": hardware,
            "runtimes": runtimes,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        print_probe_pretty(&hardware, &runtimes);
    }

    Ok(())
}

fn print_probe_pretty(hw: &HostHardwareInfo, rt: &RuntimeDiscovery) {
    println!("=== Host Hardware ===");
    println!("CPU:              {}", hw.cpu_brand);
    println!(
        "Cores:            {} physical / {} logical",
        hw.physical_cores, hw.logical_cores
    );
    println!(
        "RAM:              {} MB total / {} MB available",
        hw.total_ram_mb, hw.available_ram_mb
    );
    println!(
        "GPUs:             {}",
        if hw.gpu_names.is_empty() {
            "None detected".to_string()
        } else {
            hw.gpu_names.join(", ")
        }
    );
    println!("Display Refresh:  {} Hz", hw.primary_refresh_hz);
    println!(
        "WHPX Supported:   {}",
        if hw.whpx_supported { "yes" } else { "no" }
    );

    println!();
    println!("=== Discovered Runtimes ===");
    println!("adb.exe:          {}", format_opt_path(rt.adb_path.as_deref()));
    println!(
        "emulator.exe:     {}",
        format_opt_path(rt.android_emulator_path.as_deref())
    );
    println!("qemu-system:      {}", format_opt_path(rt.qemu_path.as_deref()));
    println!("crosvm.exe:       {}", format_opt_path(rt.crosvm_path.as_deref()));
    println!(
        "WSA Installed:    {}",
        if rt.wsa_installed { "yes" } else { "no" }
    );
}

fn format_opt_path(path: Option<&Path>) -> String {
    path.map(|p| p.display().to_string())
        .unwrap_or_else(|| "not found".to_string())
}

fn cmd_doctor(json: bool) -> Result<()> {
    let hw = probe_host_hardware();
    let runtimes = discover_runtimes();
    let report = run_doctor(&hw, &runtimes);

    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for check in &report.checks {
            let tag = match check.status {
                CheckStatus::Pass => "PASS",
                CheckStatus::Warn => "WARN",
                CheckStatus::Fail => "FAIL",
            };
            println!("[{tag}] {}: {}", check.title, check.detail);
            if let Some(hint) = &check.fix_hint {
                println!("       hint: {hint}");
            }
        }
        println!(
            "Summary: {} passed, {} warned, {} failed",
            report.passed, report.warned, report.failed
        );
    }

    if !report.is_healthy() {
        std::process::exit(1);
    }

    Ok(())
}

fn cmd_list(config_path: &Path, json: bool) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&config.instances)?);
        return Ok(());
    }

    if config.instances.is_empty() {
        println!(
            "No instances configured in {}. Use `androplay-cli create <name>` to add one.",
            config_path.display()
        );
        return Ok(());
    }

    println!("Configured instances ({}):", config.instances.len());
    for inst in &config.instances {
        let fps = inst
            .fps_cap
            .as_u32()
            .map(|v| format!("{v} FPS"))
            .unwrap_or_else(|| "Unlimited".to_string());
        println!(
            "- {} [{}] | {} | {}x{} @{}dpi | {}c / {}MB | {} | {}",
            inst.name,
            inst.id,
            inst.backend,
            inst.width,
            inst.height,
            inst.dpi,
            inst.cpu_cores,
            inst.ram_mb,
            fps,
            inst.gpu
        );
    }

    Ok(())
}

fn cmd_ps(json: bool) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_discovery(&discovery)?;
    let devices = adb.devices()?;

    if json {
        println!("{}", serde_json::to_string_pretty(&devices)?);
        return Ok(());
    }

    if devices.is_empty() {
        println!("No connected ADB devices or emulators found.");
        return Ok(());
    }

    println!("Connected ADB devices ({}):", devices.len());
    for dev in &devices {
        let model = dev.model.as_deref().unwrap_or("-");
        println!("- {} | {} | model: {}", dev.serial, dev.state, model);
    }

    Ok(())
}

fn cmd_create(config_path: &Path, args: &CreateArgs) -> Result<()> {
    let mut config = AppConfig::load_or_default(config_path)?;
    if config
        .instances
        .iter()
        .any(|inst| inst.name.eq_ignore_ascii_case(&args.name))
    {
        bail!("an instance named '{}' already exists", args.name);
    }

    let mut instance = InstanceConfig::create_preset_gaming_portrait(&args.name);
    if let Some(width) = args.width {
        instance.width = width;
    }
    if let Some(height) = args.height {
        instance.height = height;
    }
    if let Some(dpi) = args.dpi {
        instance.dpi = dpi;
    }
    if let Some(cores) = args.cores {
        instance.cpu_cores = cores;
    }
    if let Some(ram) = args.ram {
        instance.ram_mb = ram;
    }
    if let Some(fps) = args.fps {
        instance.fps_cap = fps;
    }
    if let Some(backend) = args.backend {
        instance.backend = backend.into();
    }
    if let Some(gpu) = args.gpu {
        instance.gpu = gpu.into();
    }

    instance.orientation = if instance.width > instance.height {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };

    let summary_id = instance.id;
    let summary_name = instance.name.clone();
    config.instances.push(instance);
    config.save(config_path)?;

    println!(
        "Created instance '{}' ({}) and saved to {}",
        summary_name,
        summary_id,
        config_path.display()
    );
    Ok(())
}

fn cmd_clone(config_path: &Path, args: &CloneArgs) -> Result<()> {
    let mut config = AppConfig::load_or_default(config_path)?;
    if config
        .instances
        .iter()
        .any(|inst| inst.name.eq_ignore_ascii_case(&args.new_name))
    {
        bail!("an instance named '{}' already exists", args.new_name);
    }

    let source = find_instance(&config.instances, &args.source_name_or_id)?.clone();
    let cloned = source.clone_instance(&args.new_name);
    let cloned_id = cloned.id;
    config.instances.push(cloned);
    config.save(config_path)?;

    println!(
        "Cloned '{}' -> '{}' ({}) and saved to {}",
        source.name,
        args.new_name,
        cloned_id,
        config_path.display()
    );
    Ok(())
}

fn cmd_plan(config_path: &Path, args: &TargetArgs) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    let instance = find_instance(&config.instances, &args.name_or_id)?;
    let discovery = discover_runtimes();
    let plan = build_launch_plan(instance, &discovery)?;
    let config_ini = generate_avd_config_ini(instance);

    println!("=== LaunchPlan for '{}' ({}) ===", instance.name, instance.id);
    println!("Binary: {}", plan.program.display());
    println!("Args:   {}", plan.args.join(" "));
    if let Some(dir) = &plan.working_dir {
        println!("CWD:    {}", dir.display());
    }
    if !plan.env.is_empty() {
        println!("Env:");
        for (k, v) in &plan.env {
            println!("  {k}={v}");
        }
    }
    if !plan.notes.is_empty() {
        println!("Notes:");
        for note in &plan.notes {
            println!("  - {note}");
        }
    }

    println!();
    println!("=== Generated AVD config.ini ===");
    print!("{config_ini}");
    Ok(())
}

fn cmd_start(config_path: &Path, args: &TargetArgs) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    let instance = find_instance(&config.instances, &args.name_or_id)?;
    let discovery = discover_runtimes();
    let mut manager = InstanceManager::new();
    let running = manager.launch_instance(instance, &discovery)?;

    println!(
        "Started '{}' ({}) | backend: {} | PID: {} | started_at: {}",
        instance.name, running.instance_id, running.backend, running.pid, running.started_at
    );
    Ok(())
}

fn cmd_stop(config_path: &Path, target: &str) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_discovery(&discovery)?;
    let devices = adb.devices()?;
    let online_emulators: Vec<_> = devices
        .iter()
        .filter(|d| d.state == "device" && d.serial.starts_with("emulator-"))
        .collect();

    if target.eq_ignore_ascii_case("all") {
        if online_emulators.is_empty() {
            println!("No running ADB emulator instances found.");
            return Ok(());
        }
        for dev in &online_emulators {
            adb.run_adb(&["-s", &dev.serial, "emu", "kill"])?;
            println!("Stopped emulator {}", dev.serial);
        }
        return Ok(());
    }

    let serial = if devices.iter().any(|d| d.serial == target) || target.starts_with("emulator-") {
        target.to_string()
    } else {
        let config = AppConfig::load_or_default(config_path)?;
        let instance = find_instance(&config.instances, target)?;
        match online_emulators.len() {
            0 => bail!(
                "instance '{}' resolved, but no running ADB emulator was found",
                instance.name
            ),
            1 => online_emulators[0].serial.clone(),
            n => {
                let list = online_emulators
                    .iter()
                    .map(|d| d.serial.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!(
                    "instance '{}' resolved, but {n} running emulators exist ({list}); pass an explicit serial",
                    instance.name
                );
            }
        }
    };

    adb.run_adb(&["-s", &serial, "emu", "kill"])?;
    println!("Stopped emulator {serial}");
    Ok(())
}

fn cmd_snapshot(action: &SnapshotAction) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_discovery(&discovery)?;

    match action {
        SnapshotAction::List { serial } => {
            let resolved = resolve_adb_serial(&adb, serial.as_deref())?;
            let snapshots = list_avd_snapshots(&adb, &resolved)?;
            if snapshots.is_empty() {
                println!("No snapshots found on {resolved}.");
                return Ok(());
            }
            println!("Snapshots on {resolved} ({}):", snapshots.len());
            for snap in snapshots {
                println!("- {} ({})", snap.name, snap.size_or_tag);
            }
        }
        SnapshotAction::Save { name, serial } => {
            let resolved = resolve_adb_serial(&adb, serial.as_deref())?;
            let out = save_avd_snapshot(&adb, &resolved, name)?;
            println!("Saved snapshot '{name}' on {resolved}: {out}");
        }
        SnapshotAction::Load { name, serial } => {
            let resolved = resolve_adb_serial(&adb, serial.as_deref())?;
            let out = load_avd_snapshot(&adb, &resolved, name)?;
            println!("Loaded snapshot '{name}' on {resolved}: {out}");
        }
        SnapshotAction::Delete { name, serial } => {
            let resolved = resolve_adb_serial(&adb, serial.as_deref())?;
            let out = delete_avd_snapshot(&adb, &resolved, name)?;
            println!("Deleted snapshot '{name}' on {resolved}: {out}");
        }
    }

    Ok(())
}

fn cmd_up(config_path: &Path, file: &Path) -> Result<()> {
    let spec = FleetSpec::load_from_file(file)?;
    let fleet_instances = spec.to_instance_configs()?;
    let mut config = AppConfig::load_or_default(config_path)?;

    let mut added = 0usize;
    let mut existing = 0usize;
    for inst in &fleet_instances {
        if config
            .instances
            .iter()
            .any(|cur| cur.name.eq_ignore_ascii_case(&inst.name))
        {
            existing += 1;
        } else {
            config.instances.push(inst.clone());
            added += 1;
        }
    }

    config.save(config_path)?;

    let hw = probe_host_hardware();
    let sample_ram_mb = fleet_instances
        .iter()
        .map(|i| i.ram_mb)
        .max()
        .unwrap_or(4096);
    let admission = estimate_admission(&hw, sample_ram_mb);

    println!(
        "Fleet '{}' provisioned to {}: {} added, {} already present ({} total in spec).",
        spec.fleet.name,
        config_path.display(),
        added,
        existing,
        fleet_instances.len()
    );
    println!(
        "Admission estimate ({} MB/instance): ~{} concurrent slot(s) available (available RAM: {} MB / {} MB total, will_swap: {}).",
        admission.instance_ram_mb,
        admission.estimated_slots,
        admission.available_ram_mb,
        admission.total_ram_mb,
        admission.will_swap
    );
    Ok(())
}

fn cmd_down(config_path: &Path, file: &Path) -> Result<()> {
    let spec = FleetSpec::load_from_file(file)?;
    let mut config = AppConfig::load_or_default(config_path)?;
    let before = config.instances.len();

    config.instances.retain(|inst| {
        !spec
            .instance
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&inst.name))
    });

    let removed = before.saturating_sub(config.instances.len());
    config.save(config_path)?;

    println!(
        "Fleet '{}' down: removed {} instance(s) from {} ({} remaining).",
        spec.fleet.name,
        removed,
        config_path.display(),
        config.instances.len()
    );
    Ok(())
}

fn resolve_adb_serial(adb: &AdbClient, serial: Option<&str>) -> Result<String> {
    match serial {
        Some(s) => Ok(s.to_string()),
        None => resolve_default_adb_serial(adb),
    }
}

fn cmd_install_apk(args: &InstallApkArgs) -> Result<()> {
    if !args.apk_path.is_file() {
        bail!("APK file not found: {}", args.apk_path.display());
    }

    let discovery = discover_runtimes();
    let adb = AdbClient::from_discovery(&discovery)?;
    let serial = match &args.serial {
        Some(s) => s.clone(),
        None => resolve_default_adb_serial(&adb)?,
    };

    let output = adb.install_apk(&serial, &args.apk_path)?;
    println!(
        "Installed {} on {}{}",
        args.apk_path.display(),
        serial,
        if output.is_empty() {
            String::new()
        } else {
            format!(": {output}")
        }
    );
    Ok(())
}

fn resolve_default_adb_serial(adb: &AdbClient) -> Result<String> {
    let devices = adb.devices()?;
    let online: Vec<_> = devices
        .into_iter()
        .filter(|d| d.state == "device")
        .collect();

    match online.len() {
        0 => bail!("no online ADB devices found; start an instance or pass --serial"),
        1 => Ok(online.into_iter().next().unwrap().serial),
        n => {
            let list = online
                .iter()
                .map(|d| d.serial.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            bail!("found {n} online ADB devices ({list}); specify one with --serial")
        }
    }
}

fn cmd_keymap_export(args: &KeymapExportArgs) -> Result<()> {
    let profile = match args.game {
        CliGame::Archero2 => archero2_default_profile(),
    };

    if let Some(parent) = args.output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create output directory {}", parent.display())
            })?;
        }
    }

    let is_json = args
        .output_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("json"))
        .unwrap_or(false);

    if is_json {
        profile.save_json(&args.output_path)?;
        println!(
            "Exported '{}' keymap (JSON) to {}",
            profile.name,
            args.output_path.display()
        );
    } else {
        profile.save_toml(&args.output_path)?;
        println!(
            "Exported '{}' keymap (TOML) to {}",
            profile.name,
            args.output_path.display()
        );
    }

    Ok(())
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn cmd_store(action: &StoreAction) -> Result<()> {
    match action {
        StoreAction::ListRepos => cmd_store_list_repos(),
        StoreAction::AddRepo { name, kind, url } => cmd_store_add_repo(name, *kind, url),
        StoreAction::Search { query, refresh } => cmd_store_search(query, *refresh),
        StoreAction::Install { target, serial } => cmd_store_install(target, serial.as_deref()),
    }
}

fn cmd_store_list_repos() -> Result<()> {
    let config = RepoConfig::load_or_default(&RepoConfig::default_repos_path())?;
    if config.repos.is_empty() {
        println!("No repositories configured.");
        return Ok(());
    }

    for repo in &config.repos {
        let status = if repo.enabled { "enabled" } else { "disabled" };
        println!(
            "{} [{}] ({:?}) - {} [{}]",
            repo.name, status, repo.kind, repo.url, repo.id
        );
    }
    Ok(())
}

fn cmd_store_add_repo(name: &str, kind: CliRepoKind, url: &str) -> Result<()> {
    let repos_path = RepoConfig::default_repos_path();
    let mut config = RepoConfig::load_or_default(&repos_path)?;
    config.repos.push(RepoSource {
        id: Uuid::new_v4(),
        name: name.to_string(),
        kind: kind.into(),
        url: url.to_string(),
        enabled: true,
    });
    config.save(&repos_path)?;
    println!(
        "Added repository '{}' ({}) to {}",
        name,
        url,
        repos_path.display()
    );
    Ok(())
}

fn cmd_store_search(query: &str, refresh: bool) -> Result<()> {
    let entries = collect_store_entries(refresh)?;
    let matches = search_entries(&entries, query, None);
    if matches.is_empty() {
        println!("No packages found matching '{query}'.");
        return Ok(());
    }

    for entry in matches {
        println!(
            "{} ({}) v{} [{}] - {}",
            entry.title, entry.package_name, entry.version, entry.repo_name, entry.summary
        );
    }
    Ok(())
}

fn cmd_store_install(target: &str, serial: Option<&str>) -> Result<()> {
    if target.starts_with("http://") || target.starts_with("https://") {
        let filename = filename_from_url(target);
        let (resolved_serial, output) =
            download_and_install_bundle(target, &filename, None, serial)?;
        println!(
            "Installed {} on {}{}",
            target,
            resolved_serial,
            if output.is_empty() {
                String::new()
            } else {
                format!(": {output}")
            }
        );
        return Ok(());
    }

    let entries = collect_store_entries(false)?;
    let entry = find_store_entry(&entries, target).cloned().with_context(|| {
        format!("no package found matching '{target}' (try `store search {target} --refresh`)")
    })?;

    let filename = filename_from_url(&entry.download_url);
    let expected_sha = entry.sha256.as_deref().filter(|s| !s.trim().is_empty());
    let (resolved_serial, output) =
        download_and_install_bundle(&entry.download_url, &filename, expected_sha, serial)?;

    println!(
        "Installed {} ({}) v{} on {}{}",
        entry.title,
        entry.package_name,
        entry.version,
        resolved_serial,
        if output.is_empty() {
            String::new()
        } else {
            format!(": {output}")
        }
    );
    Ok(())
}

fn collect_store_entries(refresh: bool) -> Result<Vec<StoreEntry>> {
    let config = RepoConfig::load_or_default(&RepoConfig::default_repos_path())?;
    let mut all_entries = Vec::new();

    for repo in config.repos.iter().filter(|r| r.enabled) {
        let loaded = if refresh {
            fetch_repo_entries(repo)
        } else if let Some(cached) = load_cached_entries(repo.id)? {
            Ok(cached)
        } else {
            fetch_repo_entries(repo)
        };

        match loaded {
            Ok(entries) => all_entries.extend(entries),
            Err(err) => {
                eprintln!("Warning: failed to load repository '{}': {err}", repo.name);
            }
        }
    }

    Ok(all_entries)
}

fn cmd_update(action: UpdateAction) -> Result<()> {
    match action {
        UpdateAction::Check { json } => {
            let result = check_latest_release()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                match result {
                    UpdateCheckResult::UpToDate { current, .. } => {
                        println!("AndroPlay v{current} is up to date.");
                    }
                    UpdateCheckResult::UpdateAvailable { current, release } => {
                        println!(
                            "Update available: v{current} -> v{} ({})",
                            release.version, release.html_url
                        );
                    }
                }
            }
        }
        UpdateAction::Install { yes } => {
            let result = check_latest_release()?;
            let (current, release) = match result {
                UpdateCheckResult::UpToDate { current, .. } => {
                    println!("AndroPlay v{current} is up to date.");
                    return Ok(());
                }
                UpdateCheckResult::UpdateAvailable { current, release } => (current, release),
            };

            let size_label = release
                .msi_asset
                .as_ref()
                .map(|a| format!("{:.1} MB", a.size_bytes as f64 / (1024.0 * 1024.0)))
                .unwrap_or_else(|| "unknown size".to_string());
            println!(
                "Update available: v{current} -> {} ({size_label})",
                release.tag_name
            );

            if !yes {
                print!("Download and install update? [y/N]: ");
                io::stdout().flush()?;
                let mut input = String::new();
                io::stdin().read_line(&mut input)?;
                let answer = input.trim().to_ascii_lowercase();
                if answer != "y" && answer != "yes" {
                    println!("Update cancelled.");
                    return Ok(());
                }
            }

            let mut last_pct: Option<u64> = None;
            let msi_path = download_and_verify_update(&release, &updates_staging_dir(), |p| {
                if let Some(total) = p.total_bytes.filter(|&t| t > 0) {
                    let pct = (p.downloaded_bytes * 100 / total).min(100);
                    if last_pct != Some(pct) && (pct % 10 == 0 || pct == 100) {
                        last_pct = Some(pct);
                        println!("Downloading: {pct}% ({}/{total} bytes)", p.downloaded_bytes);
                    }
                }
            })?;
            launch_msi_installer(&msi_path)?;
            println!("Launched installer: {}", msi_path.display());
        }
    }
    Ok(())
}

fn find_store_entry<'a>(entries: &'a [StoreEntry], target: &str) -> Option<&'a StoreEntry> {
    let trimmed = target.trim();
    if let Some(exact_pkg) = entries
        .iter()
        .find(|e| e.package_name.eq_ignore_ascii_case(trimmed))
    {
        return Some(exact_pkg);
    }

    if let Some(exact_title) = entries.iter().find(|e| e.title.eq_ignore_ascii_case(trimmed)) {
        return Some(exact_title);
    }

    search_entries(entries, trimmed, None).into_iter().next()
}

fn filename_from_url(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment.split('?').next().unwrap_or(without_fragment);
    let candidate = without_query.rsplit('/').next().unwrap_or_default().trim();

    let lower = candidate.to_ascii_lowercase();
    if !candidate.is_empty()
        && (lower.ends_with(".apk")
            || lower.ends_with(".xapk")
            || lower.ends_with(".apkm")
            || lower.ends_with(".zip"))
    {
        candidate.to_string()
    } else {
        "androplay_download.apk".to_string()
    }
}

fn download_and_install_bundle(
    url: &str,
    filename: &str,
    expected_sha256: Option<&str>,
    serial: Option<&str>,
) -> Result<(String, String)> {
    let dest_path = std::env::temp_dir().join(format!("androplay_{}_{}", std::process::id(), filename));
    let _guard = TempFileGuard(dest_path.clone());

    let cancel = AtomicBool::new(false);
    download_file_with_progress(url, &dest_path, &cancel, |_| {})?;

    if let Some(sha) = expected_sha256 {
        verify_sha256(&dest_path, sha)?;
    }

    let discovery = discover_runtimes();
    let adb = AdbClient::from_discovery(&discovery)?;
    let resolved_serial = match serial {
        Some(s) => s.to_string(),
        None => resolve_default_adb_serial(&adb)?,
    };

    let output = install_bundle_via_adb(&adb, &resolved_serial, &dest_path)?;
    Ok((resolved_serial, output))
}

/// Finds an instance by UUID or name (exact match first, then case-insensitive).
fn find_instance<'a>(instances: &'a [InstanceConfig], name_or_id: &str) -> Result<&'a InstanceConfig> {
    if let Ok(uuid) = Uuid::from_str(name_or_id.trim()) {
        if let Some(found) = instances.iter().find(|inst| inst.id == uuid) {
            return Ok(found);
        }
    }

    if let Some(exact) = instances.iter().find(|inst| inst.name == name_or_id) {
        return Ok(exact);
    }

    if let Some(ci) = instances
        .iter()
        .find(|inst| inst.name.eq_ignore_ascii_case(name_or_id))
    {
        return Ok(ci);
    }

    bail!("no instance found matching '{name_or_id}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_probe_pretty_and_json() {
        let cli = Cli::try_parse_from(["androplay-cli", "probe"]).unwrap();
        match cli.command {
            Commands::Probe(args) => assert!(!args.json),
            _ => panic!("expected Probe"),
        }

        let cli_json = Cli::try_parse_from(["androplay-cli", "probe", "--json"]).unwrap();
        match cli_json.command {
            Commands::Probe(args) => assert!(args.json),
            _ => panic!("expected Probe"),
        }
    }

    #[test]
    fn parse_list_with_global_config() {
        let cli =
            Cli::try_parse_from(["androplay-cli", "--config", "custom.toml", "list"]).unwrap();
        assert_eq!(cli.config, Some(PathBuf::from("custom.toml")));
        assert!(matches!(cli.command, Commands::List { json: false }));

        let cli_json = Cli::try_parse_from(["androplay-cli", "list", "--json"]).unwrap();
        assert!(matches!(cli_json.command, Commands::List { json: true }));
    }

    #[test]
    fn parse_doctor_and_ps_json() {
        let doctor_cli = Cli::try_parse_from(["androplay-cli", "doctor", "--json"]).unwrap();
        assert!(matches!(doctor_cli.command, Commands::Doctor { json: true }));

        let doctor_default = Cli::try_parse_from(["androplay-cli", "doctor"]).unwrap();
        assert!(matches!(
            doctor_default.command,
            Commands::Doctor { json: false }
        ));

        let ps_cli = Cli::try_parse_from(["androplay-cli", "ps", "--json"]).unwrap();
        assert!(matches!(ps_cli.command, Commands::Ps { json: true }));

        let ps_default = Cli::try_parse_from(["androplay-cli", "ps"]).unwrap();
        assert!(matches!(ps_default.command, Commands::Ps { json: false }));
    }

    #[test]
    fn parse_snapshot_subcommands() {
        let list_cli = Cli::try_parse_from([
            "androplay-cli",
            "snapshot",
            "list",
            "--serial",
            "emulator-5554",
        ])
        .unwrap();
        match list_cli.command {
            Commands::Snapshot {
                action: SnapshotAction::List { serial },
            } => assert_eq!(serial.as_deref(), Some("emulator-5554")),
            _ => panic!("expected Snapshot List"),
        }

        let save_cli =
            Cli::try_parse_from(["androplay-cli", "snapshot", "save", "clean-boot"]).unwrap();
        match save_cli.command {
            Commands::Snapshot {
                action: SnapshotAction::Save { name, serial },
            } => {
                assert_eq!(name, "clean-boot");
                assert!(serial.is_none());
            }
            _ => panic!("expected Snapshot Save"),
        }

        let load_cli = Cli::try_parse_from([
            "androplay-cli",
            "snapshot",
            "load",
            "clean-boot",
            "--serial",
            "emulator-5556",
        ])
        .unwrap();
        match load_cli.command {
            Commands::Snapshot {
                action: SnapshotAction::Load { name, serial },
            } => {
                assert_eq!(name, "clean-boot");
                assert_eq!(serial.as_deref(), Some("emulator-5556"));
            }
            _ => panic!("expected Snapshot Load"),
        }

        let delete_cli =
            Cli::try_parse_from(["androplay-cli", "snapshot", "delete", "clean-boot"]).unwrap();
        match delete_cli.command {
            Commands::Snapshot {
                action: SnapshotAction::Delete { name, serial },
            } => {
                assert_eq!(name, "clean-boot");
                assert!(serial.is_none());
            }
            _ => panic!("expected Snapshot Delete"),
        }
    }

    #[test]
    fn parse_up_down_and_stop() {
        let up_cli = Cli::try_parse_from(["androplay-cli", "up", "fleet.toml"]).unwrap();
        match up_cli.command {
            Commands::Up { file } => assert_eq!(file, PathBuf::from("fleet.toml")),
            _ => panic!("expected Up"),
        }

        let down_cli = Cli::try_parse_from(["androplay-cli", "down", "fleet.toml"]).unwrap();
        match down_cli.command {
            Commands::Down { file } => assert_eq!(file, PathBuf::from("fleet.toml")),
            _ => panic!("expected Down"),
        }

        let stop_cli = Cli::try_parse_from(["androplay-cli", "stop", "all"]).unwrap();
        match stop_cli.command {
            Commands::Stop { target } => assert_eq!(target, "all"),
            _ => panic!("expected Stop"),
        }
    }

    #[test]
    fn parse_create_with_all_flags() {
        let cli = Cli::try_parse_from([
            "androplay-cli",
            "create",
            "ArcheroArena",
            "--width",
            "1080",
            "--height",
            "1920",
            "--dpi",
            "420",
            "--cores",
            "8",
            "--ram",
            "12288",
            "--fps",
            "165",
            "--backend",
            "qemu-whpx",
            "--gpu",
            "vulkan-host",
        ])
        .unwrap();

        match cli.command {
            Commands::Create(args) => {
                assert_eq!(args.name, "ArcheroArena");
                assert_eq!(args.width, Some(1080));
                assert_eq!(args.height, Some(1920));
                assert_eq!(args.dpi, Some(420));
                assert_eq!(args.cores, Some(8));
                assert_eq!(args.ram, Some(12288));
                assert_eq!(args.fps, Some(FpsCap::Fps165));
                assert_eq!(args.backend, Some(CliBackend::QemuWhpx));
                assert_eq!(args.gpu, Some(CliGpu::VulkanHost));
            }
            _ => panic!("expected Create"),
        }
    }

    #[test]
    fn parse_create_unlimited_fps_and_aliases() {
        let cli = Cli::try_parse_from([
            "androplay-cli",
            "create",
            "WsaTest",
            "--fps",
            "unlimited",
            "--backend",
            "wsa",
            "--gpu",
            "angle",
        ])
        .unwrap();

        match cli.command {
            Commands::Create(args) => {
                assert_eq!(args.fps, Some(FpsCap::Unlimited));
                assert_eq!(args.backend, Some(CliBackend::WsaAdb));
                assert_eq!(args.gpu, Some(CliGpu::AngleD3d11));
            }
            _ => panic!("expected Create"),
        }
    }

    #[test]
    fn parse_create_rejects_invalid_fps() {
        let err =
            Cli::try_parse_from(["androplay-cli", "create", "BadFps", "--fps", "75"]).unwrap_err();
        assert!(err.to_string().contains("invalid FPS cap"));
    }

    #[test]
    fn parse_clone_plan_and_start() {
        let clone_cli =
            Cli::try_parse_from(["androplay-cli", "clone", "Main", "Alt"]).unwrap();
        match clone_cli.command {
            Commands::Clone(args) => {
                assert_eq!(args.source_name_or_id, "Main");
                assert_eq!(args.new_name, "Alt");
            }
            _ => panic!("expected Clone"),
        }

        let plan_cli = Cli::try_parse_from(["androplay-cli", "plan", "Main"]).unwrap();
        match plan_cli.command {
            Commands::Plan(args) => assert_eq!(args.name_or_id, "Main"),
            _ => panic!("expected Plan"),
        }

        let start_cli = Cli::try_parse_from(["androplay-cli", "start", "Main"]).unwrap();
        match start_cli.command {
            Commands::Start(args) => assert_eq!(args.name_or_id, "Main"),
            _ => panic!("expected Start"),
        }
    }

    #[test]
    fn parse_install_apk() {
        let cli = Cli::try_parse_from([
            "androplay-cli",
            "install-apk",
            "C:\\apks\\archero2.apk",
            "--serial",
            "127.0.0.1:5555",
        ])
        .unwrap();

        match cli.command {
            Commands::InstallApk(args) => {
                assert_eq!(args.apk_path, PathBuf::from("C:\\apks\\archero2.apk"));
                assert_eq!(args.serial.as_deref(), Some("127.0.0.1:5555"));
            }
            _ => panic!("expected InstallApk"),
        }
    }

    #[test]
    fn parse_keymap_export_default_and_explicit_game() {
        let cli_default =
            Cli::try_parse_from(["androplay-cli", "keymap-export", "archero2.toml"]).unwrap();
        match cli_default.command {
            Commands::KeymapExport(args) => {
                assert_eq!(args.output_path, PathBuf::from("archero2.toml"));
                assert_eq!(args.game, CliGame::Archero2);
            }
            _ => panic!("expected KeymapExport"),
        }

        let cli_explicit = Cli::try_parse_from([
            "androplay-cli",
            "keymap-export",
            "archero2.json",
            "--game",
            "archero2",
        ])
        .unwrap();
        match cli_explicit.command {
            Commands::KeymapExport(args) => {
                assert_eq!(args.output_path, PathBuf::from("archero2.json"));
                assert_eq!(args.game, CliGame::Archero2);
            }
            _ => panic!("expected KeymapExport"),
        }
    }

    #[test]
    fn find_instance_matches_uuid_exact_and_case_insensitive() {
        let a = InstanceConfig::create_preset_gaming_portrait("Arena");
        let a_id = a.id.to_string();
        let instances = vec![a];

        assert_eq!(find_instance(&instances, &a_id).unwrap().name, "Arena");
        assert_eq!(find_instance(&instances, "Arena").unwrap().name, "Arena");
        assert_eq!(find_instance(&instances, "arena").unwrap().name, "Arena");
        assert!(find_instance(&instances, "missing").is_err());
    }

    #[test]
    fn parse_store_list_repos() {
        let cli = Cli::try_parse_from(["androplay-cli", "store", "list-repos"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Store {
                action: StoreAction::ListRepos
            }
        ));
    }

    #[test]
    fn parse_store_add_repo() {
        for (kind_str, expected_kind) in [
            ("fdroid", CliRepoKind::Fdroid),
            ("github", CliRepoKind::Github),
            ("json", CliRepoKind::Json),
        ] {
            let cli = Cli::try_parse_from([
                "androplay-cli",
                "store",
                "add-repo",
                "MyRepo",
                kind_str,
                "https://example.com/repo.json",
            ])
            .unwrap();

            match cli.command {
                Commands::Store {
                    action: StoreAction::AddRepo { name, kind, url },
                } => {
                    assert_eq!(name, "MyRepo");
                    assert_eq!(kind, expected_kind);
                    assert_eq!(url, "https://example.com/repo.json");
                }
                _ => panic!("expected Store AddRepo"),
            }
        }
    }

    #[test]
    fn parse_store_search_with_and_without_refresh() {
        let cli = Cli::try_parse_from(["androplay-cli", "store", "search", "aurora"]).unwrap();
        match cli.command {
            Commands::Store {
                action: StoreAction::Search { query, refresh },
            } => {
                assert_eq!(query, "aurora");
                assert!(!refresh);
            }
            _ => panic!("expected Store Search"),
        }

        let cli_refresh =
            Cli::try_parse_from(["androplay-cli", "store", "search", "aurora", "--refresh"])
                .unwrap();
        match cli_refresh.command {
            Commands::Store {
                action: StoreAction::Search { query, refresh },
            } => {
                assert_eq!(query, "aurora");
                assert!(refresh);
            }
            _ => panic!("expected Store Search"),
        }
    }

    #[test]
    fn parse_store_install_with_and_without_serial() {
        let cli = Cli::try_parse_from([
            "androplay-cli",
            "store",
            "install",
            "https://example.com/app.xapk",
        ])
        .unwrap();
        match cli.command {
            Commands::Store {
                action: StoreAction::Install { target, serial },
            } => {
                assert_eq!(target, "https://example.com/app.xapk");
                assert!(serial.is_none());
            }
            _ => panic!("expected Store Install"),
        }

        let cli_serial = Cli::try_parse_from([
            "androplay-cli",
            "store",
            "install",
            "com.aurora.store",
            "--serial",
            "127.0.0.1:5555",
        ])
        .unwrap();
        match cli_serial.command {
            Commands::Store {
                action: StoreAction::Install { target, serial },
            } => {
                assert_eq!(target, "com.aurora.store");
                assert_eq!(serial.as_deref(), Some("127.0.0.1:5555"));
            }
            _ => panic!("expected Store Install"),
        }
    }

    #[test]
    fn filename_from_url_extracts_valid_bundle_names_and_falls_back() {
        assert_eq!(
            filename_from_url("https://example.com/releases/AuroraStore_4.5.1.apk?dl=1"),
            "AuroraStore_4.5.1.apk"
        );
        assert_eq!(
            filename_from_url("https://example.com/game.xapk#frag"),
            "game.xapk"
        );
        assert_eq!(
            filename_from_url("https://example.com/download/latest"),
            "androplay_download.apk"
        );
    }

    #[test]
    fn find_store_entry_prefers_exact_package_then_title_then_search() {
        let entries = vec![
            StoreEntry {
                package_name: "com.example.other".to_string(),
                title: "Aurora Helper".to_string(),
                summary: "Helper".to_string(),
                version: "1.0".to_string(),
                size_bytes: None,
                sha256: None,
                download_url: "https://example.com/helper.apk".to_string(),
                repo_name: "Test".to_string(),
                category: "Tools".to_string(),
            },
            StoreEntry {
                package_name: "com.aurora.store".to_string(),
                title: "Aurora Store".to_string(),
                summary: "FOSS client".to_string(),
                version: "4.5".to_string(),
                size_bytes: None,
                sha256: None,
                download_url: "https://example.com/aurora.apk".to_string(),
                repo_name: "Test".to_string(),
                category: "System".to_string(),
            },
        ];

        assert_eq!(
            find_store_entry(&entries, "com.aurora.store")
                .unwrap()
                .package_name,
            "com.aurora.store"
        );
        assert_eq!(
            find_store_entry(&entries, "aurora store")
                .unwrap()
                .package_name,
            "com.aurora.store"
        );
        assert_eq!(
            find_store_entry(&entries, "helper").unwrap().package_name,
            "com.example.other"
        );
        assert!(find_store_entry(&entries, "nonexistent").is_none());
    }

    #[test]
    fn parse_update_check() {
        let cli = Cli::try_parse_from(["androplay-cli", "update", "check"]).unwrap();
        match cli.command {
            Commands::Update {
                action: UpdateAction::Check { json },
            } => assert!(!json),
            _ => panic!("expected Update Check"),
        }
    }

    #[test]
    fn parse_update_check_json() {
        let cli = Cli::try_parse_from(["androplay-cli", "update", "check", "--json"]).unwrap();
        match cli.command {
            Commands::Update {
                action: UpdateAction::Check { json },
            } => assert!(json),
            _ => panic!("expected Update Check --json"),
        }
    }

    #[test]
    fn parse_update_install_yes() {
        let cli = Cli::try_parse_from(["androplay-cli", "update", "install", "--yes"]).unwrap();
        match cli.command {
            Commands::Update {
                action: UpdateAction::Install { yes },
            } => assert!(yes),
            _ => panic!("expected Update Install --yes"),
        }

        let cli_no_yes = Cli::try_parse_from(["androplay-cli", "update", "install"]).unwrap();
        match cli_no_yes.command {
            Commands::Update {
                action: UpdateAction::Install { yes },
            } => assert!(!yes),
            _ => panic!("expected Update Install"),
        }
    }
}
