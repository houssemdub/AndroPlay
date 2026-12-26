//! Game input profiles, normalized screen coordinates, keybind nodes, and macros.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use thiserror::Error;
use uuid::Uuid;

/// Errors that can occur when loading, saving, or serializing a [`GameInputProfile`].
#[derive(Debug, Error)]
pub enum ProfileError {
    /// Underlying filesystem I/O failure.
    #[error("profile I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// TOML serialization failure.
    #[error("TOML serialization error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
    /// TOML deserialization failure.
    #[error("TOML deserialization error: {0}")]
    TomlDeserialize(#[from] toml::de::Error),
    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// Requested profile ID was not found in the library.
    #[error("profile not found: {0}")]
    NotFound(Uuid),
}

/// Physical Xbox/XInput gamepad buttons that can be bound to profile actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GamepadButton {
    /// Face button A (bottom).
    A,
    /// Face button B (right).
    B,
    /// Face button X (left).
    X,
    /// Face button Y (top).
    Y,
    /// Left bumper / shoulder button.
    LB,
    /// Right bumper / shoulder button.
    RB,
    /// Left analog trigger (treated as digital press past threshold).
    LT,
    /// Right analog trigger (treated as digital press past threshold).
    RT,
    /// Directional pad up.
    DPadUp,
    /// Directional pad down.
    DPadDown,
    /// Directional pad left.
    DPadLeft,
    /// Directional pad right.
    DPadRight,
    /// Start / Menu button.
    Start,
    /// Back / View button.
    Back,
    /// Left thumbstick click.
    LeftThumb,
    /// Right thumbstick click.
    RightThumb,
}

impl GamepadButton {
    /// All supported [`GamepadButton`] variants in display order.
    pub const ALL: [Self; 16] = [
        Self::A,
        Self::B,
        Self::X,
        Self::Y,
        Self::LB,
        Self::RB,
        Self::LT,
        Self::RT,
        Self::DPadUp,
        Self::DPadDown,
        Self::DPadLeft,
        Self::DPadRight,
        Self::Start,
        Self::Back,
        Self::LeftThumb,
        Self::RightThumb,
    ];

    /// Returns a short human-readable label for this button.
    pub fn label(&self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::LB => "LB",
            Self::RB => "RB",
            Self::LT => "LT",
            Self::RT => "RT",
            Self::DPadUp => "D-Pad Up",
            Self::DPadDown => "D-Pad Down",
            Self::DPadLeft => "D-Pad Left",
            Self::DPadRight => "D-Pad Right",
            Self::Start => "Start",
            Self::Back => "Back",
            Self::LeftThumb => "L3",
            Self::RightThumb => "R3",
        }
    }
}

/// Maps a physical [`GamepadButton`] to a profile key/tap/swipe/macro trigger key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamepadBind {
    /// Physical gamepad button.
    pub button: GamepadButton,
    /// Target key name in the profile (e.g. `"Q"`, `"Space"`, `"Escape"`).
    pub target_key: String,
    /// Human-readable label for UI overlays.
    pub label: String,
}

/// Resolution-independent normalized screen coordinate in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormPos {
    /// Horizontal position (`0.0` = left edge, `1.0` = right edge).
    pub x: f32,
    /// Vertical position (`0.0` = top edge, `1.0` = bottom edge).
    pub y: f32,
}

impl NormPos {
    /// Creates a new [`NormPos`], clamping `x` and `y` to `0.0..=1.0`.
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
        }
    }

    /// Returns `true` if both `x` and `y` are finite and within `0.0..=1.0`.
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && (0.0..=1.0).contains(&self.x)
            && (0.0..=1.0).contains(&self.y)
    }

    /// Converts this normalized coordinate into pixel coordinates `(x, y)` for a
    /// viewport of `width` by `height` pixels.
    pub fn to_pixels(&self, width: u32, height: u32) -> (u32, u32) {
        let nx = if self.x.is_finite() {
            self.x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ny = if self.y.is_finite() {
            self.y.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = (nx * width as f32).round().clamp(0.0, width as f32) as u32;
        let py = (ny * height as f32).round().clamp(0.0, height as f32) as u32;
        (px, py)
    }
}

/// A single key-to-touch binding in a [`GameInputProfile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KeyBindNode {
    /// Virtual analog joystick driven by four directional keys (e.g. W/A/S/D).
    WasdJoystick {
        /// Key name for moving up.
        up: String,
        /// Key name for moving down.
        down: String,
        /// Key name for moving left.
        left: String,
        /// Key name for moving right.
        right: String,
        /// Normalized center of the virtual joystick.
        center: NormPos,
        /// Normalized throw radius from `center`.
        radius: f32,
    },
    /// Single tap at a normalized screen coordinate.
    Tap {
        /// Trigger key name.
        key: String,
        /// Normalized tap position.
        pos: NormPos,
        /// Human-readable label for UI overlays.
        label: String,
    },
    /// Directional swipe gesture from `start` to `end`.
    Swipe {
        /// Trigger key name.
        key: String,
        /// Normalized swipe start position.
        start: NormPos,
        /// Normalized swipe end position.
        end: NormPos,
        /// Swipe duration in milliseconds.
        duration_ms: u32,
        /// Human-readable label for UI overlays.
        label: String,
    },
    /// Aimed skill shot originating at `origin` with a maximum drag radius.
    SkillShot {
        /// Trigger key name.
        key: String,
        /// Normalized skill button origin.
        origin: NormPos,
        /// Maximum normalized drag radius.
        max_radius: f32,
        /// Human-readable label for UI overlays.
        label: String,
    },
    /// Mouse-look / camera pan toggle anchored at `anchor`.
    AimPan {
        /// Key name that toggles aim-pan mode.
        toggle_key: String,
        /// Pointer sensitivity multiplier.
        sensitivity: f32,
        /// Normalized anchor point on screen.
        anchor: NormPos,
    },
}

