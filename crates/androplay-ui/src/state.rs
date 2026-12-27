//! Centralized application state, navigation tabs, telemetry polling, and runtime actions.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use androplay_core::{
    estimate_admission, format_duration_hms, probe_host_hardware, AccountStore, AdmissionEstimate,
    AppConfig, BackendKind, CpuAffinityMode, FleetSpec, FpsCap, GoogleAccount, GpuBackend,
    HostHardwareInfo, InstanceConfig, Orientation, ThemeConfig,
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
    arrange_windows_grid, clone_avd_data, create_avd_if_missing, delete_avd_snapshot,
    discover_runtimes, find_main_window_by_pid, install_qemu_via_winget, list_avd_snapshots,
    load_avd_snapshot, run_doctor, sanitize_avd_name, save_avd_snapshot,
    set_windows_gpu_preference, toggle_borderless_window, AdbClient, AdbDevice, DoctorReport,
    GfxFrameStats, InstanceManager, RuntimeDiscovery, SnapshotInfo,
};
use chrono::Utc;
use egui::{Color32, TextureHandle};
use sysinfo::System;
use uuid::Uuid;

use crate::keymapper_view::KeymapperView;
use crate::theme_apply::{apply_theme, install_native_fonts};
use crate::ui_kit::{load_logo_texture, NavIcon};

/// Maximum number of samples retained in telemetry sparkline histories.
pub const TELEMETRY_HISTORY_LEN: usize = 60;

/// Semantic success green color.
pub const GREEN: Color32 = Color32::from_rgb(46, 213, 115);
/// Semantic warning amber color.
pub const AMBER: Color32 = Color32::from_rgb(245, 166, 35);
/// Semantic error red color.
pub const RED: Color32 = Color32::from_rgb(235, 87, 87);
/// Semantic informational / memory accent blue color.
pub const BLUE: Color32 = Color32::from_rgb(94, 178, 255);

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
    /// Android virtual machine instances and live ADB deck.
    Instances,
    /// Compute, GPU, display, and device spoofing settings.
    Tuning,
    /// Dedicated DXGI GPU hardware, Vulkan/ANGLE pipeline, image fidelity, and frame telemetry.
    Graphics,
    /// Visual touch-to-keyboard/mouse keymapper and macro editor.
    Keymapper,
    /// DPAPI-encrypted Google accounts and Golden AVD auto-login.
    Accounts,
    /// Game & app repository browser and APK/XAPK installer.
    Store,
    /// Palette, typography, and layout customization studio.
    Themes,
    /// Runtime binary discovery and activity terminal log.
    RuntimesAndLogs,
}

impl NavTab {
    /// Ordered list of all navigation tabs for rendering the rail and handling shortcuts.
    pub const ALL: [NavTab; 8] = [
        NavTab::Instances,
        NavTab::Tuning,
        NavTab::Graphics,
        NavTab::Keymapper,
        NavTab::Accounts,
        NavTab::Store,
        NavTab::Themes,
        NavTab::RuntimesAndLogs,
    ];

    /// Human-readable display label for the navigation item.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Instances => "Instances",
            Self::Tuning => "Tuning",
            Self::Graphics => "Graphics",
            Self::Keymapper => "Keymapper",
            Self::Accounts => "Accounts",
            Self::Store => "Store",
            Self::Themes => "Themes",
            Self::RuntimesAndLogs => "Runtimes & Logs",
        }
    }

    /// Vector icon variant associated with this navigation item.
    pub const fn icon(self) -> NavIcon {
        match self {
            Self::Instances => NavIcon::Monitor,
            Self::Tuning => NavIcon::Sliders,
            Self::Graphics => NavIcon::Gpu,
            Self::Keymapper => NavIcon::Gamepad,
            Self::Accounts => NavIcon::User,
            Self::Store => NavIcon::Store,
            Self::Themes => NavIcon::Palette,
            Self::RuntimesAndLogs => NavIcon::Terminal,
        }
    }

    /// Numeric keyboard shortcut hint (`"1"`..`"8"`).
    pub const fn shortcut_hint(self) -> &'static str {
        match self {
            Self::Instances => "1",
            Self::Tuning => "2",
            Self::Graphics => "3",
            Self::Keymapper => "4",
            Self::Accounts => "5",
            Self::Store => "6",
            Self::Themes => "7",
            Self::RuntimesAndLogs => "8",
        }
    }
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

