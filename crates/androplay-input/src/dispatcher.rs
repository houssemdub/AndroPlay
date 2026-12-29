//! Input command representation, ADB/Win32 dispatchers, and WASD joystick state tracking.

use crate::profile::{KeyBindNode, NormPos};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use thiserror::Error;
use tracing::{debug, warn};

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
        let input_args = format_input_args(cmd)?;
        let mut args = Vec::with_capacity(input_args.len() + 4);
        if let Some(serial) = &self.serial {
            args.push("-s".to_string());
            args.push(serial.clone());
        }
        args.push("shell".to_string());
        args.push("input".to_string());
        args.extend(input_args);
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

/// Maps common PC key names (e.g. `"Space"`, `"W"`, `"Enter"`) to Android `KEYCODE_*`
/// names for `adb shell input keyevent`. Passes through values already prefixed with `KEYCODE_`.
pub fn pc_key_to_android_keycode(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.to_ascii_uppercase().starts_with("KEYCODE_") {
        return trimmed.to_ascii_uppercase();
    }
    if trimmed.len() == 1 {
        let ch = trimmed.chars().next().unwrap_or_default();
        if ch.is_ascii_alphabetic() {
            return format!("KEYCODE_{}", ch.to_ascii_uppercase());
        }
        if ch.is_ascii_digit() {
            return format!("KEYCODE_{ch}");
        }
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "space" => "KEYCODE_SPACE".to_string(),
        "enter" | "return" => "KEYCODE_ENTER".to_string(),
        "esc" | "escape" => "KEYCODE_ESCAPE".to_string(),
        "tab" => "KEYCODE_TAB".to_string(),
        "backspace" | "back" => "KEYCODE_DEL".to_string(),
        "delete" | "del" => "KEYCODE_FORWARD_DEL".to_string(),
        "shift" | "lshift" => "KEYCODE_SHIFT_LEFT".to_string(),
        "rshift" => "KEYCODE_SHIFT_RIGHT".to_string(),
        "ctrl" | "control" | "lctrl" => "KEYCODE_CTRL_LEFT".to_string(),
        "rctrl" => "KEYCODE_CTRL_RIGHT".to_string(),
        "alt" | "lalt" => "KEYCODE_ALT_LEFT".to_string(),
        "ralt" => "KEYCODE_ALT_RIGHT".to_string(),
        "up" => "KEYCODE_DPAD_UP".to_string(),
        "down" => "KEYCODE_DPAD_DOWN".to_string(),
        "left" => "KEYCODE_DPAD_LEFT".to_string(),
        "right" => "KEYCODE_DPAD_RIGHT".to_string(),
        "home" => "KEYCODE_MOVE_HOME".to_string(),
        "end" => "KEYCODE_MOVE_END".to_string(),
        "pageup" => "KEYCODE_PAGE_UP".to_string(),
        "pagedown" => "KEYCODE_PAGE_DOWN".to_string(),
        "f1" => "KEYCODE_F1".to_string(),
        "f2" => "KEYCODE_F2".to_string(),
        "f3" => "KEYCODE_F3".to_string(),
        "f4" => "KEYCODE_F4".to_string(),
        "f5" => "KEYCODE_F5".to_string(),
        "f6" => "KEYCODE_F6".to_string(),
        "f7" => "KEYCODE_F7".to_string(),
        "f8" => "KEYCODE_F8".to_string(),
        "f9" => "KEYCODE_F9".to_string(),
        "f10" => "KEYCODE_F10".to_string(),
        "f11" => "KEYCODE_F11".to_string(),
        "f12" => "KEYCODE_F12".to_string(),
        _ => trimmed.to_string(),
    }
}

/// Formats the `input <subcommand> ...` argument list shared by one-shot and
/// persistent ADB dispatchers. Returns `None` for key-up events.
fn format_input_args(cmd: &InputCommand) -> Option<Vec<String>> {
    match cmd {
        InputCommand::TapPx(x, y) => Some(vec!["tap".to_string(), x.to_string(), y.to_string()]),
        InputCommand::SwipePx(x1, y1, x2, y2, duration_ms) => Some(vec![
            "swipe".to_string(),
            x1.to_string(),
            y1.to_string(),
            x2.to_string(),
            y2.to_string(),
            duration_ms.to_string(),
        ]),
        InputCommand::MotionPx(action, x, y) => Some(vec![
            "motionevent".to_string(),
            action.as_str().to_string(),
            x.to_string(),
            y.to_string(),
        ]),
        InputCommand::KeyEvent(key, pressed) => {
            if !pressed {
                return None;
            }
            Some(vec![
                "keyevent".to_string(),
                pc_key_to_android_keycode(key),
            ])
        }
    }
}