/// Quick directional layout presets for virtual movement joysticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementPreset {
    /// Standard QWERTY `W / S / A / D` layout.
    Wasd,
    /// French AZERTY `Z / S / Q / D` layout.
    Zqsd,
    /// Arrow keys `Up / Down / Left / Right` layout.
    Arrows,
}

impl MovementPreset {
    /// Returns `(up, down, left, right)` key names for this movement preset.
    pub const fn keys(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Wasd => ("W", "S", "A", "D"),
            Self::Zqsd => ("Z", "S", "Q", "D"),
            Self::Arrows => ("Up", "Down", "Left", "Right"),
        }
    }
}

/// An individual action step inside a [`MacroSequence`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MacroStep {
    /// Tap at the given normalized coordinate.
    Tap {
        /// Normalized tap position.
        pos: NormPos,
    },
    /// Swipe between two normalized coordinates over `duration_ms`.
    Swipe {
        /// Normalized swipe start position.
        start: NormPos,
        /// Normalized swipe end position.
        end: NormPos,
        /// Swipe duration in milliseconds.
        duration_ms: u32,
    },
    /// Press and release a named key.
    KeyPress {
        /// Key name to press.
        key: String,
    },
    /// Pause execution for `ms` milliseconds.
    Wait {
        /// Delay duration in milliseconds.
        ms: u32,
    },
}

/// A repeatable sequence of [`MacroStep`] actions bound to a trigger key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacroSequence {
    /// Unique identifier for this macro.
    pub id: Uuid,
    /// Human-readable macro name.
    pub name: String,
    /// Key name that triggers execution.
    pub trigger_key: String,
    /// Number of times to repeat the sequence (`1` = run once).
    pub repeat_count: u32,
    /// Ordered list of steps to execute.
    pub steps: Vec<MacroStep>,
}

fn default_polling_hz() -> u32 {
    60
}

fn default_stick_deadzone() -> f32 {
    0.15
}

fn default_aim_sensitivity() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

/// Complete keymapping and macro profile for an Android game package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameInputProfile {
    /// Unique identifier for this profile.
    pub id: Uuid,
    /// Display name of the profile.
    pub name: String,
    /// Android package name (e.g. `com.xq.archeroii`).
    pub package_name: String,
    /// `true` if the game runs in portrait orientation, `false` for landscape.
    pub orientation_portrait: bool,
    /// Key-to-touch bindings.
    pub nodes: Vec<KeyBindNode>,
    /// Automated macro sequences.
    pub macros: Vec<MacroSequence>,
    /// Input polling rate in Hz (clamped to `30..=120` at runtime).
    #[serde(default = "default_polling_hz")]
    pub polling_hz: u32,
    /// Radial deadzone for analog thumbsticks (`0.0..=0.99`).
    #[serde(default = "default_stick_deadzone")]
    pub stick_deadzone: f32,
    /// Aim/camera sensitivity multiplier.
    #[serde(default = "default_aim_sensitivity")]
    pub aim_sensitivity: f32,
    /// Invert vertical aim axis.
    #[serde(default)]
    pub invert_y: bool,
    /// Enable XInput gamepad polling for this profile.
    #[serde(default = "default_true")]
    pub gamepad_enabled: bool,
    /// Map the gamepad left thumbstick to the profile's WASD virtual joystick.
    #[serde(default = "default_true")]
    pub left_stick_to_wasd: bool,
    /// Physical gamepad button mappings to profile target keys.
    #[serde(default)]
    pub gamepad_bindings: Vec<GamepadBind>,
}

impl GameInputProfile {
    /// Serializes this profile to a pretty TOML string.
    pub fn to_toml(&self) -> Result<String, ProfileError> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Deserializes a profile from a TOML string.
    pub fn from_toml(content: &str) -> Result<Self, ProfileError> {
        Ok(toml::from_str(content)?)
    }

