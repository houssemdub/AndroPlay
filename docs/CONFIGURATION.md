# Configuration & Tuning

AndroPlay stores its configuration at:

```text
%LOCALAPPDATA%\AndroPlay\config.toml
```

## Instance Parameters (`InstanceConfig`)

| Field | Options / Range | Description |
| :--- | :--- | :--- |
| `backend` | `AndroidSdk`, `QemuWhpx`, `WsaAdb`, `CrosvmCustom` | Hypervisor/runtime backend |
| `gpu` | `VulkanHost`, `AngleD3d11`, `OpenGlHost`, `VirtioGpu`, `Auto` | Host GPU translation backend |
| `cpu_cores` | `1..=logical_cores` | Virtual CPU core count |
| `cpu_affinity` | `Auto`, `PerformanceCoresOnly`, `CustomMask(u64)` | Windows processor affinity bitmask |
| `high_priority` | `bool` | Sets Windows `HIGH_PRIORITY_CLASS` on launch |
| `ram_mb` | MB (e.g. `4096`, `8192`, `12288`) | Guest memory allocation |
| `width` / `height` | Pixels (e.g. `1080` × `1920`) | Guest display resolution |
| `dpi` | DPI (e.g. `420`) | Guest screen density |
| `fps_cap` | `30`, `60`, `120`, `165`, `240`, `Unlimited` | Target frame rate cap |
| `vsync` | `bool` | VSync toggle |
| `device_profile` | `Pixel 8 Pro`, `ROG Phone 8`, `Galaxy S24 Ultra`, `Custom` | Device model & GPU string spoofing |
| `graphics` | `AdvancedGraphicsConfig` | Advanced GPU adapter, Vulkan/ANGLE, render scale, MSAA/AF, frame pacing, and GPU spoof settings |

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
| `vsync` / `triple_buffering` / `low_latency_present` | `bool` | Frame pacing and swapchain queue depth |
| `shader_cache` / `gpu_cache_size_mb` | `bool` / `64..=2048` | Persistent shader cache and size limit |
| `hw_video_decode` | `bool` | Hardware-accelerated video decoding |
| `spoof_gpu_renderer` / `spoof_gpu_vendor` | `Option<String>` | Spoofed mobile GPU strings (e.g., `Adreno (TM) 750`) |

## Theme Configuration (`ThemeConfig`)

Themes are fully customizable in the **Themes** tab or via TOML/JSON export/import:
- **Built-in Presets**: `Obsidian Neon`, `Cyber Crimson`, `Minimal Slate`, `Clean Light`
- **Colors**: `bg_primary`, `bg_secondary`, `bg_surface`, `accent`, `accent_hover`, `text_primary`, `text_muted` (`[u8; 4]` RGBA)
- **Layout**: `border_radius`, `font_scale`, `sidebar_width`, `compact_mode`, `show_fps_hud`
