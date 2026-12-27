# Changelog

All notable changes to **AndroPlay** are documented in this file.

## [Unreleased]

### Added
- **Neutral Graphite Redesign & Centered App Shell (`androplay-core`, `androplay-vmm`, `androplay-ui`)**
  - Redesigned the desktop UI into 4 focused tabs (**Instances**, **Controls**, **Apps**, **Settings**) with a centered startup viewport (`1280×800`, `centered: true`), neutral graphite design tokens, visible non-floating `8 px` scrollbars, and WCAG `>=4.5:1` semantic contrast across **System** (`AppsUseLightTheme` detection), **Light**, and **Dark** appearance modes.
  - Unified **Tuning** and **Graphics** into **Instance Settings** (**Performance**, **Display**, **Graphics**, **Device** tabs with `[Discard]` / `[Save]` and editable Name + AVD/Image path).
  - Added `AdbClient::capture_screenshot_png` and cached instance thumbnails (`%LOCALAPPDATA%\AndroPlay\thumbnails\<id>.png`) rendered in the **Instances** list and as the **Controls** canvas background overlay.
  - Added **Undo** bar on instance deletion, `New instance` dropdown menu, `+ Joystick` and `+ Swipe` macro step buttons in **Controls**, `.apk`/`.xapk` support in local **Apps** install dialog, and custom repository removal in **Apps**.

### Changed & Fixed
- **P0 Consistency, Security & Responsive Overhaul**:
  - Removed duplicate `vsync` and GPU/identity spoofing fields from `AdvancedGraphicsConfig` (`InstanceConfig.vsync` is the single source of truth).
  - Removed Google account password storage/ADB typing (`delete_saved_accounts_file` cleans up any legacy `accounts.toml` on launch), removed `+ WSA Bridge`, and removed Google Play Games `crosvm.exe` auto-discovery.
  - Fixed `"← Back to Instances"` action overwrite in **Instance Settings**, overlapping row click handlers in **Instances**, light-mode contrast in **Controls**/**Top Bar**/**Status Bar**, slider clipping at `1280×800`, and added outer `ScrollArea`s across **Instances**, **Controls**, **Apps**, and **Settings** with clear disabled tooltips (`on_disabled_hover_text`).

- **System Doctor, Fleet-as-Code, Admission Control & Job Objects (`androplay-core`, `androplay-vmm`, `androplay-cli`, `androplay-ui`)**
  - `FleetSpec` (`fleet.toml` parser & `to_instance_configs`) for declarative multi-instance fleets (`androplay-cli up/down`).
  - `estimate_admission` (`AdmissionEstimate`) for RAM headroom & swap-risk prediction, plus live capacity badge in the UI top bar.
  - `JobObjectGuard` (Windows Job Objects with `KILL_ON_JOB_CLOSE` + process memory caps) and `set_background_efficiency` (`IDLE_PRIORITY_CLASS` / `NORMAL_PRIORITY_CLASS`) wired into `InstanceManager`.
  - `run_doctor` (`DoctorReport`) checking WHPX, DXGI GPU/VRAM, disk space, runtime binaries, ADB port `5037`, and RAM headroom, surfaced in the **Runtimes & Logs** System Doctor card and `androplay-cli doctor [--json]`.
  - `create_linked_clone_qcow2` for thin `qcow2` backing-file clones when `qemu-img.exe` is available.
  - Full CLI parity in `androplay-cli`: `doctor [--json]`, `list --json`, `ps [--json]`, `stop <target|all>`, `snapshot <list|save|load|delete>`, `up <fleet.toml>`, and `down <fleet.toml>`.
  - **Import Fleet...**, **Doctor** shortcut, and **Efficiency** toggle in the **Instances** view.
- **Graphics & Advanced GPU Studio (`androplay-core`, `androplay-vmm`, `androplay-ui`)**
  - DXGI GPU adapter enumeration (`GpuAdapterInfo` in `probe_host_hardware`) reporting adapter index, vendor ID, dedicated VRAM, shared memory, and discrete/software flags.
  - Backwards-compatible `AdvancedGraphicsConfig` (`gpu_adapter_index`, `gpu_power_mode`, `angle_backend`, `vulkan_enabled`, `gl_es_version`, `render_scale`, `msaa_samples`, `anisotropic_filtering`, `astc_decoding`, `texture_compression`, `vsync`, `triple_buffering`, `low_latency_present`, `shader_cache`, `gpu_cache_size_mb`, `hw_video_decode`, `spoof_gpu_renderer`, `spoof_gpu_vendor`) and `apply_graphics_preset` (`EsportsLowLatency`, `MaxFidelity`, `Balanced120Fps`, `MultiInstanceLite`).
  - Windows `UserGpuPreferences` discrete GPU pinning (`set_windows_gpu_preference`), VMM `LaunchPlan` / `config.ini` GPU wiring, and live ADB graphics tweaks (`apply_graphics_tweaks`) + `dumpsys gfxinfo` frame-time sampling (`query_gfxinfo`).
  - Dedicated **Graphics** tab (`NavTab::Graphics`, `Ctrl+3`) with Host GPU & VRAM Inventory, 1-click presets, Renderer & API Pipeline, Image Quality & Frame Pacing, Mobile GPU Spoofer, and LaunchPlan/`config.ini` preview.
