# Configuration & Tuning

AndroPlay stores its main configuration at:

```text
%LOCALAPPDATA%\AndroPlay\config.toml
```

## App Settings (`AppConfig`)

| Field | Options | Description |
| :--- | :--- | :--- |
| `appearance_mode` | `System`, `Light`, `Dark` | Manager appearance (`System` reads Windows `AppsUseLightTheme`) |
| `active_theme_name` | `Graphite`, `Clean Light`, etc. | Selected `ThemeConfig` preset name |
| `ui_scale` | `0.80..=1.50` (default `1.0`) | Interface zoom factor (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`) |
| `remember_window_bounds` | `bool` (default `true`) | Save/restore running instance window position and size |
| `auto_check_updates` | `bool` (default `true`) | Automatically check GitHub Releases on startup |
| `skipped_update_version` | `Option<String>` | Version tag skipped from startup update prompts |
| `instances` | `Vec<InstanceConfig>` | Configured Android instances |

## Instance Parameters (`InstanceConfig`)

Edited in **Instances -> Settings** (**Performance**, **Display**, **Graphics**, **Device** tabs):

| Field | Options / Range | Description |
| :--- | :--- | :--- |
| `name` | String | Instance display name |
| `backend` | `AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom` | Hypervisor/runtime backend |
| `avd_or_image_path` | Path / AVD name | AVD name or `.qcow2`/`.img`/`.iso` disk image path |
| `kernel_path` | Optional path | Linux/Android kernel (`bzImage` / `kernel-ranchu`) for `CrosvmCustom` or direct-boot `QemuWhpx` |
| `initrd_path` | Optional path | Initial ramdisk (`initrd.img` / `ramdisk.img`) for `CrosvmCustom` or direct-boot `QemuWhpx` |
| `boot_iso_path` | Optional path | Live/installer ISO (e.g. BlissOS / Android-x86) attached as `-cdrom` on `QemuWhpx`; use 1-click **Eject ISO** in **Settings -> Device** once installed to disk |
| `gpu` | `VulkanHost`, `AngleD3d11`, `OpenGlHost`, `VirtioGpu`, `Auto` | Host GPU translation backend (`Auto` resolves to `angle_indirect` + D3D11 on Windows) |
| `cpu_cores` | `1..=logical_cores` | Virtual CPU core count |
| `cpu_affinity` | `Auto`, `PerformanceCoresOnly`, `CustomMask(u64)` | Windows processor affinity bitmask |
| `high_priority` | `bool` | Sets Windows `HIGH_PRIORITY_CLASS` on launch |
| `ram_mb` | MB (e.g. `4096`, `8192`, `12288`) | Guest memory allocation |
| `width` / `height` | Pixels (e.g. `1080` × `1920`, or `1600` × `900` for BlissOS 16) | Guest display resolution (BlissOS 16 defaults to `1600×900` Landscape @ `240 DPI` so the QEMU window fits centered on 1080p screens) |
| `dpi` | DPI (e.g. `420`) | Guest screen density |
| `fps_cap` | `30`, `60`, `120`, `165`, `240`, `Unlimited` | Target frame rate cap (wired to `-vsync-rate`) |
| `vsync` | `bool` | Single-source VSync toggle (in **Display**) |
| `network_mode` | `NatDefault`, `BridgedTap { interface_name, mac_address }` | Guest networking mode (`-wifi-tap` / QEMU TAP or default NAT) |
| `auto_optimize_network` | `bool` (default `true`) | Automatically disable simulated cellular & Private DNS on boot |
| `cold_boot` | `bool` (default `false`) | Skip snapshot loading on boot (`-no-snapshot-load`) |
| `device_profile` | `Pixel 8 Pro`, `ROG Phone 8`, `Galaxy S24 Ultra`, `Custom` | Test device screen, density, and profile preset |
| `graphics` | `AdvancedGraphicsConfig` | Advanced GPU adapter, Vulkan/ANGLE, render scale, MSAA/AF, and frame pacing |
| `window_bounds` | `Option<SavedWindowBounds>` | Saved window geometry, aspect-lock, scale %, `full_height` (open with full screen height), borderless, and always-on-top preferences |

## Advanced Graphics (`InstanceConfig.graphics`)

| Field | Options / Range | Description |
| :--- | :--- | :--- |
| `gpu_adapter_index` | `Option<u32>` | DXGI adapter index (`None` = Auto best discrete GPU) |
| `gpu_power_mode` | `HighPerformance`, `Balanced`, `PowerSaver` | Windows `UserGpuPreferences` routing mode |
| `angle_backend` | `Auto`, `D3d11`, `D3d9`, `Vulkan`, `SwiftShader` | ANGLE translation backend |
| `vulkan_enabled` | `bool` | Enable Vulkan passthrough & `-feature Vulkan` |
| `gl_es_version` | `Auto`, `Es30`, `Es31`, `Es32` | Guest OpenGL ES version target |
| `render_scale` | `0.50..=2.00` | Internal resolution multiplier |
| `msaa_samples` | `0`, `2`, `4`, `8` | Multisample anti-aliasing sample count |
| `anisotropic_filtering` | `1`, `2`, `4`, `8`, `16` | Anisotropic texture filtering level |
| `astc_decoding` | `GpuHardware`, `Cpu`, `Off` | ASTC texture decoding mode |
| `texture_compression` | `Auto`, `Astc`, `Bptc`, `Etc2` | Preferred GPU texture compression |
| `triple_buffering` / `low_latency_present` | `bool` | Swapchain buffering and low-latency present toggles |
| `shader_cache` / `gpu_cache_size_mb` | `bool` / `64..=2048` | Persistent shader cache and size limit |
| `hw_video_decode` | `bool` | Hardware-accelerated video decoding |

## Fleet-as-Code (`fleet.toml`)

Provision declarative multi-instance fleets via `androplay-cli.exe up .\fleet.toml` or **Instances -> Import fleet**:

```toml
[fleet]
name = "gaming-fleet"

[defaults]
cpus = 4
memory_mb = 4096
display = { width = 1080, height = 1920, dpi = 420, fps = 120 }

[[instance]]
name = "Primary"
```
