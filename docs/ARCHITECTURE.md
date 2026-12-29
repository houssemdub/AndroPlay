# Architecture

AndroPlay is structured as a modular 6-crate Rust workspace:

```text
androplay-ui (androplay.exe)      androplay-cli (androplay-cli.exe)
         \                                   /
          +----------------+----------------+
                           |
     +------------+--------+--------+------------+
     |            |                 |            |
androplay-vmm  androplay-input  androplay-store  androplay-core
     |                                           |
     +---------------------+---------------------+
                           |
           Windows APIs (WHPX / DXGI / Win32)
```

## Crate Responsibilities

1. **`androplay-core`**
   - Owns serializable configuration (`AppConfig`, `InstanceConfig`, `AdvancedGraphicsConfig`), declarative `FleetSpec` (`fleet.toml`), `ThemeConfig`, and `AppearanceMode` (`System`, `Light`, `Dark` with Windows `AppsUseLightTheme` detection).
   - Probes host CPU, RAM, monitor refresh rate, WHPX support, and DXGI GPU adapters (`GpuAdapterInfo` via `dxgi.dll`) in `probe_host_hardware()`, and computes RAM slot capacity via `estimate_admission()`.
   - Enforces Windows **Job Objects** (`JobObjectGuard`), CPU affinity (`SetProcessAffinityMask`, hybrid P-core detection via `performance_cores_affinity_mask`), priority (`SetPriorityClass`), descendant PID discovery (`find_descendant_pids`), Windows TAP/Bridge adapter enumeration (`enumerate_tap_adapters`), and background efficiency throttling (`set_background_efficiency`).

2. **`androplay-vmm`**
   - Discovers installed virtualization/ADB runtimes across `PATH`, `%LOCALAPPDATA%\AndroPlay`, `%LOCALAPPDATA%\AndroPlay\sdk`, `%LOCALAPPDATA%\Android\Sdk`, and `C:\Program Files\qemu`.
   - Translates `InstanceConfig` + `AdvancedGraphicsConfig` into a backend-specific `LaunchPlan` (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, or `CrosvmCustom` — including `-wifi-tap`, `-vsync-rate`, `-no-snapshot-load`, `ANGLE_DEFAULT_PLATFORM`, and QEMU `cache=writeback,aio=threads`) and manages running child processes + descendant VM trees via `InstanceManager` (with post-launch tuning & post-boot network optimization).
   - Provides `AdbClient` (`devices`, `install_apk`, `capture_screenshot_png`, `apply_graphics_tweaks`, `query_gfxinfo`, `set_user_rotation`, `reset_resolution_and_density`), `snapshots` CRUD, `window_embed` (resize, aspect lock, snap regions, monitor enumeration, always-on-top, fullscreen, borderless toggle, grid tiling), `gpu_tuning` (`HKCU\...\UserGpuPreferences`), `doctor` (`run_doctor`), and `bootstrap` (AVD creation & `create_linked_clone_qcow2`).

3. **`androplay-input`**
   - Stores game profiles (`GameInputProfile`) in `ProfileLibrary` using normalized `0.0..=1.0` coordinates (`NormPos`) plus Xbox/XInput gamepad bindings and macros.
   - Runs `KeymapperEngine` on a fixed-rate loop (30–120 Hz) using `GetAsyncKeyState`, `WasdStateTracker` (WASD/ZQSD), XInput polling across all 4 slots, non-blocking `ActiveMacro` deadline scheduling, a non-blocking coalescing `PersistentAdbShellDispatcher` worker (`input motionevent` + `pc_key_to_android_keycode`), and `MultiTargetDispatcher` (Sync-Input).

4. **`androplay-store`**
   - Indexes F-Droid (`v1`/`v2`), GitHub Releases, and custom JSON app catalogs, verifies SHA-256 digests, extracts `.xapk` bundles, and installs `.apk`/`.xapk` packages via ADB.

5. **`androplay-ui`**
   - Native GPU-accelerated `eframe`/`egui` Windows desktop application (`androplay.exe`) with centered startup, neutral graphite design system, and 4 focused tabs (**Instances**, **Controls**, **Apps**, **Settings**) plus unified **Instance Settings**.

6. **`androplay-cli`**
   - Scriptable `clap` CLI (`androplay-cli.exe`) for diagnostics (`doctor`), probing, `--json` listing, instance/fleet lifecycle (`up`/`down`/`ps`/`stop`), snapshots, APK installs, store search/install, and keymap export.
