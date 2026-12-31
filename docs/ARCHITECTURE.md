# Architecture

AndroPlay is a modular Rust workspace (see `cargo metadata` / `cargo tree --workspace` for the authoritative graph):

```text
androplay-ui (androplay.exe)      androplay-cli (androplay-cli.exe)
        \                                  /
         +---------- androplay-app --------+
                           |
     +----------+----------+----------+-----------+
     |          |          |          |           |
bootstrap      vmm       input      store      updater
     |          |          |          |
     +----+-----+          +----+-----+
          |                     |
          |               androplay-adb
          |                     |
          +----------+----------+
                     |
              androplay-platform  (all Win32 FFI, process/URL helpers)
                     |
               androplay-core     (pure config/domain types)
```

## Crate Responsibilities

1. **`androplay-core`** — pure, serializable domain types: `AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`, `FleetSpec` (`fleet.toml`), `ThemeConfig`, `AppearanceMode`. No Win32, HTTP, or UI dependencies.

1a. **`androplay-platform`** — every `unsafe` Win32 call: DXGI/WHPX host probe (`probe_host_hardware`, `estimate_admission`), Job Objects (`JobObjectGuard`), CPU affinity/priority/efficiency, TAP enumeration, `window_embed`, `gpu_tuning`, registry dark-mode detection, `SendInput`/`GetAsyncKeyState`/XInput (`input`), `no_window_command()` and `open_url()` (`ShellExecuteW`, `http(s)` only).

1b. **`androplay-adb`** — `AdbClient` (`devices`, `install_apk`, `capture_screenshot_png`, `apply_graphics_tweaks`, `query_gfxinfo`, …) and AVD `snapshots`.

1c. **`androplay-updater`** — GitHub release check, SHA-256 verification, MSI launch.

1d. **`androplay-bootstrap`** — `winget` QEMU installation, AVD creation/cloning, and QCOW2 linked clones.

1e. **`androplay-app`** — UI/CLI-agnostic application services (`adb_target`, `doctor`, `instances`, `keymapper`, `store`, `update`).
2. **`androplay-vmm`**
   - Discovers installed virtualization/ADB runtimes across `PATH`, `%LOCALAPPDATA%\AndroPlay`, `%LOCALAPPDATA%\AndroPlay\sdk`, `%LOCALAPPDATA%\Android\Sdk`, and `C:\Program Files\qemu`.
   - Translates `InstanceConfig` + `AdvancedGraphicsConfig` into a backend-specific `LaunchPlan` (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, or `CrosvmCustom` — including `-wifi-tap`, `-vsync-rate`, `-no-snapshot-load`, `ANGLE_DEFAULT_PLATFORM`, and QEMU `cache=writeback,aio=threads`) and manages running child processes + descendant VM trees via `InstanceManager` (with post-launch tuning & post-boot network optimization).
   - Provides `doctor` (`run_doctor`); ADB, bootstrap, window management, and GPU tuning live in `androplay-adb`, `androplay-bootstrap`, and `androplay-platform`.

3. **`androplay-input`**
   - Stores game profiles (`GameInputProfile`) in `ProfileLibrary` using normalized `0.0..=1.0` coordinates (`NormPos`) plus Xbox/XInput gamepad bindings and macros.
   - Runs `KeymapperEngine` on a fixed-rate loop (30–120 Hz) using `GetAsyncKeyState`, `WasdStateTracker` (WASD/ZQSD), XInput polling across all 4 slots, non-blocking `ActiveMacro` deadline scheduling, a non-blocking coalescing `PersistentAdbShellDispatcher` worker (`input motionevent` + `pc_key_to_android_keycode`), and `MultiTargetDispatcher` (Sync-Input).

4. **`androplay-store`**
   - Indexes F-Droid (`v1`/`v2`), GitHub Releases, and custom JSON app catalogs, verifies SHA-256 digests, extracts `.xapk` bundles, and installs `.apk`/`.xapk` packages via ADB.

5. **`androplay-ui`**
   - Native GPU-accelerated `eframe`/`egui` Windows desktop application (`androplay.exe`) with centered startup, ArtCraft-inspired `0px` square design system (`Figtree` / `GeistMono`), always-centered spawned instance windows (with optional **Full Height**), and 4 focused tabs (**Instances**, **Controls**, **Apps**, **Settings**) plus unified **Instance Settings**.

6. **`androplay-cli`**
   - Scriptable `clap` CLI (`androplay-cli.exe`) for diagnostics (`doctor`), probing, `--json` listing, instance/fleet lifecycle (`up`/`down`/`ps`/`stop`), snapshots, APK installs, store search/install, and keymap export.
