//! Clap definitions for `androplay-cli`.

use std::path::PathBuf;

use androplay_core::{BackendKind, FpsCap, GpuBackend};
use androplay_store::RepoKind;
use clap::{Args, Parser, Subcommand, ValueEnum};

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
    /// Sample in-game frame pacing (gfxinfo jank and percentiles) for a running package.
    Bench(BenchArgs),
    /// Run ART speed-profile AOT compilation on an installed Android package to reduce JIT stutter.
    OptimizeApp(OptimizeAppArgs),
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
    /// Create a Windows TAP network bridge adapter (installs TAP-Windows via winget if missing).
    CreateBridge {
        /// Name for the created TAP adapter.
        #[arg(long, default_value = "AndroPlay-TAP")]
        name: String,
    },
    /// Autonomously install QEMU (if missing), download & verify BlissOS 16 GApps ISO, create QCOW2 disk, and register a ready-to-launch instance.
    SetupBlissos(SetupBlissosArgs),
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

/// Arguments for the `bench` subcommand.
#[derive(Debug, Args)]
pub struct BenchArgs {
    /// Android package name of the running game (e.g. `com.example.game`).
    pub package: String,
    /// Sampling window in seconds (play the game during this time).
    #[arg(long, default_value_t = 30)]
    pub seconds: u64,
    /// Optional ADB device serial.
    #[arg(long)]
    pub serial: Option<String>,
    /// Output stats as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for the `optimize-app` subcommand.
#[derive(Debug, Args)]
pub struct OptimizeAppArgs {
    /// Android package name to AOT-compile (e.g. `com.habby.archero2`).
    pub package: String,
    /// Optional ADB device serial.
    #[arg(long)]
    pub serial: Option<String>,
}

/// Arguments for the `setup-blissos` subcommand.
#[derive(Debug, Args)]
pub struct SetupBlissosArgs {
    /// Display name for the created BlissOS instance.
    #[arg(long, default_value = "BlissOS 16")]
    pub name: String,
    /// Sparse QCOW2 virtual disk size in gigabytes (8..=512).
    #[arg(long, default_value_t = 64)]
    pub disk_gb: u32,
    /// Optional explicit HTTPS URL to a BlissOS / Android-x86 `.iso` (auto-discovers latest BlissOS 16 GApps if omitted).
    #[arg(long)]
    pub iso_url: Option<String>,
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

pub(crate) fn parse_fps_cap(raw: &str) -> std::result::Result<FpsCap, String> {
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
        assert!(matches!(
            doctor_cli.command,
            Commands::Doctor { json: true }
        ));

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
        let clone_cli = Cli::try_parse_from(["androplay-cli", "clone", "Main", "Alt"]).unwrap();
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

    #[test]
    fn parse_create_bridge_default_and_custom_name() {
        let def = Cli::try_parse_from(["androplay-cli", "create-bridge"]).unwrap();
        match def.command {
            Commands::CreateBridge { name } => assert_eq!(name, "AndroPlay-TAP"),
            _ => panic!("expected CreateBridge"),
        }

        let custom =
            Cli::try_parse_from(["androplay-cli", "create-bridge", "--name", "MyBridge"]).unwrap();
        match custom.command {
            Commands::CreateBridge { name } => assert_eq!(name, "MyBridge"),
            _ => panic!("expected CreateBridge"),
        }
    }
}
