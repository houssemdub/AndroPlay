# Changelog

All notable changes to **AndroPlay** are documented in this file.

## [0.2.0] - 2027-01-01

### Added (`2027-01-01`)
- **Host-to-Guest Clipboard Paste for QEMU / BlissOS (`androplay-platform`, `androplay-adb`, `androplay-vmm`, `androplay-ui`)**:
  - Added Win32 `read_clipboard_text()` (`CF_UNICODETEXT`) and `clipboard_sequence_number()` (`GetClipboardSequenceNumber`) in `androplay-platform` and multi-line `AdbClient::paste_text()` in `androplay-adb`.
  - Added an automatic `androplay-clipboard-paste` hotkey watcher for `QemuWhpx` instances: **`Ctrl+V`** inside QEMU pastes newly copied Windows host text (tracking clipboard sequence numbers so guest-copied text never double-pastes), and **`Ctrl+Alt+V`** force-pastes the current Windows clipboard (avoiding `Ctrl+Shift` keyboard-layout switch conflicts).
  - Added a 1-click **Paste clipboard** button next to **Capture screen** in the **Instances** Overview inspector.
- **BlissOS 16 Desktop Resolution & Non-Blocking Async Centering (`androplay-bootstrap`, `androplay-platform`, `androplay-vmm`, `androplay-ui`)**:
  - Updated `provision_blissos_instance` and `preset_bliss_qemu` defaults to **`1600×900 @ 240 DPI` Landscape** (fits cleanly inside standard 1080p work areas with window chrome and zero vertical clamping or stretching).
  - Added `SDL_VIDEO_CENTERED=1` to `QemuWhpx` launch plans and non-blocking `set_window_rect_async()` (`SWP_ASYNCWINDOWPOS`) in `androplay-platform`, enabling `telemetry.rs` to re-center `QemuWhpx` windows after SeaBIOS → VirGL resolution switches without deadlocking SDL/OpenGL.
  - Fixed `apply_center_on_spawn_to_hwnd` to preserve aspect ratio (`lock_aspect = true`) when clamping oversized windows.
- **New-User Onboarding Hub & Guided "Add Instance" Modal (`androplay-ui`)**:
  - Replaced the sparse empty state with a full-width Quick-Start Hub displaying live host readiness (WHPX, GPU, RAM, display Hz, detected runtimes + 1-click QEMU install) and 3 visual 1-click cards (**BlissOS 16 Auto-Setup**, **Android 14 Portrait**, **Android 14 Landscape**).
  - Replaced the cramped `New instance +` dropdown with a prominent **`+ Add Instance`** modal wizard supporting template selection, custom naming, quality tiers (`Ultra 60 FPS`, `Balanced`, `Lite`), sparse disk sizing, and custom VM backends (`QEMU WHPX`, `crosvm`, `WSA ADB`, `Android SDK`).
  - Added ready-to-boot `preset_android_sdk_portrait` and `preset_android_sdk_landscape` presets pre-tuned to `ANGLE D3D11`, `60 FPS`, `4x MSAA`, and `16x AF` so 1-click Android SDK instances boot without missing-disk errors.
- **Autonomous BlissOS 1-Click Provisioner (`androplay-bootstrap`, `androplay-ui`, `androplay-cli`)**:
  - Added `provision_blissos_instance`, `fetch_latest_blissos_release`, `download_blissos_iso` (with live streaming progress + SHA-256 verification), and `create_blank_qcow2`.
  - Wired **New instance + -> Auto-Setup BlissOS (Download & Create)** in the desktop UI and `androplay-cli setup-blissos [--name ...] [--disk-gb 64] [--iso-url ...]` to autonomously install QEMU (if absent), download/verify the official BlissOS 16 GApps ISO, create a 64 GB sparse QCOW2 disk, and register a ready-to-boot `QemuWhpx` instance.
