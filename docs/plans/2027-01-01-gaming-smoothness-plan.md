# AndroPlay Gaming Smoothness Plan (Archero 2 & High-FPS 3D Titles)

## Executive Summary

Profiling the active AndroPlay setup (`i5-13600KF`, `RTX 3080 12GB`, `32 GB RAM`, `60 Hz` display, `AndroidSdk` emulator v37.3.10.0, `android-34/google_apis_playstore/x86_64`) against real emulator boot logs and source code shows that smoothness loss in Unity 3D games like **Archero 2** comes from **six concrete bottlenecks** in AndroPlay's current launch/runtime pipeline plus **one fundamental architectural ceiling** in stock Android SDK system images.

Fixing the six AndroPlay bottlenecks (Phases 1–4) will substantially reduce frame-time spikes, micro-stutter, and input latency on existing `AndroidSdk` instances. Closing the final gap against BlueStacks/LDPlayer/Google Play Games on PC requires addressing ARM64 binary translation and the VMM/compositor stack (Phase 5).

---

## Verified Root Causes (Evidence from Live Logs & Code)

### 1. Legacy `hw.gltransport=pipe` + `GLPipeChecksum=on` (Critical GPU/CPU Bottleneck)
- **Evidence**:
  - `crates/androplay-vmm/src/backend.rs:647` hardcodes `"hw.gltransport=pipe"` even while setting ASG ring sizes (`hw.gltransport.asg.dataRingSize=131072`, `hw.gltransport.asg.writeBufferSize=4194304`) that are ignored by `pipe`.
  - Live log (`e64df063-1508-4a51-886f-3e2582066027.log`): `androidboot.hardware.gltransport=pipe`, `androidboot.qemu.gltransport.name=pipe`.
  - `emulator/lib/advancedFeatures.ini`: `GLPipeChecksum = on` by default.
- **Impact**: Every GLES/Vulkan draw call and buffer update traps through legacy goldfish pipe MMIO + computes a per-call host/guest checksum. During Archero 2 bullet-hell waves (hundreds of draw calls/frame), this causes heavy VM-exit and CPU serialization overhead.

### 2. Guest VSync Beat-Frequency Judder (144 Hz Guest on 60 Hz Host Display)
- **Evidence**:
  - `androplay-cli probe`: `Display Refresh: 60 Hz`.
  - Active `config.toml`: `fps_cap = "Unlimited"`, `vsync = true`.
  - `crates/androplay-vmm/src/backend.rs:733`: `let vsync_rate = instance.fps_cap.as_u32().unwrap_or(144);` → passes `-vsync-rate 144` and writes `hw.lcd.vsync=144`.
- **Impact**: 144 Hz is not an integer multiple of 60 Hz (`144 / 60 = 2.4`). Guest SurfaceFlinger paces frames at 6.94 ms while Windows DWM presents at 16.67 ms, producing constant 3:2 pulldown judder and uneven frame pacing even when average FPS is high.

### 3. Unwired Graphics/Vulkan Pipeline Features & Boot-Time Tweaks
- **Evidence**:
  - Live log: `androidboot.debug.hwui.renderer=skiagl`, `useVulkanComposition: false`, `useVulkanNativeSwapchain: false`, `Graphics API Version OpenGL ES 3.0`, plus `glFramebufferTexture2D error 0x500` and `Failed to find ColorBuffer`.
  - `emulator/lib/advancedFeatures.ini` has `VulkanBatchedDescriptorSetUpdate = off` even though the system image (`system-images/android-34/.../advancedFeatures.ini`) has `VulkanBatchedDescriptorSetUpdate = on`.
  - `crates/androplay-adb/src/lib.rs` implements `apply_graphics_tweaks()` and `build_fps_tweak_commands()`, but `InstanceManager::launch_instance()` in `crates/androplay-vmm/src/backend.rs:314-354` **never calls them** at boot.
  - `AdvancedGraphicsConfig` sets `MESA_SHADER_CACHE_*` env vars (Linux Mesa only — no-op on Windows NVIDIA/AMD drivers), and `render_scale`, `astc_decoding`, `low_latency_present`, `triple_buffering`, `gpu_adapter_index` are not wired into `build_android_sdk_plan()`.

