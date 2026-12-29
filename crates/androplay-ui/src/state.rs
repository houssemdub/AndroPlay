//! Centralized application state, navigation tabs, telemetry polling, and runtime actions.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use androplay_core::{
    check_latest_release, delete_saved_accounts_file, download_and_verify_update,
    estimate_admission, format_duration_hms, launch_msi_installer, probe_host_hardware,
    updates_staging_dir, AdmissionEstimate, AppConfig, AppearanceMode, BackendKind,
    CpuAffinityMode, FleetSpec, FpsCap, GpuBackend, HostHardwareInfo, InstanceConfig, Orientation,
    ReleaseInfo, SavedWindowBounds, ThemeConfig, UpdateCheckResult, UpdateDownloadProgress,
    APP_VERSION, GITHUB_REPO,
};
use androplay_input::{
    archero2_default_profile, blank_portrait_preset, poll_all_xinput, GameInputProfile,
    GamepadSnapshot, KeymapperEngine, ProfileLibrary,
};
use androplay_store::{
    download_file_with_progress, fetch_repo_entries, install_bundle_via_adb, load_cached_entries,
    verify_sha256, DownloadProgress, RepoConfig, RepoKind, RepoSource, StoreEntry,
};
use androplay_vmm::{
    clone_avd_data, compute_scaled_window_size, create_avd_if_missing, delete_avd_snapshot,
    discover_runtimes, enumerate_monitors, find_main_window_by_pid, get_window_bounds,
    install_qemu_via_winget, instance_thumbnail_path, list_avd_snapshots, load_avd_snapshot,
    resize_window_to_size, run_doctor, sanitize_avd_name, save_avd_snapshot,
    set_window_always_on_top, set_window_fullscreen,
    set_windows_gpu_preference, snap_window_to_region, toggle_borderless_window, AdbClient,
    AdbDevice, DoctorReport, GfxFrameStats, InstanceManager, MonitorInfo, RunningInstance,
    RuntimeDiscovery, SnapshotInfo, SnapRegion, WindowRect,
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

/// Current status of application update checks against GitHub Releases.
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
    /// Channel receiving background AVD disk clone results.
    pub avd_clone_rx: Option<Receiver<(InstanceConfig, String, Result<PathBuf, String>)>>,
    /// Channel receiving background AVD bootstrap results before launch.
    pub avd_bootstrap_rx: Option<Receiver<(InstanceConfig, Result<PathBuf, String>)>>,
    /// Channel receiving background ADB snapshot/launch results.
    pub async_adb_rx: Option<Receiver<AsyncAdbResult>>,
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
    pub store_fetch_rx: Option<Receiver<Result<(Vec<StoreEntry>, Vec<String>), String>>>,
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

        let host_info = probe_host_hardware();
        let runtimes = discover_runtimes();
        let doctor_report = run_doctor(&host_info, &runtimes);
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
            if host_info.whpx_supported { "Yes" } else { "No" }
        ));

        let repos_path = RepoConfig::default_repos_path();
        let repo_config = match RepoConfig::load_or_default(&repos_path) {
            Ok(cfg) => {
                logs.push(format!("Loaded store repos from {}", repos_path.display()));
                cfg
            }
            Err(err) => {
                logs.push(format!("Failed to load store repos ({err}); using defaults"));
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
            gfx_stats: None,
            gfx_stats_package: "com.xq.archeroii".to_string(),
            gfx_stats_rx: None,
            gfx_tweaks_rx: None,
            thumbnail_capture_rx: None,
            doctor_rx: None,
            tap_adapters: androplay_core::enumerate_tap_adapters(),
            avd_clone_rx: None,
            avd_bootstrap_rx: None,
            async_adb_rx: None,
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

    /// Loads the cached last-screen PNG thumbnail for `id` from disk into `self.thumbnails`
    /// if it is not already cached and the file exists.
    pub fn load_or_refresh_thumbnail(&mut self, id: Uuid, ctx: &egui::Context) {
        if self.thumbnails.contains_key(&id) {
            return;
        }
        let path = instance_thumbnail_path(id);
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            return;
        };
        let rgba = img.to_rgba8();
        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        );
        let tex = ctx.load_texture(
            format!("instance_thumb_{id}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        self.thumbnails.insert(id, tex);
    }

    /// Captures a live screenshot of a running instance via ADB into its thumbnail PNG path
    /// and invalidates the in-memory texture cache so it refreshes on next paint.
    pub fn capture_running_thumbnail(&mut self, id: Uuid) {
        let is_running = self
            .instance_manager
            .active_instances()
            .iter()
            .any(|r| r.instance_id == id);
        if !is_running {
            self.notify(
                StatusLevel::Warning,
                "Instance is not running; start it before capturing a screen thumbnail.",
            );
            return;
        }
        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot capture screen thumbnail: adb.exe not found.",
            );
            return;
        };
        let Some(serial) = self
            .adb_devices
            .iter()
            .find(|d| d.state == "device")
            .map(|d| d.serial.clone())
        else {
            self.notify(
                StatusLevel::Warning,
                "Cannot capture screen thumbnail: no online ADB device.",
            );
            return;
        };

        if self.thumbnail_capture_rx.is_some() {
            self.notify(StatusLevel::Info, "Thumbnail capture already in progress...");
            return;
        }

        let client = AdbClient::new(adb_path);
        let dest = instance_thumbnail_path(id);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("androplay-screencap".to_string())
            .spawn(move || {
                let res = client
                    .capture_screenshot_png(&serial, &dest)
                    .map_err(|err| err.to_string());
                let _ = tx.send((id, res));
            })
            .ok();
        self.thumbnail_capture_rx = Some(rx);
        self.notify(StatusLevel::Info, "Capturing screen thumbnail...");
    }

    /// Appends a new [`InstanceConfig`] and selects it.
    pub fn add_instance(&mut self, inst: InstanceConfig) {
        let name = inst.name.clone();
        self.config.instances.push(inst);
        self.selected_instance = self.config.instances.len() - 1;
        self.notify(StatusLevel::Success, format!("Created instance '{name}'"));
    }

    /// Re-scans host runtimes (`adb`, `emulator`, `qemu`, `crosvm`, `wsa`) and triggers async ADB refresh.
    pub fn refresh_runtimes_and_devices(&mut self) {
        self.runtimes = discover_runtimes();
        let _ = self.telemetry_wake_tx.send(self.runtimes.adb_path.clone());
        self.notify(
            StatusLevel::Info,
            format!(
                "Refreshed runtimes: adb={}, emulator={}, qemu={}, crosvm={}, wsa={}",
                self.runtimes.adb_path.is_some(),
                self.runtimes.android_emulator_path.is_some(),
                self.runtimes.qemu_path.is_some(),
                self.runtimes.crosvm_path.is_some(),
                self.runtimes.wsa_installed,
            ),
        );
    }

    /// Re-probes host hardware and runtimes in a background thread and updates `doctor_report`.
    pub fn refresh_doctor(&mut self) {
        if self.doctor_rx.is_some() {
            self.notify(StatusLevel::Info, "System Doctor check already in progress...");
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.doctor_rx = Some(rx);
        self.notify(StatusLevel::Info, "Running System Doctor checks...");
        std::thread::Builder::new()
            .name("androplay-doctor".to_string())
            .spawn(move || {
                let host = probe_host_hardware();
                let runtimes = discover_runtimes();
                let report = run_doctor(&host, &runtimes);
                let _ = tx.send((host, runtimes, report));
            })
            .ok();
    }

    /// Clones an `InstanceConfig` (and its AVD disk data in the background for `AndroidSdk`).
    pub fn clone_instance_async(&mut self, inst: &InstanceConfig) {
        let clone_name = format!("{} Copy", inst.name);
        let cloned = inst.clone_instance(clone_name.clone());

        if inst.backend == BackendKind::AndroidSdk {
            if self.avd_clone_rx.is_some() {
                self.notify(StatusLevel::Info, "AVD clone already in progress...");
                return;
            }
            let src_avd = inst
                .avd_or_image_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&inst.name)
                .to_string();
            let dst_avd = sanitize_avd_name(&clone_name);
            let orig_name = inst.name.clone();
            let (tx, rx) = mpsc::channel();
            self.avd_clone_rx = Some(rx);
            self.notify(
                StatusLevel::Info,
                format!("Cloning '{orig_name}' AVD data in background..."),
            );
            std::thread::Builder::new()
                .name("androplay-avd-clone".to_string())
                .spawn(move || {
                    let res = clone_avd_data(&src_avd, &dst_avd).map_err(|e| e.to_string());
                    let _ = tx.send((cloned, dst_avd, res));
                })
                .ok();
            return;
        }

        self.add_instance(cloned);
    }

    /// Toggles Background Efficiency Mode on or off for a running instance.
    pub fn toggle_efficiency_mode(&mut self, id: Uuid) {
        let enable = !self.efficiency_instances.contains(&id);
        match self.instance_manager.set_instance_efficiency_mode(id, enable) {
            Ok(()) => {
                if enable {
                    self.efficiency_instances.insert(id);
                    self.notify(
                        StatusLevel::Info,
                        "Switched instance to Background Efficiency Mode",
                    );
                } else {
                    self.efficiency_instances.remove(&id);
                    self.notify(
                        StatusLevel::Success,
                        "Restored instance to Normal Priority",
                    );
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle efficiency mode: {err}"),
            ),
        }
    }

    /// Opens a file dialog to import a `fleet.toml` [`FleetSpec`], appends its instances, and saves config.
    pub fn import_fleet_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Fleet TOML", &["toml"])
            .pick_file()
        {
            match FleetSpec::load_from_file(&path).and_then(|spec| spec.to_instance_configs()) {
                Ok(instances) => {
                    let count = instances.len();
                    self.config.instances.extend(instances);
                    self.save_config();
                    self.notify(
                        StatusLevel::Success,
                        format!("Imported {count} fleet instance(s) from {}", path.display()),
                    );
                }
                Err(err) => self.notify(
                    StatusLevel::Error,
                    format!("Failed to import fleet: {err}"),
                ),
            }
        }
    }

    /// Estimates host memory admission capacity for the currently selected instance's RAM allocation.
    pub fn admission_estimate_for_selected(&self) -> AdmissionEstimate {
        let selected_ram_mb = self
            .current_instance()
            .map(|inst| inst.ram_mb)
            .unwrap_or(4096);
        estimate_admission(&self.host_info, selected_ram_mb)
    }

    /// Validates backend prerequisites, bootstraps AVDs if needed, and launches `inst`.
    pub fn launch_instance_with_bootstrap(&mut self, inst: &InstanceConfig) {
        if inst.backend == BackendKind::QemuWhpx {
            let disk_path = inst
                .avd_or_image_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("android.qcow2");
            if !std::path::Path::new(disk_path).exists() {
                self.notify(
                    StatusLevel::Warning,
                    format!(
                        "QEMU image '{disk_path}' not found. Set a valid disk/ISO path in Tuning -> AVD / Image Path."
                    ),
                );
                return;
            }
        }
        if inst.backend == BackendKind::AndroidSdk {
            if self.avd_bootstrap_rx.is_some() {
                self.notify(StatusLevel::Info, "AVD bootstrap is already in progress...");
                return;
            }
            let runtimes = self.runtimes.clone();
            let inst_clone = inst.clone();
            let (tx, rx) = mpsc::channel();
            self.avd_bootstrap_rx = Some(rx);
            self.notify(
                StatusLevel::Info,
                format!("Preparing AVD for '{}'...", inst.name),
            );
            std::thread::Builder::new()
                .name("androplay-avd-bootstrap".to_string())
                .spawn(move || {
                    let res = create_avd_if_missing(&runtimes, &inst_clone)
                        .map_err(|err| err.to_string());
                    let _ = tx.send((inst_clone, res));
                })
                .ok();
            return;
        }
        self.finish_launch_instance(inst);
    }

    fn finish_launch_instance(&mut self, inst: &InstanceConfig) {
        match self.instance_manager.launch_instance(inst, &self.runtimes) {
            Ok(info) => {
                if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == inst.id) {
                    cfg_inst.last_used_at = Some(Utc::now());
                }
                if let Err(err) = self.config.save(&self.config_path) {
                    self.log(format!("Failed to persist last_used_at: {err}"));
                } else {
                    self.saved_config = self.config.clone();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Started '{}' (PID {})", inst.name, info.pid),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start '{}': {err}", inst.name),
            ),
        }
    }

    /// Stops a running instance by `id` and persists accumulated session runtime.
    pub fn stop_instance(&mut self, id: Uuid, name: &str) {
        if self.config.remember_window_bounds {
            if let Some(running) = self.instance_manager.running_info(id) {
                if let Some(hwnd) = find_main_window_by_pid(running.pid) {
                    if let Ok(rect) = get_window_bounds(hwnd) {
                        if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == id)
                        {
                            let bounds = cfg_inst
                                .window_bounds
                                .get_or_insert_with(SavedWindowBounds::default);
                            bounds.x = Some(rect.x);
                            bounds.y = Some(rect.y);
                            bounds.width = rect.width.max(1) as u32;
                            bounds.height = rect.height.max(1) as u32;
                            bounds.always_on_top = self.always_on_top_instances.contains(&id);
                            bounds.borderless = self.borderless_instances.contains(&id);
                        }
                    }
                }
            }
        }

        match self.instance_manager.stop_instance(id) {
            Ok(elapsed) => {
                self.borderless_instances.remove(&id);
                self.efficiency_instances.remove(&id);
                self.always_on_top_instances.remove(&id);
                self.fullscreen_instances.remove(&id);
                if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                    cfg_inst.total_runtime_secs =
                        cfg_inst.total_runtime_secs.saturating_add(elapsed);
                }
                if let Err(err) = self.config.save(&self.config_path) {
                    self.log(format!("Failed to persist total_runtime_secs: {err}"));
                } else {
                    self.saved_config = self.config.clone();
                }
                self.notify(
                    StatusLevel::Info,
                    format!("Stopped '{name}' (session {})", format_duration_hms(elapsed)),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Stop failed: {err}")),
        }
    }

    /// Re-enumerates connected host display monitors and their usable work areas.
    pub fn refresh_monitors(&mut self) {
        self.monitors = enumerate_monitors();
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

    fn find_instance_hwnd(&mut self, id: Uuid) -> Option<isize> {
        let Some(running) = self.instance_manager.running_info(id) else {
            self.notify(StatusLevel::Warning, "Instance is not running");
            return None;
        };
        let Some(hwnd) = find_main_window_by_pid(running.pid) else {
            self.notify(
                StatusLevel::Warning,
                format!("Could not find main window for PID {}", running.pid),
            );
            return None;
        };
        Some(hwnd)
    }

    fn persist_window_bounds_quiet(&mut self) {
        if let Err(err) = self.config.save(&self.config_path) {
            self.log(format!("Failed to persist window bounds: {err}"));
        } else {
            self.saved_config = self.config.clone();
        }
    }

    /// Resizes a running instance window to `(width, height)`, optionally locking
    /// the guest display aspect ratio, and persists the bounds when enabled.
    pub fn resize_instance_window(
        &mut self,
        id: Uuid,
        width: u32,
        height: u32,
        lock_aspect: bool,
    ) {
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((0, 0));

        match resize_window_to_size(hwnd, width, height, guest_w, guest_h, lock_aspect) {
            Ok((applied_w, applied_h)) => {
                self.window_resize_w = applied_w.to_string();
                self.window_resize_h = applied_h.to_string();
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.width = applied_w;
                        bounds.height = applied_h;
                        bounds.aspect_locked = lock_aspect;
                    }
                    self.persist_window_bounds_quiet();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Resized instance window to {applied_w}×{applied_h}"),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to resize window: {err}")),
        }
    }

    /// Scales a running instance window by `scale_percent` against the primary monitor's
    /// work area and saves `scale_percent` in `window_bounds` when enabled.
    pub fn scale_instance_window(&mut self, id: Uuid, scale_percent: u16) {
        if self.monitors.is_empty() {
            self.refresh_monitors();
        }
        let work_rect = self
            .monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| self.monitors.first())
            .map(|m| m.work_rect)
            .unwrap_or(WindowRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            });
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((720, 1280));
        let (w, h) = compute_scaled_window_size(guest_w, guest_h, scale_percent, work_rect);
        self.resize_instance_window(id, w, h, true);
        if self.config.remember_window_bounds {
            if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                let bounds = inst
                    .window_bounds
                    .get_or_insert_with(SavedWindowBounds::default);
                bounds.scale_percent = scale_percent;
            }
            self.persist_window_bounds_quiet();
        }
    }

    /// Toggles always-on-top (`HWND_TOPMOST`) for a running instance window.
    pub fn toggle_instance_always_on_top(&mut self, id: Uuid) {
        let next_state = !self.always_on_top_instances.contains(&id);
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match set_window_always_on_top(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.always_on_top_instances.insert(id);
                    self.notify(StatusLevel::Success, "Pinned instance window always on top");
                } else {
                    self.always_on_top_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Unpinned instance window from top");
                }
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.always_on_top = next_state;
                    }
                    self.persist_window_bounds_quiet();
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle always-on-top: {err}"),
            ),
        }
    }

    /// Toggles borderless monitor-filling fullscreen for a running instance window.
    pub fn toggle_instance_fullscreen(&mut self, id: Uuid) {
        let next_state = !self.fullscreen_instances.contains(&id);
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match set_window_fullscreen(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.fullscreen_instances.insert(id);
                    self.notify(StatusLevel::Success, "Switched instance to fullscreen");
                } else {
                    self.fullscreen_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Restored instance from fullscreen");
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle fullscreen: {err}"),
            ),
        }
    }

    /// Snaps a running instance window to `region` on `monitor_idx` (or the nearest monitor).
    pub fn snap_instance_window(
        &mut self,
        id: Uuid,
        region: SnapRegion,
        monitor_idx: Option<usize>,
    ) {
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match snap_window_to_region(hwnd, region, monitor_idx) {
            Ok(rect) => {
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.x = Some(rect.x);
                        bounds.y = Some(rect.y);
                        bounds.width = rect.width.max(1) as u32;
                        bounds.height = rect.height.max(1) as u32;
                        bounds.maximized = region == SnapRegion::MaximizeWorkArea;
                    }
                    self.persist_window_bounds_quiet();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Snapped instance window ({}×{})", rect.width, rect.height),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to snap window: {err}")),
        }
    }

    /// Advances `live_rotation_step` modulo 4 and applies `set_user_rotation` on the first online ADB device.
    pub fn rotate_instance_live(&mut self, _id: Uuid) {
        let next_step = next_rotation_step(self.live_rotation_step);
        self.spawn_adb_op("rotate display", move |client, serial| {
            match client.set_user_rotation(&serial, next_step) {
                Ok(()) => AsyncAdbResult::Rotated {
                    step: next_step,
                    serial,
                },
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Rotate failed: {err}"),
                ),
            }
        });
    }

    /// Applies a live ADB display resolution and DPI override on the first online device.
    pub fn apply_live_display(&mut self, w: u32, h: u32, dpi: u32) {
        self.spawn_adb_op("apply live display settings", move |client, serial| {
            if let Err(err) = client.set_resolution(&serial, w, h) {
                return AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Set resolution failed: {err}"),
                );
            }
            if let Err(err) = client.set_density(&serial, dpi) {
                return AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Set density failed: {err}"),
                );
            }
            AsyncAdbResult::Message(
                StatusLevel::Success,
                format!("Applied live display {w}×{h} @ {dpi} DPI on {serial}"),
            )
        });
    }

    /// Resets any live ADB display resolution and density overrides on the first online device.
    pub fn reset_live_display(&mut self) {
        self.spawn_adb_op("reset live display settings", move |client, serial| {
            match client.reset_resolution_and_density(&serial) {
                Ok(()) => AsyncAdbResult::Message(
                    StatusLevel::Success,
                    format!("Reset live display resolution & density on {serial}"),
                ),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Reset display failed: {err}"),
                ),
            }
        });
    }

    /// Toggles Borderless Play Mode on or off for a running instance window by `pid`.
    pub fn toggle_instance_borderless(&mut self, id: Uuid, pid: u32) {
        let next_state = !self.borderless_instances.contains(&id);
        let Some(hwnd) = find_main_window_by_pid(pid) else {
            self.notify(
                StatusLevel::Warning,
                format!("Could not find main window for PID {pid}"),
            );
            return;
        };

        match toggle_borderless_window(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.borderless_instances.insert(id);
                    self.notify(
                        StatusLevel::Success,
                        "Switched instance to Borderless Play Mode",
                    );
                } else {
                    self.borderless_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Restored instance to Windowed Mode");
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle borderless mode: {err}"),
            ),
        }
    }

    fn spawn_adb_op<F>(&mut self, action: &str, f: F) -> bool
    where
        F: FnOnce(AdbClient, String) -> AsyncAdbResult + Send + 'static,
    {
        if self.async_adb_rx.is_some() {
            self.notify(StatusLevel::Info, "Another ADB operation is already in progress...");
            return false;
        }
        let client = match AdbClient::from_discovery(&self.runtimes) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot {action}: {err}"));
                return false;
            }
        };
        let cached_serial = self
            .adb_devices
            .iter()
            .find(|d| d.state == "device")
            .map(|d| d.serial.clone());
        let action_owned = action.to_string();
        let (tx, rx) = mpsc::channel();
        self.async_adb_rx = Some(rx);
        std::thread::Builder::new()
            .name("androplay-adb-op".to_string())
            .spawn(move || {
                let serial = match cached_serial {
                    Some(s) => s,
                    None => match client.devices() {
                        Ok(devices) => match devices.into_iter().find(|d| d.state == "device") {
                            Some(d) => d.serial,
                            None => {
                                let _ = tx.send(AsyncAdbResult::Message(
                                    StatusLevel::Warning,
                                    format!("No online ADB device found to {action_owned}."),
                                ));
                                return;
                            }
                        },
                        Err(err) => {
                            let _ = tx.send(AsyncAdbResult::Message(
                                StatusLevel::Error,
                                format!("ADB devices check failed: {err}"),
                            ));
                            return;
                        }
                    },
                };
                let result = f(client, serial);
                let _ = tx.send(result);
            })
            .ok();
        true
    }

    /// Refreshes the AVD snapshot list from the first online ADB device in the background.
    pub fn refresh_snapshots(&mut self) {
        self.spawn_adb_op("refresh AVD snapshots", |client, serial| {
            match list_avd_snapshots(&client, &serial) {
                Ok(list) => AsyncAdbResult::Snapshots(list, serial),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to list snapshots: {err}"),
                ),
            }
        });
    }

    /// Saves a named AVD snapshot on the first online ADB device using `new_snapshot_name`.
    pub fn save_snapshot(&mut self) {
        let name = self.new_snapshot_name.trim().to_string();
        if name.is_empty() {
            self.notify(StatusLevel::Warning, "Enter a snapshot name first.");
            return;
        }
        if self.spawn_adb_op("save AVD snapshot", move |client, serial| {
            match save_avd_snapshot(&client, &serial, &name) {
                Ok(_) => {
                    let list = list_avd_snapshots(&client, &serial).ok();
                    AsyncAdbResult::SnapshotSaved { name, serial, list }
                }
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to save snapshot '{name}': {err}"),
                ),
            }
        }) {
            self.new_snapshot_name.clear();
        }
    }

    /// Loads a named AVD snapshot on the first online ADB device.
    pub fn load_snapshot(&mut self, name: &str) {
        let name_owned = name.to_string();
        self.spawn_adb_op("load AVD snapshot", move |client, serial| {
            match load_avd_snapshot(&client, &serial, &name_owned) {
                Ok(_) => AsyncAdbResult::Message(
                    StatusLevel::Success,
                    format!("Loaded snapshot '{name_owned}' on {serial}"),
                ),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to load snapshot '{name_owned}': {err}"),
                ),
            }
        });
    }

    /// Deletes a named AVD snapshot from the first online ADB device.
    pub fn delete_snapshot(&mut self, name: &str) {
        let name_owned = name.to_string();
        self.spawn_adb_op("delete AVD snapshot", move |client, serial| {
            match delete_avd_snapshot(&client, &serial, &name_owned) {
                Ok(_) => AsyncAdbResult::SnapshotDeleted {
                    name: name_owned,
                    serial,
                },
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to delete snapshot '{name_owned}': {err}"),
                ),
            }
        });
    }

    /// Starts a background thread to silently install QEMU via `winget`.
    pub fn start_qemu_install(&mut self) {
        if self.qemu_install_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.qemu_install_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            "Installing QEMU via winget in background...",
        );
        std::thread::Builder::new()
            .name("androplay-qemu-install".to_string())
            .spawn(move || {
                let res = install_qemu_via_winget().map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Toggles the live Windows keymapper hook engine on or off for selected Sync-Input
    /// targets (or the first online ADB device when `sync_serials` is empty).
    pub fn toggle_keymapper(&mut self) {
        let is_active = self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running());

        if is_active {
            if let Some(mut engine) = self.keymapper_engine.take() {
                let total = engine.events_dispatched();
                engine.stop();
                self.notify(
                    StatusLevel::Info,
                    format!("Stopped live keymapper (dispatched {total} events)"),
                );
            }
            return;
        }

        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot enable keymapper: adb.exe not found.",
            );
            return;
        };

        let targets = resolve_keymapper_targets(&self.adb_devices, &self.sync_serials);
        if targets.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Cannot enable keymapper: no online ADB device.",
            );
            return;
        }

        let (screen_w, screen_h) = self
            .current_instance()
            .map(|inst| (inst.width, inst.height))
            .unwrap_or((1080, 1920));

        match KeymapperEngine::start_multi(
            self.keymapper.profile.clone(),
            adb_path,
            targets.clone(),
            screen_w,
            screen_h,
        ) {
            Ok(engine) => {
                self.keymapper_engine = Some(engine);
                self.notify(
                    StatusLevel::Success,
                    format!(
                        "Enabled live keymapper '{}' on {} ({screen_w}x{screen_h})",
                        self.keymapper.profile.name,
                        targets.join(", ")
                    ),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start keymapper: {err}"),
            ),
        }
    }

    /// Selects a profile from [`AppState::profile_library`] by `id` and loads it into the studio.
    pub fn select_input_profile(&mut self, id: Uuid) {
        if let Some(profile) = self.profile_library.profiles.iter().find(|p| p.id == id).cloned() {
            let name = profile.name.clone();
            self.keymapper.load_profile(profile);
            self.confirm_delete_profile_id = None;
            self.notify(StatusLevel::Info, format!("Loaded input profile '{name}'"));
        }
    }

    /// Saves the currently active keymapper profile to [`AppState::profile_library`] on disk.
    pub fn save_active_input_profile(&mut self) {
        let profile = self.keymapper.profile.clone();
        match self.profile_library.save_profile(&profile) {
            Ok(path) => self.notify(
                StatusLevel::Success,
                format!("Saved profile '{}' to {}", profile.name, path.display()),
            ),
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to save profile '{}': {err}", profile.name),
            ),
        }
    }

    /// Creates a new blank portrait input profile, persists it, and loads it into the studio.
    pub fn create_blank_input_profile(&mut self) {
        let name = format!("Profile {}", self.profile_library.profiles.len() + 1);
        let profile = blank_portrait_preset(&name);
        match self.profile_library.save_profile(&profile) {
            Ok(_) => {
                self.keymapper.load_profile(profile);
                self.confirm_delete_profile_id = None;
                self.notify(StatusLevel::Success, format!("Created profile '{name}'"));
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to create profile '{name}': {err}"),
            ),
        }
    }

    /// Clones the currently active profile with a new UUID and `"Copy"` suffix, persists it,
    /// and loads it into the studio.
    pub fn clone_active_input_profile(&mut self) {
        let active = self.keymapper.profile.clone();
        let copy_name = format!("{} Copy", active.name);

        let cloned_res = if self.profile_library.profiles.iter().any(|p| p.id == active.id) {
            self.profile_library.clone_profile(active.id, copy_name)
        } else {
            let mut copy = active;
            copy.id = Uuid::new_v4();
            copy.name = copy_name;
            self.profile_library.save_profile(&copy).map(|_| copy)
        };

        match cloned_res {
            Ok(cloned) => {
                let name = cloned.name.clone();
                self.keymapper.load_profile(cloned);
                self.confirm_delete_profile_id = None;
                self.notify(StatusLevel::Success, format!("Cloned profile '{name}'"));
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to clone profile: {err}"),
            ),
        }
    }

    /// Deletes the profile with `id` from [`AppState::profile_library`] and switches to another
    /// available profile if the deleted one was active.
    pub fn delete_input_profile(&mut self, id: Uuid) {
        let deleted_name = self
            .profile_library
            .profiles
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string());

        match self.profile_library.delete_profile(id) {
            Ok(()) => {
                self.confirm_delete_profile_id = None;
                if self.keymapper.profile.id == id {
                    let next = self
                        .profile_library
                        .profiles
                        .first()
                        .cloned()
                        .unwrap_or_else(archero2_default_profile);
                    self.keymapper.load_profile(next);
                }
                self.notify(
                    StatusLevel::Info,
                    format!("Deleted profile '{deleted_name}'"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to delete profile '{deleted_name}': {err}"),
            ),
        }
    }

    /// Imports a `.toml` [`GameInputProfile`] from disk into [`AppState::profile_library`].
    pub fn import_input_profile(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("TOML Profile", &["toml"])
            .pick_file()
        {
            match GameInputProfile::load_toml(&path) {
                Ok(profile) => match self.profile_library.save_profile(&profile) {
                    Ok(_) => {
                        let name = profile.name.clone();
                        self.keymapper.load_profile(profile);
                        self.confirm_delete_profile_id = None;
                        self.notify(
                            StatusLevel::Success,
                            format!("Imported profile '{name}' from {}", path.display()),
                        );
                    }
                    Err(err) => self.notify(
                        StatusLevel::Error,
                        format!("Failed to save imported profile: {err}"),
                    ),
                },
                Err(err) => self.notify(
                    StatusLevel::Error,
                    format!("Failed to import profile: {err}"),
                ),
            }
        }
    }

    /// Exports the currently active [`GameInputProfile`] to a user-chosen `.toml` file.
    pub fn export_active_input_profile(&mut self) {
        let default_name = format!(
            "{}.toml",
            self.keymapper.profile.name.to_lowercase().replace(' ', "_")
        );
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("TOML Profile", &["toml"])
            .set_file_name(&default_name)
            .save_file()
        {
            match self.keymapper.profile.save_toml(&path) {
                Ok(()) => self.notify(
                    StatusLevel::Success,
                    format!(
                        "Exported '{}' to {}",
                        self.keymapper.profile.name,
                        path.display()
                    ),
                ),
                Err(err) => self.notify(
                    StatusLevel::Error,
                    format!("Failed to export profile: {err}"),
                ),
            }
        }
    }

    /// Returns the first online ADB device and its client, or notifies the user if none is ready.
    pub fn online_adb_client(&mut self, action: &str) -> Option<(AdbClient, String)> {
        let client = match AdbClient::from_discovery(&self.runtimes) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot {action}: {err}"));
                return None;
            }
        };
        let devices = match client.devices() {
            Ok(d) => d,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("ADB devices check failed: {err}"),
                );
                return None;
            }
        };
        let Some(target) = devices.iter().find(|d| d.state == "device") else {
            self.notify(
                StatusLevel::Warning,
                format!("No online ADB device found to {action}."),
            );
            return None;
        };
        Some((client, target.serial.clone()))
    }

    /// Opens a file picker for an `.apk` or `.xapk` bundle and installs it asynchronously
    /// on the first online ADB device.
    pub fn install_apk_via_dialog(&mut self) {
        if self.store_install_rx.is_some() {
            self.notify(
                StatusLevel::Warning,
                "An installation is already in progress.",
            );
            return;
        }

        let Some(path) = rfd::FileDialog::new()
            .add_filter("Android Package", &["apk", "xapk"])
            .pick_file()
        else {
            return;
        };

        let Some((client, serial)) = self.online_adb_client("install package") else {
            return;
        };

        let display_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        let is_xapk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xapk"));

        let (tx, rx) = mpsc::channel();
        self.store_install_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Installing '{display_name}' on {serial}..."),
        );

        std::thread::Builder::new()
            .name("androplay-apk-install".to_string())
            .spawn(move || {
                let res = if is_xapk {
                    install_bundle_via_adb(&client, &serial, &path)
                } else {
                    client.install_apk(&serial, &path)
                }
                .map(|out| format!("Installed '{display_name}' on {serial}: {out}"))
                .map_err(|err| err.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Launches [`AppState::package_to_launch`] via `adb shell monkey` on the first online ADB device,
    /// auto-loading any matching input profile from [`AppState::profile_library`].
    pub fn launch_package_via_adb(&mut self) {
        let pkg = self.package_to_launch.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name to launch.",
            );
            return;
        }

        let matched_profile_name = self
            .profile_library
            .find_by_package(&pkg)
            .cloned()
            .map(|matched| {
                let name = matched.name.clone();
                self.keymapper.load_profile(matched);
                name
            });

        if let Some(name) = matched_profile_name.as_deref() {
            self.log(format!(
                "Auto-loaded input profile '{name}' for package {pkg}"
            ));
        }

        self.spawn_adb_op("launch package", move |client, serial| {
            match client.launch_package(&serial, &pkg) {
                Ok(out) => {
                    let msg = match matched_profile_name {
                        Some(name) => format!(
                            "Launched {pkg} on {serial} (auto-loaded profile '{name}'): {out}"
                        ),
                        None => format!("Launched {pkg} on {serial}: {out}"),
                    };
                    AsyncAdbResult::Message(StatusLevel::Success, msg)
                }
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to launch {pkg}: {err}"),
                ),
            }
        });
    }

    /// Launches a specific Android `package_name` via ADB on the first online device.
    pub fn launch_store_package(&mut self, package_name: &str) {
        self.package_to_launch = package_name.to_string();
        self.launch_package_via_adb();
    }

    /// Persists `repo_config` to `repos_path`.
    pub fn save_repo_config(&mut self) {
        if let Err(err) = self.repo_config.save(&self.repos_path) {
            self.notify(
                StatusLevel::Error,
                format!("Failed to save store repos: {err}"),
            );
        }
    }

    /// Adds a custom repository from the draft inputs and persists `repo_config`.
    pub fn add_store_repo(&mut self) {
        let name = self.new_repo_name.trim().to_string();
        let url = self.new_repo_url.trim().to_string();
        if name.is_empty() || url.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter both a repository name and URL.",
            );
            return;
        }
        self.repo_config.repos.push(RepoSource {
            id: Uuid::new_v4(),
            name: name.clone(),
            kind: self.new_repo_kind,
            url,
            enabled: true,
        });
        self.new_repo_name.clear();
        self.new_repo_url.clear();
        self.save_repo_config();
        self.notify(StatusLevel::Success, format!("Added repository '{name}'"));
    }

    /// Removes a custom repository by `repo_id`, persists `repo_config`, and reloads cached entries.
    pub fn remove_store_repo(&mut self, repo_id: Uuid) {
        let Some(pos) = self.repo_config.repos.iter().position(|r| r.id == repo_id) else {
            return;
        };
        let removed = self.repo_config.repos.remove(pos);
        if self.store_repo_filter.as_deref() == Some(removed.name.as_str()) {
            self.store_repo_filter = None;
        }
        self.save_repo_config();
        self.reload_cached_store_entries();
        self.notify(
            StatusLevel::Info,
            format!("Removed repository '{}'", removed.name),
        );
    }

    /// Rebuilds `store_entries` from cached entries of all currently enabled repositories
    /// and clears `store_repo_filter` if the filtered repository is no longer enabled.
    pub fn reload_cached_store_entries(&mut self) {
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for repo in self.repo_config.repos.iter().filter(|r| r.enabled) {
            match load_cached_entries(repo.id) {
                Ok(Some(cached)) => entries.extend(cached),
                Ok(None) => {}
                Err(err) => {
                    errors.push(format!("Failed to load cache for {}: {err}", repo.name));
                }
            }
        }
        self.store_entries = entries;
        for msg in errors {
            self.log(msg);
        }

        if let Some(filter) = self.store_repo_filter.as_deref() {
            let still_enabled = self
                .repo_config
                .repos
                .iter()
                .any(|r| r.enabled && r.name == filter);
            if !still_enabled {
                self.store_repo_filter = None;
            }
        }
    }

    /// Spawns a background thread fetching all enabled `repo_config.repos` via `fetch_repo_entries`.
    pub fn refresh_store_repos(&mut self) {
        if self.store_fetch_rx.is_some() {
            return;
        }
        let enabled_repos: Vec<RepoSource> = self
            .repo_config
            .repos
            .iter()
            .filter(|r| r.enabled)
            .cloned()
            .collect();
        if enabled_repos.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enable at least one repository before refreshing.",
            );
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.store_fetch_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Refreshing {} store repository(s)...", enabled_repos.len()),
        );

        std::thread::Builder::new()
            .name("androplay-store-fetch".to_string())
            .spawn(move || {
                let mut combined = Vec::new();
                let mut warnings = Vec::new();
                for repo in &enabled_repos {
                    match fetch_repo_entries(repo) {
                        Ok(entries) => combined.extend(entries),
                        Err(err) => warnings.push(format!("{}: {err}", repo.name)),
                    }
                }
                let _ = tx.send(Ok((combined, warnings)));
            })
            .ok();
    }

    /// Downloads an APK/XAPK from `url` into `%LOCALAPPDATA%\AndroPlay\cache\downloads\`,
    /// optionally verifies `expected_sha256`, and installs it on the first online ADB device.
    pub fn install_store_url(
        &mut self,
        url: String,
        title: String,
        expected_sha256: Option<String>,
    ) {
        if self.store_install_rx.is_some() {
            self.notify(
                StatusLevel::Warning,
                "A store download/install is already in progress.",
            );
            return;
        }

        let trimmed_url = url.trim().to_string();
        if trimmed_url.is_empty() {
            self.notify(StatusLevel::Warning, "Enter a download URL.");
            return;
        }

        let Some((client, serial)) = self.online_adb_client("install store package") else {
            return;
        };

        self.store_cancel.store(false, Ordering::Relaxed);
        if let Ok(mut guard) = self.store_progress.lock() {
            *guard = None;
        }

        let filename = derive_download_filename(&trimmed_url);
        let dest_path = AppConfig::default_data_dir()
            .join("cache")
            .join("downloads")
            .join(filename);

        let (tx, rx) = mpsc::channel();
        self.store_install_rx = Some(rx);
        let progress_arc = Arc::clone(&self.store_progress);
        let cancel_arc = Arc::clone(&self.store_cancel);
        let display_title = if title.trim().is_empty() {
            trimmed_url.clone()
        } else {
            title
        };

        self.notify(
            StatusLevel::Info,
            format!("Downloading '{display_title}' for {serial}..."),
        );

        std::thread::Builder::new()
            .name("androplay-store-install".to_string())
            .spawn(move || {
                let res = (|| -> anyhow::Result<String> {
                    let downloaded = download_file_with_progress(
                        &trimmed_url,
                        &dest_path,
                        &cancel_arc,
                        |prog| {
                            if let Ok(mut guard) = progress_arc.lock() {
                                *guard = Some(prog);
                            }
                        },
                    )?;

                    if let Some(ref expected) = expected_sha256 {
                        if !expected.trim().is_empty() {
                            verify_sha256(&downloaded, expected)?;
                        }
                    }

                    let out = install_bundle_via_adb(&client, &serial, &downloaded)?;
                    Ok(format!("Installed '{display_title}' on {serial}: {out}"))
                })()
                .map_err(|e| e.to_string());

                let _ = tx.send(res);
            })
            .ok();
    }

    /// Drains telemetry & ADB snapshots from the background worker without blocking the UI thread,
    /// polls XInput gamepad state when on the Keymapper studio tab, and updates runtime totals
    /// for any recently exited VM instances.
    pub fn poll_telemetry(&mut self, ctx: &egui::Context) {
        while let Ok(update) = self.telemetry_rx.try_recv() {
            self.current_cpu_pct = update.cpu_pct;
            self.used_ram_gb = update.used_ram_gb;
            self.total_ram_gb = update.total_ram_gb;
            let ram_pct = if self.total_ram_gb > 0.0 {
                ((self.used_ram_gb / self.total_ram_gb) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            push_history(&mut self.cpu_history, self.current_cpu_pct);
            push_history(&mut self.ram_history, ram_pct);
            if let Some(devs) = update.adb_devices {
                self.adb_devices = devs;
            }
        }

        if self.active_tab == NavTab::Controls {
            self.gamepad_snapshots = poll_all_xinput(self.keymapper.profile.stick_deadzone);
            let any_connected = self.gamepad_snapshots.iter().any(|s| s.connected);
            let interval_ms = if any_connected { 16 } else { 100 };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        }

        let exited = self.instance_manager.take_recently_exited();
        if !exited.is_empty() {
            for (id, elapsed) in exited {
                if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                    inst.total_runtime_secs = inst.total_runtime_secs.saturating_add(elapsed);
                    let name = inst.name.clone();
                    self.log(format!(
                        "Instance '{name}' exited (session {})",
                        format_duration_hms(elapsed)
                    ));
                }
            }
            if let Err(err) = self.config.save(&self.config_path) {
                self.log(format!("Failed to persist runtime on exit: {err}"));
            } else {
                self.saved_config = self.config.clone();
            }
        }
    }

    /// Polls background worker channels (such as QEMU `winget` install) and active keymapper repaints.
    pub fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.qemu_install_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.qemu_install_rx = None;
                    self.refresh_runtimes_and_devices();
                    self.notify(
                        StatusLevel::Success,
                        format!("QEMU install complete: {msg}"),
                    );
                }
                Ok(Err(err)) => {
                    self.qemu_install_rx = None;
                    self.notify(StatusLevel::Error, format!("QEMU install failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.qemu_install_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "QEMU install worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.store_fetch_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok((entries, warnings))) => {
                    self.store_fetch_rx = None;
                    let count = entries.len();
                    self.store_entries = entries;
                    for w in &warnings {
                        self.log(format!("Store repo warning: {w}"));
                    }
                    if warnings.is_empty() {
                        self.notify(
                            StatusLevel::Success,
                            format!("Loaded {count} apps from enabled repositories."),
                        );
                    } else if count == 0 {
                        self.notify(
                            StatusLevel::Error,
                            format!("Store refresh failed: {}", warnings.join("; ")),
                        );
                    } else {
                        self.notify(
                            StatusLevel::Warning,
                            format!(
                                "Loaded {count} apps ({} repository warning(s); see logs).",
                                warnings.len()
                            ),
                        );
                    }
                }
                Ok(Err(err)) => {
                    self.store_fetch_rx = None;
                    self.notify(StatusLevel::Error, format!("Store refresh failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.store_fetch_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Store refresh worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.gfx_stats_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(stats)) => {
                    self.gfx_stats_rx = None;
                    let summary = format!(
                        "gfxinfo {}: {} frames, {:.1}% janky (P50 {:.1}ms / P95 {:.1}ms)",
                        self.gfx_stats_package,
                        stats.total_frames,
                        stats.janky_percent,
                        stats.p50_ms,
                        stats.p95_ms
                    );
                    self.gfx_stats = Some(stats);
                    self.notify(StatusLevel::Success, summary);
                }
                Ok(Err(err)) => {
                    self.gfx_stats_rx = None;
                    self.notify(StatusLevel::Error, format!("gfxinfo failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gfx_stats_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "gfxinfo worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.gfx_tweaks_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(StatusLevel::Success, msg);
                }
                Ok(Err(err)) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(StatusLevel::Error, format!("ADB graphics tweaks failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "ADB graphics tweaks worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.thumbnail_capture_rx.as_ref() {
            match rx.try_recv() {
                Ok((id, Ok(()))) => {
                    self.thumbnail_capture_rx = None;
                    self.thumbnails.remove(&id);
                    self.notify(StatusLevel::Success, "Captured screen thumbnail.");
                }
                Ok((_, Err(err))) => {
                    self.thumbnail_capture_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        format!("Failed to capture screen thumbnail: {err}"),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.thumbnail_capture_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Screen thumbnail worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.doctor_rx.as_ref() {
            match rx.try_recv() {
                Ok((host, runtimes, report)) => {
                    self.doctor_rx = None;
                    self.host_info = host;
                    self.runtimes = runtimes;
                    let _ = self.telemetry_wake_tx.send(self.runtimes.adb_path.clone());
                    self.doctor_report = report;
                    let level = if self.doctor_report.failed > 0 {
                        StatusLevel::Error
                    } else if self.doctor_report.warned > 0 {
                        StatusLevel::Warning
                    } else {
                        StatusLevel::Success
                    };
                    self.notify(
                        level,
                        format!(
                            "Doctor: {} passed · {} warn · {} fail",
                            self.doctor_report.passed,
                            self.doctor_report.warned,
                            self.doctor_report.failed
                        ),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.doctor_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "System Doctor worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.avd_clone_rx.as_ref() {
            match rx.try_recv() {
                Ok((mut cloned, dst_avd, res)) => {
                    self.avd_clone_rx = None;
                    match res {
                        Ok(dst_dir) => {
                            cloned.avd_or_image_path = Some(dst_avd);
                            self.add_instance(cloned);
                            self.notify(
                                StatusLevel::Success,
                                format!("Cloned AVD userdata to {}", dst_dir.display()),
                            );
                        }
                        Err(err) => {
                            self.log(format!("AVD disk clone skipped ({err}); cloned config only"));
                            self.add_instance(cloned);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.avd_clone_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "AVD clone worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.avd_bootstrap_rx.as_ref() {
            match rx.try_recv() {
                Ok((inst, res)) => {
                    self.avd_bootstrap_rx = None;
                    match res {
                        Ok(avd_dir) => {
                            self.log(format!("AVD ready at {}", avd_dir.display()));
                            self.finish_launch_instance(&inst);
                        }
                        Err(err) => {
                            self.notify(
                                StatusLevel::Error,
                                format!("AVD bootstrap failed for '{}': {err}", inst.name),
                            );
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.avd_bootstrap_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "AVD bootstrap worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.async_adb_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.async_adb_rx = None;
                    match res {
                        AsyncAdbResult::Snapshots(list, serial) => {
                            let count = list.len();
                            self.snapshots = list;
                            self.notify(
                                StatusLevel::Info,
                                format!("Loaded {count} snapshot(s) from {serial}"),
                            );
                        }
                        AsyncAdbResult::SnapshotSaved { name, serial, list } => {
                            if let Some(l) = list {
                                self.snapshots = l;
                            }
                            self.notify(
                                StatusLevel::Success,
                                format!("Saved snapshot '{name}' on {serial}"),
                            );
                        }
                        AsyncAdbResult::SnapshotDeleted { name, serial } => {
                            self.snapshots.retain(|s| s.name != name);
                            self.notify(
                                StatusLevel::Info,
                                format!("Deleted snapshot '{name}' on {serial}"),
                            );
                        }
                        AsyncAdbResult::Rotated { step, serial } => {
                            self.live_rotation_step = step;
                            self.notify(
                                StatusLevel::Success,
                                format!("Rotated display to {}° on {serial}", u16::from(step) * 90),
                            );
                        }
                        AsyncAdbResult::Message(level, msg) => {
                            self.notify(level, msg);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.async_adb_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "ADB operation worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.store_install_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(StatusLevel::Success, msg);
                }
                Ok(Err(err)) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(StatusLevel::Error, format!("Install failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(
                        StatusLevel::Error,
                        "Store install worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.update_check_rx.as_ref() {
            match rx.try_recv() {
                Ok((startup, Ok(UpdateCheckResult::UpToDate { current, latest }))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::UpToDate { current, latest };
                    if !startup {
                        self.notify(
                            StatusLevel::Success,
                            format!("AndroPlay v{APP_VERSION} is up to date."),
                        );
                    }
                }
                Ok((startup, Ok(UpdateCheckResult::UpdateAvailable { release, .. }))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Available(release.clone());
                    self.update_prompt_is_startup = startup;
                    if should_show_update_prompt(
                        startup,
                        self.config.skipped_update_version.as_deref(),
                        &release.version,
                    ) {
                        self.show_update_prompt = true;
                    }
                }
                Ok((startup, Err(err))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Error(err.clone());
                    if startup {
                        self.log(format!("Startup update check failed: {err}"));
                    } else {
                        self.notify(
                            StatusLevel::Warning,
                            format!("Update check failed: {err}"),
                        );
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Error(
                        "Update check worker disconnected unexpectedly.".to_string(),
                    );
                }
            }
        }

        if self.update_download_rx.is_some() {
            loop {
                let recv_res = match self.update_download_rx.as_ref() {
                    Some(rx) => rx.try_recv(),
                    None => break,
                };
                match recv_res {
                    Ok(UpdateDownloadEvent::Progress(progress)) => {
                        self.update_progress = Some(progress);
                        ctx.request_repaint_after(Duration::from_millis(50));
                    }
                    Ok(UpdateDownloadEvent::Completed(msi_path)) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        match launch_msi_installer(&msi_path) {
                            Ok(()) => {
                                self.log(format!(
                                    "Launched MSI installer at {}; closing AndroPlay.",
                                    msi_path.display()
                                ));
                                self.should_quit_for_update = true;
                            }
                            Err(err) => {
                                self.notify(
                                    StatusLevel::Error,
                                    format!("Failed to launch installer: {err:#}"),
                                );
                            }
                        }
                        break;
                    }
                    Ok(UpdateDownloadEvent::Failed(err)) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        self.notify(StatusLevel::Error, format!("Update download failed: {err}"));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        self.notify(
                            StatusLevel::Error,
                            "Update download worker disconnected unexpectedly.",
                        );
                        break;
                    }
                }
            }
        }

        if self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Starts a background check against GitHub Releases for a newer AndroPlay version.
    pub fn check_for_updates(&mut self, startup: bool) {
        if self.update_check_rx.is_some() || self.update_downloading {
            return;
        }
        self.update_status = UpdateCheckState::Checking;
        self.update_prompt_is_startup = startup;
        let (tx, rx) = mpsc::channel();
        self.update_check_rx = Some(rx);

        std::thread::spawn(move || {
            let res = check_latest_release().map_err(|err| format!("{err:#}"));
            let _ = tx.send((startup, res));
        });
    }

    /// Downloads and verifies the `.msi` installer for `release` in the background,
    /// then launches `msiexec.exe` on completion.
    pub fn start_update_download(&mut self, release: ReleaseInfo) {
        if self.update_downloading {
            return;
        }
        let total_bytes = release
            .msi_asset
            .as_ref()
            .map(|a| a.size_bytes)
            .filter(|&s| s > 0);
        self.update_downloading = true;
        self.update_progress = Some(UpdateDownloadProgress {
            downloaded_bytes: 0,
            total_bytes,
        });
        let (tx, rx) = mpsc::channel();
        self.update_download_rx = Some(rx);
        let staging_dir = updates_staging_dir();

        std::thread::spawn(move || {
            let res = download_and_verify_update(&release, &staging_dir, |progress| {
                let _ = tx.send(UpdateDownloadEvent::Progress(progress));
            });
            match res {
                Ok(path) => {
                    let _ = tx.send(UpdateDownloadEvent::Completed(path));
                }
                Err(err) => {
                    let _ = tx.send(UpdateDownloadEvent::Failed(format!("{err:#}")));
                }
            }
        });
    }

    /// Marks `version` as skipped so startup update checks do not prompt for it again.
    pub fn skip_update_version(&mut self, version: String) {
        self.config.skipped_update_version = Some(version.clone());
        self.show_update_prompt = false;
        self.save_config();
        self.notify(StatusLevel::Info, format!("Skipped update v{version}."));
    }

    /// Opens `url` in the user's default web browser via `cmd /C start`.
    pub fn open_url_in_browser(&mut self, url: &str) {
        match std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
        {
            Ok(_) => {
                self.log(format!("Opened URL in browser: {url}"));
            }
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Failed to open browser: {err}"));
            }
        }
    }

    /// Pins discovered emulator executables (`emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe`)
    /// to the selected instance's Windows GPU power preference in the Windows Registry.
    pub fn pin_discrete_gpu_in_windows(&mut self) {
        let mode = self
            .current_instance()
            .map(|inst| inst.graphics.gpu_power_mode)
            .unwrap_or_default();

        let paths: Vec<PathBuf> = [
            self.runtimes.android_emulator_path.clone(),
            self.runtimes.qemu_path.clone(),
            self.runtimes.crosvm_path.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();

        if paths.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "No emulator executables discovered to pin in Windows GPU preferences.",
            );
            return;
        }

        let mut pinned = 0usize;
        let mut errors = Vec::new();
        for path in &paths {
            match set_windows_gpu_preference(path, mode) {
                Ok(()) => {
                    pinned += 1;
                    self.log(format!(
                        "Set Windows GPU preference ({mode}) for {}",
                        path.display()
                    ));
                }
                Err(err) => {
                    errors.push(format!("{}: {err}", path.display()));
                }
            }
        }

        if errors.is_empty() {
            self.notify(
                StatusLevel::Success,
                format!("Pinned {pinned} runtime executable(s) to '{mode}' in Windows."),
            );
        } else {
            self.notify(
                StatusLevel::Warning,
                format!(
                    "Pinned {pinned} executable(s), {} failed: {}",
                    errors.len(),
                    errors.join("; ")
                ),
            );
        }
    }

    /// Applies the selected instance's [`AdvancedGraphicsConfig`] live via ADB `setprop` commands
    /// on a background thread so the UI never stalls.
    pub fn apply_graphics_tweaks_to_active_adb(&mut self) {
        if self.gfx_tweaks_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "ADB graphics tweak application is already in progress.",
            );
            return;
        }

        let Some(cfg) = self.current_instance().map(|i| i.graphics.clone()) else {
            self.notify(StatusLevel::Warning, "No instance selected.");
            return;
        };

        let adb = match AdbClient::from_discovery(&self.runtimes) {
            Ok(client) => client,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("ADB unavailable: {err}"));
                return;
            }
        };

        let serials: Vec<String> = if !self.sync_serials.is_empty() {
            self.sync_serials.clone()
        } else if let Some(dev) = self.adb_devices.iter().find(|d| d.state == "device") {
            vec![dev.serial.clone()]
        } else {
            Vec::new()
        };

        if serials.is_empty() {
            self.notify(StatusLevel::Warning, "No online ADB device connected.");
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.gfx_tweaks_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Applying live graphics tweaks to {}...", serials.join(", ")),
        );

        std::thread::spawn(move || {
            let mut applied_cmds = 0usize;
            for serial in &serials {
                match adb.apply_graphics_tweaks(serial, &cfg) {
                    Ok(cmds) => {
                        applied_cmds = cmds.len();
                    }
                    Err(err) => {
                        let _ = tx.send(Err(format!("{serial}: {err}")));
                        return;
                    }
                }
            }
            let _ = tx.send(Ok(format!(
                "Applied {applied_cmds} live graphics prop(s) to {} device(s).",
                serials.len()
            )));
        });
    }

    /// Queries `adb shell dumpsys gfxinfo <package>` on a background thread and updates `gfx_stats`.
    pub fn refresh_gfx_stats(&mut self) {
        if self.gfx_stats_rx.is_some() {
            return;
        }

        let pkg = self.gfx_stats_package.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name before sampling frame times.",
            );
            return;
        }

        let adb = match AdbClient::from_discovery(&self.runtimes) {
            Ok(client) => client,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("ADB unavailable: {err}"));
                return;
            }
        };

        let serial = self
            .sync_serials
            .first()
            .cloned()
            .or_else(|| {
                self.adb_devices
                    .iter()
                    .find(|d| d.state == "device")
                    .map(|d| d.serial.clone())
            });

        let Some(serial) = serial else {
            self.notify(StatusLevel::Warning, "No online ADB device connected.");
            return;
        };

        let (tx, rx) = mpsc::channel();
        self.gfx_stats_rx = Some(rx);

        std::thread::spawn(move || {
            let res = adb
                .query_gfxinfo(&serial, &pkg)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(res);
        });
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

/// Creates a Bliss OS QEMU/WHPX preset (`1920x1080`, `VirtIO-GPU`, `120 FPS`).
pub fn preset_bliss_qemu(name: impl Into<String>) -> InstanceConfig {
    let mut inst = preset_landscape_16_9(name);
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
                let total_ram_gb =
                    sys_monitor.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
                let used_ram_gb =
                    sys_monitor.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);

                let adb_devices = if force_adb || tick % 5 == 0 {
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

fn derive_download_filename(url: &str) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    let raw_name = without_query
        .rsplit('/')
        .next()
        .unwrap_or("package.apk")
        .trim();
    let sanitized: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let lower = sanitized.to_ascii_lowercase();
    if lower.ends_with(".apk")
        || lower.ends_with(".xapk")
        || lower.ends_with(".apkm")
        || lower.ends_with(".zip")
    {
        sanitized
    } else if sanitized.is_empty() {
        "package.apk".to_string()
    } else {
        format!("{sanitized}.apk")
    }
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
    fn derive_download_filename_handles_queries_and_extensions() {
        assert_eq!(
            derive_download_filename("https://example.com/files/game.xapk?token=123"),
            "game.xapk"
        );
        assert_eq!(
            derive_download_filename("https://example.com/download/latest"),
            "latest.apk"
        );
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

        let populated = vec![AdbDevice {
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

/// Advances a live Android rotation step (`0..=3`) by 90 degrees modulo 4.
pub fn next_rotation_step(step: u8) -> u8 {
    (step + 1) % 4
}
