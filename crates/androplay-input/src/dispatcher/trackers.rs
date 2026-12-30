//! Win32 SendInput helper and continuous WASD / gamepad joystick state trackers.

use crate::profile::{KeyBindNode, NormPos};

use super::types::{InputCommand, InputDispatcher, InputError, MotionAction};

/// Helper for mapping key names to Win32 virtual-key codes and synthesizing
/// keyboard events via `SendInput`.
#[derive(Debug, Default, Clone, Copy)]
pub struct Win32SendInputHelper;

impl Win32SendInputHelper {
    /// Maps a human-readable key name (e.g. `"W"`, `"Space"`, `"Escape"`, `"F1"`)
    /// to a Win32 virtual-key (`VK_*`) code.
    pub fn key_name_to_vk(key: &str) -> Option<u16> {
        androplay_platform::key_name_to_vk(key)
    }

    /// Synthesizes a Win32 keyboard event for `key` (`pressed = true` for key-down,
    /// `false` for key-up).
    #[cfg(windows)]
    pub fn send_key(key: &str, pressed: bool) -> Result<(), InputError> {
        let vk = Self::key_name_to_vk(key).ok_or_else(|| InputError::UnknownKey(key.into()))?;
        if !androplay_platform::send_vk(vk, pressed) {
            return Err(InputError::Win32SendFailed);
        }
        Ok(())
    }

    /// Stub for non-Windows hosts; always returns [`InputError::UnsupportedCommand`].
    #[cfg(not(windows))]
    pub fn send_key(key: &str, _pressed: bool) -> Result<(), InputError> {
        let _ = Self::key_name_to_vk(key).ok_or_else(|| InputError::UnknownKey(key.into()))?;
        Err(InputError::UnsupportedCommand(
            "Win32 SendInput is only available on Windows".to_string(),
        ))
    }
}

impl InputDispatcher for Win32SendInputHelper {
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
        match cmd {
            InputCommand::KeyEvent(key, pressed) => Self::send_key(key, *pressed),
            InputCommand::TapPx(..) | InputCommand::SwipePx(..) | InputCommand::MotionPx(..) => {
                Err(InputError::UnsupportedCommand(
                    "Win32SendInputHelper only dispatches KeyEvent".into(),
                ))
            }
        }
    }
}

/// Tracks held directional keys (W/A/S/D) and computes 8-way normalized virtual
/// joystick touch coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct WasdStateTracker {
    /// Key name bound to up movement.
    pub up_key: String,
    /// Key name bound to down movement.
    pub down_key: String,
    /// Key name bound to left movement.
    pub left_key: String,
    /// Key name bound to right movement.
    pub right_key: String,
    /// Normalized center of the virtual joystick.
    pub center: NormPos,
    /// Normalized throw radius from `center`.
    pub radius: f32,
    up_held: bool,
    down_held: bool,
    left_held: bool,
    right_held: bool,
}

impl WasdStateTracker {
    /// Creates a new [`WasdStateTracker`] from explicit key names, center, and radius.
    pub fn new(
        up_key: impl Into<String>,
        down_key: impl Into<String>,
        left_key: impl Into<String>,
        right_key: impl Into<String>,
        center: NormPos,
        radius: f32,
    ) -> Self {
        Self {
            up_key: up_key.into(),
            down_key: down_key.into(),
            left_key: left_key.into(),
            right_key: right_key.into(),
            center,
            radius,
            up_held: false,
            down_held: false,
            left_held: false,
            right_held: false,
        }
    }

    /// Constructs a [`WasdStateTracker`] from a [`KeyBindNode::WasdJoystick`].
    pub fn from_node(node: &KeyBindNode) -> Option<Self> {
        match node {
            KeyBindNode::WasdJoystick {
                up,
                down,
                left,
                right,
                center,
                radius,
            } => Some(Self::new(
                up.clone(),
                down.clone(),
                left.clone(),
                right.clone(),
                *center,
                *radius,
            )),
            _ => None,
        }
    }

