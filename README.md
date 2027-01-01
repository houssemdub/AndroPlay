<p align="center">
  <img src="assets/logo.png" width="180" alt="AndroPlay" />
</p>

<h1 align="center">AndroPlay</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.85%2B-5BC98C?style=for-the-badge&labelColor=25272B" alt="Rust" />
  <img src="https://img.shields.io/badge/Windows_11-WHPX-8AB0FF?style=for-the-badge&labelColor=25272B" alt="Windows 11 WHPX" />
  <img src="https://img.shields.io/badge/UI-egui_%2F_eframe-ECEDEF?style=for-the-badge&labelColor=25272B" alt="egui eframe" />
  <img src="https://img.shields.io/badge/GPU-Vulkan_%2F_DX12-ECEDEF?style=for-the-badge&labelColor=25272B" alt="GPU Vulkan DX12" />
  <img src="https://img.shields.io/badge/License-GPLv3%2B-ECEDEF?style=for-the-badge&labelColor=25272B" alt="License GPLv3+" />
  <img src="https://img.shields.io/badge/Version-0.1.0-ECEDEF?style=for-the-badge&labelColor=25272B" alt="Version 0.1.0" />
</p>

<p align="center">
  A 100% free, open-source, zero-bloat, GPU-accelerated <strong>Rust</strong> Android emulator manager, VMM launcher, and low-latency gaming input/macro studio for Windows 11.
</p>

## Features
- **Zero Bloat & Zero Telemetry**: Native `eframe` / `egui` desktop app (`androplay.exe`) and CLI (`androplay-cli.exe`) with no Electron/WebView overhead, ads, password harvesting, or background updaters.
- **1-Click Autonomous BlissOS 16 Gaming & Quick-Start Hub**: First-run Quick-Start Hub displays live host readiness (WHPX, GPU, RAM, display Hz, detected runtimes) with 1-click cards for **BlissOS 16 Gaming** (auto-installs QEMU if missing, downloads & SHA-256 verifies official BlissOS 16 GApps ISO, creates a 64 GB sparse QCOW2 disk, and boots hardware-accelerated `virtio-vga-gl` VirGL OpenGL ES 3.2 with auto-ADB and 1-click **Eject ISO**), **Android 14 Portrait**, and **Android 14 Landscape**, plus a guided **`+ Add Instance`** modal wizard.
- **ArtCraft-Inspired UI & 4-Tab Workspace**: Centered startup window with `Figtree` & `GeistMono` typography, crisp `0px` square geometry, **Instances**, **Controls**, **Apps**, and **Settings** (`System` / `Light` / `Dark` appearance matching Windows 11, explicit scrollbars, and real screen thumbnails), plus always-centered spawned instance windows with optional **Full Height** sizing.
- **Unified Instance Settings & DXGI GPU Control**: Per-instance **Performance**, **Display**, **Graphics**, and **Device** settings with Windows DXGI GPU adapter enumeration, `UserGpuPreferences` discrete GPU pinning, Vulkan/ANGLE backend control, render scale, MSAA, anisotropic filtering, and live `dumpsys gfxinfo` frame-time sampling.
- **Hardware Resource & Bridged Network Control**: Host hardware probe (`sysinfo`, DXGI, `WinHvPlatform.dll`, `EnumDisplaySettingsW`), RAM **Admission Control** (`"Room for N more"`), hybrid P-core affinity (`PerformanceCoresOnly`) + post-launch child VM tuning, **Bridged TAP** networking (`-wifi-tap` / QEMU TAP) with automatic guest network optimization, `-vsync-rate` frame pacing, and **Efficiency** mode for background instances.
- **Fleet-as-Code, Snapshots & Linked Clones**: Declarative `fleet.toml` manifests (`androplay-cli up` / `down` or UI `Import fleet...`), AVD snapshots (`save`/`load`/`delete`), cold-boot toggle (`-no-snapshot-load`), Win32 borderless/snap/fullscreen controls, and `qcow2` linked clones (`create_linked_clone_qcow2`).
- **Controls & XInput Gamepad Studio**: Resolution-independent normalized coordinates (`0.0..=1.0`), WASD/ZQSD 8-way joystick tracking, non-blocking move-coalescing `PersistentAdbShellDispatcher` with direct Android Emulator Console VirtIO touch injection (zero `app_process` forks on non-root Play Store AVDs) + `evdev` / `input motionevent` fallback, Xbox/XInput gamepad bindings across slots 1–4, non-blocking macro sequences, live screenshot canvas overlay, and a built-in **Archero 2 (`com.xq.archeroii`)** profile.
- **Apps Catalog & `.apk`/`.xapk` Installer**: Browse F-Droid, GitHub Releases, and JSON catalogs, install local `.apk`/`.xapk` bundles or direct URLs, and manage custom repositories.
- **System Doctor & 1-Click Runtime Bootstrapper**: `androplay-cli doctor` (and Settings -> System Doctor) validates WHPX, discrete GPU VRAM, free disk space, runtime binaries (`adb.exe`, `emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe` including Google Play Games on PC), ADB port `5037`, RAM headroom, and AVD `gltransport`/VSync smoothness alignment.

