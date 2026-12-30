# AGENTS.md — AndroPlay

Instructions for AI coding agents working in `F:\Projects\AndroPlay`.

## Workspace Overview
- `crates/androplay-platform` — all Win32 FFI (hardware/DXGI probe, Admission Control, Job Objects, CPU affinity/efficiency, `window_embed`, `gpu_tuning`, registry dark mode, XInput/`SendInput`, `no_window_command`, `open_url`).
- `crates/androplay-adb` — `AdbClient` (`devices`, `install_apk`, `capture_screenshot_png`, `query_gfxinfo`, live display/graphics tweaks) + AVD `snapshots`.
- `crates/androplay-updater` — GitHub release check, SHA-256 verification, and MSI launch.
- `crates/androplay-bootstrap` — `winget` QEMU installation, AVD creation/cloning, and `create_linked_clone_qcow2`.
- `crates/androplay-core` — pure, serializable domain & config types (`AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`, `FleetSpec`, `ThemeConfig`, `AppearanceMode`).
- `crates/androplay-vmm` — runtime discovery (`discover_runtimes`), pluggable `LaunchPlan` builders (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom`), `InstanceManager`, and `doctor` (`run_doctor`).
- `crates/androplay-input` — normalized keymap profiles (`NormPos`, `KeyBindNode`, `MacroSequence`), `ProfileLibrary`, `WasdStateTracker` (WASD/ZQSD), XInput gamepad support, `PersistentAdbShellDispatcher`, `MultiTargetDispatcher`, and `KeymapperEngine`.
- `crates/androplay-store` — open-source app repository indexing (`fdroid`, `github`, `json`), SHA-256 verification, XAPK bundle extraction, and ADB installation.
- `crates/androplay-app` — shared UI/CLI-agnostic application services (`adb_target`, `doctor`, `instances`, `keymapper`, `store`, `update`).
- `crates/androplay-ui` — native GPU-accelerated `eframe`/`egui` Windows desktop app (`androplay.exe`) + `androplay_ui` library with 4 top-level tabs (**Instances**, **Controls**, **Apps**, **Settings**) and unified **Instance Settings**.
- `crates/androplay-cli` — scriptable `clap` CLI (`androplay-cli.exe`) + `androplay_cli` library.

## Build & Verification Commands
```powershell
# Run all unit tests (must pass with 0 warnings)
cargo test --workspace

# Build optimized release binaries
cargo build --release --workspace

# Run host readiness checks & hardware probe
.\target\release\androplay-cli.exe doctor
.\target\release\androplay-cli.exe probe
```

## Engineering Guidelines
1. **Zero Bloat & Native Performance**: Do not introduce Electron, WebView, or heavy runtime dependencies. Keep `androplay.exe` pure Rust (`eframe`/`egui`).
2. **Contrast & UI Polish**: Maintain WCAG >=4.5:1 contrast across Light and Dark modes using `theme_apply::palette`, `theme_apply::semantic`, and `theme_apply::contrasting_text`. Use `ui_kit` helpers (`card_frame`, `primary_button`, `segmented_pill`, `status_badge`, `section_header`) and explicit scrollbars (`ScrollStyle { floating: false, ... }`).
3. **Windows-Specific Code**: Gate or design Win32 FFI calls (`windows-sys`) cleanly inside `androplay-platform`; never panic if optional runtimes (`emulator.exe`, `qemu-system-x86_64.exe`, `adb.exe`, `crosvm.exe`) are absent—return typed `Result` errors in library crates (`core`, `platform`, `adb`, `vmm`, `store`, `bootstrap`, `updater`, `input`) and `anyhow::Result` at `app`/`ui`/`cli` boundaries. Do not store plaintext/DPAPI-wrapped Google account passwords or bundle third-party proprietary binaries.
4. **Tests Required**: Every new public module/function in `core`, `vmm`, `input`, `store`, `ui`, or `cli` must include unit tests and compile with 0 warnings.
5. **Documentation Integrity**: Keep `README.md`, `CHANGELOG.md`, and `docs/*.md` in sync when adding CLI flags, config fields, or backends.