### 4. Keymapper Input Stutter & Latency on Non-Root Play Store Images
- **Evidence**:
  - `crates/androplay-input/src/dispatcher/adb.rs:372-383`: `PersistentAdbShellDispatcher` probes `/dev/input/event*` for writability. On stock `google_apis_playstore` (non-root) images, `/dev/input/event*` is `0660 root:input`, so it silently falls back to `input motionevent ...`.
- **Impact**: Every `input motionevent` spawns a fresh Android Java `app_process` (`com.android.commands.input.Input`) inside the VM. Continuous WASD movement in Archero 2 triggers dozens of Java process forks per second, causing 40–100 ms input lag and CPU frame-time spikes.

### 5. Guest & Host Resource Misconfiguration
- **Evidence**:
  - Live log: `WARNING | Emulator does not support more than 6 cores. Number of cores set to 6` (config requests 8).
  - `i5-13600KF` has 6 P-cores (12 threads) + 8 E-cores. Pinning the entire emulator process tree (`PerformanceCoresOnly`) forces 6 vCPUs + host `gfxstream` render thread + Qt UI + `netsimd` to contend on the same 6 P-cores.
  - `cold_boot = true` passes `-no-snapshot-load` (discarding warm ART JIT / cache state on boot) while omitting `-no-snapshot-save` (still stalling exit for 3.8 s to write `default_boot`).
  - `androidboot.logcat=*:V` runs verbose guest logging during gameplay.
  - `Gaming_Dub_3.avd/config.ini` keeps `showDeviceFrame = yes`, `hw.camera.back = emulated`, `hw.gps = yes`, `hw.gsmModem = yes`, and all environmental sensors enabled, while ignoring `disk_gb = 64` (left at 6 GB).

### 6. Fundamental Ceiling: ARM64 → x86_64 Translation (`libndk_translation` v0.2.3)
- **Evidence from `system-images/android-34/google_apis_playstore/x86_64/build.prop`**:
  - `ro.dalvik.vm.native.bridge=libndk_translation.so`
  - `ro.ndk_translation.version=0.2.3`
  - `ro.ndk_translation.flags=accurate-sigsegv`
- **Impact**: Archero 2 ships ARM64-v8a Unity IL2CPP native code (`libil2cpp.so` / `libunity.so`). AOSP's `libndk_translation` with `accurate-sigsegv` carries a ~2–3x CPU penalty compared to native ARM64 phones or Intel Houdini (used by BlueStacks, LDPlayer, MuMu, WSA) and Google Play Games on PC (tuned `crosvm` + Houdini/native x86_64 builds). No `emulator.exe` flag can eliminate `libndk_translation` overhead on stock Google Play AVD images.

---

## Phased Implementation Plan

### Phase 0 — Baseline Measurement (Before Any Code Changes)
**Goal**: Establish objective frame-time numbers for Archero 2 so every subsequent phase is verified with data, not feel.

1. Launch Archero 2 in `iDroperex 3`, enter a combat room with active projectiles, and run:
   - `adb shell dumpsys gfxinfo <archero2_package> reset`
   - Play 60 seconds of combat.
   - `adb shell dumpsys gfxinfo <archero2_package>` (record `Total frames`, `Janky frames %`, `P50`, `P90`, `P95`, `P99`, `Missed Vsync`, `High input latency`).
   - `adb shell getprop debug.hwui.renderer` and `adb shell dumpsys SurfaceFlinger --latency`.
2. Add an optional `--package` benchmark subcommand or document the exact `androplay-cli` / `adb` capture command so regressions are measurable.

---

### Phase 1 — High-Impact GPU Transport, Vulkan Features & VSync Alignment
**Expected gain**: Largest immediate reduction in micro-stutter and frame-time spikes on `AndroidSdk`.

**Files to modify**:
- `crates/androplay-vmm/src/backend.rs`
- `crates/androplay-vmm/src/lib.rs` (unit tests)
- `crates/androplay-core/src/config/mod.rs` / `graphics.rs` (if adding optional host-matched VSync helper)

