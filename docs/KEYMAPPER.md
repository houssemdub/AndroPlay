# Keymapper & Macros

AndroPlay's input system (`androplay-input`) uses **resolution-independent normalized coordinates** (`NormPos { x, y }` in `0.0..=1.0`) so a single profile works at `720×1280`, `1080×1920`, or `1440×2560`.

## Supported Node Types (`KeyBindNode`)
- **`WasdJoystick`**: Maps 4 directional keys (default `W`, `A`, `S`, `D`) to an 8-way normalized virtual joystick centered at `(x, y)` with `radius`.
- **`Tap`**: Maps a single key to a screen tap coordinate.
- **`Swipe`**: Maps a key to a timed swipe from `start` to `end` (`duration_ms`).
- **`SkillShot`**: Origin + max cast radius for directional abilities.
- **`AimPan`**: Toggle key + sensitivity + screen anchor.

## Macro Sequences (`MacroSequence`)
Each macro has a `name`, `trigger_key`, `repeat_count`, and ordered `MacroStep` items:
- `Tap { pos }`
- `Swipe { start, end, duration_ms }`
- `KeyPress { key }`
- `Wait { ms }`

## Live Keymapper (`KeymapperEngine`)
1. Select an active ADB device in **Instances** (or **Keymapper**).
2. Click **Enable Live Keymapper** to start the ~60 Hz `GetAsyncKeyState` polling thread.
3. Tap, swipe, and macro triggers fire on key-down edges (holding a key will not spam); WASD updates emit directional joystick swipes on direction changes.

## Built-in Archero 2 Profile (`com.xq.archeroii`)
Export via CLI:
```powershell
.\target\release\androplay-cli.exe keymap-export .\archero2.toml --game archero2
```