/// Snapshot pushed periodically from the background telemetry & ADB poller thread.
pub struct BgTelemetryUpdate {
    cpu_pct: f32,
    used_ram_gb: f32,
    total_ram_gb: f32,
    adb_devices: Option<Vec<AdbDevice>>,
}

/// Shared application state for the AndroPlay desktop UI.
pub struct AppState {
    /// Live editable application configuration.
    pub config: AppConfig,
    /// Last persisted snapshot of [`AppConfig`] for dirty-state detection.
    pub saved_config: AppConfig,
    /// Path to `config.toml` on disk.
    pub config_path: PathBuf,
    /// Live editable DPAPI-encrypted Google account store.
    pub account_store: AccountStore,
    /// Last persisted snapshot of [`AccountStore`] for dirty-state detection.
    pub saved_account_store: AccountStore,
    /// Path to `accounts.toml` on disk.
    pub accounts_path: PathBuf,
    /// Draft label for adding a new Google account.
    pub new_account_label: String,
    /// Draft email for adding a new Google account.
    pub new_account_email: String,
    /// Draft password for adding a new Google account (cleared immediately on submit).
    pub new_account_password: String,
    /// Optional Golden AVD name selected for a new Google account.
    pub new_account_golden_avd: Option<String>,
    /// Account ID awaiting inline delete confirmation.
    pub confirm_delete_account_id: Option<Uuid>,
    /// Live editable UI theme configuration.
    pub theme: ThemeConfig,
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
    /// Running instance IDs currently toggled into Borderless Play Mode.
    pub borderless_instances: HashSet<Uuid>,
    /// Running instance IDs currently toggled into Background Efficiency Mode.
    pub efficiency_instances: HashSet<Uuid>,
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
    /// Whether the AVD `config.ini` / launch command preview is expanded.
    pub show_config_preview: bool,
    /// Active background Windows hook-to-ADB keymapper engine.
    pub keymapper_engine: Option<KeymapperEngine>,
    /// Channel receiving completion status for background `winget` QEMU install.
    pub qemu_install_rx: Option<Receiver<Result<String, String>>>,
    /// Channel receiving completion status for background ADB Google Auto Sign-In.
    pub adb_signin_rx: Option<Receiver<Result<String, String>>>,
    /// Latest parsed frame-timing telemetry from `adb shell dumpsys gfxinfo`.
    pub gfx_stats: Option<GfxFrameStats>,
    /// Target Android package name for `dumpsys gfxinfo` frame-time sampling.
    pub gfx_stats_package: String,
    /// Channel receiving background `dumpsys gfxinfo` results.
    pub gfx_stats_rx: Option<Receiver<Result<GfxFrameStats, String>>>,
    /// Channel receiving background `apply_graphics_tweaks` results.
    pub gfx_tweaks_rx: Option<Receiver<Result<String, String>>>,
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
}

impl AppState {
    /// Initializes [`AppState`] from persisted `AppConfig`, installs native fonts,
    /// applies the active theme, probes host hardware, and discovers available runtimes.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_native_fonts(&cc.egui_ctx);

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

        let accounts_path = AccountStore::default_accounts_path();
        let account_store = match AccountStore::load_or_default(&accounts_path) {
            Ok(store) => {
                logs.push(format!("Loaded accounts from {}", accounts_path.display()));
                store
            }
            Err(err) => {
                logs.push(format!("Failed to load accounts ({err}); using empty store"));
                AccountStore::default()
            }
        };

        let theme = ThemeConfig::by_name(&config.active_theme_name).unwrap_or_default();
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
        let saved_account_store = account_store.clone();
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