const MAX_QUEUED_INPUT_COMMANDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
struct QueuedInput {
    line: String,
    coalesceable: bool,
}

#[derive(Default)]
struct PersistentQueueInner {
    queue: VecDeque<QueuedInput>,
    closed: bool,
}

struct PersistentQueueState {
    inner: Mutex<PersistentQueueInner>,
    cv: Condvar,
    active_child: Mutex<Option<Child>>,
}

fn enqueue_input_command(queue: &mut VecDeque<QueuedInput>, item: QueuedInput, max_len: usize) {
    if max_len == 0 {
        return;
    }

    if item.coalesceable {
        if let Some(last) = queue.back_mut() {
            if last.coalesceable {
                *last = item;
                return;
            }
        }
    }

    if queue.len() >= max_len {
        if let Some(idx) = queue.iter().position(|entry| entry.coalesceable) {
            queue.remove(idx);
        } else if item.coalesceable {
            return;
        } else if let Some(idx) = queue
            .iter()
            .position(|entry| !entry.line.starts_with("input motionevent UP "))
        {
            queue.remove(idx);
        } else {
            queue.pop_front();
        }
    }

    queue.push_back(item);
}

fn spawn_adb_shell(
    adb_path: &PathBuf,
    serial: &str,
) -> Result<(Child, BufWriter<ChildStdin>), InputError> {
    let mut command = Command::new(adb_path);
    if !serial.trim().is_empty() {
        command.arg("-s").arg(serial);
    }
    command
        .arg("shell")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn()?;
    let stdin = child.stdin.take().ok_or_else(|| {
        InputError::ProcessIo(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "failed to open stdin for persistent adb shell",
        ))
    })?;
    Ok((child, BufWriter::new(stdin)))
}