- **`androplay-cli bench <package> [--seconds N] [--serial S] [--json]`**: samples in-game frame pacing (jank %, p50/p90/p95/p99) via `dumpsys gfxinfo` and prints a verdict.
- **`androplay-cli optimize-app <package> [--serial S]`** & **Optimize game (AOT)** UI button (`androplay-adb`, `androplay-ui`, `androplay-cli`): runs `cmd package compile -m speed-profile -f <pkg>` to eliminate in-game DEX/JIT stutter.
- **Zero-Fork Emulator Console Touch Fast-Path (`androplay-input`)**: `PersistentAdbShellDispatcher` now auto-connects to `127.0.0.1:<port>` for `emulator-<port>` serials (via `.emulator_console_auth_token`) and streams `event send EV_ABS:...` directly into QEMU VirtIO multitouch on non-root Play Store AVDs, falling back to `evdev` and `adb shell input`.
- **Phase 5 `crosvm` & BlissOS/Android-x86 Support (`androplay-core`, `androplay-vmm`, `androplay-ui`)**:
  - Added `kernel_path`, `initrd_path`, and `boot_iso_path` to `InstanceConfig` with file pickers in **Instance Settings -> Device**.
  - Auto-discovers Google Play Games `crosvm.exe` (`C:\Program Files\Google\Play Games\current\emulator\crosvm.exe`) and generates full WHPX + `gfxstream` (`vulkan`/`angle`/`wsi=vk`/`--block`/`--virtio-snd`/`--no-balloon`/`--host-cpu-topology`) launch plans.
  - Upgraded `QemuWhpx` with `-cdrom`/`-boot d` (BlissOS / Android-x86 live/installer ISO), direct `-kernel`/`-initrd`/`-append`, `virtio-gpu-gl-pci,xres=...,yres=...`, `virtio-keyboard-pci`, and Windows NVIDIA shader disk cache env vars.
- **Doctor Smoothness Audit (`androplay-vmm`)**: added `avd_smoothness` check to `androplay-cli doctor` flagging `hw.gltransport=asg` (WHPX Unity loading stall) and VSync beat-frequency mismatches against the host display refresh rate.

### Changed (`2027-01-01`)
- **Empirically-Tuned Android SDK Gaming Stack (`androplay-vmm`, `androplay-platform`, `androplay-adb`)**:
  - Defaulted `GpuBackend::Auto` on Windows to `angle_indirect` (`ANGLE_DEFAULT_PLATFORM=d3d11`) — benchmarked +20% faster than legacy host OpenGL translator on Unity GLES titles (`58–61 FPS` locked vs `47–50 FPS`).
  - Aligned `-vsync-rate` and `hw.lcd.vsync` to `primary_display_refresh_hz()` (`60 Hz` on 60 Hz displays instead of `144 Hz` beat judder), disabled `GLPipeChecksum` (`-feature -GLPipeChecksum`), enabled `VulkanBatchedDescriptorSetUpdate` & `VulkanQueueSubmitWithCommands` when Vulkan is active, wired `render_scale`, capped Android SDK cores at `6`, added Windows NVIDIA shader cache env vars (`__GL_SHADER_DISK_CACHE_*`), passed `-no-snapshot-save` on cold boot, and disabled unused device frame/camera/GPS/environmental sensors.
  - Excluded `netsimd.exe`, `adb.exe`, and `crashpad` descendants from P-core affinity pinning and `ABOVE_NORMAL` priority so they don't compete with VM vCPUs.
  - Waited for `sys.boot_completed == 1` before running post-boot ADB tuning (`optimize_guest_performance` + `cmd power set-fixed-performance-mode-enabled true`, `apply_graphics_tweaks` keeping `debug.hwui.renderer=skiagl` to avoid Android 14 `libhwui` `VK_KHR_EXTERNAL_SEMAPHORE_FD` aborts, and `apply_fps_tweaks`).
- **QEMU WHPX smoothness & BlissOS VirGL boot**: switched `QemuWhpx` GPU device from `virtio-gpu-gl-pci` to `virtio-vga-gl` (fixes SeaBIOS/GRUB `"Display output is not active."` and enables hardware-accelerated Mesa `virgl` OpenGL ES 3.2), passed `-machine q35,accel=whpx,kernel-irqchip=off` (eliminates QEMU WHPX `"Ignoring request for interrupt vector 0"` early-boot APIC deadlock on Linux 6.x / BlissOS 16) and skipped cross-process `SetWindowPos` during SDL/OpenGL VirGL init (fixing `QEMU (Not Responding)`), auto-connects ADB to dynamic `127.0.0.1:<adb_port>` in `androplay-boot-tune`, added 1-click **Eject ISO** in Settings → Device, dedicated `iothread` + `virtio-blk-pci` disk with `discard=unmap`, low-latency DirectSound (20 ms buffer), and host-clock RTC.

## [Unreleased] — Updated 2026-12-31

### Changed (`2026-12-31`)
- **ArtCraft Launcher Visual Overhaul (`androplay-ui`)**
  - Embedded `Figtree` and `GeistMono` variable fonts (`assets/fonts/`) and adopted the ArtCraft Dark (`#0d0e11` / `#14161b` / `#1b1f27`, `#4f5eff` accent) and Light (`#f5f6f8` / `#ffffff` / `#eef1f6`, `#3b55e6` accent) palettes with crisp `0px` square geometry, `1px` `StrokeKind::Inside` hairlines, and `2px` active underline/rail indicators across `theme_apply`, `ui_kit`, `top_bar`, `sidebar`, `status_bar`, and all 4 views while preserving WCAG >=4.5:1 contrast.