        Self {
            config,
            saved_config,
            config_path,
            account_store,
            saved_account_store,
            accounts_path,
            new_account_label: String::new(),
            new_account_email: String::new(),
            new_account_password: String::new(),
            new_account_golden_avd: None,
            confirm_delete_account_id: None,
            theme: theme.clone(),
            saved_theme,
            applied_theme_snapshot: Some(theme),
            host_info,
            runtimes,
            doctor_report,
            adb_devices,
            sync_serials: Vec::new(),
            instance_manager: InstanceManager::new(),
            borderless_instances: HashSet::new(),
            efficiency_instances: HashSet::new(),
            snapshots: Vec::new(),
            new_snapshot_name: String::new(),
            selected_instance: 0,
            active_tab: NavTab::Instances,
            sidebar_collapsed: false,
            instance_search: String::new(),
            confirm_delete_id: None,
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
            show_config_preview: false,
            keymapper_engine: None,
            qemu_install_rx: None,
            adb_signin_rx: None,
            gfx_stats: None,
            gfx_stats_package: "com.xq.archeroii".to_string(),
            gfx_stats_rx: None,
            gfx_tweaks_rx: None,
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
        }
    }

    /// Returns `true` when `config`, `theme`, or `account_store` has unsaved modifications.
    pub fn is_dirty(&self) -> bool {
        self.config != self.saved_config
            || self.theme != self.saved_theme
            || self.account_store != self.saved_account_store
    }

    /// Appends a message to the activity log and sets the bottom status banner.
    pub fn notify(&mut self, level: StatusLevel, msg: impl Into<String>) {
        let text = msg.into();
        self.log(text.clone());
        self.status_banner = Some((level, text));
    }

    /// Appends a message to the bounded rolling activity log (max 500 entries).
    pub fn log(&mut self, msg: impl Into<String>) {
        self.activity_log.push(msg.into());
        if self.activity_log.len() > 500 {
            let drain_count = self.activity_log.len() - 500;
            self.activity_log.drain(0..drain_count);
        }
    }

    /// Persists `config` (including active theme name) and `account_store` to disk and updates saved snapshots.
    pub fn save_config(&mut self) {
        self.config.active_theme_name = self.theme.name.clone();
        if let Err(err) = self.account_store.save(&self.accounts_path) {
            self.notify(StatusLevel::Error, format!("Error saving accounts: {err}"));
            return;
        }
        self.saved_account_store = self.account_store.clone();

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

    /// Looks up a stored Google account by its UUID.
    pub fn find_account(&self, id: Uuid) -> Option<&GoogleAccount> {
        self.account_store.find_by_id(id)
    }

    /// Validates input, encrypts any optional password via Windows DPAPI, saves `account_store`,
    /// and clears the draft password buffer immediately.
    pub fn add_google_account(&mut self) {
        let email = self.new_account_email.trim().to_string();
        if email.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter a Google account email address.",
            );
            return;
        }

        let label = {
            let trimmed = self.new_account_label.trim();
            if trimmed.is_empty() {
                email.clone()
            } else {
                trimmed.to_string()
            }
        };

        let golden_avd = self
            .new_account_golden_avd
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let result = {
            let secret = if self.new_account_password.is_empty() {
                None
            } else {
                Some(self.new_account_password.as_str())
            };
            self.account_store
                .add_account(label, email.clone(), secret, golden_avd)
                .map(|_| ())
        };
        self.new_account_password.clear();

        match result {
            Ok(()) => {
                self.new_account_label.clear();
                self.new_account_email.clear();
                self.new_account_golden_avd = None;
                if let Err(err) = self.account_store.save(&self.accounts_path) {
                    self.notify(StatusLevel::Error, format!("Failed to save accounts: {err}"));
                    return;
                }
                self.saved_account_store = self.account_store.clone();
                self.notify(StatusLevel::Success, format!("Added Google account '{email}'"));
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to add account: {err}")),
        }
    }

    /// Creates a new `InstanceConfig` bound to `account_id`, cloning its Golden AVD if configured,
    /// switches to `NavTab::Instances`, and notifies the user.
    pub fn create_instance_for_account(&mut self, account_id: Uuid) {
        let Some(account) = self.account_store.find_by_id(account_id).cloned() else {
            self.notify(StatusLevel::Warning, "Selected Google account no longer exists.");
            return;
        };

        let idx_num = self.config.instances.len() + 1;
        let inst_name = format!("{} {idx_num}", account.label);
        let mut inst = InstanceConfig::create_preset_gaming_portrait(inst_name.clone());
        inst.backend = BackendKind::AndroidSdk;
        inst.gpu = GpuBackend::VulkanHost;
        inst.account_id = Some(account_id);

        if let Some(src_avd) = account
            .golden_avd_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let dst_avd = sanitize_avd_name(&format!("{src_avd}_{idx_num}"));
            match clone_avd_data(src_avd, &dst_avd) {
                Ok(dst_dir) => {
                    inst.avd_or_image_path = Some(dst_avd);
                    self.add_instance(inst);
                    if let Err(err) = self.config.save(&self.config_path) {
                        self.log(format!("Failed to save config after cloning: {err}"));
                    } else {
                        self.saved_config = self.config.clone();
                    }
                    self.active_tab = NavTab::Instances;
                    self.notify(
                        StatusLevel::Success,
                        format!(
                            "Created instance '{inst_name}' from Golden AVD '{src_avd}' ({})",
                            dst_dir.display()
                        ),
                    );
                }
                Err(err) => {
                    self.notify(
                        StatusLevel::Error,
                        format!("Failed to clone Golden AVD '{src_avd}': {err}"),
                    );
                }
            }
        } else {
            self.add_instance(inst);
            if let Err(err) = self.config.save(&self.config_path) {
                self.log(format!("Failed to save config: {err}"));
            } else {
                self.saved_config = self.config.clone();
            }
            self.active_tab = NavTab::Instances;
            self.notify(
                StatusLevel::Success,
                format!("Created instance '{inst_name}' for {}", account.email),
            );
        }
    }

    /// Starts an asynchronous ADB + `uiautomator` Google Sign-In flow on the first online ADB device.
    pub fn start_auto_google_signin(&mut self, account_id: Uuid) {
        if self.adb_signin_rx.is_some() {
            self.notify(StatusLevel::Info, "Google Auto Sign-In is already running...");
            return;
        }

        let Some(account) = self.account_store.find_by_id(account_id).cloned() else {
            self.notify(StatusLevel::Warning, "Google account not found.");
            return;
        };

        let Some((client, serial)) = self.online_adb_client("run Auto Google Sign-In") else {
            return;
        };

        let password = match AccountStore::decrypt_secret(&account) {
            Ok(pw) => pw,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("Failed to decrypt DPAPI password: {err}"),
                );
                return;
            }
        };

        if let Some(acc) = self
            .account_store
            .accounts
            .iter_mut()
            .find(|a| a.id == account_id)
        {
            acc.last_used_at = Some(Utc::now());
        }
        let _ = self.account_store.save(&self.accounts_path);
        self.saved_account_store = self.account_store.clone();

        let (tx, rx) = mpsc::channel();
        self.adb_signin_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Running Auto Sign-In on {serial} for {}...", account.email),
        );

        let email = account.email;
        std::thread::Builder::new()
            .name("androplay-auto-signin".to_string())
            .spawn(move || {
                let res = client
                    .auto_google_signin(&serial, &email, password.as_deref())
                    .map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Opens the Android "Add Google account" screen on the first online ADB device and updates `last_used_at`.
    pub fn open_google_signin_on_adb(&mut self, account_id: Uuid) {
        let Some(email) = self
            .account_store
            .find_by_id(account_id)
            .map(|a| a.email.clone())
        else {
            self.notify(StatusLevel::Warning, "Google account not found.");
            return;
        };

        let Some((client, serial)) = self.online_adb_client("open Google Sign-In") else {
            return;
        };

        match client.open_google_add_account(&serial) {
            Ok(_) => {
                if let Some(acc) = self
                    .account_store
                    .accounts
                    .iter_mut()
                    .find(|a| a.id == account_id)
                {
                    acc.last_used_at = Some(Utc::now());
                }
                if let Err(err) = self.account_store.save(&self.accounts_path) {
                    self.log(format!("Failed to persist account last_used_at: {err}"));
                } else {
                    self.saved_account_store = self.account_store.clone();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Opened Google Sign-In on {serial} for {email}"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to open Google Sign-In: {err}"),
            ),
        }
    }

    /// Types the stored Google account email into the focused input field on the first online ADB device.
    pub fn type_account_email_on_adb(&mut self, account_id: Uuid) {
        let Some(email) = self
            .account_store
            .find_by_id(account_id)
            .map(|a| a.email.clone())
        else {
            self.notify(StatusLevel::Warning, "Google account not found.");
            return;
        };

        let Some((client, serial)) = self.online_adb_client("type account email") else {
            return;
        };

        match client.input_text(&serial, &email) {
            Ok(_) => self.notify(
                StatusLevel::Success,
                format!("Typed {email} on {serial}"),
            ),
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to type email via ADB: {err}"),
            ),
        }
    }

    /// Decrypts the DPAPI-protected password for `account_id` without logging the plaintext secret.
    pub fn decrypt_account_password(&self, account_id: Uuid) -> anyhow::Result<Option<String>> {
        let Some(account) = self.account_store.find_by_id(account_id) else {
            anyhow::bail!("Google account not found");
        };
        AccountStore::decrypt_secret(account)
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

    /// Re-probes host hardware and runtimes, updates `doctor_report`, and logs a summary.
    pub fn refresh_doctor(&mut self) {
        self.host_info = probe_host_hardware();
        self.runtimes = discover_runtimes();
        let _ = self.telemetry_wake_tx.send(self.runtimes.adb_path.clone());
        self.doctor_report = run_doctor(&self.host_info, &self.runtimes);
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
                self.doctor_report.passed, self.doctor_report.warned, self.doctor_report.failed
            ),
        );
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
            match create_avd_if_missing(&self.runtimes, inst) {
                Ok(avd_dir) => self.log(format!("AVD ready at {}", avd_dir.display())),
                Err(err) => {
                    self.notify(
                        StatusLevel::Error,
                        format!("AVD bootstrap failed for '{}': {err}", inst.name),
                    );
                    return;
                }
            }
        }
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
        match self.instance_manager.stop_instance(id) {
            Ok(elapsed) => {
                self.borderless_instances.remove(&id);
                self.efficiency_instances.remove(&id);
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

    /// Launches all currently stopped instances in `config.instances`.
    pub fn launch_all_instances(&mut self) {
        let stopped: Vec<InstanceConfig> = self
            .config
            .instances
            .iter()
            .filter(|inst| !self.instance_manager.is_running(inst.id))
            .cloned()
            .collect();

        if stopped.is_empty() {
            self.notify(StatusLevel::Info, "All configured instances are already running.");
            return;
        }

        for inst in stopped {
            self.launch_instance_with_bootstrap(&inst);
        }
    }

    /// Stops all running instances, accumulates runtime, persists config, and notifies the user.
    pub fn stop_all_instances(&mut self) {
        let results = self.instance_manager.stop_all();
        if results.is_empty() {
            self.notify(StatusLevel::Info, "No running instances to stop.");
            return;
        }

        let mut stopped_count = 0usize;
        let mut error_count = 0usize;
        for (id, res) in results {
            self.borderless_instances.remove(&id);
            self.efficiency_instances.remove(&id);
            match res {
                Ok(elapsed) => {
                    stopped_count += 1;
                    if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        cfg_inst.total_runtime_secs =
                            cfg_inst.total_runtime_secs.saturating_add(elapsed);
                    }
                }
                Err(err) => {
                    error_count += 1;
                    self.log(format!("Failed to stop instance {id}: {err}"));
                }
            }
        }

        if let Err(err) = self.config.save(&self.config_path) {
            self.log(format!("Failed to persist total_runtime_secs: {err}"));
        } else {
            self.saved_config = self.config.clone();
        }

        if error_count == 0 {
            self.notify(
                StatusLevel::Info,
                format!("Stopped {stopped_count} running instance(s)"),
            );
        } else {
            self.notify(
                StatusLevel::Warning,
                format!("Stopped {stopped_count} instance(s), {error_count} failed"),
            );
        }
    }

    /// Arranges all running emulator windows into an even multi-instance desktop grid.
    pub fn arrange_running_grid(&mut self) {
        let pids: Vec<u32> = self
            .instance_manager
            .active_instances()
            .into_iter()
            .map(|r| r.pid)
            .collect();

        if pids.is_empty() {
            self.notify(StatusLevel::Info, "No running instances to arrange.");
            return;
        }

        match arrange_windows_grid(&pids) {
            Ok(arranged) => self.notify(
                StatusLevel::Success,
                format!("Arranged {arranged} running window(s) into grid"),
            ),
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to arrange grid: {err}"),
            ),
        }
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

    /// Refreshes the AVD snapshot list from the first online ADB device.
    pub fn refresh_snapshots(&mut self) {
        let Some((client, serial)) = self.online_adb_client("refresh AVD snapshots") else {
            return;
        };
        match list_avd_snapshots(&client, &serial) {
            Ok(list) => {
                let count = list.len();
                self.snapshots = list;
                self.notify(
                    StatusLevel::Info,
                    format!("Loaded {count} snapshot(s) from {serial}"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to list snapshots: {err}"),
            ),
        }
    }

    /// Saves a named AVD snapshot on the first online ADB device using `new_snapshot_name`.
    pub fn save_snapshot(&mut self) {
        let name = self.new_snapshot_name.trim().to_string();
        if name.is_empty() {
            self.notify(StatusLevel::Warning, "Enter a snapshot name first.");
            return;
        }
        let Some((client, serial)) = self.online_adb_client("save AVD snapshot") else {
            return;
        };
        match save_avd_snapshot(&client, &serial, &name) {
            Ok(_) => {
                self.new_snapshot_name.clear();
                self.notify(
                    StatusLevel::Success,
                    format!("Saved snapshot '{name}' on {serial}"),
                );
                if let Ok(list) = list_avd_snapshots(&client, &serial) {
                    self.snapshots = list;
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to save snapshot '{name}': {err}"),
            ),
        }
    }

    /// Loads a named AVD snapshot on the first online ADB device.
    pub fn load_snapshot(&mut self, name: &str) {
        let Some((client, serial)) = self.online_adb_client("load AVD snapshot") else {
            return;
        };
        match load_avd_snapshot(&client, &serial, name) {
            Ok(_) => self.notify(
                StatusLevel::Success,
                format!("Loaded snapshot '{name}' on {serial}"),
            ),
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to load snapshot '{name}': {err}"),
            ),
        }
    }

    /// Deletes a named AVD snapshot from the first online ADB device.
    pub fn delete_snapshot(&mut self, name: &str) {
        let Some((client, serial)) = self.online_adb_client("delete AVD snapshot") else {
            return;
        };
        match delete_avd_snapshot(&client, &serial, name) {
            Ok(_) => {
                self.snapshots.retain(|s| s.name != name);
                self.notify(
                    StatusLevel::Info,
                    format!("Deleted snapshot '{name}' on {serial}"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to delete snapshot '{name}': {err}"),
            ),
        }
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

    /// Applies resolution and DPI overrides via `adb shell wm` on the first online ADB device.
    pub fn apply_adb_display_preset(&mut self, w: u32, h: u32, dpi: u32) {
        let Some((client, serial)) = self.online_adb_client("apply ADB display preset") else {
            return;
        };
        if let Err(err) = client.set_resolution(&serial, w, h) {
            self.notify(
                StatusLevel::Error,
                format!("Failed to set resolution: {err}"),
            );
            return;
        }
        if let Err(err) = client.set_density(&serial, dpi) {
            self.notify(StatusLevel::Error, format!("Failed to set density: {err}"));
            return;
        }
        self.notify(
            StatusLevel::Success,
            format!("Applied {w}x{h} @ {dpi} DPI on {serial}"),
        );
    }

    /// Opens a file picker for an `.apk` and installs it on the first online ADB device.
    pub fn install_apk_via_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Android APK", &["apk"])
            .pick_file()
        else {
            return;
        };

        let Some((client, serial)) = self.online_adb_client("install APK") else {
            return;
        };

        match client.install_apk(&serial, &path) {
            Ok(out) => self.notify(
                StatusLevel::Success,
                format!("Installed {} on {serial}: {out}", path.display()),
            ),
            Err(err) => self.notify(StatusLevel::Error, format!("APK install failed: {err}")),
        }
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

        let Some((client, serial)) = self.online_adb_client("launch package") else {
            if let Some(name) = matched_profile_name {
                self.log(format!(
                    "Auto-loaded input profile '{name}' for package {pkg}"
                ));
            }
            return;
        };

        match client.launch_package(&serial, &pkg) {
            Ok(out) => {
                let msg = match matched_profile_name {
                    Some(name) => format!(
                        "Launched {pkg} on {serial} (auto-loaded profile '{name}'): {out}"
                    ),
                    None => format!("Launched {pkg} on {serial}: {out}"),
                };
                self.notify(StatusLevel::Success, msg);
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to launch {pkg}: {err}"),
            ),
        }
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

        if self.active_tab == NavTab::Keymapper {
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

        if let Some(rx) = self.adb_signin_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.adb_signin_rx = None;
                    self.notify(StatusLevel::Success, msg);
                }
                Ok(Err(err)) => {
                    self.adb_signin_rx = None;
                    self.notify(StatusLevel::Error, format!("Auto Sign-In failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.adb_signin_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Auto Sign-In worker disconnected unexpectedly.",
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
                    self.notify(StatusLevel::Error, format!("Store install failed: {err}"));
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

        if self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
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

/// Creates a Windows Subsystem for Android ADB bridge preset (`1080x1920`, `ANGLE D3D11`).
pub fn preset_wsa_bridge(name: impl Into<String>) -> InstanceConfig {
    let mut inst = InstanceConfig::create_preset_gaming_portrait(name);
    inst.backend = BackendKind::WsaAdb;
    inst.gpu = GpuBackend::AngleD3d11;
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
        assert_eq!(NavTab::ALL.len(), 8);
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

        let wsa = preset_wsa_bridge("Wsa");
        assert_eq!(wsa.backend, BackendKind::WsaAdb);
        assert_eq!(wsa.gpu, GpuBackend::AngleD3d11);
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
}