## Workspace Crates
| Crate | Purpose |
| :--- | :--- |
| `androplay-core` | Pure domain & config types (`AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`, `FleetSpec`, `ThemeConfig`, `AppearanceMode`) |
| `androplay-platform` | Centralized Win32 FFI (DXGI/hardware probe, Admission Control, Job Objects, CPU affinity, `window_embed`, `gpu_tuning`, registry dark mode, XInput/`SendInput`, `no_window_command`, `open_url`) |
| `androplay-adb` | `AdbClient` (`devices`, `install_apk`, `capture_screenshot_png`, `query_gfxinfo`, live display/graphics tweaks) and AVD `snapshots` |
| `androplay-updater` | GitHub release check, SHA-256 verification, and MSI installer launch |
| `androplay-bootstrap` | `winget` QEMU installation, autonomous BlissOS 16 ISO download + SHA-256 verification + sparse QCOW2 provisioning, AVD creation/cloning, and QCOW2 linked clones |
| `androplay-vmm` | Runtime discovery (`AndroidSdk`, `QemuWhpx` + `virtio-vga-gl`, `CrosvmCustom`, `WsaAdb`), `LaunchPlan` builders, `InstanceManager`, and `doctor` |
| `androplay-input` | Normalized keymap profiles, `ProfileLibrary`, WASD/ZQSD & XInput gamepad engine, `PersistentAdbShellDispatcher`, multi-target Sync-Input |
| `androplay-store` | F-Droid / GitHub / JSON repo indexing, SHA-256 verification, XAPK extraction, and ADB app installer |
| `androplay-app` | Shared, UI/CLI-agnostic application services (`adb_target`, `doctor`, `instances`, `keymapper`, `store`, `update`) |
| `androplay-ui` | Native GPU-accelerated `eframe`/`egui` Windows desktop UI (`androplay.exe`) + `androplay_ui` library |
| `androplay-cli` | Scriptable CLI (`androplay-cli.exe`) + `androplay_cli` library with `--json`, `doctor`, `setup-blissos`, `bench`, `optimize-app`, `ps`, `stop`, `snapshot`, `up`/`down`, and `store` |

## Quick Start
```powershell
# Build release binaries
cargo build --release --workspace

# Run unit tests & strict clippy (0 warnings)
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Check host readiness via System Doctor
.\target\release\androplay-cli.exe doctor

# Optional: 1-command autonomous BlissOS 16 Gaming setup
.\target\release\androplay-cli.exe setup-blissos

# Launch the desktop UI
.\target\release\androplay.exe
```

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Configuration & Tuning](docs/CONFIGURATION.md)
- [Keymapper & Macros](docs/KEYMAPPER.md)
- [CLI Reference](docs/CLI.md)
- [Changelog](CHANGELOG.md)