### Fixed (`2026-12-31`)
- **Frame Pacing & Smooth Gaming Performance (`androplay-platform`, `androplay-vmm`)**
  - Added RAII `TimerResolutionGuard` (`timeBeginPeriod(1)` / `timeEndPeriod(1)` via `winmm`) on `ManagedProcess` to cut Windows scheduler/frame-pacing jitter from 15.6 ms to 1 ms while instances are running.
  - Matched `-vsync-rate` to `fps_cap` (fallback `144` for `Unlimited`) instead of forcing out-of-sync `240` Hz when `vsync = false`, added `-no-metrics`, pinned `qemu-system-x86_64.exe` (not just `emulator.exe`) in Windows `UserGpuPreferences`, and applied `debug.hwui.fps_limit` in `androplay-boot-tune` (without hot-swapping `debug.hwui.renderer` to `skiavk`, which caused a black-screen `VkInstance` loop).
- **Full-Workspace Audit Hardening (`core`, `platform`, `adb`, `vmm`, `input`, `store`, `updater`, `app`, `ui`)**
  - **Config & Security**: Made `AppConfig::save` atomic (temp file + rename); enforced `https://`, rejected draft releases, and fixed prerelease semver upgrades (`0.2.0-rc.1` -> `0.2.0`) in `androplay-updater`; deleted corrupt store downloads on SHA-256 mismatch and recovered from corrupt per-repo cache files in `androplay-app`; added `mkdir -p` before XAPK OBB pushes in `androplay-store`; restricted snapshot names to `[A-Za-z0-9._-]` and validated PNG magic bytes + cleared stale `/sdcard/ap_ui.xml` in `androplay-adb`.
  - **Platform, Windowing & VMM**: Queried `WHvGetCapability(WHvCapabilityCodeHypervisorPresent)` instead of just `LoadLibraryW("WinHvPlatform.dll")`; fixed `compute_full_height_rect` landscape vertical stretching and `arrange_windows_grid` taskbar overlap (using primary `work_rect`); escaped commas in QEMU `BridgedTap` `ifname`.
  - **Input & UI**: Drained pending `MotionAction::Up` events for up to 200ms in `PersistentAdbShellDispatcher::drop`; fixed UTF-8 byte-slice panic in `compact_gpu_label`; fixed dark-mode `primary_button` hover contrast (`#4352EB`); persisted `add_instance` immediately; cleared window-flag sets on unexpected exit; fixed mismatched `perf_custom_selected` `egui::Id` scope; guarded `Escape` with `!ctx.wants_keyboard_input()`; and reset `show_instance_settings` on sidebar tab clicks.
- **High-Speed Guest Networking & Adapter Prioritization (`androplay-vmm`, `androplay-adb`, `androplay-platform`)**
  - Added `-netfast` and trailing `-netsim-args "--no-test-beacons"` to `build_android_sdk_plan` (reverted `--slirp-native` after observing `netsimd 1.0.29` stall guest Wi-Fi DHCP on `"Obtaining IP address..."` on Windows).
  - Set `QEMU_AUDIO_DAC_FIXED_FREQ=48000` in `build_android_sdk_plan` and switched `apply_process_tuning` from `HIGH_PRIORITY_CLASS` to `ABOVE_NORMAL_PRIORITY_CLASS` to prevent Windows `audiodg.exe` starvation and headphone crackling/static noise.
  - Wired `mac_address` into `virtio-net-pci,netdev=net0,mac=...` in `build_qemu_whpx_plan`, increased the post-boot `androplay-net-opt` readiness poll window from 20s to 60s, and batched `optimize_guest_network` as best-effort commands (`mobile_data 0`, `mobile_data_always_on 0`, `private_dns_mode off`, `captive_portal_mode 0`, `wifi_sleep_policy 2`, `wifi_scan_always_enabled 0`, `svc wifi enable`, `net.dns1/dns2`).
  - Sorted `parse_netsh_interfaces` so real `TAP-Windows` / `Bridge` adapters rank ahead of `OpenVPN Data Channel Offload` (`ovpn-dco`) and `Wintun`.
- **Spawned Emulator Window Selection & Centering (`androplay-platform`, `androplay-ui`)**
  - Updated `find_visible_window_for_exact_pid` (`score_window_candidate`) to prefer unowned, non-`WS_EX_TOOLWINDOW`, titled emulator/QEMU display windows over floating Qt toolbars, added `compute_centered_rect`, and wired `telemetry` + `apply_full_height_to_hwnd` / `apply_center_on_spawn_to_hwnd` so every launched instance always spawns centered on the primary screen work area (including horizontal centering for **Full Height**).
- **TAP Adapter Creation Driver (`androplay-platform`)**
  - Updated `format_tapctl_create_args` to pass `--hwid root\tap0901` so `tapctl.exe create` installs the QEMU-compatible TAP-Windows V9 driver instead of `ovpn-dco`.

