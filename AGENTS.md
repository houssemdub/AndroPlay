# AGENTS.md — AndroPlay

Instructions for AI coding agents working in `F:\Projects\AndroPlay`.

## Workspace Overview
- `crates/androplay-core` — Configs (`AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`), `FleetSpec` (`fleet.toml`), `ThemeConfig` & `AppearanceMode`, Windows hardware & DXGI GPU probe (`probe_host_hardware`), Admission Control (`estimate_admission`), Windows Job Objects (`JobObjectGuard`), and CPU affinity/priority/efficiency tuning.
- `crates/androplay-vmm` — Runtime discovery (`discover_runtimes`), pluggable `LaunchPlan` builders (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom`), `InstanceManager`, `AdbClient` (with `capture_screenshot_png` & `query_gfxinfo`), `doctor` (`run_doctor`), `snapshots`, `gpu_tuning`, `window_embed`, and `bootstrap` (including `create_linked_clone_qcow2`).
- `crates/androplay-input` — Normalized keymap profiles (`NormPos`, `KeyBindNode`, `MacroSequence`), `ProfileLibrary`, `WasdStateTracker` (WASD/ZQSD), XInput gamepad support, `PersistentAdbShellDispatcher`, `MultiTargetDispatcher`, and `KeymapperEngine`.
- `crates/androplay-store` — Open-source app repository indexing (`fdroid`, `github`, `json`), SHA-256 verification, XAPK bundle extraction, and ADB installation.
- `crates/androplay-ui` — Native GPU-accelerated `eframe`/`egui` Windows desktop app (`androplay.exe`) with 4 top-level tabs (**Instances**, **Controls**, **Apps**, **Settings**) and unified **Instance Settings**.
- `crates/androplay-cli` — Scriptable `clap` CLI (`androplay-cli.exe`).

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
3. **Windows-Specific Code**: Gate or design Win32 FFI calls (`windows-sys`) cleanly; never panic if optional runtimes (`emulator.exe`, `qemu-system-x86_64.exe`, `adb.exe`, `crosvm.exe`) are absent—return actionable `anyhow::Result` errors. Do not store plaintext/DPAPI-wrapped Google account passwords or bundle third-party proprietary binaries.
4. **Tests Required**: Every new public module/function in `core`, `vmm`, `input`, `store`, `ui`, or `cli` must include unit tests and compile with 0 warnings.
5. **Documentation Integrity**: Keep `README.md`, `CHANGELOG.md`, and `docs/*.md` in sync when adding CLI flags, config fields, or backends.
