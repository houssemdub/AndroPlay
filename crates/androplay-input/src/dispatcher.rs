//! Input command representation, ADB/Win32 dispatchers, and WASD joystick state tracking.

use crate::profile::{KeyBindNode, NormPos};
use serde::{Deserialize, Serialize};
use std::process::Command;
use thiserror::Error;
use tracing::debug;

/// Errors returned by [`InputDispatcher`] implementations.
#[derive(Debug, Error)]
pub enum InputError {
    /// Failed to spawn or communicate with an external input process (e.g. `adb`).
    #[error("command execution failed: {0}")]
    ProcessIo(#[from] std::io::Error),
    /// External command exited with a non-zero status code.
    #[error("command exited with status {code}: {stderr}")]
    CommandFailed {
        /// Process exit code, or `-1` if terminated by signal.
        code: i32,
        /// Captured standard error output.
        stderr: String,
    },
    /// Unknown or unmapped key name.
    #[error("unrecognized key name: {0}")]
    UnknownKey(String),
    /// Dispatcher does not support the given [`InputCommand`] variant.
    #[error("unsupported input command for this dispatcher: {0}")]
    UnsupportedCommand(String),
    /// Win32 `SendInput` API call failed.
    #[error("Win32 SendInput failed")]
    Win32SendFailed,
}

/// Low-level input command ready for dispatch to an emulator or host window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputCommand {
    /// Tap at absolute pixel coordinates `(x, y)`.
    TapPx(u32, u32),
    /// Swipe from `(x1, y1)` to `(x2, y2)` over `duration_ms` milliseconds.
    SwipePx(u32, u32, u32, u32, u32),
    /// Key press (`true`) or release (`false`) for a named key.
    KeyEvent(String, bool),
}

/// Abstraction over backends that can execute [`InputCommand`]s.
pub trait InputDispatcher {
    /// Dispatches a single [`InputCommand`] to the target backend.
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError>;
}

/// Dispatches touch and key commands over `adb shell input`.
#[derive(Debug, Clone)]
pub struct AdbInputDispatcher {
    /// Optional ADB device serial (`-s <serial>`).
    pub serial: Option<String>,
    /// Path or executable name for `adb`.
    pub adb_path: String,
    /// When `true`, commands are formatted and logged without spawning `adb`.
    pub dry_run: bool,
}

impl AdbInputDispatcher {
    /// Creates a new [`AdbInputDispatcher`] targeting an optional device `serial`.
    pub fn new(serial: Option<String>) -> Self {
        Self {
            serial,
            adb_path: "adb".to_string(),
            dry_run: false,
        }
    }

    /// Sets a custom path to the `adb` executable.
    pub fn with_adb_path(mut self, adb_path: impl Into<String>) -> Self {
        self.adb_path = adb_path.into();
        self
    }

    /// Enables or disables dry-run mode (no subprocess execution).
    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    /// Formats the `adb` CLI arguments for `cmd`, returning `None` if `cmd`
    /// is a key-up event that `adb shell input keyevent` does not represent.
    pub fn format_adb_args(&self, cmd: &InputCommand) -> Option<Vec<String>> {
        let mut args = Vec::new();
        if let Some(serial) = &self.serial {
            args.push("-s".to_string());
            args.push(serial.clone());
        }
        args.push("shell".to_string());
        args.push("input".to_string());

        match cmd {
            InputCommand::TapPx(x, y) => {
                args.push("tap".to_string());
                args.push(x.to_string());
                args.push(y.to_string());
            }
            InputCommand::SwipePx(x1, y1, x2, y2, duration_ms) => {
                args.push("swipe".to_string());
                args.push(x1.to_string());
                args.push(y1.to_string());
                args.push(x2.to_string());
                args.push(y2.to_string());
                args.push(duration_ms.to_string());
            }
            InputCommand::KeyEvent(key, pressed) => {
                if !pressed {
                    return None;
                }
                args.push("keyevent".to_string());
                args.push(key.clone());
            }
        }

        Some(args)
    }

    /// Formats the full shell command string for logging or testing.
    pub fn format_command_line(&self, cmd: &InputCommand) -> Option<String> {
        let args = self.format_adb_args(cmd)?;
        Some(format!("{} {}", self.adb_path, args.join(" ")))
    }
}

impl InputDispatcher for AdbInputDispatcher {
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
        let Some(args) = self.format_adb_args(cmd) else {
            return Ok(());
        };

        if self.dry_run {
            debug!(command = %format!("{} {}", self.adb_path, args.join(" ")), "adb dry-run");
            return Ok(());
        }

        let mut command = Command::new(&self.adb_path);
        command.args(&args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = command.output()?;
        if !output.status.success() {
            return Err(InputError::CommandFailed {
                code: output.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        Ok(())
    }
}

/// Helper for mapping key names to Win32 virtual-key codes and synthesizing
/// keyboard events via `SendInput`.
#[derive(Debug, Default, Clone, Copy)]
pub struct Win32SendInputHelper;

impl Win32SendInputHelper {
    /// Maps a human-readable key name (e.g. `"W"`, `"Space"`, `"Escape"`, `"F1"`)
    /// to a Win32 virtual-key (`VK_*`) code.
    pub fn key_name_to_vk(key: &str) -> Option<u16> {
        let trimmed = key.trim();
        if trimmed.len() == 1 {
            let ch = trimmed.chars().next()?.to_ascii_uppercase();
            if ch.is_ascii_alphanumeric() {
                return Some(ch as u16);
            }
        }

        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12,
            VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_LEFT, VK_MENU, VK_RETURN,
            VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
        };

        let vk = match trimmed.to_ascii_lowercase().as_str() {
            "space" => VK_SPACE,
            "esc" | "escape" => VK_ESCAPE,
            "enter" | "return" => VK_RETURN,
            "shift" | "lshift" | "rshift" => VK_SHIFT,
            "ctrl" | "control" | "lctrl" | "rctrl" => VK_CONTROL,
            "alt" | "lalt" | "ralt" => VK_MENU,
            "tab" => VK_TAB,
            "backspace" | "back" => VK_BACK,
            "delete" | "del" => VK_DELETE,
            "up" | "arrowup" => VK_UP,
            "down" | "arrowdown" => VK_DOWN,
            "left" | "arrowleft" => VK_LEFT,
            "right" | "arrowright" => VK_RIGHT,
            "f1" => VK_F1,
            "f2" => VK_F2,
            "f3" => VK_F3,
            "f4" => VK_F4,
            "f5" => VK_F5,
            "f6" => VK_F6,
            "f7" => VK_F7,
            "f8" => VK_F8,
            "f9" => VK_F9,
            "f10" => VK_F10,
            "f11" => VK_F11,
            "f12" => VK_F12,
            _ => return None,
        };
        Some(vk)
    }

    /// Synthesizes a Win32 keyboard event for `key` (`pressed = true` for key-down,
    /// `false` for key-up).
    #[cfg(windows)]
    pub fn send_key(key: &str, pressed: bool) -> Result<(), InputError> {
        use std::mem::size_of;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        };

        let vk = Self::key_name_to_vk(key).ok_or_else(|| InputError::UnknownKey(key.into()))?;
        let flags = if pressed { 0 } else { KEYEVENTF_KEYUP };

        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };

        // SAFETY: `input` is a valid, stack-allocated `INPUT` struct of size `size_of::<INPUT>()`.
        let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        if sent != 1 {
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
            InputCommand::TapPx(..) | InputCommand::SwipePx(..) => Err(
                InputError::UnsupportedCommand("Win32SendInputHelper only dispatches KeyEvent".into()),
            ),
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
