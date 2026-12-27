# Blueprint: a Rust Android Emulator and Instance Manager for Windows

**Working name:** Hangar (placeholder)
**Research snapshot:** 27 December 2026
**Status of numbers:** every performance figure here is a design target, not a measurement.

---

## Contents

1. Short answer
2. The market and the gap
3. Who it is for
4. Hard constraints to accept first
5. Architecture
6. Rust technology stack
7. Instance manager
8. Emulator features
9. What puts it above the rest
10. Performance
11. Security, privacy and trust
12. UX design
13. Automation and API
14. Testing and quality
15. Roadmap
16. Risks
17. Business model and licensing
18. Launch checklist
19. Sources

---

## 1. Short answer

A great emulator does six things well:

1. **Runs the app.** Compatibility matters more than any feature.
2. **Feels native.** Low input latency, smooth frames, correct audio.
3. **Stays light.** Ten instances should not cost ten times one instance.
4. **Never loses data.** Crashes, updates and full disks must not corrupt instances.
5. **Is automatable.** Everything in the window is also in a CLI and an API.
6. **Is trustworthy.** No ads, no bundled software, no surprise network traffic.

The winning idea for this project:

> **"Docker for Android on Windows, with a great GUI."** Declarative, scriptable fleets of Android instances that clone in seconds, share resources, and can be trusted.

Do not try to beat established gaming emulators on game count at the start. Beat them on fleet management, resource use, automation and trust, then widen compatibility.

---

## 2. The market and the gap

Based on third-party reviews read in December 2026. Versions change often, so check each vendor before relying on them.

| Product | Strength | Opening for you |
|---|---|---|
| BlueStacks | Large user base, polished controls, multi-instance manager | Ads and promotions, heavy footprint |
| LDPlayer | Popular for multi-instance, input synchronizer; Android 14 build in beta | Stable line still on Android 9 |
| MuMu Player | Newer Android (up to 15), high frame rates | Ads reported on the free tier |
| MEmu | Light, many settings | Older Android ceiling, ads |
| Google Play Games on PC | Official, passes Google's virtual integrity check | Curated catalog, no multi-instance route |
| Android Studio Emulator | Official developer tool | Not built for managing many instances |

**The gap:** no product in this list is built around all of these at once:

- reproducible, file-defined instance fleets
- a complete CLI and local API
- no ads and no telemetry by default
- open, auditable code
- clear per-instance resource budgets

This is a judgment from a limited survey, not proof that nobody does it. Try each competitor for a week before building.

---

## 3. Who it is for

Pick a primary user. "Everyone" produces a weak product.

| Persona | Needs | Priority |
|---|---|---|
| **App developer / QA engineer** | Many Android configurations, scripting, snapshots, logs, CI | **Primary** |
| **Automation builder** | Stable API, headless mode, scheduling | Primary |
| **Power user with several accounts** | Cloning, groups, input sync, low RAM | Secondary |
| **Casual gamer** | One click, keymapping, high FPS | Later |

Why developers first: they tolerate missing Google services, file good bug reports, and will pay for reliability. Gamers expect Play Store, ARM games and anti-cheat acceptance on day one, which are the three hardest problems.

---

## 4. Hard constraints to accept first

Read this before writing code. These decide what the product can be.

### 4.1 "Written in Rust" will not mean 100% Rust

The host app, orchestration and virtual machine monitor can be Rust. The Android guest, the Linux kernel, the graphics translation library (gfxstream) and the ARM translator are C and C++. Promise "Rust core", not "pure Rust".

### 4.2 Do not write a VMM from scratch

Use **crosvm**, a virtual machine monitor written in Rust that supports Windows through the Windows Hypervisor Platform (WHPX) and implements virtio devices. Fork it, keep your patches small, and upstream what you can.

Caveats to verify in a prototype:

- Linux is its main home. Expect real work on the Windows path.
- USB passthrough does nothing on Windows.
- Enabling gfxstream turns off the sandbox for the virtio-gpu device.
- Check which file-sharing, audio and networking backends actually work on Windows before designing around them.