### Added (`2026-12-31`)
- **Next-Level Gaming & Input Performance (`input`, `adb`, `vmm`, `store`, `ui`)**
  - **Sub-2ms Input & Full Controls (`androplay-input`)**: Added a persistent `evdev` Type-B multitouch fast-path (`EvdevTouchDevice` probing writable `/dev/input/event*` with automatic `input motionevent` fallback), `TimerResolutionGuard::new(1)` in `KeymapperEngine::start_multi`, circular WASD scaling (`min(width, height)`), held `gamepad_bindings` feeding WASD, and full runtime support for `SkillShot` and `AimPan` nodes.
  - **Guest Game Mode & Frame Pacing (`androplay-adb`, `androplay-vmm`)**: Added `optimize_guest_performance` (zero-animation scales + `cached_apps_freezer`) wired into `androplay-boot-tune`, `get_foreground_package` / `parse_foreground_package`, and raised AVD `config.ini` defaults (`vm.heapSize=512M`/`256M`, `hw.gltransport.asg.dataRingSize=131072`, `hw.gltransport.asg.writeBufferSize=4194304`, `hw.lcd.vsync`).
  - **ABI-Aware XAPK & Zip-Bomb Hardening (`androplay-store`)**: Added `filter_compatible_apk_splits` (querying `ro.product.cpu.abilist`), symlink skipping, `MAX_XAPK_ENTRIES = 2048`, and per-chunk streaming byte limits in `extract_xapk_bundle`.
  - **UI Tuning & Telemetry (`androplay-ui`)**: Added **Match host (Hz)** in Instance Settings -> Display and a live **Sample FPS** (`dumpsys gfxinfo`) readout in the Side Inspector Overview.
- **Standalone `QemuWhpx` Polish, EcoQoS Scheduler, Tile Running & Drag-and-Drop Install (`platform`, `vmm`, `ui`)**
  - Upgraded `build_qemu_whpx_plan_with_ports` with `-machine q35`, `-device qemu-xhci`, `-device usb-tablet`, `-audiodev dsound,id=snd0`, `-device ich9-intel-hda`, `-device hda-output,audiodev=snd0`, dynamic NAT `hostfwd=tcp:127.0.0.1:<adb_port>-:5555`, case-insensitive `.img`/`.raw` detection, and `-qmp tcp:127.0.0.1:<qmp_port>,server=on,wait=off` with graceful QMP `system_powerdown` in `stop_instance`.
  - Added `foreground_window_pid` and `set_process_power_throttling` (Windows 11 EcoQoS `ProcessPowerThrottling`) in `androplay-platform`, wired into `set_background_efficiency` (replacing `IDLE_PRIORITY_CLASS` with `BELOW_NORMAL_PRIORITY_CLASS` + EcoQoS) and a dynamic foreground/background scheduler in `poll_telemetry` when 2+ instances are running.
  - Added a 1-click **Tile running** button in the Instances header (`tile_running_instances` -> `arrange_windows_grid`) and global drag-and-drop `.apk`/`.xapk`/`.apkm`/`.zip` installation (`install_bundle_path`).
- **Full-Height Instance Window & Launch Diagnostics (`androplay-core`, `androplay-platform`, `androplay-vmm`, `androplay-ui`)**
  - Added `SavedWindowBounds.full_height`, `compute_full_height_rect` / `set_window_rect`, a **Full Height** pill in the instance Window controls, and **Open with full screen height** under **Instance Settings -> Display** (automatically applied once the spawned emulator window appears).
  - Set `Stdio::null()` on spawned VM child `stdin` in `InstanceManager::launch_instance` and added `take_recently_exited_detailed()` so early/non-zero instance exits surface an actionable error banner pointing to `%LOCALAPPDATA%\AndroPlay\logs\<id>.log`.
- **On-Demand Network Bridge / TAP Adapter Creation (`androplay-platform`, `androplay-bootstrap`, `androplay-ui`, `androplay-cli`)**
  - Added `create_tap_adapter` / `validate_adapter_name` (`ShellExecuteExW` `"runas"` + `tapctl.exe`), `ensure_tap_adapter` (auto-installs OpenVPN TAP-Windows via `winget` if `tapctl.exe` is absent), a **Create Bridge Adapter** button under **Instance Settings -> Performance -> Network & Boot**, and `androplay-cli.exe create-bridge [--name ...]`.

