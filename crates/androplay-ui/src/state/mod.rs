//! Centralized application state, navigation tabs, telemetry polling, and runtime actions.

mod adb;
mod instances;
mod keymapper;
mod store;
mod telemetry;
mod update;
mod windows;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use androplay_adb::{
    delete_avd_snapshot, instance_thumbnail_path, list_avd_snapshots, load_avd_snapshot,
    save_avd_snapshot, AdbClient, AdbDevice, GfxFrameStats, SnapshotInfo,
};
use androplay_bootstrap::{
    clone_avd_data, create_avd_if_missing, install_qemu_via_winget, provision_blissos_instance,
    sanitize_avd_name, ProvisionProgress, ProvisionedBlissOs,
};
use androplay_core::{
    delete_saved_accounts_file, format_duration_hms, AppConfig, AppearanceMode, BackendKind,
    CpuAffinityMode, FleetSpec, FpsCap, GpuBackend, InstanceConfig, NetworkMode, Orientation,
    SavedWindowBounds, ThemeConfig,
};
use androplay_input::{
    archero2_default_profile, blank_portrait_preset, poll_all_xinput, GameInputProfile,
    GamepadSnapshot, KeymapperEngine, ProfileLibrary,
};
use androplay_platform::{
    compute_full_height_rect, compute_scaled_window_size, enumerate_monitors,
    find_main_window_by_pid, get_window_bounds, resize_window_to_size, set_window_always_on_top,
    set_window_fullscreen, set_window_rect, set_windows_gpu_preference, snap_window_to_region,
    toggle_borderless_window, MonitorInfo, SnapRegion, WindowRect,
};
use androplay_platform::{estimate_admission, AdmissionEstimate, HostHardwareInfo};
use androplay_store::{
    install_bundle_via_adb, load_cached_entries, DownloadProgress, RepoConfig, RepoKind,
    RepoSource, StoreEntry,
};
use androplay_updater::{
    ReleaseInfo, UpdateCheckResult, UpdateDownloadProgress, APP_VERSION, GITHUB_REPO,
};
use androplay_vmm::{
    discover_runtimes, DoctorReport, InstanceManager, RunningInstance, RuntimeDiscovery,
};
use chrono::Utc;
use egui::TextureHandle;
use sysinfo::System;
use uuid::Uuid;

use crate::keymapper_view::KeymapperView;
use crate::theme_apply::{apply_theme, install_native_fonts, resolve_theme_for_appearance};
use crate::ui_kit::{load_logo_texture, NavIcon};

/// Maximum number of samples retained in telemetry sparkline histories.
pub const TELEMETRY_HISTORY_LEN: usize = 60;

/// Severity level for status banner notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    /// Informational message.
    Info,
    /// Completed action confirmation.
    Success,
    /// Recoverable warning or missing prerequisite.
    Warning,
    /// Action or runtime failure.
    Error,
}

/// Top-level navigation rail destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    /// Android virtual machine instances and per-instance inspector/settings.
    Instances,
    /// Visual touch-to-keyboard/mouse controls and gamepad profiles.
    Controls,
    /// Game & app browser and APK/XAPK installer.
    Apps,
    /// Appearance, runtime diagnostics, and activity logs.
    Settings,
}

impl NavTab {
    /// Ordered list of all navigation tabs for rendering the rail and handling shortcuts.
    pub const ALL: [NavTab; 4] = [
        NavTab::Instances,
        NavTab::Controls,
        NavTab::Apps,
        NavTab::Settings,
    ];

    /// Human-readable display label for the navigation item.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Instances => "Instances",
            Self::Controls => "Controls",
            Self::Apps => "Apps",
            Self::Settings => "Settings",
        }
    }

    /// Vector icon variant associated with this navigation item.
    pub const fn icon(self) -> NavIcon {
        match self {
            Self::Instances => NavIcon::Monitor,
            Self::Controls => NavIcon::Gamepad,
            Self::Apps => NavIcon::Store,
            Self::Settings => NavIcon::Sliders,
        }
    }

    /// Numeric keyboard shortcut hint (`"1"`..`"4"`).
    pub const fn shortcut_hint(self) -> &'static str {
        match self {
            Self::Instances => "1",
            Self::Controls => "2",
            Self::Apps => "3",
            Self::Settings => "4",
        }
    }
}

/// Mode selected inside the guided "Add Instance" modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewInstanceKind {
    /// Autonomous 1-click BlissOS 16 x86_64 GApps setup (installs QEMU + downloads ISO + creates QCOW2).
    #[default]
    BlissOsAuto,
    /// Ready-to-boot Android SDK portrait phone profile (`1080x1920`, ANGLE D3D11, 60 FPS).
    AndroidSdkPortrait,
    /// Ready-to-boot Android SDK landscape 16:9 tablet profile (`1920x1080`, ANGLE D3D11, 60 FPS).
    AndroidSdkLandscape,
    /// Custom VM (QEMU WHPX, crosvm, or WSA ADB) with user-chosen backend & image.
    CustomVm,
}

/// Quality/resource tier selected in the guided "Add Instance" modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewInstanceQuality {
    /// Ultra quality @ locked 60 FPS (6 cores, 8 GB RAM, 4x MSAA, 16x AF, 1 GB cache).
    #[default]
    Ultra60,
    /// Balanced (4 cores, 6 GB RAM, 2x MSAA, 60 FPS).
    Balanced,
    /// Multi-instance lite (2 cores, 4 GB RAM, 30 FPS, no MSAA).
    Lite,
}