    /// Serializes this profile to a pretty JSON string.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes a profile from a JSON string.
    pub fn from_json(content: &str) -> Result<Self, ProfileError> {
        Ok(serde_json::from_str(content)?)
    }

    /// Writes this profile to `path` in TOML format.
    pub fn save_toml(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        let content = self.to_toml()?;
        fs::write(path, content)?;
        Ok(())
    }

    /// Loads a profile from a TOML file at `path`.
    pub fn load_toml(path: impl AsRef<Path>) -> Result<Self, ProfileError> {
        let content = fs::read_to_string(path)?;
        Self::from_toml(&content)
    }

    /// Writes this profile to `path` in JSON format.
    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        let content = self.to_json()?;
        fs::write(path, content)?;
        Ok(())
    }

    /// Loads a profile from a JSON file at `path`.
    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, ProfileError> {
        let content = fs::read_to_string(path)?;
        Self::from_json(&content)
    }

    /// Updates all `WasdJoystick` nodes in this profile to the given [`MovementPreset`].
    pub fn set_movement_preset(&mut self, preset: MovementPreset) {
        let (u, d, l, r) = preset.keys();
        for node in &mut self.nodes {
            if let KeyBindNode::WasdJoystick {
                up,
                down,
                left,
                right,
                ..
            } = node
            {
                *up = u.to_string();
                *down = d.to_string();
                *left = l.to_string();
                *right = r.to_string();
            }
        }
    }
}

/// Returns the built-in default input profile for Archero 2 (`com.xq.archeroii`).
pub fn archero2_default_profile() -> GameInputProfile {
    GameInputProfile {
        id: Uuid::new_v4(),
        name: "Archero 2 Default".to_string(),
        package_name: "com.xq.archeroii".to_string(),
        orientation_portrait: true,
        nodes: vec![
            KeyBindNode::WasdJoystick {
                up: "W".to_string(),
                down: "S".to_string(),
                left: "A".to_string(),
                right: "D".to_string(),
                center: NormPos::new(0.5, 0.78),
                radius: 0.12,
            },
            KeyBindNode::Tap {
                key: "Escape".to_string(),
                pos: NormPos::new(0.92, 0.06),
                label: "Pause".to_string(),
            },
            KeyBindNode::Tap {
                key: "Q".to_string(),
                pos: NormPos::new(0.84, 0.76),
                label: "Skill 1".to_string(),
            },
            KeyBindNode::Tap {
                key: "E".to_string(),
                pos: NormPos::new(0.84, 0.64),
                label: "Ultimate".to_string(),
            },
            KeyBindNode::Swipe {
                key: "Space".to_string(),
                start: NormPos::new(0.5, 0.78),
                end: NormPos::new(0.5, 0.60),
                duration_ms: 80,
                label: "Quick Dodge".to_string(),
            },
        ],
        macros: Vec::new(),
        polling_hz: 60,
        stick_deadzone: 0.15,
        aim_sensitivity: 1.0,
        invert_y: false,
        gamepad_enabled: true,
        left_stick_to_wasd: true,
        gamepad_bindings: vec![
            GamepadBind {
                button: GamepadButton::A,
                target_key: "Q".to_string(),
                label: "Skill 1".to_string(),
            },
            GamepadBind {
                button: GamepadButton::B,
                target_key: "Space".to_string(),
                label: "Quick Dodge".to_string(),
            },
            GamepadBind {
                button: GamepadButton::Y,
                target_key: "E".to_string(),
                label: "Ultimate".to_string(),
            },
            GamepadBind {
                button: GamepadButton::Start,
                target_key: "Escape".to_string(),
                label: "Pause".to_string(),
            },
        ],
    }
}

