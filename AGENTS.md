# AGENTS.md — AndroPlay

Instructions for AI coding agents working in `F:\Projects\AndroPlay`.

## Workspace Overview
- `crates/androplay-core` — Configs (`AppConfig`, `InstanceConfig`), `ThemeConfig`, Windows hardware probe (`probe_host_hardware`), process affinity/priority tuning (`apply_process_tuning`).
- `crates/androplay-vmm` — Runtime discovery (`discover_runtimes`), pluggable `LaunchPlan` builders (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom`), `InstanceManager`, `AdbClient`, and `bootstrap`.
- `crates/androplay-input` — Normalized keymap profiles (`NormPos`, `KeyBindNode`, `MacroSequence`), `WasdStateTracker`, `AdbInputDispatcher`, and `KeymapperEngine`.
- `crates/androplay-ui` — Native GPU-accelerated `eframe`/`egui` Windows desktop app (`androplay.exe`).
- `crates/androplay-cli` — Scriptable `clap` CLI (`androplay-cli.exe`).

## Build & Verification Commands
```powershell
# Run all unit tests (must pass with 0 warnings)
cargo test --workspace

# Build optimized release binaries
cargo build --release --workspace

# Probe host hardware & runtimes
.\target\release\androplay-cli.exe probe
```

## Engineering Guidelines
1. **Zero Bloat & Native Performance**: Do not introduce Electron, WebView, or heavy runtime dependencies. Keep `androplay.exe` pure Rust (`eframe`/`egui`).
2. **Contrast & UI Polish**: Whenever rendering text on `theme.accent`, always use `theme_apply::contrasting_text(accent)`. Use `ui_kit` helpers (`card_frame`, `accent_button`, `pill_badge`, `section_header`) for consistent Bento cards.
3. **Windows-Specific Code**: Gate or design Win32 FFI calls (`windows-sys`) cleanly; never panic if optional runtimes (`emulator.exe`, `qemu-system-x86_64.exe`, `adb.exe`, `crosvm.exe`) are absent—return actionable `anyhow::Result` errors.
4. **Tests Required**: Every new public module/function in `core`, `vmm`, `input`, `ui`, or `cli` must include unit tests and compile with 0 warnings.
5. **Documentation Integrity**: Keep `README.md`, `CHANGELOG.md`, and `docs/*.md` in sync when adding CLI flags, config fields, or backends.