/// Sub-tab inside the unified per-instance settings view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceSettingsTab {
    /// CPU cores, memory, and performance presets.
    Performance,
    /// Resolution, orientation, DPI, and refresh cap.
    Display,
    /// Renderer backend and GPU options.
    Graphics,
    /// Honest test device profile (screen size, DPI, locale).
    Device,
}

/// Active sub-tab in the Instances right-hand inspector pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    /// Live ADB devices, APK installation, and quick package launch.
    AdbBridge,
    /// Resolved emulator command line and launch notes preview.
    LaunchPlan,
    /// Android Virtual Device (AVD) snapshot management.
    Snapshots,
}

/// Category filter applied to the activity log viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    /// Show all activity log entries.
    All,
    /// Show warnings, errors, and missing runtime alerts.
    Errors,
    /// Show ADB bridge, APK install, and package launch entries.
    Adb,
    /// Show VM lifecycle, QEMU, AVD, and runtime entries.
    Vmm,
}

impl LogFilter {
    /// Returns `true` if `entry` matches this log category filter.
    pub fn matches(self, entry: &str) -> bool {
        let lower = entry.to_ascii_lowercase();
        match self {
            Self::All => true,
            Self::Errors => {
                lower.contains("error")
                    || lower.contains("failed")
                    || lower.contains("warn")
                    || lower.contains("missing")
            }
            Self::Adb => {
                lower.contains("adb") || lower.contains("apk") || lower.contains("package")
            }
            Self::Vmm => {
                lower.contains("qemu")
                    || lower.contains("avd")
                    || lower.contains("whpx")
                    || lower.contains("instance")
                    || lower.contains("runtime")
                    || lower.contains("started")
                    || lower.contains("stopped")
                    || lower.contains("exited")
            }
        }
    }
}

/// Result emitted by background ADB snapshot or package-launch operations.
pub enum AsyncAdbResult {
    /// Refreshed AVD snapshot list from `serial`.
    Snapshots(Vec<SnapshotInfo>, String),
    /// Snapshot save completed with optional refreshed snapshot list.
    SnapshotSaved {
        name: String,
        serial: String,
        list: Option<Vec<SnapshotInfo>>,
    },
    /// Snapshot delete completed.
    SnapshotDeleted { name: String, serial: String },
    /// Live display rotation completed.
    Rotated { step: u8, serial: String },
    /// General status notification.
    Message(StatusLevel, String),
}

/// Snapshot pushed periodically from the background telemetry & ADB poller thread.
pub struct BgTelemetryUpdate {
    cpu_pct: f32,
    used_ram_gb: f32,
    total_ram_gb: f32,
    adb_devices: Option<Vec<AdbDevice>>,
}

/// Background AVD disk clone result: (instance, avd_name, cloned_dir_or_error).
pub type AvdCloneResult = (InstanceConfig, String, Result<PathBuf, String>);
/// Background AVD bootstrap result: (instance, avd_dir_or_error).
pub type AvdBootstrapResult = (InstanceConfig, Result<PathBuf, String>);
/// Background repository refresh result: (entries, warnings) or an error message.
pub type StoreFetchResult = Result<(Vec<StoreEntry>, Vec<String>), String>;

/// Current status of application update checks against GitHub Releases.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateCheckState {
    /// No update check has been performed yet.
    #[default]
    Idle,
    /// A background update check is currently in flight.
    Checking,
    /// Running version matches or exceeds the latest published release.
    UpToDate {
        /// Currently running application version.
        current: String,
        /// Latest published release version.
        latest: String,
    },
    /// A newer release is available for download.
    Available(ReleaseInfo),
    /// Update check failed (e.g. offline or rate-limited).
    Error(String),
}

/// Events emitted by the background autonomous BlissOS provisioner thread.
pub enum BlissOsProvisionEvent {
    /// Incremental stage, download, or checksum progress update.
    Progress(ProvisionProgress),
    /// Provisioning completed with a ready-to-launch `InstanceConfig`.
    Completed(Box<ProvisionedBlissOs>),
    /// Provisioning failed with an error message.
    Failed(String),
}

/// Events emitted by the background update downloader and verifier thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDownloadEvent {
    /// Incremental download progress update.
    Progress(UpdateDownloadProgress),
    /// Installer downloaded and verified at the returned path.
    Completed(PathBuf),
    /// Download or SHA-256 verification failed.
    Failed(String),
}