fn run_persistent_adb_worker(adb_path: PathBuf, serial: String, state: Arc<PersistentQueueState>) {
    let mut writer_opt: Option<BufWriter<ChildStdin>> = None;

    let kill_active_child = |state: &PersistentQueueState| {
        if let Ok(mut child_guard) = state.active_child.lock() {
            if let Some(mut child) = child_guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    };

    loop {
        let item = {
            let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            while guard.queue.is_empty() && !guard.closed {
                guard = state.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if guard.closed && guard.queue.is_empty() {
                break;
            }
            guard.queue.pop_front()
        };

        let Some(item) = item else {
            continue;
        };

        let mut written = false;
        if let Some(writer) = writer_opt.as_mut() {
            let alive = state
                .active_child
                .lock()
                .ok()
                .and_then(|mut g| g.as_mut().map(|c| matches!(c.try_wait(), Ok(None))))
                .unwrap_or(false);
            if alive && writer.write_all(item.line.as_bytes()).is_ok() && writer.flush().is_ok() {
                written = true;
            } else {
                writer_opt = None;
                kill_active_child(&state);
            }
        }

        if !written {
            match spawn_adb_shell(&adb_path, &serial) {
                Ok((child, mut writer)) => {
                    {
                        let mut child_guard =
                            state.active_child.lock().unwrap_or_else(|e| e.into_inner());
                        *child_guard = Some(child);
                    }
                    if let Err(err) = writer
                        .write_all(item.line.as_bytes())
                        .and_then(|_| writer.flush())
                    {
                        warn!(serial = %serial, error = %err, "failed to write to persistent adb shell");
                        kill_active_child(&state);
                    } else {
                        writer_opt = Some(writer);
                    }
                }
                Err(err) => {
                    warn!(serial = %serial, error = %err, "failed to spawn persistent adb shell");
                }
            }
        }
    }

    drop(writer_opt);
    kill_active_child(&state);
}

/// Low-latency persistent `adb -s <serial> shell` dispatcher that keeps a single
/// shell process open and streams `input ...\n` commands over stdin from a
/// non-blocking background worker thread so guest `adbd` stalls never freeze the
/// keymapper polling loop.
pub struct PersistentAdbShellDispatcher {
    adb_path: PathBuf,
    serial: String,
    dry_run: bool,
    state: Arc<PersistentQueueState>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl PersistentAdbShellDispatcher {
    /// Creates a new [`PersistentAdbShellDispatcher`] for `serial` using `adb_path`.
    pub fn new(adb_path: impl Into<PathBuf>, serial: impl Into<String>) -> Self {
        Self {
            adb_path: adb_path.into(),
            serial: serial.into(),
            dry_run: false,
            state: Arc::new(PersistentQueueState {
                inner: Mutex::new(PersistentQueueInner::default()),
                cv: Condvar::new(),
                active_child: Mutex::new(None),
            }),
            worker: Mutex::new(None),
        }
    }

    /// Enables or disables dry-run mode (no subprocess spawned).
    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    fn ensure_worker(&self) -> Result<(), InputError> {
        let mut worker_guard = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        if worker_guard.is_none() {
            let adb_path = self.adb_path.clone();
            let serial = self.serial.clone();
            let state = Arc::clone(&self.state);
            let handle = thread::Builder::new()
                .name("androplay-adb-input".to_string())
                .spawn(move || run_persistent_adb_worker(adb_path, serial, state))?;
            *worker_guard = Some(handle);
        }
        Ok(())
    }
}

impl InputDispatcher for PersistentAdbShellDispatcher {
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
        let Some(args) = format_input_args(cmd) else {
            return Ok(());
        };
        let line = format!("input {}\n", args.join(" "));

        if self.dry_run {
            debug!(serial = %self.serial, command = %line.trim_end(), "persistent adb dry-run");
            return Ok(());
        }

        self.ensure_worker()?;

        let coalesceable = matches!(cmd, InputCommand::MotionPx(MotionAction::Move, _, _));
        let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.closed {
            enqueue_input_command(
                &mut guard.queue,
                QueuedInput { line, coalesceable },
                MAX_QUEUED_INPUT_COMMANDS,
            );
            self.state.cv.notify_one();
        }
        Ok(())
    }
}

impl Drop for PersistentAdbShellDispatcher {
    fn drop(&mut self) {
        {
            let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            guard.queue.retain(|item| !item.coalesceable);
            self.state.cv.notify_all();
        }
        // Kill any stalled adb child process so a blocked write_all/flush unblocks immediately.
        if let Ok(mut child_guard) = self.state.active_child.lock() {
            if let Some(mut child) = child_guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut worker_guard) = self.worker.lock() {
            if let Some(handle) = worker_guard.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Fans out every [`InputCommand`] to multiple [`InputDispatcher`] targets for
/// multi-instance Sync-Input.
#[derive(Clone, Default)]
pub struct MultiTargetDispatcher {
    targets: Vec<Arc<dyn InputDispatcher + Send + Sync>>,
}

impl MultiTargetDispatcher {
    /// Creates a new [`MultiTargetDispatcher`] wrapping `targets`.
    pub fn new(targets: Vec<Arc<dyn InputDispatcher + Send + Sync>>) -> Self {
        Self { targets }
    }

    /// Returns a slice of the underlying target dispatchers.
    pub fn targets(&self) -> &[Arc<dyn InputDispatcher + Send + Sync>] {
        &self.targets
    }
}

impl InputDispatcher for MultiTargetDispatcher {
    fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
        let mut first_err: Option<InputError> = None;
        for target in &self.targets {
            if let Err(err) = target.dispatch(cmd) {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingDispatcher {
        commands: Mutex<Vec<InputCommand>>,
    }

    impl InputDispatcher for RecordingDispatcher {
        fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
            self.commands.lock().unwrap().push(cmd.clone());
            Ok(())
        }
    }

    #[test]
    fn motion_px_formats_adb_args_and_command_line() {
        let dispatcher = AdbInputDispatcher::new(Some("127.0.0.1:5555".into())).with_dry_run(true);

        let down = InputCommand::MotionPx(MotionAction::Down, 500, 780);
        assert_eq!(
            dispatcher.format_adb_args(&down).as_deref(),
            Some(
                [
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "input",
                    "motionevent",
                    "DOWN",
                    "500",
                    "780",
                ]
                .map(String::from)
                .as_slice()
            )
        );
        assert_eq!(
            dispatcher.format_command_line(&down).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent DOWN 500 780")
        );

        let mv = InputCommand::MotionPx(MotionAction::Move, 500, 660);
        assert_eq!(
            dispatcher.format_command_line(&mv).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent MOVE 500 660")
        );

        let up = InputCommand::MotionPx(MotionAction::Up, 585, 695);
        assert_eq!(
            dispatcher.format_command_line(&up).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent UP 585 695")
        );

        let persistent = PersistentAdbShellDispatcher::new("adb", "127.0.0.1:5555").with_dry_run(true);
        persistent.dispatch(&down).expect("dry-run persistent down");
        persistent.dispatch(&mv).expect("dry-run persistent move");
        persistent.dispatch(&up).expect("dry-run persistent up");
    }

    #[test]
    fn enqueue_input_command_coalesces_moves_and_preserves_up_events() {
        let mut queue = VecDeque::new();

        // Consecutive Move events coalesce in place.
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent MOVE 10 10\n".to_string(),
                coalesceable: true,
            },
            4,
        );
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent MOVE 20 20\n".to_string(),
                coalesceable: true,
            },
            4,
        );
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].line, "input motionevent MOVE 20 20\n");

        // Fill up to capacity with a Down and Tap, then verify Up evicts Move rather than dropping Up.
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent DOWN 20 20\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input tap 50 50\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        assert_eq!(queue.len(), 3);

        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent UP 20 20\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        assert_eq!(queue.len(), 3);
        assert!(queue.iter().any(|q| q.line.contains("UP 20 20")));
        assert!(!queue.iter().any(|q| q.line.contains("MOVE 20 20")));
    }

    #[test]
    fn pc_key_to_android_keycode_maps_common_keys() {
        assert_eq!(pc_key_to_android_keycode("Space"), "KEYCODE_SPACE");
        assert_eq!(pc_key_to_android_keycode("w"), "KEYCODE_W");
        assert_eq!(pc_key_to_android_keycode("1"), "KEYCODE_1");
        assert_eq!(pc_key_to_android_keycode("Escape"), "KEYCODE_ESCAPE");
        assert_eq!(pc_key_to_android_keycode("KEYCODE_HOME"), "KEYCODE_HOME");
    }

    #[test]
    fn continuous_joystick_tracker_emits_down_move_up_sequence() {
        let mut tracker = ContinuousJoystickTracker::new();
        let center = (500, 780);

        // Idle -> idle emits nothing.
        assert!(tracker.update(center, None).is_empty());
        assert_eq!(tracker.active_touch(), None);

        // Idle -> non-zero emits Down(center) then Move(target).
        assert_eq!(
            tracker.update(center, Some((500, 660))),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );
        assert_eq!(tracker.active_touch(), Some((500, 660)));

        // Same target while held emits nothing.
        assert!(tracker.update(center, Some((500, 660))).is_empty());

        // Direction change while held emits Move(new_target).
        assert_eq!(
            tracker.update(center, Some((585, 695))),
            vec![InputCommand::MotionPx(MotionAction::Move, 585, 695)]
        );
        assert_eq!(tracker.active_touch(), Some((585, 695)));

        // Return to zero emits Up(last_target) and clears active_touch.
        assert_eq!(
            tracker.update(center, None),
            vec![InputCommand::MotionPx(MotionAction::Up, 585, 695)]
        );
        assert_eq!(tracker.active_touch(), None);
    }

    #[test]
    fn multi_target_dispatcher_fans_out_to_all_targets() {
        let t1 = Arc::new(RecordingDispatcher::default());
        let t2 = Arc::new(RecordingDispatcher::default());
        let multi = MultiTargetDispatcher::new(vec![t1.clone(), t2.clone()]);

        let tap = InputCommand::TapPx(100, 200);
        let motion = InputCommand::MotionPx(MotionAction::Down, 500, 780);
        multi.dispatch(&tap).expect("fan-out tap");
        multi.dispatch(&motion).expect("fan-out motion");

        let expected = vec![tap, motion];
        assert_eq!(*t1.commands.lock().unwrap(), expected);
        assert_eq!(*t2.commands.lock().unwrap(), expected);
    }
}
