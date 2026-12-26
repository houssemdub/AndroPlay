# Changelog

All notable changes to **AndroPlay** are documented in this file.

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