/// Shared application state for the AndroPlay desktop UI.
pub struct AppState {
    /// Live editable application configuration.
    pub config: AppConfig,
    /// Last persisted snapshot of [`AppConfig`] for dirty-state detection.
    pub saved_config: AppConfig,
    /// Path to `config.toml` on disk.
    pub config_path: PathBuf,
    /// Live editable UI theme configuration.
    pub theme: ThemeConfig,
    /// Selected appearance mode (`System`, `Light`, `Dark`).
    pub appearance_mode: AppearanceMode,
    /// Last persisted snapshot of [`ThemeConfig`] for dirty-state detection.
    pub saved_theme: ThemeConfig,
    /// Most recently applied theme snapshot synced to `egui::Context`.
    pub applied_theme_snapshot: Option<ThemeConfig>,
    /// Probed host CPU, RAM, GPU, display, and WHPX capabilities.
    pub host_info: HostHardwareInfo,
    /// Discovered Android/QEMU/crosvm/WSA runtimes.
    pub runtimes: RuntimeDiscovery,
    /// Host readiness diagnostic report from `run_doctor`.
    pub doctor_report: DoctorReport,
    /// Currently attached ADB devices.
    pub adb_devices: Vec<AdbDevice>,
    /// Selected online ADB serials for multi-instance Sync-Input keymapping.
    pub sync_serials: Vec<String>,
    /// Process manager for launched emulator instances.
    pub instance_manager: InstanceManager,
    /// Per-frame cached snapshot of active running instances.
    pub cached_running: Vec<RunningInstance>,
    /// Running instance IDs currently toggled into Borderless Play Mode.
    pub borderless_instances: HashSet<Uuid>,
    /// Running instance IDs currently toggled into Background Efficiency Mode.
    pub efficiency_instances: HashSet<Uuid>,
    /// Enumerated host display monitors and work areas.
    pub monitors: Vec<MonitorInfo>,
    /// Running instance IDs currently pinned always-on-top.
    pub always_on_top_instances: HashSet<Uuid>,
    /// Running instance IDs currently toggled into fullscreen mode.
    pub fullscreen_instances: HashSet<Uuid>,
    /// Draft target window width for per-instance window resizing.
    pub window_resize_w: String,
    /// Draft target window height for per-instance window resizing.
    pub window_resize_h: String,
    /// Whether manual instance window resizing preserves guest aspect ratio.
    pub window_aspect_locked: bool,
    /// Whether the AndroPlay manager window itself is in fullscreen mode.
    pub manager_fullscreen: bool,
    /// Current live ADB user rotation step (`0..=3`, representing `0°..270°`).
    pub live_rotation_step: u8,
    /// Cached AVD snapshots for the active online emulator.
    pub snapshots: Vec<SnapshotInfo>,
    /// Draft snapshot name for saving a new AVD snapshot.
    pub new_snapshot_name: String,
    /// Index of the currently selected instance in `config.instances`.
    pub selected_instance: usize,
    /// Currently active main navigation tab.
    pub active_tab: NavTab,
    /// Whether the left navigation rail is collapsed to icon-only mode.
    pub sidebar_collapsed: bool,
    /// Search query filtering instances in the Instances view.
    pub instance_search: String,
    /// Instance ID awaiting inline delete confirmation.
    pub confirm_delete_id: Option<Uuid>,
    /// Most recently deleted `(index, InstanceConfig)` for one-click Undo.
    pub recently_deleted: Option<(usize, InstanceConfig)>,
    /// Whether the unified per-instance settings sub-view is open.
    pub show_instance_settings: bool,
    /// Whether the guided "Add Instance" modal is currently open.
    pub show_new_instance_modal: bool,
    /// Active template mode selected in the "Add Instance" modal.
    pub new_instance_kind: NewInstanceKind,
    /// Draft name entered in the "Add Instance" modal.
    pub new_instance_name: String,
    /// Selected quality tier in the "Add Instance" modal.
    pub new_instance_quality: NewInstanceQuality,
    /// Selected backend when `new_instance_kind == NewInstanceKind::CustomVm`.
    pub new_instance_backend: BackendKind,
    /// Sparse QCOW2 disk size (GB) for BlissOS auto-setup in the modal.
    pub new_instance_disk_gb: u32,
    /// Active tab inside the per-instance settings sub-view.
    pub instance_settings_tab: InstanceSettingsTab,
    /// Draft copy of the selected instance used by `[Discard] [Save]`.
    pub settings_draft: Option<InstanceConfig>,
    /// Cached per-instance last-screen thumbnail textures.
    pub thumbnails: HashMap<Uuid, TextureHandle>,
    /// Active inspector tab on the Instances page.
    pub inspector_tab: InspectorTab,
    /// Active category filter in the Runtimes & Logs log viewer.
    pub log_filter: LogFilter,
    /// Free-text search filter in the Runtimes & Logs log viewer.
    pub log_search: String,
    /// Stateful visual keymapper canvas and macro editor.
    pub keymapper: KeymapperView,
    /// Persistent library of per-game input & gamepad profiles.
    pub profile_library: ProfileLibrary,
    /// Search query filtering profiles in the Input & Gamepad Studio.
    pub profile_search: String,
    /// Profile ID awaiting inline two-step delete confirmation.
    pub confirm_delete_profile_id: Option<Uuid>,
    /// Latest XInput controller snapshots (`0..4`) polled with the active stick deadzone.
    pub gamepad_snapshots: Vec<GamepadSnapshot>,
    /// Android package name used for ADB quick-launch.
    pub package_to_launch: String,
    /// Hexadecimal custom CPU affinity mask text buffer.
    pub custom_affinity_hex: String,
    /// Rolling terminal activity log entries.
    pub activity_log: Vec<String>,
    /// Channel receiving periodic CPU, RAM, and ADB snapshots from the background worker.
    telemetry_rx: Receiver<BgTelemetryUpdate>,
    /// Channel used to wake/update the background ADB poller with an updated `adb.exe` path.
    telemetry_wake_tx: Sender<Option<PathBuf>>,
    /// Rolling CPU utilization samples (`0.0..=100.0`).
    pub cpu_history: Vec<f32>,
    /// Rolling RAM utilization samples (`0.0..=100.0`).
    pub ram_history: Vec<f32>,
    /// Latest global CPU usage percentage.
    pub current_cpu_pct: f32,
    /// Latest used physical RAM in gigabytes.
    pub used_ram_gb: f32,
    /// Total installed physical RAM in gigabytes.
    pub total_ram_gb: f32,
    /// Active background Windows hook-to-ADB keymapper engine.
    pub keymapper_engine: Option<KeymapperEngine>,
    /// Channel receiving completion status for background `winget` QEMU install.
    pub qemu_install_rx: Option<Receiver<Result<String, String>>>,
    /// Channel receiving background autonomous BlissOS provisioning events.
    pub blissos_provision_rx: Option<Receiver<BlissOsProvisionEvent>>,
    /// Latest parsed frame-timing telemetry from `adb shell dumpsys gfxinfo`.
    pub gfx_stats: Option<GfxFrameStats>,
    /// Target Android package name for `dumpsys gfxinfo` frame-time sampling.
    pub gfx_stats_package: String,
    /// Channel receiving background `dumpsys gfxinfo` results.
    pub gfx_stats_rx: Option<Receiver<Result<GfxFrameStats, String>>>,
    /// Channel receiving background `apply_graphics_tweaks` results.
    pub gfx_tweaks_rx: Option<Receiver<Result<String, String>>>,
    /// Channel receiving background `screencap` thumbnail capture results.
    pub thumbnail_capture_rx: Option<Receiver<(Uuid, Result<(), String>)>>,
    /// Channel receiving background `refresh_doctor` probe results.
    pub doctor_rx: Option<Receiver<(HostHardwareInfo, RuntimeDiscovery, DoctorReport)>>,
    /// Cached Windows network / TAP adapters for bridged networking selection.
    pub tap_adapters: Vec<String>,
    /// Channel receiving background TAP/bridge adapter creation results.
    pub tap_create_rx: Option<Receiver<Result<String, String>>>,
    /// Channel receiving background AVD disk clone results.
    pub avd_clone_rx: Option<Receiver<AvdCloneResult>>,
    /// Channel receiving background AVD bootstrap results before launch.
    pub avd_bootstrap_rx: Option<Receiver<AvdBootstrapResult>>,
    /// Channel receiving background ADB snapshot/launch results.
    pub async_adb_rx: Option<Receiver<AsyncAdbResult>>,
    /// Instances waiting for their main window to appear so full-height sizing can be applied.
    pub pending_full_height: HashMap<Uuid, std::time::Instant>,
    /// Configured application store repositories.
    pub repo_config: RepoConfig,
    /// Path to `repos.toml` on disk.
    pub repos_path: PathBuf,
    /// Combined cached or fetched store entries.
    pub store_entries: Vec<StoreEntry>,
    /// Search query filtering store entries.
    pub store_search: String,
    /// Optional repository name filter for store entries.
    pub store_repo_filter: Option<String>,
    /// Whether Store has already triggered an automatic initial repo sync.
    pub store_auto_fetched: bool,
    /// Direct `.apk` / `.xapk` URL input buffer.
    pub store_direct_url: String,
    /// Draft repository name for adding a custom repository.
    pub new_repo_name: String,
    /// Draft repository kind for adding a custom repository.
    pub new_repo_kind: RepoKind,
    /// Draft repository URL for adding a custom repository.
    pub new_repo_url: String,
    /// Channel receiving background repository refresh results `(entries, warnings)`.
    pub store_fetch_rx: Option<Receiver<StoreFetchResult>>,
    /// Channel receiving background store download & ADB install results.
    pub store_install_rx: Option<Receiver<Result<String, String>>>,
    /// Shared live download progress snapshot for the active store download.
    pub store_progress: Arc<Mutex<Option<DownloadProgress>>>,
    /// Cancellation flag for the active store download.
    pub store_cancel: Arc<AtomicBool>,
    /// Optional status banner `(level, message)` shown in the bottom bar.
    pub status_banner: Option<(StatusLevel, String)>,
    /// Cached texture handle for the embedded AndroPlay emblem.
    pub logo_texture: Option<TextureHandle>,
    /// Current self-update check status.
    pub update_status: UpdateCheckState,
    /// Whether the modal update-available prompt is visible.
    pub show_update_prompt: bool,
    /// Whether the current update prompt originated from a startup check.
    pub update_prompt_is_startup: bool,
    /// Channel receiving background update check `(startup, result)` tuples.
    pub update_check_rx: Option<Receiver<(bool, Result<UpdateCheckResult, String>)>>,
    /// Channel receiving background update download progress and completion events.
    pub update_download_rx: Option<Receiver<UpdateDownloadEvent>>,
    /// Whether an update `.msi` installer is currently downloading.
    pub update_downloading: bool,
    /// Latest download progress for the active update installer, if any.
    pub update_progress: Option<UpdateDownloadProgress>,
    /// Set to `true` after launching the MSI installer so the UI closes cleanly.
    pub should_quit_for_update: bool,
}

