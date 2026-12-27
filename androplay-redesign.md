# AndroPlay redesign: remove the slop, keep the power

Based on eight screenshots of v0.1. I have not seen the code, the running game window, or any hover, focus or error states.

---

## 1. The verdict

The base is good: real system checks, a visual keymapper, fleet import, per-instance tuning. The problem is that every feature is shown at once, with equal weight, in the language of the code.

It reads as generated because of:

- Bracket tags on every panel: `[CPU]`, `[DXGI]`, `[SPOOF]`, `[QUAL]`, `[BIN]`, `[PREV]`
- Near-black background with one bright mint accent
- Everything boxed, with the same rounded border
- ALL CAPS labels (`NAVIGATION`, `STOPPED`, `STORED ACCOUNTS`)
- Monospace used for decoration
- Strings chained with `·`
- Subtitles full of system words ("Harness full DXGI GPU hardware...")

**The one idea for the redesign:** *the games are the interface.* The app is quiet and neutral. Colour and imagery come from your instances' actual screens.

---

## 2. Fix these first

These are bugs and risks, not taste.

### P0: broken or risky

| # | Where | Problem | Fix |
|---|---|---|---|
| 1 | Tuning vs Graphics | `Gaming_Dub` has VSync **on** in Tuning and **off** in Graphics | One setting, one place, one source of truth |
| 2 | Tuning vs Graphics | GPU renderer shows `Adreno (TM) 750` in one and `None (Native)` in the other | Same as above |
| 3 | Tuning, Keymapper, Themes | Slider rails are invisible; only a floating circle shows | Give rails a visible fill and show the filled part |
| 4 | Keymapper, right panel | "Movement Joystick" is unreadable (about 1.15:1 contrast) | Never style read-only values as near-invisible |
| 5 | Keymapper, right panel | Content is cut off on the right and bottom | Fixed-width inspector with its own scroll |
| 6 | Themes | "Surface" colour swatch is invisible | Give every swatch an outline |
| 7 | Runtimes | crosvm path points inside **Google Play Games** | Do not run another product's binary. An update can break you, and its terms may forbid it. Build and ship your own |
| 8 | Accounts | Stores Google passwords and types them in over ADB | Remove it (see below) |
| 9 | Tuning, Graphics | Device spoofing, GPU spoofing, "New Android ID" | Remove or limit (see below) |
| 10 | Instances | "+ WSA Bridge" | Microsoft has ended support for Windows Subsystem for Android. Remove it |

**About passwords.** DPAPI protects the file from other Windows users, not from other programs running as you. Typing a password through `adb shell input text` can also expose it to process listings and logs. "Copy Password" puts it on the clipboard. Let people sign in once inside Android, then clone or snapshot that instance. Store no password at all, and delete the ones already saved.

**About spoofing.** Randomised Android IDs, fake device and GPU names, and automatic sign-in together look like account farming to anti-abuse systems. Your users can lose accounts. Keep honest **test profiles** (screen size, DPI, locale) and drop the identity faking.

### P1: confusing

| Problem | Fix |
|---|---|
| `Gaming_Dub` appears twice (big card and list row) | One list. Details live in a side panel |
| Five creation buttons in a row | One **New instance** button that opens a choice |
| Delete sits at the top, acting on an unseen selection | Move into each instance's `…` menu, with undo |
| `~2 slots` | "Room for 2 more" |
| `▲ 60 Hz` in amber, unexplained | Show only when it matters: "Your screen is 60 Hz, so 165 FPS won't be visible" |
| `ADB: 0` in the header | Move to Diagnostics |
| "Boost Network (ADB)" | Say exactly what it changes, or remove it |
| "Spoof: ASUS ASUS_AI2401_A" on the main card | Remove |
| Log says `14P/20L cores` | "14 cores, 20 threads" (`P` reads as performance cores) |
| Store: every app has **Launch**, installed or not | **Install** first, then **Open** |
| "Game & App Store" lists F-Droid utilities alphabetically | Call it **Apps**. Show installed apps and drop-to-install first |
| Checkboxes look like radio buttons | Square boxes, 4 px radius |

**Also check every graphics control.** Screenshots cannot show whether MSAA, anisotropic filtering, render scale or ASTC decoding actually reach each backend. Any control with no effect must be hidden or disabled with a reason.

---

## 3. New structure

Eight sections become four.