### 4.3 ARM apps on x86 PCs

Many apps ship only ARM native libraries.

| Option | Notes |
|---|---|
| libhoudini (Intel) | Proprietary. Do not bundle without a written licence. |
| libndk_translation (Google) | Proprietary. Same rule. |
| Berberis (AOSP) | Open source, but upstream targets RISC-V, not ARM. |
| **Digitalis** (ARM64 on Berberis) | Apache-2.0, open source, young project. No 32-bit ARM guest claimed; test compatibility yourself. |

**Recommendation:** make the translator a swappable component. Start with x86_64-native apps, evaluate Digitalis, and negotiate a commercial translator if the business needs it.

### 4.4 Google Play services

- Google Mobile Services (GMS) cannot simply be copied into your image. Ship **AOSP** unless you obtain a licence.
- microG is a possible optional add-on. It is not equivalent and many apps will notice.
- Google's `MEETS_VIRTUAL_INTEGRITY` verdict is currently limited to Google Play Games on PC. Assume banking apps, some streaming apps and some games will refuse to run.
- Say this on the download page. Hidden limits destroy trust.

### 4.5 No detection evasion

Do not make "undetectable by anti-cheat" or integrity spoofing a feature. It invites bans for your users, legal trouble for you, and an arms race you will lose. Device profiles for **testing** (screen, locale, sensors) are fine.

---

## 5. Architecture

### 5.1 Process model

```
┌───────────────────────────────────────────────────────────┐
│ hangar-ui  (GUI)            hangar  (CLI)    3rd-party    │
└──────────────┬──────────────────┬───────────────┬─────────┘
               │ named pipe (authenticated)       │ localhost API
┌──────────────▼──────────────────▼───────────────▼─────────┐
│ hangard  (per-user background service)                    │
│  state DB · scheduler · images · snapshots · updates      │
└──────┬────────────────────┬────────────────────┬──────────┘
       │                    │                    │
┌──────▼──────┐      ┌──────▼──────┐      ┌──────▼──────┐
│ VM process 1│      │ VM process 2│      │ VM process N│
│ crosvm fork │      │             │      │             │
│ gpu·net·blk │      │             │      │             │
└──────┬──────┘      └─────────────┘      └─────────────┘
       │
┌──────▼───────────────────────────────────────────────────┐
│ Windows Hypervisor Platform (WHPX) · D3D / Vulkan · WASAPI│
└──────────────────────────────────────────────────────────┘
```

Rules:

- **One process tree per instance.** A crash takes down one instance only.
- **The GUI is disposable.** Closing it never stops instances.
- **The daemon owns state.** GUI and CLI are both clients of the same API.
- **No admin rights at runtime.** Elevate only to enable Windows features at setup.

### 5.2 Cargo workspace

```
hangar/
├── crates/
│   ├── hangar-types     # shared IDs, config, errors, IPC messages
│   ├── hangar-daemon    # lifecycle, scheduler, state
│   ├── hangar-vm        # launches and controls the VMM
│   ├── hangar-host      # Windows APIs (all unsafe code lives here)
│   ├── hangar-image     # base images, overlays, snapshots, integrity
│   ├── hangar-input     # keyboard, mouse, gamepad, mapping, sync
│   ├── hangar-display   # windowing, frame presentation, capture
│   ├── hangar-adb       # ADB client and port management
│   ├── hangar-script    # plugin and script runtime
│   ├── hangar-cli
│   └── hangar-ui
├── guest/               # AOSP device tree, kernel config, guest agent
├── vmm/                 # crosvm fork (pinned)
└── tests/
```

Put `#![forbid(unsafe_code)]` on every crate that does not need it.

### 5.3 Instance state machine

Make illegal transitions impossible, not just unlikely.

```rust
pub enum InstanceState {
    Stopped,
    Queued { position: u32 },
    Booting { stage: BootStage },
    Running { pid: u32, adb_port: u16 },
    Paused,
    Suspending,
    Suspended { snapshot: SnapshotId },
    Stopping { deadline: std::time::Instant },
    Failed { error: InstanceError, log: std::path::PathBuf },
}
```