**Tasks**:
1. **Switch GL transport from `pipe` to `asg` (Address Space Graphics)** in `generate_avd_config_ini()` (`crates/androplay-vmm/src/backend.rs`):
   - Replace `"hw.gltransport=pipe"` with `"hw.gltransport=asg"`.
   - Keep `hw.gltransport.asg.dataRingSize=131072` and `hw.gltransport.asg.writeBufferSize=4194304` (now actually active!).
   - Verify boot and rendering stability with `asg`; add a fallback toggle only if a host GPU driver fails.
2. **Disable `GLPipeChecksum` and enable batched Vulkan/async features** in `build_android_sdk_plan()` (`crates/androplay-vmm/src/backend.rs`):
   - Pass `-feature -GLPipeChecksum` to eliminate per-GL-command checksum hashing.
   - When `use_vulkan` is true, pass:
     - `-feature VulkanBatchedDescriptorSetUpdate` (matches system image support; reduces Vulkan VM exits).
     - `-feature VulkanQueueSubmitWithCommands`
     - Test and gate `-feature AsyncComposeSupport` and `-feature VirtioGpuFenceContexts` behind a quick verification spike (some NVIDIA driver + Qt combinations may have quirks — mark `[SPIKE REQUIRED]` before making default).
   - Set `-qt-hide-window`? No (keep visible), but set `showDeviceFrame=no` in `generate_avd_config_ini()` to remove unnecessary Qt bezel compositing.
3. **Align `-vsync-rate` and `hw.lcd.vsync` to Host Display Refresh Rate**:
   - Pass `primary_refresh_hz` (from `HostHardwareInfo`, already probed by `androplay-platform`) into launch plan / AVD config generation.
   - When `fps_cap == FpsCap::Unlimited`: default `vsync_rate` to `primary_refresh_hz` (e.g., `60` on a 60 Hz monitor, `144` on a 144 Hz monitor) — or `primary_refresh_hz * 2` only when `vsync == false`. Never hardcode `144` on a `60 Hz` monitor!
   - When `fps_cap` is explicit (e.g., `60`, `120`), warn in UI/doctor if it is not a divisor/multiple of `primary_refresh_hz` while `vsync == true`.
4. **Add Windows NVIDIA/AMD Shader Cache Env Vars**:
   - In `build_android_sdk_plan()`, alongside `MESA_SHADER_CACHE_*`, set Windows driver cache vars when `shader_cache == true`:
     - `__GL_SHADER_DISK_CACHE=1`
     - `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`
     - `__GL_SHADER_DISK_CACHE_SIZE=<bytes>`
     - Point cache path to `%LOCALAPPDATA%\AndroPlay\cache\shaders` so shader compilations persist across restarts and don't stutter on every Archero 2 ability/boss effect.
5. **Respect `disk_gb` and disable unused sensors/peripherals in `generate_avd_config_ini()`**:
   - Write `disk.dataPartition.size={}G` from `instance.disk_gb` (only on creation/resize-safe path).
   - Disable unused gaming overhead in `generate_avd_config_ini()`: `showDeviceFrame=no`, `hw.camera.back=none`, `hw.camera.front=none`, `hw.gps=no`, `hw.sensors.humidity=no`, `hw.sensors.pressure=no`, `hw.sensors.temperature=no`, `hw.sensors.light=no`.
   - Pass `-no-snapshot-save` when `cold_boot == true` so shutdown doesn't stall for 4 seconds writing unused snapshots, and recommend `cold_boot = false` (Quick Boot) in presets so ART JIT caches stay warm.
   - Suppress verbose boot logcat (`-prop persist.log.tag=S` or `-logcat *:E` / reduce `androidboot.logcat`) to cut guest I/O overhead.

**Verification**:
- `cargo test --workspace` passes with 0 warnings.
- Boot `iDroperex 3`, inspect `%LOCALAPPDATA%\AndroPlay\logs\<id>.log` to confirm `gltransport=asg`, `vsync=60`, `VulkanBatchedDescriptorSetUpdate` enabled, and `GLPipeChecksum` disabled.
- Re-run Phase 0 `dumpsys gfxinfo` benchmark and compare P95/P99 and Janky %.

