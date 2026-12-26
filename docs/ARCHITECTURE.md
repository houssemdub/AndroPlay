# Architecture

AndroPlay is structured as a modular 5-crate Rust workspace:

```text
androplay-ui (androplay.exe)      androplay-cli (androplay-cli.exe)
         \                                   /
          +----------------+----------------+
                           |
          +----------------+----------------+
          |                |                |
    androplay-vmm    androplay-input   androplay-core
          |                                 |
          +----------------+----------------+
                           |
              Windows APIs (WHPX / Win32)
```

## Crate Responsibilities

1. **`androplay-core`**
   - Owns serializable configuration (`AppConfig`, `InstanceConfig`), themes (`ThemeConfig`), and Windows host hardware probing (`probe_host_hardware`).
   - Applies process-level CPU affinity (`SetProcessAffinityMask`) and priority (`SetPriorityClass`) via `apply_process_tuning`.

2. **`androplay-vmm`**
   - Discovers installed virtualization/ADB runtimes across `PATH`, `%LOCALAPPDATA%\AndroPlay\sdk`, `%LOCALAPPDATA%\Android\Sdk`, `C:\Program Files\qemu`, and Google Play Games directories.
   - Translates an `InstanceConfig` into a backend-specific `LaunchPlan` (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, or `CrosvmCustom`) and manages running child processes via `InstanceManager`.
   - Provides `AdbClient` for device queries, APK sideloading, `wm size`/`wm density` overrides, and package launching.

3. **`androplay-input`**
   - Stores game profiles (`GameInputProfile`) using normalized `0.0..=1.0` coordinates (`NormPos`) so bindings scale cleanly across resolutions.
   - Runs `KeymapperEngine` on a background ~60 Hz polling thread using `GetAsyncKeyState` for edge-triggered taps/swipes/macros and `WasdStateTracker` for 8-way joystick movement.

4. **`androplay-ui`**
   - Native GPU-accelerated `eframe`/`egui` application (`androplay.exe`) with live `sysinfo` telemetry, Bento instance/tuning cards, interactive keymap canvas, and live theme studio.

5. **`androplay-cli`**
   - Headless `clap` CLI (`androplay-cli.exe`) for scripting, probing, instance management, and APK/keymap operations.