| Now | Becomes |
|---|---|
| Instances | **Instances** (home) |
| Tuning, Graphics | Tabs inside an instance's settings |
| Keymapper | **Controls** |
| Store | **Apps** |
| Accounts | Removed |
| Themes | Settings → Appearance (System, Light, Dark) |
| Runtimes & Logs | Settings → Diagnostics, surfaced only when something fails |

Also remove the CPU graph from the sidebar, the FPS HUD toggle from themes, and the theme editor. A theme studio in v0.1 costs effort that the emulator needs.

---

## 4. Design system

### Colour

Neutral graphite. Colour means **state**, not decoration.

| Token | Hex | Use |
|---|---|---|
| `bg` | `#1B1C1F` | Window |
| `surface` | `#25272B` | Panels, menus |
| `raised` | `#2F3237` | Hover, selected row |
| `outline` | `#7D828C` | Input borders, slider rails |
| `text` | `#ECEDEF` | Main text |
| `muted` | `#A9ADB5` | Secondary text |
| `running` | `#5BC98C` | Running only |
| `warn` | `#E2A93B` | Needs attention |
| `danger` | `#F0807A` | Failed, destructive |
| `focus` | `#8AB0FF` | Focus ring, selection |

**Primary button:** `#ECEDEF` fill with `#17181B` text. One per screen.

All text colours above reach at least 4.5:1 on all three backgrounds. `outline` is for shapes, not text.

### Type

- **Segoe UI Variable** for the interface. This is a Windows tool and should feel native.
- **Cascadia Mono** only for things people copy: paths, package names, logs.
- Sizes: 20 (page title), 15 (item name), 13 (body), 12 (secondary).
- Sentence case everywhere. No all caps.

### Shape and space

- Spacing scale: 4, 8, 12, 16, 24, 32.
- Radius: 4 for inputs and checkboxes, 8 for panels, 0 for list rows.
- Separate with space first, a divider second, a box last.
- Never put a box inside a box inside a box.

### Motion

Only in response to the user: menu open, boot progress, save confirmed. Respect the Windows "animation effects" setting.

---

## 5. Screens

### Instances

```
┌──────────┬─────────────────────────────────────────┬────────────────────┐
│Instances │ Instances            [Search] [New ▾]   │ Gaming_Dub         │
│Controls  │                                         │ Stopped            │
│Apps      │ ┌────┐ Gaming_Dub               [Play]  │                    │
│          │ │scrn│ Portrait, 60 FPS            …    │ [     Play      ]  │
│          │ └────┘                                  │                    │
│          │ ┌────┐ Gaming_Portrait_1        [Play]  │ 6 cores, 8 GB      │
│          │ │scrn│ Portrait, 165 FPS           …    │ 1080 × 1920        │
│          │ └────┘                                  │ Last used yesterday│
│          │ ┌────┐ iDroperex 3              [Play]  │                    │
│Settings  │ │scrn│ Portrait, 165 FPS           …    │ Settings           │
│          │ └────┘                                  │ Snapshots          │
│          ├─────────────────────────────────────────┤ Install APK        │
│          │ 22 GB RAM free. Room for 2 more.        │                    │
└──────────┴─────────────────────────────────────────┴────────────────────┘
```

- The thumbnail is the **last real screen**, at its true aspect ratio. This is the signature element.
- A running instance shows a green dot, the word "Running", memory use, and **Stop**.
- Double-click plays. `Enter` plays. `F2` renames.
- Bulk actions appear only after selecting two or more.

### Instance settings

```
Gaming_Dub
[Performance]  [Display]  [Graphics]  [Device]

Preset   (•) Balanced   ( ) Low latency   ( ) Many instances   ( ) Custom

CPU cores      ━━━━━━●────────   6   of 20 threads
Memory         ━━━━●──────────   8 GB   leaves 14 GB free

▸ Advanced  (core pinning, renderer, shader cache)

                                Applies next launch.  [Discard] [Save]
```

- Presets come first. Raw values sit under **Advanced**.
- Each slider shows its cost ("leaves 14 GB free").
- Say when a change needs a restart.
- One save behaviour across the app. Remove the header **Save** button.

### Controls

```
┌──────────┬────────────────────────────┬───────────────────┐
│ Profiles │ [Add ▾] [Test]             │ Selected: Skill 1 │
│ Archero 2│  ┌──────────────┐          │ Key      [ Q ]    │
│ Shooter  │  │ live game    │          │ Gamepad  [ A ]    │
│ MOBA     │  │ screenshot   │          │ Type     Tap      │
│          │  │   (Q)  (E)   │          │                   │
│          │  └──────────────┘          │ [Remove]          │
└──────────┴────────────────────────────┴───────────────────┘
```