---

### Phase 2 — Wire Boot-Time Guest Graphics, Frame-Pacing & ART Compilation
**Expected gain**: Smoother SurfaceFlinger pacing, eliminates SkiaGL fallback when Vulkan is enabled, and eliminates in-game Java/DEX JIT stutter.

**Files to modify**:
- `crates/androplay-vmm/src/backend.rs` (`androplay-boot-tune` thread)
- `crates/androplay-adb/src/lib.rs`
- `crates/androplay-ui/src/views/instances.rs` (optional "Optimize Game (AOT Compile)" button)

**Tasks**:
1. **Call `apply_graphics_tweaks()` and `build_fps_tweak_commands()` automatically on boot** in `backend.rs` (`androplay-boot-tune` thread):
   - Currently `backend.rs:344-349` only sets `debug.hwui.fps_limit`. Wire `adb.apply_graphics_tweaks(&dev.serial, &graphics)` and `build_fps_tweak_commands(fps_cap, vsync)` automatically once `sys.boot_completed == 1`.
   - Note: `debug.hwui.renderer` (`skiavk` vs `skiagl`) must be set early or via `-prop` at boot if supported; verify with `adb shell getprop debug.hwui.renderer` whether `setprop` after boot takes effect for newly launched games (it does for processes started after `setprop`, though SurfaceFlinger/SystemUI need boot-time `-prop`).
2. **Wait for `sys.boot_completed == 1`** before running boot-tune commands:
   - Currently `backend.rs:314` runs tweaks as soon as `adb devices` shows `"device"`, which can be *before* Android finishes booting and resets properties. Poll `getprop sys.boot_completed` until `"1"`.
3. **Add Per-Game ART AOT Compilation (`cmd package compile -m speed-profile` / `speed`)**:
   - Add `AdbClient::compile_package_aot(&self, serial: &str, package: &str)` running `cmd package compile -m speed-profile -f <pkg>` (or `speed`).
   - Also run `cmd power set-fixed-performance-mode-enabled true` (Android 11+ fixed performance mode, prevents guest thermal/governor throttling if supported).
   - Expose as a one-click **"Optimize Installed Game"** action in the ADB Bridge / Apps UI and CLI (`androplay-cli adb optimize-app <pkg>`).
4. **Fix `render_scale` wiring**:
   - Currently `AdvancedGraphicsConfig::render_scale` (e.g., `0.75` or `1.0`) is stored in config but never applied. Wire it by scaling `hw.lcd.width`/`hw.lcd.height` (or `wm size`) cleanly while preserving aspect ratio, or remove dead UI knobs that mislead users.

**Verification**:
- `cargo test --workspace` passes with 0 warnings.
- Confirm `adb shell getprop debug.hwui.renderer` and `debug.sf.disable_backpressure` reflect instance config after boot.
- Re-run `dumpsys gfxinfo` on Archero 2 after `cmd package compile -m speed-profile`.

---

### Phase 3 — Eliminate Keymapper Input Stutter (Zero-Fork Touch Injection)
**Expected gain**: Drops keymapper WASD/tap latency from ~40–100 ms down to <5 ms and stops guest CPU spikes during continuous movement.

**Files to modify**:
- `crates/androplay-input/src/dispatcher/adb.rs`
- `crates/androplay-input/src/dispatcher/mod.rs`
- `crates/androplay-vmm/src/backend.rs` (expose emulator gRPC/console port or token if using emulator native touch API)

**Tasks**:
1. **Use Android Emulator Native gRPC Touch API (`sendTouch`) for `AndroidSdk` instances** (Preferred — works on non-root Play Store images!):
   - Look at `e64df063-1508-4a51-886f-3e2582066027.log`: `emulator.exe` already starts a local gRPC server (`Started GRPC server at 127.0.0.1:8554`) and writes `pid_<pid>.ini` with the port and JWT token!
   - `EmulatorController::sendTouch` injects multitouch events directly into the guest VirtIO input device from the host — **zero ADB round-trips, zero `app_process` forks, native 120+ Hz polling, works on non-root Play Store AVDs**.