### Changed (architecture overhaul, PLAN1 P0/P1/P2)
- Extracted `androplay-platform` (all Win32 FFI incl. XInput/`SendInput`, `window_embed`, `gpu_tuning`, hardware probe, shared `no_window_command`), `androplay-adb` (`AdbClient` + snapshots), `androplay-updater`, `androplay-bootstrap` (QEMU/AVD/QCOW2 bootstrap), and `androplay-app` (shared UI/CLI application services); `androplay-core` is now pure config/domain types (no `windows-sys`/`ureq`/`sha2`). `androplay-store` no longer depends on `androplay-vmm`.
- Added `lib.rs` targets and integration smoke tests for `androplay-ui` and `androplay-cli`, split `ui/state`, `cli/commands`, `core/config`, `store/repo`, and `input/dispatcher` into focused submodules, and migrated library crates (`core`, `platform`, `adb`, `vmm`, `store`, `bootstrap`, `updater`) to typed `thiserror` error enums.
- Fixed `RunningInstance::elapsed_secs()` fallback for deserialized instances (`Option<Instant>`) and `ManagedProcess::_job_object` RAII naming.
- `AdbClient::from_discovery` replaced by `AdbClient::from_optional_path`.

### Security
- Replaced `cmd /C start <url>` with validated `androplay_platform::open_url` (`http(s)` only, `ShellExecuteW`).
- Removed unused DPAPI-based `accounts.rs` (policy: no stored Google credentials).
- Workspace is clean under `cargo clippy --workspace --all-targets -- -D warnings`.

### Added (`2026-12-29`)
- **Bridged TAP Networking, Frame-Pacing & Non-Blocking Macro/UI Overhaul (`androplay-core`, `androplay-vmm`, `androplay-input`, `androplay-ui`)** — `2026-12-29 20:40`
  - Added `NetworkMode` (`NatDefault` / `BridgedTap { interface_name, mac_address }`), `auto_optimize_network`, and `cold_boot` to `InstanceConfig` (`crates/androplay-core/src/config.rs`), plus `enumerate_tap_adapters` (`crates/androplay-core/src/hardware.rs`), wired into `build_android_sdk_plan` (`-wifi-tap`, `-wifi-mac-address`, `-vsync-rate`, `-no-snapshot-load`), `build_qemu_whpx_plan` (`-netdev tap`, `cache=writeback,aio=threads`), post-boot `optimize_guest_network`, `build_fps_tweak_commands` (`androplay-vmm`), and **Instance Settings -> Performance** (`crates/androplay-ui/src/views/instances.rs`).
  - Replaced blocking `MacroStep::Wait` sleeps in `KeymapperProcessor` (`crates/androplay-input/src/engine.rs`) with a non-blocking `ActiveMacro` deadline state machine so WASD/gamepad polling never stalls during macros.
  - Replaced hardcoded `GREEN`/`AMBER`/`RED`/`BLUE` constants with `theme_apply::semantic` across all UI views for Light/Dark WCAG >=4.5:1 contrast, cached `active_instances()` once per frame (`AppState.cached_running`), and offloaded `create_avd_if_missing` (`avd_bootstrap_rx`) and `rotate_instance_live`.

### Fixed (`2026-12-29`)
- **Input Stutter, P-Core Affinity & Non-Blocking ADB/UI Dispatch (`androplay-core`, `androplay-input`, `androplay-vmm`, `androplay-ui`)** — `2026-12-29 20:15`
  - Refactored `PersistentAdbShellDispatcher` to stream `adb shell` commands from a dedicated background worker thread (`androplay-adb-input`) with a bounded queue (`MAX_QUEUED_INPUT_COMMANDS = 64`) that coalesces consecutive `MotionAction::Move` events and preserves `Down`/`Up`/`TapPx` events, preventing guest `adbd` stalls from freezing or sticking WASD input in `KeymapperEngine`; added fixed-rate tick pacing in `KeymapperEngine::start_multi`.
  - Implemented `performance_cores_affinity_mask` (`GetLogicalProcessorInformationEx` / `RelationProcessorCore`) and wired `CpuAffinityMode::PerformanceCoresOnly` in `androplay-vmm`, plus a post-launch re-tuning pass (`1.5s` / `4.0s`) in `InstanceManager::launch_instance` so child `qemu-system-x86_64.exe` processes inherit `HIGH_PRIORITY_CLASS` and P-core affinity.
  - Removed the unrecognized `-feature HWDecoder` flag from `build_android_sdk_plan`.
  - Moved `capture_running_thumbnail` (`adb exec-out screencap -p`) off the UI thread onto a background worker channel (`thumbnail_capture_rx`).
  - Hardened `KeymapperEngine` & `PersistentAdbShellDispatcher`: released active WASD touches on stop, polled all XInput slots (`0..4`), used nanosecond tick intervals, preserved `MotionAction::Up` under queue backpressure, and killed stalled `adb` child processes in `Drop`.
  - Hardened `androplay-vmm` & `androplay-store`: terminated descendant VM processes on `stop_instance`, guarded post-launch tuning against PID reuse, fixed duplicate QEMU WHPX GPU devices (`-vga none` + `-cpu host` + comma-escaped `-drive`), wired `ANGLE_DEFAULT_PLATFORM`, validated Android package names in `AdbClient`, added `CREATE_NO_WINDOW` in `bootstrap.rs`, added HTTP timeouts/URL validation/atomic writes/zip-bomb & zip-slip guards in `androplay-store`, and used UUID-scoped XAPK temp directories.
  - Offloaded `refresh_doctor`, `clone_avd_data`, and ADB snapshot/package-launch operations (`async_adb_rx`) off the UI thread, removed 4 orphaned legacy view files (`accounts.rs`, `graphics.rs`, `themes.rs`, `tuning.rs`), and added `pc_key_to_android_keycode` mapping for `adb shell input keyevent`.