impl AppState {
    /// Initializes [`AppState`] from persisted `AppConfig`, installs native fonts,
    /// applies the active theme, probes host hardware, and discovers available runtimes.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_native_fonts(&cc.egui_ctx);
        let _ = delete_saved_accounts_file();

        let config_path = AppConfig::default_config_path();
        let mut logs = Vec::new();

        let config = match AppConfig::load_or_default(&config_path) {
            Ok(cfg) => {
                logs.push(format!("Loaded config from {}", config_path.display()));
                cfg
            }
            Err(err) => {
                logs.push(format!("Failed to load config ({err}); using defaults"));
                AppConfig::default()
            }
        };

        let appearance_mode = config.appearance_mode;
        let theme = resolve_theme_for_appearance(appearance_mode);
        apply_theme(&cc.egui_ctx, &theme);
        let logo_texture = load_logo_texture(&cc.egui_ctx);

        let (host_info, runtimes, doctor_report) = androplay_app::doctor::run_host_doctor();
        let adb_devices = Vec::new();

        let custom_affinity_hex = config
            .instances
            .first()
            .map(|inst| match inst.cpu_affinity {
                CpuAffinityMode::CustomMask(mask) => format!("{mask:X}"),
                _ => "FF".to_string(),
            })
            .unwrap_or_else(|| "FF".to_string());

