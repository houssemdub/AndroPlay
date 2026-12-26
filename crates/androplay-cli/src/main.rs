//! Command-line interface for AndroPlay VM management, probing, APK install, and keymap export.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use androplay_core::{
    probe_host_hardware, AppConfig, BackendKind, FpsCap, GpuBackend, HostHardwareInfo,
    InstanceConfig, Orientation,
};
use androplay_input::archero2_default_profile;
use androplay_vmm::{
    build_launch_plan, discover_runtimes, generate_avd_config_ini, AdbClient, InstanceManager,
    RuntimeDiscovery,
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
    /// List configured Android instances from AppConfig.
    List,
    /// Create a new Android instance and save it to AppConfig.
    Create(CreateArgs),
    /// Clone an existing instance to a new name.
    Clone(CloneArgs),
    /// Print the resolved LaunchPlan and generated AVD config.ini without launching.
    Plan(TargetArgs),
    /// Launch a configured instance via InstanceManager.
    Start(TargetArgs),
    /// Install an APK onto a running device or emulator via ADB.
    InstallApk(InstallApkArgs),
    /// Export a built-in game keymap profile to TOML or JSON.
    KeymapExport(KeymapExportArgs),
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
        Commands::List => cmd_list(&config_path),
        Commands::Create(args) => cmd_create(&config_path, &args),
        Commands::Clone(args) => cmd_clone(&config_path, &args),
        Commands::Plan(args) => cmd_plan(&config_path, &args),
        Commands::Start(args) => cmd_start(&config_path, &args),
        Commands::InstallApk(args) => cmd_install_apk(&args),
        Commands::KeymapExport(args) => cmd_keymap_export(&args),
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

fn cmd_list(config_path: &Path) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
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
        assert!(matches!(cli.command, Commands::List));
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
}