### Added (`2026-12-27`)
- **Auto-Update Suite & About Section (`androplay-core`, `androplay-cli`, `androplay-ui`)** — `2026-12-27 20:08`
  - Added `updater` module in `androplay-core` (`check_latest_release`, `parse_semver_triplet`, `is_newer_version`, `parse_github_release_json`, `parse_sha256sums`, `download_and_verify_update`, `launch_msi_installer`) querying GitHub Releases (`houssemdub/AndroPlay`), verifying `.msi` SHA-256 checksums against `SHA256SUMS.txt`, and launching `msiexec.exe`.
  - Added `AppConfig.auto_check_updates` and `AppConfig.skipped_update_version`.
  - Added `androplay-cli update check [--json]` and `androplay-cli update install [--yes]`.
  - Added non-blocking startup update checks, the **Update available** prompt modal (`Update now`, `Remind me later`, `Skip this version`, `Open release page`), and the **About & Updates** card in **Settings**.
- **Window Size, Resize, Snap, Pin & Interface Zoom (`androplay-core`, `androplay-vmm`, `androplay-ui`)** — `2026-12-27 19:18`
  - Added `SavedWindowBounds` (`InstanceConfig.window_bounds`), `AppConfig.ui_scale` (`0.80..=1.50`), and `AppConfig.remember_window_bounds`.
  - Added Win32 `window_embed` controls: `SnapRegion`, `MonitorInfo`, `compute_aspect_fitted_size`, `compute_scaled_window_size`, `compute_snap_rect`, `enumerate_monitors`, `get_window_bounds`, `resize_window_to_size`, `set_window_always_on_top`, `set_window_fullscreen`, and `snap_window_to_region`.
  - Added `AdbClient::set_user_rotation` and `AdbClient::reset_resolution_and_density`.
  - Added **Window** controls in the **Instances** inspector (`50%`/`75%`/`100%`/`Fit`, custom `W × H` + `Resize`, `Lock aspect`, `Pin on top`, `Borderless`, `Fullscreen`, `Rotate 90°`, `Snap window` + monitor targeting), `Lock window aspect ratio` + `Apply now (wm size / dpi)` / `Reset to native` in **Instance Settings -> Display**, and **Window & Zoom** presets (`1120×720`–`1600×960`, `Maximize`, `Fullscreen (F11)`, `85%`–`150%` zoom, `Ctrl+=`/`Ctrl+-`/`Ctrl+0`) in **Settings**.
- **Neutral Graphite Redesign & Centered App Shell (`androplay-core`, `androplay-vmm`, `androplay-ui`)** — `2026-12-27 18:53`
  - Redesigned the desktop UI into 4 focused tabs (**Instances**, **Controls**, **Apps**, **Settings**) with a centered startup viewport (`1280×800`, `centered: true`), neutral graphite design tokens, visible non-floating `8 px` scrollbars, and WCAG `>=4.5:1` semantic contrast across **System** (`AppsUseLightTheme` detection), **Light**, and **Dark** appearance modes.
  - Unified **Tuning** and **Graphics** into **Instance Settings** (**Performance**, **Display**, **Graphics**, **Device** tabs with `[Discard]` / `[Save]` and editable Name + AVD/Image path).
  - Added `AdbClient::capture_screenshot_png` and cached instance thumbnails (`%LOCALAPPDATA%\AndroPlay\thumbnails\<id>.png`) rendered in the **Instances** list and as the **Controls** canvas background overlay.
  - Added **Undo** bar on instance deletion, `New instance` dropdown menu, `+ Joystick` and `+ Swipe` macro step buttons in **Controls**, `.apk`/`.xapk` support in local **Apps** install dialog, and custom repository removal in **Apps**.