- **Draw controls over a real screenshot of the game.** A blank grid is guesswork.
- Click the canvas, press a key, done.
- Warn when controls overlap: "Space sits inside the movement stick."
- Keep the ZQSD preset and detect the keyboard layout to suggest it.
- Show gamepad settings only when a gamepad is connected.

### The game window

This matters more than every screen above.

- Opens at the right aspect ratio and remembers its position
- Thin side toolbar: controls on/off, screenshot, volume, rotate, full screen, more
- `F11` full screen; a documented key releases the mouse
- Controls editor opens **over the running game**
- Boot shows real stages: "Starting Android", "Loading apps"
- Closing the window asks once whether to stop or keep running

### First run

1. Check the PC. Show only what needs action.
2. Download the runtime, with size, progress and resume.
3. Create one instance with a recommended preset.
4. Land on the Android home screen.

---

## 6. Words

| Now | Use |
|---|---|
| Launch / Launch App | Play / Open |
| Tune | Settings |
| Enable Live Input Engine | Controls: On / Off |
| Apply Live via ADB | Apply now |
| Golden AVD | Template |
| Sample Frame Times | Measure smoothness |
| Pin Discrete GPU in Windows | Always use the RTX 3080 |
| No ADB devices connected... | Start an instance to see it here |

Errors state what happened and what to do:

> **Couldn't start Gaming_Dub.** Not enough free memory: it needs 8 GB and 5 GB is free. Lower its memory or stop another instance.

---

## 7. How an Android emulator app should be

1. **One click from opening the app to playing.**
2. **The game window is the product.** The manager is a doorway.
3. **Defaults that work.** Detect the PC and choose settings.
4. **Depth on demand.** Power tools exist but stay out of the way.
5. **Honest.** Show real limits, real numbers, and only working switches.
6. **Predictable.** A setting lives in one place.
7. **Safe.** No stored passwords, no hidden network traffic, no ads.
8. **Recoverable.** Snapshots, undo for delete, updates that can roll back.
9. **Light.** The manager should use almost no CPU when idle.
10. **Keyboard friendly.** Full keyboard use and a visible focus ring.

---

## 8. Implementation notes (egui)

The widgets look like **egui**. If so, the round checkboxes likely come from applying the 10 px theme radius to every widget. Starting point (not compiled; field names differ between egui versions, and older ones use `rounding`):

```rust
use egui::{Color32, CornerRadius, Stroke, Visuals};

const BG: Color32 = Color32::from_rgb(0x1B, 0x1C, 0x1F);
const SURFACE: Color32 = Color32::from_rgb(0x25, 0x27, 0x2B);
const RAISED: Color32 = Color32::from_rgb(0x2F, 0x32, 0x37);
const OUTLINE: Color32 = Color32::from_rgb(0x7D, 0x82, 0x8C);
const TEXT: Color32 = Color32::from_rgb(0xEC, 0xED, 0xEF);
const FOCUS: Color32 = Color32::from_rgb(0x8A, 0xB0, 0xFF);

pub fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = BG;
    v.slider_trailing_fill = true;
    v.selection.bg_fill = FOCUS.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, TEXT);

    let w = &mut v.widgets;
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = CornerRadius::same(4);
        s.fg_stroke = Stroke::new(1.0, TEXT);
    }
    w.inactive.bg_fill = OUTLINE; // slider rails and checkbox fill
    w.inactive.weak_bg_fill = SURFACE; // buttons
    w.inactive.bg_stroke = Stroke::new(1.0, OUTLINE);
    w.hovered.weak_bg_fill = RAISED;
    v
}
```

Check checkbox contrast after applying this, since `bg_fill` drives both rails and boxes.

---

## 9. Order of work

1. Fix the P0 table.
2. Apply the colour, type and shape tokens. Delete the bracket tags.
3. Merge the navigation and the duplicated settings.
4. Rebuild the Instances screen with screen thumbnails.
5. Polish the game window.
6. Rebuild Controls over live screenshots.
7. Test with three people who have never seen it: "Install a game and play it." Watch without helping.

---

## 10. Rules for whoever builds it (person or AI agent)

- No bracket tags, eyebrow labels or all caps
- No new colour without a state it represents
- No setting in two places
- No button that does nothing
- No jargon on main screens: ADB, DXGI, AVD, VMM
- No new panel when a line of text will do
- Every screen has an empty state, a loading state and an error state
- Test at 100%, 150% and 200% Windows scaling, and at 1280 × 720