Persist transitions transactionally. On daemon start, reconcile the database with the processes actually running.

### 5.4 Storage layout

```
%LOCALAPPDATA%\Hangar\
├── images\        # read-only, versioned, hash-verified base images
├── instances\<id>\
│   ├── overlay.qcow2     # this instance's changes only
│   ├── userdata.qcow2
│   ├── instance.toml
│   └── logs\
├── snapshots\
└── state.db
```

### 5.5 Guest image

- Base on a recent AOSP release (Android 16 or newer), x86_64.
- Use virtio drivers: GPU, block, network, input, sound, balloon, vsock where supported.
- Strip unused services to cut boot time and RAM.
- Include a small **guest agent** (it can be Rust) for clipboard, file transfer, health, app list, resolution changes and clean shutdown.
- Publish build scripts so anyone can reproduce the image.
- Offer at least one older Android version for developers, later.

---

## 6. Rust technology stack

| Area | Choice | Alternative |
|---|---|---|
| Async runtime | `tokio` | |
| Windows APIs | `windows` (windows-rs) | `windows-sys` |
| Hypervisor | crosvm's WHPX backend | |
| GUI | **Slint** (check licence terms) | `egui`, `iced`, Tauri |
| Guest display | Native window with D3D11/12 or Vulkan | `wgpu` |
| Config | `serde` + `toml` | |
| Database | `rusqlite` (SQLite, WAL mode) | `redb` |
| CLI | `clap` | |
| IPC | Named pipes with access control lists | |
| HTTP API | `axum` | |
| Errors | `thiserror` in libraries, `anyhow` in binaries | |
| Logging | `tracing` | |
| Scripting | Lua via `mlua` | `rhai` |
| Plugins | WebAssembly via `wasmtime` | |
| Gamepads | `gilrs` | XInput / GameInput directly |
| Audio | WASAPI | `cpal` |
| Installer | `cargo-wix` (MSI) | MSIX |
| Supply chain | `cargo-deny`, `cargo-audit`, `cargo-vet` | |

**Key design point:** never push guest frames through the GUI toolkit. Give each instance its own swap chain so the manager UI cannot slow a game down.

---

## 7. Instance manager

This is where the product can be clearly better.

### 7.1 Essentials

- Create, start, stop, restart, pause, suspend, delete
- Clone (linked clone by default, full clone optional)
- Rename, tag, group, search, filter, sort
- Multi-select bulk actions
- Per-instance CPU, RAM, resolution, DPI, FPS cap, renderer
- Import and export as a single portable file
- Recycle bin for deleted instances, with a retention period

### 7.2 Advanced

- **Templates:** "Pixel-like phone", "Low-RAM device", "10-inch tablet".
- **Start queue:** staggered boots based on free RAM and disk load.
- **Resource budgets:** per group, enforced with Windows Job Objects.
- **Background mode:** lower FPS, CPU priority and memory for unfocused instances.
- **Headless mode:** no window, no display rendering cost.
- **Live wall:** low-frame-rate thumbnails of all instances, click to focus.
- **Snapshot tree:** named restore points with branching.
- **Scheduling:** start or stop groups at set times.
- **Admission control:** warn before a launch would push the PC into swapping.
- **Window layouts:** grid, cascade, per-monitor, saved arrangements.
- **Input synchronizer:** send one input stream to many instances, with a very visible "sync is on" indicator. Tell users that game terms may forbid it.

### 7.3 Fleet file

The signature feature. A fleet is described in a file, kept in Git, and applied with one command.

```toml
# fleet.toml
[fleet]
name = "checkout-tests"
image = "aosp-16@sha256:<digest>"

[defaults]
cpus = 2
memory_mb = 2048
display = { width = 1080, height = 2400, dpi = 420, fps = 60 }

[[instance]]
name = "en-phone"
locale = "en-US"

[[instance]]
name = "ar-phone"
locale = "ar-DZ"

[[instance]]
name = "tablet"
display = { width = 2560, height = 1600, dpi = 320, fps = 60 }

[provision]
install = ["app-debug.apk"]
run = ["scripts/login.lua"]
```