/// Returns a built-in landscape 16:9 MOBA / Brawl preset with WASD movement and
/// `Q`/`E`/`R`/`Space` ability bindings.
pub fn moba_brawl_preset() -> GameInputProfile {
    GameInputProfile {
        id: Uuid::new_v4(),
        name: "MOBA / Brawl (16:9)".to_string(),
        package_name: "com.androplay.preset.moba".to_string(),
        orientation_portrait: false,
        nodes: vec![
            KeyBindNode::WasdJoystick {
                up: "W".to_string(),
                down: "S".to_string(),
                left: "A".to_string(),
                right: "D".to_string(),
                center: NormPos::new(0.16, 0.74),
                radius: 0.11,
            },
            KeyBindNode::Tap {
                key: "Space".to_string(),
                pos: NormPos::new(0.88, 0.80),
                label: "Basic Attack".to_string(),
            },
            KeyBindNode::Tap {
                key: "Q".to_string(),
                pos: NormPos::new(0.75, 0.82),
                label: "Ability 1".to_string(),
            },
            KeyBindNode::Tap {
                key: "E".to_string(),
                pos: NormPos::new(0.79, 0.65),
                label: "Ability 2".to_string(),
            },
            KeyBindNode::Tap {
                key: "R".to_string(),
                pos: NormPos::new(0.89, 0.56),
                label: "Ultimate".to_string(),
            },
            KeyBindNode::Tap {
                key: "Escape".to_string(),
                pos: NormPos::new(0.95, 0.08),
                label: "Menu".to_string(),
            },
        ],
        macros: Vec::new(),
        polling_hz: 60,
        stick_deadzone: 0.15,
        aim_sensitivity: 1.0,
        invert_y: false,
        gamepad_enabled: true,
        left_stick_to_wasd: true,
        gamepad_bindings: vec![
            GamepadBind {
                button: GamepadButton::A,
                target_key: "Space".to_string(),
                label: "Basic Attack".to_string(),
            },
            GamepadBind {
                button: GamepadButton::X,
                target_key: "Q".to_string(),
                label: "Ability 1".to_string(),
            },
            GamepadBind {
                button: GamepadButton::Y,
                target_key: "E".to_string(),
                label: "Ability 2".to_string(),
            },
            GamepadBind {
                button: GamepadButton::RB,
                target_key: "R".to_string(),
                label: "Ultimate".to_string(),
            },
            GamepadBind {
                button: GamepadButton::Start,
                target_key: "Escape".to_string(),
                label: "Menu".to_string(),
            },
        ],
    }
}

/// Returns a built-in landscape 16:9 FPS shooter preset with WASD movement,
/// `AimPan`, and Fire/Reload/Jump bindings.
pub fn fps_shooter_preset() -> GameInputProfile {
    GameInputProfile {
        id: Uuid::new_v4(),
        name: "FPS Shooter (16:9)".to_string(),
        package_name: "com.androplay.preset.fps".to_string(),
        orientation_portrait: false,
        nodes: vec![
            KeyBindNode::WasdJoystick {
                up: "W".to_string(),
                down: "S".to_string(),
                left: "A".to_string(),
                right: "D".to_string(),
                center: NormPos::new(0.15, 0.72),
                radius: 0.11,
            },
            KeyBindNode::AimPan {
                toggle_key: "Tab".to_string(),
                sensitivity: 1.0,
                anchor: NormPos::new(0.68, 0.50),
            },
            KeyBindNode::Tap {
                key: "F".to_string(),
                pos: NormPos::new(0.86, 0.74),
                label: "Fire".to_string(),
            },
            KeyBindNode::Tap {
                key: "R".to_string(),
                pos: NormPos::new(0.76, 0.84),
                label: "Reload".to_string(),
            },
            KeyBindNode::Tap {
                key: "Space".to_string(),
                pos: NormPos::new(0.92, 0.56),
                label: "Jump".to_string(),
            },
            KeyBindNode::Tap {
                key: "Escape".to_string(),
                pos: NormPos::new(0.95, 0.08),
                label: "Pause".to_string(),
            },
        ],
        macros: Vec::new(),
        polling_hz: 90,
        stick_deadzone: 0.12,
        aim_sensitivity: 1.2,
        invert_y: false,
        gamepad_enabled: true,
        left_stick_to_wasd: true,
        gamepad_bindings: vec![
            GamepadBind {
                button: GamepadButton::RT,
                target_key: "F".to_string(),
                label: "Fire".to_string(),
            },
            GamepadBind {
                button: GamepadButton::X,
                target_key: "R".to_string(),
                label: "Reload".to_string(),
            },
            GamepadBind {
                button: GamepadButton::A,
                target_key: "Space".to_string(),
                label: "Jump".to_string(),
            },
            GamepadBind {
                button: GamepadButton::Start,
                target_key: "Escape".to_string(),
                label: "Pause".to_string(),
            },
        ],
    }
}

/// Returns an empty portrait-mode profile with the given display `name`.
pub fn blank_portrait_preset(name: impl Into<String>) -> GameInputProfile {
    GameInputProfile {
        id: Uuid::new_v4(),
        name: name.into(),
        package_name: String::new(),
        orientation_portrait: true,
        nodes: Vec::new(),
        macros: Vec::new(),
        polling_hz: 60,
        stick_deadzone: 0.15,
        aim_sensitivity: 1.0,
        invert_y: false,
        gamepad_enabled: true,
        left_stick_to_wasd: true,
        gamepad_bindings: Vec::new(),
    }
}

/// Returns all built-in preset profiles.
pub fn all_presets() -> Vec<GameInputProfile> {
    vec![
        archero2_default_profile(),
        moba_brawl_preset(),
        fps_shooter_preset(),
        blank_portrait_preset("Blank Portrait"),
    ]
}
