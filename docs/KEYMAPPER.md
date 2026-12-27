# Controls, Keymapper & Gamepads

AndroPlay's input system (`androplay-input`) uses **resolution-independent normalized coordinates** (`NormPos { x, y }` in `0.0..=1.0`) so a single profile scales across `720×1280`, `1080×1920`, `1440×2560`, or `16:9` landscape displays.

## Supported Node Types (`KeyBindNode`)
- **`WasdJoystick`**: Maps 4 directional keys (**WASD** or **ZQSD** presets via one click) to an 8-way normalized virtual joystick centered at `(x, y)` with `radius`. Uses `ContinuousJoystickTracker` for smooth `DOWN`/`MOVE`/`UP` drag streaming.
- **`Tap`**: Maps a single key to a screen tap coordinate.
- **`Swipe`**: Maps a key to a timed swipe from `start` to `end` (`duration_ms`).
- **`SkillShot`**: Origin + max cast radius for directional abilities.
- **`AimPan`**: Toggle key + sensitivity + screen anchor.

## Xbox / XInput Gamepad Support
- Polls connected XInput controllers (`P1`–`P4`) with radial stick deadzone (`0.00..=0.45`), left-stick-to-WASD mapping, and per-button bindings (`GamepadBind`).

## Macro Sequences (`MacroSequence`)
Each macro has a `name`, `trigger_key`, `repeat_count`, and ordered `MacroStep` items:
- `Tap { pos }`
- `Swipe { start, end, duration_ms }`
- `KeyPress { key }`
- `Wait { ms }`

## Live Input Engine (`KeymapperEngine`)
1. Capture a screen thumbnail (or boot an instance) so **Controls** overlays bindings directly over your game screen, with automatic joystick overlap warnings.
2. Click **Controls: Off** in the **Controls** tab (`Ctrl+2`) to start the 60 Hz or 120 Hz `KeymapperEngine` using `PersistentAdbShellDispatcher` (`input motionevent`) and optional multi-device Sync-Input (`start_multi`).
3. Profiles are stored under `%LOCALAPPDATA%\AndroPlay\profiles\` and can be cloned, imported, or exported as TOML/JSON.

## Built-in Archero 2 Profile (`com.xq.archeroii`)
Export via CLI:
```powershell
.\target\release\androplay-cli.exe keymap-export .\archero2.toml --game archero2
```