```powershell
hangar up fleet.toml       # create or update to match the file
hangar ps                  # status and resource use
hangar exec ar-phone -- getprop ro.product.locale
hangar snapshot checkout-tests clean
hangar reset checkout-tests clean
hangar down checkout-tests
```

---

## 8. Emulator features

### Display and graphics
- GPU acceleration through gfxstream over virtio-gpu
- Vulkan and OpenGL ES, with a software fallback
- Any resolution, rotation, multi-monitor, correct high-DPI scaling
- FPS cap, VSync options, on-screen performance overlay

### Input
- Visual keymapping editor with drag-and-drop
- Profiles per app, stored as readable files that users can share
- True multi-touch synthesis, mouse look, gamepad with dead-zone tuning
- Full Unicode and IME support, including right-to-left languages
- Macro recorder that produces an editable script

### Device simulation (for testing)
- GPS location and routes
- Network conditions: latency, loss, bandwidth, offline
- Battery level and charging state
- Accelerometer, gyroscope, orientation
- Camera from webcam, image or video file
- Phone calls and SMS where the guest supports it

### Integration with Windows
- Drag and drop APK, split APK and XAPK install
- Shared folder, limited to what the user chose
- Clipboard sync, per instance, off switch included
- Desktop shortcuts that launch straight into an app
- Screenshots and hardware-encoded screen recording

### Developer tools
- ADB with automatic, stable port assignment
- Live logcat viewer with filters
- File explorer
- Per-instance CPU, memory, disk and network graphs
- One-click bug report bundle, with private data redacted and previewable

---

## 9. What puts it above the rest

Ranked by value compared with difficulty.

| # | Differentiator | Why it matters | Difficulty |
|---|---|---|---|
| 1 | **Fleet-as-code** | Reproducible setups, shareable and reviewable | Medium |
| 2 | **Complete CLI and API** | Everything scriptable; fits CI | Medium |
| 3 | **Zero ads, no bundleware, telemetry off** | Immediate trust | Low (business discipline) |
| 4 | **`hangar doctor`** | Fixes the worst part of emulators: setup failures | Low |
| 5 | **Safe updates with rollback** | Instances never break after an update | Medium |
| 6 | **Visible resource budgets** | "You can run 6 more instances" | Medium |
| 7 | **Reliable snapshots and linked clones** | Fast reset, small disk use | Medium to high |
| 8 | **Warm fork** | Clone a running, booted instance in seconds | **High, research risk** |
| 9 | **Shared memory between instances** | Much higher instance density | **High, research risk** |
| 10 | **Plugin system with permissions** | Community growth without giving plugins full access | Medium |
| 11 | **AI agent interface** | Screen, UI tree and input tools for test agents, with user approval | Medium |
| 12 | **Accessibility and languages** | Keyboard-only use, screen readers, Arabic and French UI | Low to medium |

### Warm fork, the headline bet

1. Boot a "golden" instance once and set it up.
2. Save its memory and device state.
3. Start each clone by mapping that memory **copy-on-write**, so unchanged pages can stay shared.
4. Give each clone a disk overlay, new identifiers and fresh entropy and clock.

This could cut both launch time and RAM sharply. It is **unproven here**: prototype it on WHPX before advertising it. Watch for GPU state, which is hard to snapshot, and for duplicated secrets or network identity in clones.

### `hangar doctor`

Checks and explains, in plain language:

- CPU virtualization disabled in firmware
- Windows Hypervisor Platform not enabled
- Old or unsupported GPU driver
- Low disk space or slow disk
- Antivirus locking image files
- Port conflicts
- Laptop using the wrong GPU

Each failure gets one clear fix.

---

## 10. Performance

### Targets (on a 6-core, 16 GB, SSD, mid-range GPU PC)

| Metric | Target |
|---|---|
| Cold boot to home screen | under 15 s |
| Resume from snapshot | under 3 s |
| Idle instance CPU | under 2% of the host |
| Light instance RAM | 1.5 to 2 GB |
| Added input latency | under one frame (16.7 ms) |
| Manager UI memory | under 100 MB |
| Manager cold start | under 1 s |
| New linked clone disk use | under 200 MB |

