<p align="center">
  <img src="assets/logo.png" width="160" alt="AndroPlay" />
</p>

<h1 align="center">AndroPlay</h1>

<p align="center">
  <strong>Zero-bloat, GPU-accelerated Rust Android emulator manager, BlissOS 16 VMM launcher, and gaming input studio for Windows 11.</strong>
</p>

<p align="center">
  <a href="https://github.com/houssemdub/AndroPlay/releases/latest">
    <img src="https://img.shields.io/badge/Download-v0.2.0_MSI-4F5EFF?style=for-the-badge&labelColor=14161B" alt="Download v0.2.0 MSI" />
  </a>
  <img src="https://img.shields.io/badge/Rust-1.85%2B-5BC98C?style=for-the-badge&labelColor=14161B" alt="Rust 1.85+" />
  <img src="https://img.shields.io/badge/Windows_11-WHPX-8AB0FF?style=for-the-badge&labelColor=14161B" alt="Windows 11 WHPX" />
  <img src="https://img.shields.io/badge/UI-egui_%2F_eframe-ECEDEF?style=for-the-badge&labelColor=14161B" alt="egui eframe" />
  <img src="https://img.shields.io/badge/License-GPLv3%2B-ECEDEF?style=for-the-badge&labelColor=14161B" alt="License GPLv3+" />
</p>

<p align="center">
  <img src="screenshots/01_instances.png" alt="AndroPlay Instances Dashboard" width="960" />
</p>

---

## Why AndroPlay?

Traditional Windows Android emulators ship Electron wrappers, background adware, telemetry daemons, and opaque settings. **AndroPlay** is a 100% free, open-source, single-binary native **Rust** desktop app (`androplay.exe`) + scriptable CLI (`androplay-cli.exe`) built for speed, transparency, and low-latency gaming.

## Highlights

- **1-Click BlissOS 16 Gaming (QEMU + WHPX + VirGL)**: Automatically installs QEMU if absent, downloads & SHA-256 verifies the official BlissOS 16 x86_64 GApps ISO, provisions a 64 GB sparse QCOW2 disk, and boots hardware-accelerated `virtio-vga-gl` OpenGL ES 3.2 at a crisp centered `1600×900` landscape display with auto-ADB, non-blocking async window centering, 1-click **Eject ISO**, and host→guest clipboard paste (**`Ctrl+V`** / **`Ctrl+Alt+V`** / **Paste clipboard**).
- **Quick-Start Onboarding Hub & Multi-Backend VMM**: Live host readiness probe (WHPX, DXGI GPU/VRAM, RAM, display Hz, detected runtimes) with 1-click cards for **BlissOS 16**, **Android 14 Portrait**, and **Android 14 Landscape**, plus a guided **`+ Add Instance`** wizard supporting **Android SDK**, **QEMU WHPX**, **crosvm**, and **WSA ADB**.
- **Empirically-Tuned Gaming Performance**: Windows `ANGLE D3D11` default for Android SDK, host-matched `-vsync-rate`, 1 ms Windows timer resolution (`timeBeginPeriod(1)`), hybrid P-core CPU affinity (`PerformanceCoresOnly`), Windows `UserGpuPreferences` discrete GPU pinning, EcoQoS background throttling, **Bridged TAP** networking, **Optimize game (AOT)** (`cmd package compile -m speed-profile`), and live `dumpsys gfxinfo` frame-pacing benchmarks (`androplay-cli bench`).
- **Low-Latency Controls & XInput Gamepad Studio**: Resolution-independent normalized bindings (`0.0..=1.0`), WASD/ZQSD 8-way virtual joystick, zero-fork Emulator Console VirtIO touch fast-path + `evdev` / `input motionevent` fallback, Xbox/XInput controllers (slots 1–4), non-blocking macro sequences, multi-device Sync-Input, and live screenshot overlay.
- **Built-in Apps Catalog & System Doctor**: Browse F-Droid, GitHub Releases, and custom JSON repositories; drag-and-drop or install `.apk`/`.xapk` bundles with ABI-aware split filtering; diagnose WHPX, VRAM, runtimes, ADB port `5037`, and AVD smoothness in one click.
- **Fleet-as-Code & Snapshots**: Declarative `fleet.toml` provisioning (`androplay-cli up` / `down`), AVD snapshots (`save`/`load`/`delete`), Win32 window tiling/snapping/borderless/fullscreen controls, and QCOW2 linked clones.

