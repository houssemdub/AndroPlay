<p align="center">
  <img src="assets/logo.png" width="180" alt="AndroPlay" />
</p>

<h1 align="center">AndroPlay</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.99+-00E5A3?style=for-the-badge&logo=rust&logoColor=0A0E14&labelColor=10161F" alt="Rust" />
  <img src="https://img.shields.io/badge/Windows_11-WHPX-00E5A3?style=for-the-badge&logo=windows&logoColor=0A0E14&labelColor=10161F" alt="Windows 11 WHPX" />
  <img src="https://img.shields.io/badge/UI-egui_%2F_eframe-00E5A3?style=for-the-badge&labelColor=10161F" alt="egui eframe" />
  <img src="https://img.shields.io/badge/GPU-Vulkan_%2F_DX12-00E5A3?style=for-the-badge&labelColor=10161F" alt="GPU Vulkan DX12" />
  <img src="https://img.shields.io/badge/License-GPLv3+-00E5A3?style=for-the-badge&labelColor=10161F" alt="License GPLv3+" />
  <img src="https://img.shields.io/badge/Version-0.1.0-00E5A3?style=for-the-badge&labelColor=10161F" alt="Version 0.1.0" />
</p>

<p align="center">
  A 100% free, open-source, zero-bloat, GPU-accelerated <strong>Rust</strong> Android emulator manager, VMM launcher, and low-latency gaming input/macro studio for Windows 11.
</p>

## Features
- **Zero Bloat & Zero Telemetry**: Native `eframe` / `egui` desktop app (`androplay.exe`) and CLI (`androplay-cli.exe`) with no Electron/WebView overhead, ads, password harvesting, or background updaters.
- **Neutral Graphite UI & 4-Tab Workspace**: Centered startup window with **Instances**, **Controls**, **Apps**, and **Settings** (`System` / `Light` / `Dark` appearance matching Windows 11, visible scrollbars, and real screen thumbnails).
- **Unified Instance Settings & DXGI GPU Control**: Per-instance **Performance**, **Display**, **Graphics**, and **Device** settings with Windows DXGI GPU adapter enumeration, `UserGpuPreferences` discrete GPU pinning, Vulkan/ANGLE backend control, render scale, MSAA, anisotropic filtering, and live `dumpsys gfxinfo` frame-time sampling.
- **Hardware Resource Control**: Host hardware probe (`sysinfo`, DXGI, `WinHvPlatform.dll`, `EnumDisplaySettingsW`), RAM **Admission Control** (`"Room for N more"`), **Windows Job Objects** (`KILL_ON_JOB_CLOSE` + memory caps), CPU core affinity pinning (`SetProcessAffinityMask`), priority tuning, and **Efficiency** mode for background instances.
- **Fleet-as-Code, Snapshots & Linked Clones**: Declarative `fleet.toml` manifests (`androplay-cli up` / `down` or UI `Import fleet...`), AVD snapshots (`save`/`load`/`delete`), Win32 borderless toggle, and `qcow2` linked clones (`create_linked_clone_qcow2`).
- **Controls & XInput Gamepad Studio**: Resolution-independent normalized coordinates (`0.0..=1.0`), WASD/ZQSD 8-way joystick tracking, persistent `adb shell` input streaming (`PersistentAdbShellDispatcher`), Xbox/XInput gamepad bindings, macro sequences, live screenshot canvas overlay, and a built-in **Archero 2 (`com.xq.archeroii`)** profile.
- **Apps Catalog & `.apk`/`.xapk` Installer**: Browse F-Droid, GitHub Releases, and JSON catalogs, install local `.apk`/`.xapk` bundles or direct URLs, and manage custom repositories.
- **System Doctor & 1-Click Runtime Bootstrapper**: `androplay-cli doctor` (and Settings -> System Doctor) validates WHPX, discrete GPU VRAM, free disk space, runtime binaries (`adb.exe`, `emulator.exe`, `qemu-system-x86_64.exe`, standalone `crosvm.exe`), ADB port `5037`, and RAM headroom.

## Workspace Crates
| Crate | Purpose |
| :--- | :--- |
| `androplay-core` | Configs, `FleetSpec`, `AdvancedGraphicsConfig`, DXGI/hardware probe, Admission Control, Windows Job Objects & CPU tuning |
| `androplay-vmm` | Runtime discovery, `LaunchPlan` builders, `InstanceManager`, `AdbClient`, `doctor`, `snapshots`, `gpu_tuning`, `window_embed`, `bootstrap` |
| `androplay-input` | Normalized keymap profiles, `ProfileLibrary`, WASD/ZQSD & XInput gamepad engine, `PersistentAdbShellDispatcher`, multi-target Sync-Input |
| `androplay-store` | F-Droid / GitHub / JSON repo indexing, SHA-256 verification, XAPK extraction, and ADB app installer |
| `androplay-ui` | Native GPU-accelerated `eframe`/`egui` Windows desktop UI (`androplay.exe`) |
| `androplay-cli` | Scriptable CLI (`androplay-cli.exe`) with `--json`, `doctor`, `ps`, `stop`, `snapshot`, `up`/`down`, and `store` |

## Quick Start
```powershell
# Build release binaries
cargo build --release --workspace

# Run unit tests (0 warnings)
cargo test --workspace

# Check host readiness via System Doctor
.\target\release\androplay-cli.exe doctor

# Launch the desktop UI
.\target\release\androplay.exe
```

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Configuration & Tuning](docs/CONFIGURATION.md)
- [Keymapper & Macros](docs/KEYMAPPER.md)
- [CLI Reference](docs/CLI.md)
- [Changelog](CHANGELOG.md)