### Techniques
- Paravirtual devices everywhere; avoid emulated legacy hardware
- Memory ballooning to return unused RAM
- Zero-copy or minimal-copy frame path
- Disk TRIM and overlay compaction
- Lower timer wakeups in idle guests
- Efficiency mode for background instances
- A public benchmark suite, run on every release

**Capacity rule of thumb:** instances ≈ (host RAM − 6 GB) ÷ RAM per instance. A 16 GB PC with 2 GB instances fits about five. Measure and show the real figure in the app.

---

## 11. Security, privacy and trust

Android apps in the emulator are untrusted code.

- Isolate each VM process with restricted tokens and Job Objects where possible.
- Treat every byte from the guest as hostile. **Fuzz** virtio devices and IPC parsers.
- Bind ADB and the API to `127.0.0.1` only. Require a token for the API.
- Block web pages from calling the local API (check `Origin` and `Host`).
- Shared folders are off by default and never include the whole drive.
- Sign every binary, installer, image and update. Verify before use.
- Publish a software bill of materials and aim for reproducible builds.
- Telemetry is opt-in. Show exactly what would be sent.
- Publish a security policy and a private reporting address.

Rust removes many memory bugs. It does not remove logic bugs, `unsafe` mistakes, or flaws in the C++ parts.

---

## 12. UX design

### First run
1. Run the doctor checks.
2. Enable required Windows features, with a plain explanation.
3. Download a verified image with resumable progress.
4. Create the first instance.
5. Reach the Android home screen with no account and no advertising.

### Main window

```
┌─────────────┬───────────────────────────────────────────────┐
│ Instances   │ [+ New] [Start] [Stop] [Clone]     [Search]   │
│ Groups      ├───────────────────────────────────────────────┤
│ Templates   │ ● en-phone     Running   1.8 GB   3%   60fps  │
│ Snapshots   │ ● ar-phone     Running   1.7 GB   1%   30fps  │
│ Scripts     │ ○ tablet       Stopped   --       --   --     │
│ Images      ├───────────────────────────────────────────────┤
│ Settings    │ Host: RAM 9.4/16 GB · room for about 3 more   │
└─────────────┴───────────────────────────────────────────────┘
```

### Principles
- Sensible defaults; advanced settings tucked away
- Every error says what happened and what to do
- Long actions show progress and can be cancelled
- Destructive actions can be undone where possible
- Command palette (`Ctrl+K`)
- Light and dark themes

---

## 13. Automation and API

- **CLI:** stable commands, `--json` output, meaningful exit codes
- **Local API:** versioned (`/v1`), event stream for state changes, OpenAPI document
- **SDKs:** Rust and Python first
- **CI:** headless runner, deterministic reset between tests
- **Compatibility:** standard ADB, so Android Studio, Appium, Maestro and scrcpy-style tools work
- **Plugins:** declare permissions such as `input`, `screen`, `network`; user approves them

Example:

```http
POST /v1/instances/ar-phone/start
Authorization: Bearer <token>
```

---

## 14. Testing and quality

| Layer | What |
|---|---|
| Unit | Config parsing, state machine, scheduler |
| Property | Random lifecycle sequences never corrupt state |
| Fuzz | IPC, image formats, virtio devices |
| Integration | Boot real images on real hardware |
| Compatibility | A fixed list of apps, results published per release |
| GPU matrix | Intel, AMD, NVIDIA, laptops with two GPUs |
| Chaos | Kill processes, fill the disk, sleep and resume the PC |
| Soak | Ten or more instances for 72 hours |
| Upgrade | Instances from every prior release still boot |

Android's Compatibility Test Suite (CTS) is a useful measure of guest correctness, even without certification.

---

## 15. Roadmap

Move on only when the exit test passes.