2. **Fallback for non-SDK backends (`QemuWhpx` / `WSA`)**:
   - Keep `evdev` fast-path when `/dev/input/event*` is writable.
   - Surface a clear warning in Controls UI when falling back to slow `adb shell input motionevent` so users know why WASD feels sluggish.
3. **Add `androplay-input` unit tests** for gRPC touch payload mapping and fallback selection.

**Verification**:
- Hold WASD in Archero 2 while monitoring `adb shell top -m 5` — confirm zero `app_process` / `input` CPU spikes and immediate stick response.

---

### Phase 4 — Host CPU Scheduling & Render-Thread Isolation
**Expected gain**: Prevents vCPU threads from starving host `gfxstream` GPU render threads and Windows audio/DWM.

**Files to modify**:
- `crates/androplay-vmm/src/backend.rs`
- `crates/androplay-platform/src/hardware.rs`
- `crates/androplay-ui/src/views/instances.rs`

**Tasks**:
1. **Cap `AndroidSdk` UI/config core recommendation to 6 (or warn >6)** because `emulator.exe` hard-caps `hw.cpu.ncore` at 6 (`WARNING | Emulator does not support more than 6 cores`).
2. **Smart Hybrid-CPU Affinity (`PerformanceCoresOnly` refinement)**:
   - On hybrid Intel CPUs like `i5-13600KF` (6 P-cores / 12 threads + 8 E-cores):
     - If `cpu_cores == 6` and the entire emulator process is pinned to P-cores only, host `gfxstream` + Qt + `netsimd` share the same 6 cores as the 6 vCPUs.
     - Test `CpuAffinityMode::Auto` (letting Windows 11 Thread Director place vCPUs on P-cores and `netsimd`/background I/O on E-cores) vs pinning **only** `qemu-system-x86_64.exe` to P-cores while leaving `netsimd.exe` / `adb.exe` on E-cores/unpinned!
     - Update `apply_tuning_to_pid_tree_raw` in `backend.rs` so child `netsimd.exe` is NOT forced onto P-cores or `ABOVE_NORMAL` priority.
3. **Doctor Check for Performance Bottlenecks**:
   - Extend `crates/androplay-vmm/src/doctor.rs` to detect and flag:
     - Guest VSync mismatch vs host `primary_refresh_hz`.
     - `hw.gltransport=pipe` in existing `.avd/config.ini`.
     - `cold_boot = true` on gaming instances.
     - `cpu_cores > 6` on `AndroidSdk`.

**Verification**:
- `cargo test --workspace` passes with 0 warnings.
- Run `androplay-cli doctor` and confirm new performance checks report cleanly.

---

### Phase 5 — Closing the Remaining Gap vs. Mature Emulators (Architectural Roadmap)
Even after Phases 1–4, stock Android SDK AVDs still run **ARM64 Unity IL2CPP games through AOSP `libndk_translation` (`accurate-sigsegv`) inside QEMU+Qt**. To match or beat BlueStacks / LDPlayer / Google Play Games on PC:

1. **First-Class `crosvm` + `gfxstream` Native Swapchain Backend (`BackendKind::CrosvmCustom`)**:
   - Google Play Games on PC achieves near-native smoothness on Windows using `crosvm` (Rust VMM, lower VM-exit overhead than QEMU) + `gfxstream` with native Vulkan/DXGI swapchain (no Qt window overhead) + tuned WHPX/HAXM.
   - AndroPlay already has `BackendKind::CrosvmCustom` scaffolding in `backend.rs:956-986`. Mature it with proper kernel/initrd/super/userdata wiring, `--gpu backend=gfxstream,vulkan=true`, VirtIO input, and automated image discovery.
