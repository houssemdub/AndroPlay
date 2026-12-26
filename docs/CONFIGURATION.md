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

## Theme Configuration (`ThemeConfig`)

Themes are fully customizable in the **Themes** tab or via TOML/JSON export/import:
- **Built-in Presets**: `Obsidian Neon`, `Cyber Crimson`, `Minimal Slate`, `Clean Light`
- **Colors**: `bg_primary`, `bg_secondary`, `bg_surface`, `accent`, `accent_hover`, `text_primary`, `text_muted` (`[u8; 4]` RGBA)
- **Layout**: `border_radius`, `font_scale`, `sidebar_width`, `compact_mode`, `show_fps_hud`
