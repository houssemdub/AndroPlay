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
2. Click **Controls: Off** in the **Controls** tab (`Ctrl+2`) to start the 30–120 Hz fixed-rate `KeymapperEngine` using a non-blocking, move-coalescing `PersistentAdbShellDispatcher` worker (`input motionevent`, `pc_key_to_android_keycode`) and optional multi-device Sync-Input (`start_multi`).
3. Macros execute via a non-blocking `ActiveMacro` deadline state machine so `MacroStep::Wait` never stalls WASD/gamepad polling, and stopping the engine automatically releases any active virtual joystick touches.
4. Profiles are stored under `%LOCALAPPDATA%\AndroPlay\profiles\` and can be cloned, imported, or exported as TOML/JSON.

## Host-to-Guest Clipboard Paste (QEMU / BlissOS)
Because QEMU SDL has no native Android clipboard daemon, AndroPlay bridges the Windows host clipboard to running `QemuWhpx` instances via ADB (`input text`):
- Press **`Ctrl+V`** inside the QEMU window after copying text on Windows to paste newly copied host text (uses `GetClipboardSequenceNumber()` so guest-copied text never double-pastes).
- Press **`Ctrl+Alt+V`** inside QEMU to force-paste the current Windows clipboard again (avoids `Ctrl+Shift` keyboard-layout switchers).
- Or click **Paste clipboard** in the **Instances** Overview panel.

## Built-in Archero 2 Profile (`com.xq.archeroii`)
Export via CLI:
```powershell
.\target\release\androplay-cli.exe keymap-export .\archero2.toml --game archero2
```