### Changed & Fixed (`2026-12-27`)
- **VMM Performance, Descendant Process Tuning & Packaging (`androplay-core`, `androplay-vmm`, `androplay-ui`, `README.md`)** — `2026-12-27 19:33`
  - Removed the tight `ram_mb + 1024` `JOB_OBJECT_LIMIT_PROCESS_MEMORY` cap and `kill_on_close` flag in `InstanceManager::launch_instance` so QEMU/Vulkan host allocations are never starved and closing the UI does not kill running VMs.
  - Added `find_descendant_pids` and `InstanceManager::tune_running_instance_tree` (plus descendant support in `set_instance_efficiency_mode` and `find_main_window_by_pid`) so child `qemu-system-x86_64.exe` processes receive priority/affinity tuning and Win32 window controls.
  - Fixed `crates/androplay-ui/build.rs` to locate Windows SDK `rc.exe` and strip `\\?\` UNC prefixes so `androplay.exe` embeds `assets/androplay.ico`.
  - Fixed broken `shields.io` header badges in `README.md`.
- **P0 Consistency, Security & Responsive Overhaul** — `2026-12-27 18:53`:
  - Removed duplicate `vsync` and GPU/identity spoofing fields from `AdvancedGraphicsConfig` (`InstanceConfig.vsync` is the single source of truth).
  - Removed Google account password storage/ADB typing (`delete_saved_accounts_file` cleans up any legacy `accounts.toml` on launch), removed `+ WSA Bridge`, and removed Google Play Games `crosvm.exe` auto-discovery.
  - Fixed `"← Back to Instances"` action overwrite in **Instance Settings**, overlapping row click handlers in **Instances**, light-mode contrast in **Controls**/**Top Bar**/**Status Bar**, slider clipping at `1280×800`, and added outer `ScrollArea`s across **Instances**, **Controls**, **Apps**, and **Settings** with clear disabled tooltips (`on_disabled_hover_text`).

- **System Doctor, Fleet-as-Code, Admission Control & Job Objects (`androplay-core`, `androplay-vmm`, `androplay-cli`, `androplay-ui`)**
  - `FleetSpec` (`fleet.toml` parser & `to_instance_configs`) for declarative multi-instance fleets (`androplay-cli up/down`).
  - `estimate_admission` (`AdmissionEstimate`) for RAM headroom & swap-risk prediction, plus live capacity badge in the UI top bar.
  - `JobObjectGuard` (Windows Job Objects with `KILL_ON_JOB_CLOSE` + process memory caps) and `set_background_efficiency` (`IDLE_PRIORITY_CLASS` / `NORMAL_PRIORITY_CLASS`) wired into `InstanceManager`.
  - `run_doctor` (`DoctorReport`) checking WHPX, DXGI GPU/VRAM, disk space, runtime binaries, ADB port `5037`, and RAM headroom, surfaced in the **Runtimes & Logs** System Doctor card and `androplay-cli doctor [--json]`.
  - `create_linked_clone_qcow2` for thin `qcow2` backing-file clones when `qemu-img.exe` is available.
  - Full CLI parity in `androplay-cli`: `doctor [--json]`, `list --json`, `ps [--json]`, `stop <target|all>`, `snapshot <list|save|load|delete>`, `up <fleet.toml>`, and `down <fleet.toml>`.
  - **Import Fleet...**, **Doctor** shortcut, and **Efficiency** toggle in the **Instances** view.
- **Graphics & Advanced GPU Studio (`androplay-core`, `androplay-vmm`, `androplay-ui`)**
  - DXGI GPU adapter enumeration (`GpuAdapterInfo` in `probe_host_hardware`) reporting adapter index, vendor ID, dedicated VRAM, shared memory, and discrete/software flags.
  - Backwards-compatible `AdvancedGraphicsConfig` (`gpu_adapter_index`, `gpu_power_mode`, `angle_backend`, `vulkan_enabled`, `gl_es_version`, `render_scale`, `msaa_samples`, `anisotropic_filtering`, `astc_decoding`, `texture_compression`, `vsync`, `triple_buffering`, `low_latency_present`, `shader_cache`, `gpu_cache_size_mb`, `hw_video_decode`, `spoof_gpu_renderer`, `spoof_gpu_vendor`) and `apply_graphics_preset` (`EsportsLowLatency`, `MaxFidelity`, `Balanced120Fps`, `MultiInstanceLite`).
  - Windows `UserGpuPreferences` discrete GPU pinning (`set_windows_gpu_preference`), VMM `LaunchPlan` / `config.ini` GPU wiring, and live ADB graphics tweaks (`apply_graphics_tweaks`) + `dumpsys gfxinfo` frame-time sampling (`query_gfxinfo`).
  - Dedicated **Graphics** tab (`NavTab::Graphics`, `Ctrl+3`) with Host GPU & VRAM Inventory, 1-click presets, Renderer & API Pipeline, Image Quality & Frame Pacing, Mobile GPU Spoofer, and LaunchPlan/`config.ini` preview.
- **Low-Latency & Multi-Target Input (`androplay-input`)**
  - `PersistentAdbShellDispatcher` for persistent `adb shell` stdin streaming (`input motionevent DOWN/MOVE/UP` and `tap`/`swipe`) eliminating per-event process spawn overhead.
  - `ContinuousJoystickTracker` for smooth `DOWN`/`MOVE`/`UP` joystick drag streaming and `MotionAction` / `InputCommand::MotionPx`.
  - `MultiTargetDispatcher` and `KeymapperEngine::start_multi` for synchronized multi-instance input (Sync-Input).
- **AVD Snapshots & Win32 Window Management (`androplay-vmm`)**
  - `snapshots` module (`list_avd_snapshots`, `save_avd_snapshot`, `load_avd_snapshot`, `delete_avd_snapshot`) via `adb emu avd snapshot`.
  - `window_embed` module (`find_main_window_by_pid`, `toggle_borderless_window`, `arrange_windows_grid`, `compute_grid_rects`) for Win32 borderless window toggling and multi-instance grid tiling.
  - `InstanceManager::stop_all` for batch instance shutdown.
- **Play Mode, Sync-Input & Snapshots UI (`androplay-ui`)**
  - Batch toolbar on **Instances** (`Launch All`, `Stop All`, `Arrange Grid`) with live running count.
  - `Borderless`/`Windowed` toggle in the Hero Stage for running instances.
  - `Sync` checkboxes in the **ADB Bridge** inspector to broadcast keymapper/gamepad input across multiple devices.
  - **Snapshots** inspector tab for saving, loading, and deleting AVD snapshots.

### Fixed
- **Keymapper UI (`androplay-ui`)**: Fixed dark-on-dark text contrast for target keys in the Gamepad Bindings list.

## [0.1.0] - 2026-12-26

### Added
- **Workspace & Core (`androplay-core`)**
  - `AppConfig`, `InstanceConfig`, `BackendKind` (`AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom`), `GpuBackend`, `FpsCap`, `Orientation`, `CpuAffinityMode`, and `DeviceProfile` presets (`Pixel 8 Pro`, `ROG Phone 8`, `Galaxy S24 Ultra`, `Custom`).
  - `ThemeConfig` with 4 built-in presets (`Obsidian Neon`, `Cyber Crimson`, `Minimal Slate`, `Clean Light`) and TOML/JSON import/export.
  - `probe_host_hardware()` (`sysinfo`, `EnumDisplaySettingsW`, `WinHvPlatform.dll` WHPX check) and `apply_process_tuning()` (`OpenProcess`, `SetProcessAffinityMask`, `SetPriorityClass`).
- **VMM & Runtime Engine (`androplay-vmm`)**
  - `discover_runtimes()` detecting `adb.exe`, `emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe`, `sdkmanager.bat`, `avdmanager.bat`, and WSA packages.
  - `build_launch_plan()` and `generate_avd_config_ini()` for `AndroidSdk`, `QemuWhpx`, `WsaAdb`, and `CrosvmCustom`.
  - `InstanceManager` with post-spawn CPU affinity and priority tuning.
  - `AdbClient` (`devices`, `install_apk`, `set_resolution`, `set_density`, `launch_package`, `shell`).
  - `bootstrap` module (`install_qemu_via_winget`, `create_avd_if_missing`, `androplay_sdk_dir`).
- **Input & Macro Engine (`androplay-input`)**
  - `GameInputProfile`, `NormPos`, `KeyBindNode` (`WasdJoystick`, `Tap`, `Swipe`, `SkillShot`, `AimPan`), `MacroSequence`, and `archero2_default_profile()` (`com.xq.archeroii`).
  - `WasdStateTracker` (8-way directional normalization), `AdbInputDispatcher`, `Win32SendInputHelper`, and live 60 Hz `KeymapperEngine` (`GetAsyncKeyState`).
- **Desktop UI (`androplay-ui` / `androplay.exe`)**
  - GPU-accelerated `eframe`/`egui` desktop UI with procedural 64×64 app icon, Top HUD with live CPU/RAM sparklines, and Left Navigation Rail with vector icons.
  - Bento dashboard across 5 tabs: **Instances** (with phone silhouette preview, Quick-Deploy blueprints, Live ADB & Quick-Launch Deck), **Tuning** (interactive CPU core bitmask grid, segmented FPS pills, `config.ini` preview), **Keymapper** (drag-and-drop 9:16/16:9 canvas + macro editor), **Themes**, and **Runtimes & Logs**.
- **CLI (`androplay-cli` / `androplay-cli.exe`)**
  - `probe`, `list`, `create`, `clone`, `plan`, `start`, `install-apk`, and `keymap-export` subcommands.
