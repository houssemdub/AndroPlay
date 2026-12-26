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

### `keymap-export`
Exports the default keymap profile (`.toml` or `.json` based on extension).
```powershell
androplay-cli.exe keymap-export .\archero2.toml --game archero2
```
