//! Core input command, motion action, error, and dispatcher trait types.

use serde::{Deserialize, Serialize};
use thiserror::Error;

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

/// Touch motion action for `adb shell input motionevent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionAction {
    /// Touch down (`DOWN`).
    Down,
    /// Touch move (`MOVE`).
    Move,
    /// Touch up (`UP`).
    Up,
}

impl MotionAction {
    /// Returns the uppercase ADB `motionevent` action keyword.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Down => "DOWN",
            Self::Move => "MOVE",
            Self::Up => "UP",
        }
    }
}

/// Low-level input command ready for dispatch to an emulator or host window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputCommand {
    /// Tap at absolute pixel coordinates `(x, y)`.
    TapPx(u32, u32),
    /// Swipe from `(x1, y1)` to `(x2, y2)` over `duration_ms` milliseconds.
    SwipePx(u32, u32, u32, u32, u32),
    /// Continuous touch motion event (`DOWN`, `MOVE`, or `UP`) at `(x, y)`.
    MotionPx(MotionAction, u32, u32),
    /// Key press (`true`) or release (`false`) for a named key.
    KeyEvent(String, bool),
}

/// Abstraction over backends that can execute [`InputCommand`]s.
pub trait InputDispatcher {
    /// Dispatches a single [`InputCommand`] to the target backend.
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError>;
}