## Screenshots

| Controls & Keymapper | Apps Catalog | Settings & System Doctor |
| :---: | :---: | :---: |
| ![Controls](screenshots/02_controls.png) | ![Apps](screenshots/03_apps.png) | ![Settings](screenshots/04_settings.png) |

## Installation

### Option 1 — Windows Installer (Recommended)
Download **`AndroPlay-0.2.0-x86_64.msi`** from the [Latest Release](https://github.com/houssemdub/AndroPlay/releases/latest) and verify its SHA-256 against `SHA256SUMS.txt`.

The installer places `androplay.exe` and `androplay-cli.exe` in `C:\Program Files\AndroPlay\`, adds `androplay-cli` to `PATH`, and creates Start Menu & Desktop shortcuts.

### Option 2 — Build from Source
Requirements: Windows 11 x64, [Rust 1.85+](https://rustup.rs/), and Windows Hypervisor Platform (WHPX) enabled.

```powershell
# Build release binaries
cargo build --release --workspace

# Run strict clippy (0 warnings) & full test suite
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Check host readiness via System Doctor
.\target\release\androplay-cli.exe doctor

# Optional: 1-command autonomous BlissOS 16 Gaming setup
.\target\release\androplay-cli.exe setup-blissos

# Launch the desktop UI
.\target\release\androplay.exe
```

## Architecture & Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| `androplay-core` | Pure domain & config types (`AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`, `FleetSpec`, `ThemeConfig`) |
| `androplay-platform` | Centralized Win32 FFI (DXGI/WHPX probe, Admission Control, Job Objects, P-core affinity, async `window_embed`, `gpu_tuning`, Win32 clipboard, XInput/`SendInput`) |
| `androplay-adb` | `AdbClient` (`devices`, `install_apk`, `paste_text`, `capture_screenshot_png`, `query_gfxinfo`, live display/graphics tweaks) & AVD `snapshots` |
| `androplay-bootstrap` | `winget` QEMU & TAP-Windows installation, autonomous BlissOS 16 ISO download + SHA-256 verification + sparse QCOW2 provisioning, AVD & linked-clone helpers |
| `androplay-vmm` | Runtime discovery (`AndroidSdk`, `QemuWhpx`, `CrosvmCustom`, `WsaAdb`), `LaunchPlan` builders, `InstanceManager`, QEMU clipboard hotkey bridge, & `doctor` |
| `androplay-input` | Normalized keymap profiles, `ProfileLibrary`, WASD/ZQSD & XInput gamepad engine, zero-fork Emulator Console / `evdev` / `PersistentAdbShellDispatcher`, Sync-Input |
| `androplay-store` | F-Droid / GitHub / JSON repo indexing, SHA-256 verification, ABI-aware `.xapk` extraction, and ADB installer |
| `androplay-updater` | GitHub release check, SHA-256 verification, and MSI installer launch |
| `androplay-app` | Shared, UI/CLI-agnostic application services (`adb_target`, `doctor`, `instances`, `keymapper`, `store`, `update`) |
| `androplay-ui` | Native GPU-accelerated `eframe`/`egui` Windows desktop app (`androplay.exe`) |
| `androplay-cli` | Scriptable CLI (`androplay-cli.exe`) with `--json`, `doctor`, `setup-blissos`, `bench`, `optimize-app`, `ps`, `stop`, `snapshot`, `up`/`down`, and `store` |

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Configuration & Tuning](docs/CONFIGURATION.md)
- [Controls, Keymapper & Gamepads](docs/KEYMAPPER.md)
- [CLI Reference](docs/CLI.md)
- [Changelog](CHANGELOG.md)

## License

Licensed under the [GNU General Public License v3.0 or later](https://www.gnu.org/licenses/gpl-3.0.html).
