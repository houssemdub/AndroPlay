# CLI Reference (`androplay-cli.exe`)

`androplay-cli.exe` provides scriptable control over hardware probing, instance management, launch plans, ADB APK installs, and keymap exports.

## Commands

### `probe`
Inspects host CPU, RAM, GPU, monitor refresh rate, WHPX support, and discovered runtimes.
```powershell
androplay-cli.exe probe
androplay-cli.exe probe --json
```

### `list`
Lists all configured instances in `%LOCALAPPDATA%\AndroPlay\config.toml`.
```powershell
androplay-cli.exe list
androplay-cli.exe list --json
```

### `doctor`
Runs pre-flight system diagnostics (WHPX, DXGI GPU, disk space, runtimes, ADB port `5037`, RAM headroom, and AVD `gltransport`/VSync smoothness checks).
```powershell
androplay-cli.exe doctor
androplay-cli.exe doctor --json
```

### `ps`
Lists connected/running ADB devices.
```powershell
androplay-cli.exe ps
androplay-cli.exe ps --json
```

### `stop`
Stops a running emulator instance by name, UUID, ADB serial, or `all`.
```powershell
androplay-cli.exe stop "Gaming_Portrait_1"
androplay-cli.exe stop all
```

### `snapshot`
Manages AVD snapshots on a running emulator instance.
```powershell
androplay-cli.exe snapshot list
androplay-cli.exe snapshot save clean-state
androplay-cli.exe snapshot load clean-state
androplay-cli.exe snapshot delete clean-state
```

### `up` / `down`
Provisions or removes a declarative `fleet.toml` fleet.
```powershell
androplay-cli.exe up .\fleet.toml
androplay-cli.exe down .\fleet.toml
```

### `create`
Creates a new instance profile.
```powershell
androplay-cli.exe create "Gaming_Portrait_1" `
  --backend android-sdk `
  --gpu vulkan `
  --cores 6 `
  --ram 8192 `
  --width 1080 `
  --height 1920 `
  --dpi 420 `
  --fps 165
```

### `clone`
Clones an existing instance by name or UUID.
```powershell
androplay-cli.exe clone "Gaming_Portrait_1" "Gaming_Portrait_2"
```

### `plan`
Prints the exact `LaunchPlan` (executable, arguments, environment) and generated AVD `config.ini` without launching.
```powershell
androplay-cli.exe plan "Gaming_Portrait_1"
```

### `start`
Launches an instance and applies configured CPU affinity/priority tuning.
```powershell
androplay-cli.exe start "Gaming_Portrait_1"
```

### `install-apk`
Installs an APK onto a connected ADB device.
```powershell
androplay-cli.exe install-apk .\game.apk --serial emulator-5554
```

### `optimize-app`
Runs ART `speed-profile` AOT compilation on an installed Android package (`cmd package compile -m speed-profile -f <package>`) to eliminate in-game DEX/JIT stutter.
```powershell
androplay-cli.exe optimize-app com.habby.archero2
androplay-cli.exe optimize-app com.habby.archero2 --serial emulator-5554
```

### `bench`
Samples live in-game frame pacing (`jank %`, `p50`/`p90`/`p95`/`p99` ms) via `dumpsys gfxinfo` and prints a smoothness verdict.
```powershell
androplay-cli.exe bench com.habby.archero2 --seconds 15
androplay-cli.exe bench com.habby.archero2 --serial 127.0.0.1:5555 --json
```

### `keymap-export`
Exports the default keymap profile (`.toml` or `.json` based on extension).
```powershell
androplay-cli.exe keymap-export .\archero2.toml --game archero2
```

### `store`
Manages app repositories, searches catalogs, and installs APKs/XAPKs via ADB.
```powershell
androplay-cli.exe store list-repos
androplay-cli.exe store add-repo "Custom Repo" json https://example.com/catalog.json
androplay-cli.exe store search "archero" --refresh
androplay-cli.exe store install https://example.com/game.xapk --serial emulator-5554
```

### `update`
Checks GitHub Releases for a newer AndroPlay version, verifies SHA-256, and launches the `.msi` installer.
```powershell
androplay-cli.exe update check
androplay-cli.exe update check --json
androplay-cli.exe update install --yes
```

### `create-bridge`
Creates a Windows TAP network bridge adapter (installing OpenVPN TAP-Windows via `winget` if `tapctl.exe` is not yet present).
```powershell
androplay-cli.exe create-bridge
androplay-cli.exe create-bridge --name "AndroPlay-TAP"
```

### `setup-blissos`
Autonomously installs QEMU (if missing), discovers and downloads the latest official BlissOS 16 x86_64 GApps `.iso` with SHA-256 verification, creates a sparse QCOW2 virtual disk, and saves a ready-to-launch `QemuWhpx` instance to `config.toml`.
```powershell
androplay-cli.exe setup-blissos
androplay-cli.exe setup-blissos --name "BlissOS Gaming" --disk-gb 64
```