- **Low-Latency & Multi-Target Input (`androplay-input`)**
  - `PersistentAdbShellDispatcher` for persistent `adb shell` stdin streaming (`input motionevent DOWN/MOVE/UP` and `tap`/`swipe`) eliminating per-event process spawn overhead.
  - `ContinuousJoystickTracker` for smooth `DOWN`/`MOVE`/`UP` joystick drag streaming and `MotionAction` / `InputCommand::MotionPx`.
  - `MultiTargetDispatcher` and `KeymapperEngine::start_multi` for synchronized multi-instance input (Sync-Input).
- **AVD Snapshots & Win32 Window Management (`androplay-vmm`)**
  - `snapshots` module (`list_avd_snapshots`, `save_avd_snapshot`, `load_avd_snapshot`, `delete_avd_snapshot`) via `adb emu avd snapshot`.
  - `window_embed` module (`find_main_window_by_pid`, `toggle_borderless_window`, `arrange_windows_grid`, `compute_grid_rects`) for Win32 borderless window toggling and multi-instance grid tiling.
  - `InstanceManager::stop_all` for batch instance shutdown.
- **Play Mode, Sync-Input & Snapshots UI (`androplay-ui`)**
  - Batch toolbar on **Instances** (`Launch All`, `Stop All`, `Arrange Grid`) with live running count.
  - `Borderless`/`Windowed` toggle in the Hero Stage for running instances.
  - `Sync` checkboxes in the **ADB Bridge** inspector to broadcast keymapper/gamepad input across multiple devices.
  - **Snapshots** inspector tab for saving, loading, and deleting AVD snapshots.

### Fixed
- **Keymapper UI (`androplay-ui`)**: Fixed dark-on-dark text contrast for target keys in the Gamepad Bindings list.

## [0.1.0] - 2026-12-26

### Added
- **Workspace & Core (`androplay-core`)**
  - `AppConfig`, `InstanceConfig`, `BackendKind` (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom`), `GpuBackend`, `FpsCap`, `Orientation`, `CpuAffinityMode`, and `DeviceProfile` presets (`Pixel 8 Pro`, `ROG Phone 8`, `Galaxy S24 Ultra`, `Custom`).
  - `ThemeConfig` with 4 built-in presets (`Obsidian Neon`, `Cyber Crimson`, `Minimal Slate`, `Clean Light`) and TOML/JSON import/export.
  - `probe_host_hardware()` (`sysinfo`, `EnumDisplaySettingsW`, `WinHvPlatform.dll` WHPX check) and `apply_process_tuning()` (`OpenProcess`, `SetProcessAffinityMask`, `SetPriorityClass`).
- **VMM & Runtime Engine (`androplay-vmm`)**
  - `discover_runtimes()` detecting `adb.exe`, `emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe`, `sdkmanager.bat`, `avdmanager.bat`, and WSA packages.
  - `build_launch_plan()` and `generate_avd_config_ini()` for `AndroidSdk`, `QemuWhpx`, `WsaAdb`, and `CrosvmCustom`.
  - `InstanceManager` with post-spawn CPU affinity and priority tuning.
  - `AdbClient` (`devices`, `install_apk`, `set_resolution`, `set_density`, `launch_package`, `shell`).
  - `bootstrap` module (`install_qemu_via_winget`, `create_avd_if_missing`, `androplay_sdk_dir`).
- **Input & Macro Engine (`androplay-input`)**
  - `GameInputProfile`, `NormPos`, `KeyBindNode` (`WasdJoystick`, `Tap`, `Swipe`, `SkillShot`, `AimPan`), `MacroSequence`, and `archero2_default_profile()` (`com.xq.archeroii`).
  - `WasdStateTracker` (8-way directional normalization), `AdbInputDispatcher`, `Win32SendInputHelper`, and live 60 Hz `KeymapperEngine` (`GetAsyncKeyState`).
- **Desktop UI (`androplay-ui` / `androplay.exe`)**
  - GPU-accelerated `eframe`/`egui` desktop UI with procedural 64×64 app icon, Top HUD with live CPU/RAM sparklines, and Left Navigation Rail with vector icons.
  - Bento dashboard across 5 tabs: **Instances** (with phone silhouette preview, Quick-Deploy blueprints, Live ADB & Quick-Launch Deck), **Tuning** (interactive CPU core bitmask grid, segmented FPS pills, `config.ini` preview), **Keymapper** (drag-and-drop 9:16/16:9 canvas + macro editor), **Themes**, and **Runtimes & Logs**.
- **CLI (`androplay-cli` / `androplay-cli.exe`)**
  - `probe`, `list`, `create`, `clone`, `plan`, `start`, `install-apk`, and `keymap-export` subcommands.