| Phase | Build | Exit test |
|---|---|---|
| **0. Spikes** | Boot Android on crosvm/WHPX; gfxstream on three GPU vendors; snapshot prototype | Home screen, accelerated, on all three |
| **1. Single instance** | Display, input, audio, network, ADB, installer | Daily use for a week without a crash |
| **2. Manager** | Daemon, CLI, GUI, linked clones, doctor | Five instances stable for 24 hours |
| **3. Fleet** | Fleet files, snapshots, API, headless | Runs a real team's test suite |
| **4. Density** | Ballooning, background mode, warm fork if viable | Published benchmarks beat your earlier baseline |
| **5. Compatibility** | ARM translation, keymapping, gamepad | Published app compatibility list |
| **6. Ecosystem** | Plugins, shared profiles, Windows on Arm | External contributors shipping plugins |

**Phase 0 decides everything.** If graphics or WHPX fail there, change the plan before building any UI.

### Smallest useful first release
- One AOSP image
- Create, start, stop, linked clone, delete
- CLI plus a simple GUI
- ADB, APK drag and drop
- `doctor`
- Signed installer

---

## 16. Risks

| Risk | Impact | Response |
|---|---|---|
| Graphics bugs across drivers | Black screens, bad reviews | Test matrix, software fallback, renderer switch |
| ARM translation gaps or licensing | Apps will not run | Swappable translator, honest compatibility list |
| No Google Play | Limits consumer appeal | Target developers first |
| WHPX limits or performance | Core design at risk | Prove it in Phase 0 |
| Fork drifts from crosvm | Growing maintenance | Small patches, regular merges, upstreaming |
| AOSP maintenance load | Security patches fall behind | Automate image builds and updates |
| Scope too large | Never ships | Hold to the smallest first release |
| Abuse (bot farms, fraud) | Reputation and legal exposure | Clear terms, no evasion features |

This is a large systems project. It needs skills in virtualization, AOSP builds, graphics, Windows and UI. A solo developer should consider a narrower first product: **a Rust fleet manager for the official Android Emulator**, then replace the engine later. Check Google's SDK terms first, and have users install the SDK themselves.

---

## 17. Business model and licensing

**Suggested model: open core**

- **Free:** emulator, manager, CLI, unlimited local instances
- **Paid:** team fleet sharing, remote hosts, audit logs, priority support

Avoid ads and affiliate installs. They destroy the main advantage.

**Licences to review with a lawyer:**

- crosvm and AOSP components (mostly permissive, per file)
- Linux kernel (GPLv2: publish your kernel source)
- gfxstream, FFmpeg or codecs
- GUI toolkit licence
- ADB binaries (building from AOSP source differs from redistributing SDK downloads)
- Trademarks: do not put "Android" in the product name

---

## 18. Launch checklist

- [ ] Clean install and uninstall on a fresh Windows 11 PC
- [ ] Works on Windows Home
- [ ] Coexists with WSL 2 and Docker Desktop
- [ ] Signed installer and binaries
- [ ] Update and rollback tested
- [ ] Sleep, resume and GPU driver reset handled
- [ ] Non-English usernames and paths work
- [ ] Offline use works after setup
- [ ] Limitations page published (Play services, ARM, integrity)
- [ ] Privacy and security policies published
- [ ] Benchmarks reproducible by others

---

## 19. Sources

- crosvm documentation: https://crosvm.dev/doc/crosvm/
- crosvm feature flags: https://crosvm.dev/doc/crosvm_direct/index.html
- Berberis: https://android.googlesource.com/platform/frameworks/libs/binary_translation
- Digitalis: https://github.com/DigitalisX64
- Play Integrity verdicts: https://developer.android.com/google/play/integrity/setup
- Integrity and PC emulators (third-party): https://tech-insider.org/best-android-emulator-for-pc-play-integrity-ban-risk-2026/
- Multi-instance comparison (third-party): https://tech-insider.org/android-emulator-multi-instance-pc-bluestacks-mumu-ldplayer-memu-gameloop/
- Emulator roundup (third-party): https://forgepc.co.uk/picks/best-android-emulators-pc-2026
- ARM translator redistribution notes (community project): https://github.com/Artleboss2/Veyra
