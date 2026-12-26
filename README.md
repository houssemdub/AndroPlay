<p align="center">
  <img src="assets/logo.png" width="140" alt="AndroPlay Logo" />
</p>

<h1 align="center">AndroPlay</h1>

<p align="center">
  A 100% free, open-source, zero-bloat, GPU-accelerated <strong>Rust</strong> Android emulator manager, VMM launcher, and low-latency gaming input/macro studio for Windows 11.
</p>

## Features
- **Zero Bloat & Zero Telemetry**: Native `eframe` / `egui` desktop app (`androplay.exe`, ~7.1 MB) and CLI (`androplay-cli.exe`, ~2.7 MB) with no Electron/WebView overhead, ads, or background updaters.
- **Pluggable VMM Backends**: Supports **Android SDK (`emulator.exe`)** with `-gpu host` / Vulkan, **QEMU + WHPX** (`qemu-system-x86_64.exe`), **WSA (`adb`)**, and custom **`crosvm`** plans.
- **Hardware & CPU Pinning**: Host hardware probe (`sysinfo`, `WinHvPlatform.dll`, `EnumDisplaySettingsW`) plus Windows `SetProcessAffinityMask` (P-core/custom bitmask) and `SetPriorityClass` tuning.
- **100% Customizable Theme Studio**: 4 built-in presets (*Obsidian Neon*, *Cyber Crimson*, *Minimal Slate*, *Clean Light*), live RGBA color pickers, border radius, font scale, sidebar width, compact mode, and TOML/JSON import/export.
- **Interactive Keymapper & Macro Studio**: Resolution-independent normalized coordinates (`0.0..=1.0`), 8-way WASD joystick tracker, Tap/Swipe/SkillShot/AimPan nodes, macro sequences, and a live 60 Hz `KeymapperEngine` (`GetAsyncKeyState` + `adb` dispatcher), including a built-in **Archero 2 (`com.xq.archeroii`)** profile.
- **1-Click Runtime Bootstrapper**: Auto-discovers `adb.exe`, `emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe`, and WSA, with built-in QEMU (`winget`) install and AVD `config.ini` generation.

## Workspace Crates
| Crate | Purpose |
| :--- | :--- |
| `androplay-core` | Configs, instance presets, theme engine, hardware probe, Windows CPU affinity/priority tuning |
| `androplay-vmm` | Runtime discovery, pluggable `LaunchPlan` builders, `InstanceManager`, `AdbClient`, `bootstrap` |
| `androplay-input` | Normalized keymap profiles, `WasdStateTracker`, `AdbInputDispatcher`, `KeymapperEngine`, Archero 2 profile |
| `androplay-ui` | Native GPU-accelerated `eframe`/`egui` Windows UI (`androplay.exe`) |
| `androplay-cli` | Scriptable CLI (`androplay-cli.exe`) |

## Quick Start
```powershell
# Build release binaries
cargo build --release --workspace

# Run unit tests
cargo test --workspace

# Launch the desktop UI
.\target\release\androplay.exe

# Or probe your system via CLI
.\target\release\androplay-cli.exe probe
```

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Configuration & Tuning](docs/CONFIGURATION.md)
- [Keymapper & Macros](docs/KEYMAPPER.md)
- [CLI Reference](docs/CLI.md)
- [Changelog](CHANGELOG.md)