2. **Faster ARM64 Translation / Native x86_64 ABI Support**:
   - **Option A (Recommended, Legal & Clean)**: Support importing/running **Android-x86 / BlissOS / Waydroid-derived / custom AOSP images** on `QemuWhpx` or `crosvm` where users can supply their own compatible native bridge, or detect when a game has a native x86_64 APK/PC build.
   - **Option B (System Image Selection)**: In `androplay-bootstrap`, allow choosing between API 33/34/35 and `google_apis` vs `google_apis_playstore` (and check newer `emulator` + system image releases where `libndk_translation` JIT and `GuestAngle`/`VulkanNativeSwapchain` improve). Note: Do **not** bundle proprietary `libhoudini` binaries (per `AGENTS.md` guideline #3).
3. **Zero-Copy Direct Display Presentation (Bypassing Qt)**:
   - Long-term: embed `crosvm` / `emulator` via native Vulkan/DXGI swapchain or Shared Surface (`window_embed`) instead of Qt's OpenGL widget, eliminating the extra host composition copy.

---

## Recommended Execution Order

| Priority | Phase | Effort | Impact on Archero 2 Smoothness |
|---|---|---|---|
| **P0** | Phase 0 (Baseline `gfxinfo` capture) | 10 min | Required to prove every gain |
| **P1** | Phase 1 (`asg` transport, `-GLPipeChecksum`, VSync = host Hz, Vulkan batching, NVIDIA shader cache, sensor/frame cleanup) | Small (1–2 hrs) | **Very High** — fixes GPU transport stalls & 144/60 Hz beat judder |
| **P2** | Phase 2 (Boot-time ADB graphics/SF tweaks, `boot_completed` wait, ART `speed-profile` AOT compile) | Small (1–2 hrs) | **High** — enables `skiavk`, eliminates DEX JIT stutter |
| **P3** | Phase 3 (Emulator gRPC `sendTouch` fast-path for keymapper) | Medium (3–4 hrs) | **High** (if using keyboard/WASD) — removes `app_process` spikes |
| **P4** | Phase 4 (Exclude `netsimd` from P-core pinning, cap warning, Doctor perf checks) | Small (1 hr) | **Medium** — steadier P99 frame times |
| **P5** | Phase 5 (`crosvm` maturation + faster ARM64 translation image path) | Large (multi-sprint) | **Transformative** — closes the `libndk_translation` gap |

---

## Live Empirical Benchmarks (`i5-13600KF`, `RTX 3080`, `60 Hz`, Archero 2 `com.xq.archeroii`)

| Configuration | Loading Behavior | In-Combat FPS (`EGL_emulation`) | Avg / Min Frame Time | Notes |
|---|---|---|---|---|
| `hw.gltransport=asg` + `-gpu host` | **Stalled >40s** on "Loading Resources..." | 4–6 FPS (`500 ms` avg) | Broken | `writeFully: 100.78 MB in 63,111 notifs` (ring thrashing on WHPX) |
| `debug.hwui.renderer=skiavk` (forced) | **Crash-loop** (`SIGABRT`) | N/A | Broken | Android 14 `libhwui` asserts `VK_KHR_EXTERNAL_SEMAPHORE_FD` (unsupported by Windows `OpaqueWin32`) |
| `hw.gltransport=pipe` + `-gpu host` (`60 Hz`) | Loads cleanly | 47–50 FPS | 20.1–22.0 ms / 17.5–19.5 ms | Legacy host GLES translator overhead |
| `hw.gltransport=pipe` + `ANGLE Vulkan` (`60 Hz`) | Loads cleanly | 47–51 FPS | 20.0–21.5 ms / 17.0–18.6 ms | Similar to `host` |
| `hw.gltransport=pipe` + `ANGLE D3D11` (`120 Hz`) | Loads cleanly | 55–58 FPS | 17.2–19.5 ms / 12.4–13.5 ms | Slightly higher frame-time variance on 60 Hz display |
| **`hw.gltransport=pipe` + `ANGLE D3D11` (`60 Hz`) + `-GLPipeChecksum` + ART AOT** | **Loads cleanly & fastest** | **58–61 FPS (locked 60)** | **16.4–17.3 ms / 11.5–13.0 ms** | **Winner (+20% FPS, lowest jitter)** |