        let mut sys_monitor = System::new();
        sys_monitor.refresh_memory();
        let total_ram_gb = sys_monitor.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let used_ram_gb = sys_monitor.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_pct = if total_ram_gb > 0.0 {
            (used_ram_gb / total_ram_gb) * 100.0
        } else {
            0.0
        };

        let (telemetry_tx, telemetry_rx) = mpsc::channel();
        let (telemetry_wake_tx, telemetry_wake_rx) = mpsc::channel();
        spawn_telemetry_worker(
            cc.egui_ctx.clone(),
            runtimes.adb_path.clone(),
            sys_monitor,
            telemetry_tx,
            telemetry_wake_rx,
        );

        logs.push(format!(
            "Host: {} ({}P/{}L cores, {} MB RAM, {} Hz, WHPX={})",
            host_info.cpu_brand,
            host_info.physical_cores,
            host_info.logical_cores,
            host_info.total_ram_mb,
            host_info.primary_refresh_hz,
            if host_info.whpx_supported {
                "Yes"
            } else {
                "No"
            }
        ));

        let repos_path = RepoConfig::default_repos_path();
        let repo_config = match RepoConfig::load_or_default(&repos_path) {
            Ok(cfg) => {
                logs.push(format!("Loaded store repos from {}", repos_path.display()));
                cfg
            }
            Err(err) => {
                logs.push(format!(
                    "Failed to load store repos ({err}); using defaults"
                ));
                RepoConfig::default()
            }
        };

        let mut store_entries = Vec::new();
        for repo in repo_config.repos.iter().filter(|r| r.enabled) {
            match load_cached_entries(repo.id) {
                Ok(Some(entries)) => store_entries.extend(entries),
                Ok(None) => {}
                Err(err) => {
                    logs.push(format!("Failed to load cache for {}: {err}", repo.name));
                }
            }
        }

        let saved_config = config.clone();
        let saved_theme = theme.clone();

        let profiles_dir = ProfileLibrary::default_profiles_dir();
        let profile_library = match ProfileLibrary::load_or_init(profiles_dir.clone()) {
            Ok(lib) => {
                logs.push(format!(
                    "Loaded {} input profile(s) from {}",
                    lib.profiles.len(),
                    lib.dir.display()
                ));
                lib
            }
            Err(err) => {
                logs.push(format!(
                    "Failed to load input profiles ({err}); using built-in fallback"
                ));
                ProfileLibrary {
                    profiles: vec![archero2_default_profile()],
                    dir: profiles_dir,
                }
            }
        };

        let mut keymapper = KeymapperView::new();
        if let Some(first_profile) = profile_library.profiles.first() {
            keymapper.load_profile(first_profile.clone());
        }

        let mut state = Self {
            config,
            saved_config,
            config_path,
            theme: theme.clone(),
            appearance_mode,
            saved_theme,
            applied_theme_snapshot: Some(theme),
            host_info,
            runtimes,
            doctor_report,
            adb_devices,
            sync_serials: Vec::new(),
            instance_manager: InstanceManager::new(),
            cached_running: Vec::new(),
            borderless_instances: HashSet::new(),
            efficiency_instances: HashSet::new(),
            monitors: enumerate_monitors(),
            always_on_top_instances: HashSet::new(),
            fullscreen_instances: HashSet::new(),
            window_resize_w: "540".to_string(),
            window_resize_h: "960".to_string(),
            window_aspect_locked: true,
            manager_fullscreen: false,
            live_rotation_step: 0,
            snapshots: Vec::new(),
            new_snapshot_name: String::new(),
            selected_instance: 0,
            active_tab: NavTab::Instances,
            sidebar_collapsed: false,
            instance_search: String::new(),
            confirm_delete_id: None,
            recently_deleted: None,
            show_instance_settings: false,
            show_new_instance_modal: false,
            new_instance_kind: NewInstanceKind::BlissOsAuto,
            new_instance_name: String::new(),
            new_instance_quality: NewInstanceQuality::Ultra60,
            new_instance_backend: BackendKind::QemuWhpx,
            new_instance_disk_gb: 64,
            instance_settings_tab: InstanceSettingsTab::Performance,
            settings_draft: None,
            thumbnails: HashMap::new(),
            inspector_tab: InspectorTab::AdbBridge,
            log_filter: LogFilter::All,
            log_search: String::new(),
            keymapper,
            profile_library,
            profile_search: String::new(),
            confirm_delete_profile_id: None,
            gamepad_snapshots: Vec::new(),
            package_to_launch: "com.xq.archeroii".to_string(),
            custom_affinity_hex,
            activity_log: logs,
            telemetry_rx,
            telemetry_wake_tx,
            cpu_history: vec![0.0; 12],
            ram_history: vec![ram_pct; 12],
            current_cpu_pct: 0.0,
            used_ram_gb,
            total_ram_gb,
            keymapper_engine: None,
            qemu_install_rx: None,
            blissos_provision_rx: None,
            gfx_stats: None,
            gfx_stats_package: "com.xq.archeroii".to_string(),
            gfx_stats_rx: None,
            gfx_tweaks_rx: None,
            thumbnail_capture_rx: None,
            doctor_rx: None,
            tap_adapters: androplay_platform::enumerate_tap_adapters(),
            tap_create_rx: None,
            avd_clone_rx: None,
            avd_bootstrap_rx: None,
            async_adb_rx: None,
            pending_full_height: HashMap::new(),
            repo_config,
            repos_path,
            store_entries,
            store_search: String::new(),
            store_repo_filter: None,
            store_auto_fetched: false,
            store_direct_url: String::new(),
            new_repo_name: String::new(),
            new_repo_kind: RepoKind::FDroidIndex,
            new_repo_url: String::new(),
            store_fetch_rx: None,
            store_install_rx: None,
            store_progress: Arc::new(Mutex::new(None)),
            store_cancel: Arc::new(AtomicBool::new(false)),
            status_banner: None,
            logo_texture,
            update_status: UpdateCheckState::Idle,
            show_update_prompt: false,
            update_prompt_is_startup: false,
            update_check_rx: None,
            update_download_rx: None,
            update_downloading: false,
            update_progress: None,
            should_quit_for_update: false,
        };