    /// Updates held state for `key` (`pressed = true` on key-down, `false` on key-up).
    /// Returns `true` if `key` matched one of the four directional bindings.
    pub fn handle_key(&mut self, key: &str, pressed: bool) -> bool {
        if key.eq_ignore_ascii_case(&self.up_key) {
            self.up_held = pressed;
            true
        } else if key.eq_ignore_ascii_case(&self.down_key) {
            self.down_held = pressed;
            true
        } else if key.eq_ignore_ascii_case(&self.left_key) {
            self.left_held = pressed;
            true
        } else if key.eq_ignore_ascii_case(&self.right_key) {
            self.right_held = pressed;
            true
        } else {
            false
        }
    }

    /// Clears all held directional key states.
    pub fn reset(&mut self) {
        self.up_held = false;
        self.down_held = false;
        self.left_held = false;
        self.right_held = false;
    }

    /// Returns `true` if the net directional vector is non-zero.
    pub fn is_active(&self) -> bool {
        self.direction_vector().is_some()
    }

    /// Returns the unit-length 8-way direction vector `(dx, dy)` where `+x` is right
    /// and `+y` is down, or `None` when neutral.
    pub fn direction_vector(&self) -> Option<(f32, f32)> {
        let dx = (self.right_held as i32 - self.left_held as i32) as f32;
        let dy = (self.down_held as i32 - self.up_held as i32) as f32;
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        let len = (dx * dx + dy * dy).sqrt();
        Some((dx / len, dy / len))
    }

    /// Computes the target normalized touch position for the currently held keys,
    /// or `None` if the joystick is neutral.
    pub fn target_norm(&self) -> Option<NormPos> {
        let (nx, ny) = self.direction_vector()?;
        Some(NormPos::new(
            self.center.x + nx * self.radius,
            self.center.y + ny * self.radius,
        ))
    }

    /// Computes the target touch position `(x, y)` in pixels for a viewport of
    /// `width` by `height` pixels, or `None` if the joystick is neutral.
    pub fn target_pixels(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        self.target_norm().map(|pos| pos.to_pixels(width, height))
    }
}

/// Tracks continuous touch state for a virtual joystick and emits
/// `MotionPx(Down)` -> `MotionPx(Move)` -> `MotionPx(Up)` transitions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContinuousJoystickTracker {
    active_touch: Option<(u32, u32)>,
}

impl ContinuousJoystickTracker {
    /// Creates a new idle [`ContinuousJoystickTracker`].
    pub fn new() -> Self {
        Self { active_touch: None }
    }

    /// Returns the last active touch coordinates, or `None` when released.
    pub fn active_touch(&self) -> Option<(u32, u32)> {
        self.active_touch
    }

    /// Clears the active touch state without emitting any commands.
    pub fn reset(&mut self) {
        self.active_touch = None;
    }

    /// Advances the touch state given joystick `center` and optional `target`:
    /// - When `target` is `Some((tx, ty))` and previously idle, emits `Down` at
    ///   `center` followed by `Move` to `(tx, ty)`.
    /// - When `target` is `Some((tx, ty))` and already active at a different
    ///   coordinate, emits `Move` to `(tx, ty)`.
    /// - When `target` is `None` and previously active at `(lx, ly)`, emits `Up`
    ///   at `(lx, ly)` and clears `active_touch`.
    pub fn update(&mut self, center: (u32, u32), target: Option<(u32, u32)>) -> Vec<InputCommand> {
        match (self.active_touch, target) {
            (None, Some((tx, ty))) => {
                self.active_touch = Some((tx, ty));
                vec![
                    InputCommand::MotionPx(MotionAction::Down, center.0, center.1),
                    InputCommand::MotionPx(MotionAction::Move, tx, ty),
                ]
            }
            (Some(prev), Some((tx, ty))) => {
                if prev == (tx, ty) {
                    Vec::new()
                } else {
                    self.active_touch = Some((tx, ty));
                    vec![InputCommand::MotionPx(MotionAction::Move, tx, ty)]
                }
            }
            (Some((lx, ly)), None) => {
                self.active_touch = None;
                vec![InputCommand::MotionPx(MotionAction::Up, lx, ly)]
            }
            (None, None) => Vec::new(),
        }
    }
}