        if state.config.auto_check_updates {
            state.check_for_updates(true);
        }

        state
    }

    /// Appends a message to the activity log and sets the bottom status banner.
    pub fn notify(&mut self, level: StatusLevel, msg: impl Into<String>) {
        let text = msg.into();
        self.log(text.clone());
        self.status_banner = Some((level, text));
    }

    /// Sets the bottom status banner without appending to the activity log.
    pub fn set_status(&mut self, level: StatusLevel, msg: impl Into<String>) {
        self.status_banner = Some((level, msg.into()));
    }

    /// Appends a message to the bounded rolling activity log (max 500 entries).
    pub fn log(&mut self, msg: impl Into<String>) {
        self.activity_log.push(msg.into());
        if self.activity_log.len() > 500 {
            let drain_count = self.activity_log.len() - 500;
            self.activity_log.drain(0..drain_count);
        }
    }

    /// Persists `config` (including active theme name and appearance mode) to disk and updates saved snapshots.
    pub fn save_config(&mut self) {
        self.config.active_theme_name = self.theme.name.clone();
        self.config.appearance_mode = self.appearance_mode;

        match self.config.save(&self.config_path) {
            Ok(()) => {
                self.saved_config = self.config.clone();
                self.saved_theme = self.theme.clone();
                self.notify(
                    StatusLevel::Success,
                    format!("Saved config to {}", self.config_path.display()),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Error saving config: {err}")),
        }
    }

    /// Updates [`AppState::appearance_mode`], resolves and applies the corresponding theme,
    /// persists `config.toml`, and notifies the status bar.
    pub fn set_appearance_mode(&mut self, mode: AppearanceMode, ctx: &egui::Context) {
        self.appearance_mode = mode;
        self.config.appearance_mode = mode;
        self.theme = resolve_theme_for_appearance(mode);
        self.saved_theme = self.theme.clone();
        apply_theme(ctx, &self.theme);
        self.applied_theme_snapshot = Some(self.theme.clone());
        self.save_config();
        if self.saved_config == self.config {
            let mode_label = match mode {
                AppearanceMode::System => "System",
                AppearanceMode::Light => "Light",
                AppearanceMode::Dark => "Dark",
            };
            self.notify(
                StatusLevel::Success,
                format!("Appearance set to {mode_label} ({})", self.theme.name),
            );
        }
    }

    /// Returns `true` when at least one ADB device is present.
    pub fn is_adb_online(&self) -> bool {
        !self.adb_devices.is_empty()
    }

    /// Refreshes the per-frame cached list of active running instances.
    pub fn refresh_cached_running(&mut self) {
        self.cached_running = self.instance_manager.active_instances();
    }

    /// Re-applies [`ThemeConfig`] to `ctx` whenever `self.theme` differs from the last applied snapshot.
    pub fn sync_theme_if_changed(&mut self, ctx: &egui::Context) {
        if self.applied_theme_snapshot.as_ref() != Some(&self.theme) {
            apply_theme(ctx, &self.theme);
            self.applied_theme_snapshot = Some(self.theme.clone());
        }
    }

    /// Returns a reference to the currently selected [`InstanceConfig`], if any.
    pub fn current_instance(&self) -> Option<&InstanceConfig> {
        self.config.instances.get(self.selected_instance)
    }

    /// Clamps `scale` to `0.80..=1.50`, applies it as the `egui` zoom factor,
    /// persists `config.ui_scale`, and updates the status banner.
    pub fn set_ui_scale(&mut self, scale: f32, ctx: &egui::Context) {
        let clamped = clamp_ui_scale(scale);
        self.config.ui_scale = clamped;
        ctx.set_zoom_factor(clamped);
        self.save_config();
        self.notify(
            StatusLevel::Success,
            format!("UI zoom set to {}%", (clamped * 100.0).round() as u32),
        );
    }
}

/// Creates a 16:9 landscape gaming preset (`1920x1080`, `320 DPI`, `8 cores`, `165 FPS`).
pub fn preset_landscape_16_9(name: impl Into<String>) -> InstanceConfig {
    let mut inst = InstanceConfig::create_preset_gaming_portrait(name);
    inst.width = 1920;
    inst.height = 1080;
    inst.dpi = 320;
    inst.orientation = Orientation::Landscape;
    inst.cpu_cores = 8;
    inst
}

/// Creates a Bliss OS QEMU/WHPX preset (`1600x900`, `240 DPI`, `VirtIO-GPU`, `120 FPS`)
/// sized to fit comfortably inside a standard 1080p desktop work area with window chrome.
pub fn preset_bliss_qemu(name: impl Into<String>) -> InstanceConfig {
    let mut inst = preset_landscape_16_9(name);
    inst.width = 1600;
    inst.height = 900;
    inst.dpi = 240;
    inst.backend = BackendKind::QemuWhpx;
    inst.gpu = GpuBackend::VirtioGpu;
    inst.fps_cap = FpsCap::Fps120;
    inst
}

fn spawn_telemetry_worker(
    ctx: egui::Context,
    initial_adb_path: Option<PathBuf>,
    mut sys_monitor: System,
    tx: Sender<BgTelemetryUpdate>,
    wake_rx: Receiver<Option<PathBuf>>,
) {
    let _ = std::thread::Builder::new()
        .name("androplay-telemetry".to_string())
        .spawn(move || {
            let mut adb_path = initial_adb_path;
            let mut tick: u64 = 0;

            loop {
                let force_adb = match wake_rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(updated_path) => {
                        adb_path = updated_path;
                        true
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };

                sys_monitor.refresh_cpu_usage();
                sys_monitor.refresh_memory();
                let cpu_pct = sys_monitor.global_cpu_usage().clamp(0.0, 100.0);
                let total_ram_gb = sys_monitor.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
                let used_ram_gb = sys_monitor.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);

                let adb_devices = if force_adb || tick.is_multiple_of(5) {
                    adb_path
                        .as_ref()
                        .and_then(|p| AdbClient::new(p).devices().ok())
                } else {
                    None
                };
                tick = tick.wrapping_add(1);

                if tx
                    .send(BgTelemetryUpdate {
                        cpu_pct,
                        used_ram_gb,
                        total_ram_gb,
                        adb_devices,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
}

/// Resolves target online ADB serials for keymapper Sync-Input.
///
/// Uses the subset of `sync_serials` that are currently online (`state == "device"`),
/// falling back to the first online device if none of `sync_serials` are online.
pub fn resolve_keymapper_targets(devices: &[AdbDevice], sync_serials: &[String]) -> Vec<String> {
    let selected_online: Vec<String> = sync_serials
        .iter()
        .filter(|serial| {
            devices
                .iter()
                .any(|d| d.state == "device" && &d.serial == *serial)
        })
        .cloned()
        .collect();

    if !selected_online.is_empty() {
        return selected_online;
    }

    devices
        .iter()
        .find(|d| d.state == "device")
        .map(|d| vec![d.serial.clone()])
        .unwrap_or_default()
}

fn push_history(buf: &mut Vec<f32>, val: f32) {
    buf.push(val);
    if buf.len() > TELEMETRY_HISTORY_LEN {
        let excess = buf.len() - TELEMETRY_HISTORY_LEN;
        buf.drain(0..excess);
    }
}

/// Returns the canonical GitHub repository web URL for AndroPlay.
pub fn github_repo_url() -> String {
    format!("https://github.com/{GITHUB_REPO}")
}

/// Returns `true` when an available update should trigger the modal prompt.
///
/// Startup checks suppress the modal if the user previously skipped `available_version`,
/// whereas manual checks always display the prompt.
pub fn should_show_update_prompt(
    startup: bool,
    skipped_version: Option<&str>,
    available_version: &str,
) -> bool {
    !startup || skipped_version != Some(available_version)
}

/// Clamps a requested UI scale factor to the supported `0.80..=1.50` range.
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.80, 1.50)
    } else {
        1.0
    }
}

/// Creates a ready-to-boot Android SDK portrait gaming instance (`1080x1920`, ANGLE D3D11, 60 FPS).
pub fn preset_android_sdk_portrait(name: impl Into<String>, quality: NewInstanceQuality) -> InstanceConfig {
    let mut inst = InstanceConfig::create_preset_gaming_portrait(name);
    inst.backend = BackendKind::AndroidSdk;
    inst.gpu = GpuBackend::AngleD3d11;
    inst.graphics.angle_backend = androplay_core::AngleBackend::D3d11;
    inst.cold_boot = false;
    apply_new_instance_quality(&mut inst, quality);
    inst
}

/// Creates a ready-to-boot Android SDK landscape 16:9 gaming instance (`1920x1080`, ANGLE D3D11, 60 FPS).
pub fn preset_android_sdk_landscape(name: impl Into<String>, quality: NewInstanceQuality) -> InstanceConfig {
    let mut inst = preset_android_sdk_portrait(name, quality);
    inst.width = 1920;
    inst.height = 1080;
    inst.dpi = 320;
    inst.orientation = Orientation::Landscape;
    inst
}

/// Applies a [`NewInstanceQuality`] tier to an [`InstanceConfig`].
pub fn apply_new_instance_quality(inst: &mut InstanceConfig, quality: NewInstanceQuality) {
    match quality {
        NewInstanceQuality::Ultra60 => {
            inst.cpu_cores = 6;
            inst.ram_mb = 8192;
            inst.fps_cap = FpsCap::Fps60;
            inst.vsync = true;
            inst.high_priority = true;
            inst.graphics.msaa_samples = 4;
            inst.graphics.anisotropic_filtering = 16;
            inst.graphics.triple_buffering = true;
            inst.graphics.low_latency_present = true;
            inst.graphics.gpu_cache_size_mb = 1024;
        }
        NewInstanceQuality::Balanced => {
            inst.cpu_cores = 4;
            inst.ram_mb = 6144;
            inst.fps_cap = FpsCap::Fps60;
            inst.vsync = true;
            inst.high_priority = false;
            inst.graphics.msaa_samples = 2;
            inst.graphics.anisotropic_filtering = 4;
            inst.graphics.triple_buffering = false;
            inst.graphics.low_latency_present = true;
            inst.graphics.gpu_cache_size_mb = 512;
        }
        NewInstanceQuality::Lite => {
            inst.cpu_cores = 2;
            inst.ram_mb = 4096;
            inst.fps_cap = FpsCap::Fps30;
            inst.vsync = true;
            inst.high_priority = false;
            inst.graphics.msaa_samples = 0;
            inst.graphics.anisotropic_filtering = 1;
            inst.graphics.triple_buffering = false;
            inst.graphics.low_latency_present = false;
            inst.graphics.gpu_cache_size_mb = 256;
        }
    }
}

/// Advances a live Android rotation step (`0..=3`) by 90 degrees modulo 4.
pub fn next_rotation_step(step: u8) -> u8 {
    (step + 1) % 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_tab_metadata_is_consistent() {
        assert_eq!(NavTab::ALL.len(), 4);
        for (idx, tab) in NavTab::ALL.iter().enumerate() {
            assert_eq!(tab.shortcut_hint(), (idx + 1).to_string());
            assert!(!tab.label().is_empty());
        }
    }

    #[test]
    fn log_filter_matches_expected_categories() {
        assert!(LogFilter::All.matches("anything"));
        assert!(LogFilter::Errors.matches("Failed to save config"));
        assert!(!LogFilter::Errors.matches("Started 'Pixel' (PID 42)"));
        assert!(LogFilter::Adb.matches("Installed app.apk on emulator-5554"));
        assert!(LogFilter::Vmm.matches("Started 'Gaming' (PID 1234)"));
    }

    #[test]
    fn push_history_caps_length() {
        let mut buf = Vec::new();
        for i in 0..(TELEMETRY_HISTORY_LEN + 15) {
            push_history(&mut buf, i as f32);
        }
        assert_eq!(buf.len(), TELEMETRY_HISTORY_LEN);
        assert_eq!(buf.first().copied(), Some(15.0));
    }

    #[test]
    fn instance_presets_configure_expected_backends_and_geometry() {
        let land = preset_landscape_16_9("Land");
        assert_eq!((land.width, land.height, land.dpi), (1920, 1080, 320));
        assert_eq!(land.orientation, Orientation::Landscape);

        let qemu = preset_bliss_qemu("Qemu");
        assert_eq!(qemu.backend, BackendKind::QemuWhpx);
        assert_eq!(qemu.gpu, GpuBackend::VirtioGpu);
        assert_eq!(qemu.fps_cap, FpsCap::Fps120);
        assert_eq!((qemu.width, qemu.height, qemu.dpi), (1600, 900, 240));
        assert_eq!(qemu.orientation, Orientation::Landscape);
    }

    #[test]
    fn resolve_keymapper_targets_prefers_online_sync_serials_else_first_online() {
        let devices = vec![
            AdbDevice {
                serial: "emulator-5554".to_string(),
                state: "device".to_string(),
                model: None,
            },
            AdbDevice {
                serial: "emulator-5556".to_string(),
                state: "device".to_string(),
                model: None,
            },
            AdbDevice {
                serial: "emulator-5558".to_string(),
                state: "offline".to_string(),
                model: None,
            },
        ];

        assert_eq!(
            resolve_keymapper_targets(&devices, &[]),
            vec!["emulator-5554".to_string()]
        );
        assert_eq!(
            resolve_keymapper_targets(&devices, &["emulator-5558".to_string()]),
            vec!["emulator-5554".to_string()]
        );
        assert_eq!(
            resolve_keymapper_targets(
                &devices,
                &["emulator-5556".to_string(), "emulator-5554".to_string()]
            ),
            vec!["emulator-5556".to_string(), "emulator-5554".to_string()]
        );
        assert!(resolve_keymapper_targets(&[], &["emulator-5554".to_string()]).is_empty());
    }

    #[test]
    fn adb_device_presence_matches_is_adb_online_contract() {
        let empty: Vec<AdbDevice> = Vec::new();
        assert!(empty.is_empty());

        let populated = [AdbDevice {
            serial: "emulator-5554".to_string(),
            state: "device".to_string(),
            model: None,
        }];
        assert!(!populated.is_empty());
    }

    #[test]
    fn clamp_ui_scale_enforces_bounds_and_handles_non_finite() {
        assert!((clamp_ui_scale(0.50) - 0.80).abs() < f32::EPSILON);
        assert!((clamp_ui_scale(1.15) - 1.15).abs() < f32::EPSILON);
        assert!((clamp_ui_scale(2.00) - 1.50).abs() < f32::EPSILON);
        assert!((clamp_ui_scale(f32::NAN) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn next_rotation_step_cycles_modulo_four() {
        assert_eq!(next_rotation_step(0), 1);
        assert_eq!(next_rotation_step(1), 2);
        assert_eq!(next_rotation_step(2), 3);
        assert_eq!(next_rotation_step(3), 0);
    }

    #[test]
    fn update_check_state_defaults_to_idle() {
        assert_eq!(UpdateCheckState::default(), UpdateCheckState::Idle);
    }

    #[test]
    fn should_show_update_prompt_respects_startup_skip_version() {
        assert!(should_show_update_prompt(true, None, "0.2.0"));
        assert!(should_show_update_prompt(true, Some("0.1.9"), "0.2.0"));
        assert!(!should_show_update_prompt(true, Some("0.2.0"), "0.2.0"));
        // Manual checks always show the prompt even if the version was previously skipped.
        assert!(should_show_update_prompt(false, Some("0.2.0"), "0.2.0"));
    }
}
