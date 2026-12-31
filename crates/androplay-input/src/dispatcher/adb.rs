//! ADB-backed input dispatchers (one-shot, persistent shell, and multi-target sync).

use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use tracing::{debug, warn};

use super::types::{InputCommand, InputDispatcher, InputError, MotionAction};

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

        let mut command = androplay_platform::no_window_command(&self.adb_path);
        command.args(&args);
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
            Some(vec!["keyevent".to_string(), pc_key_to_android_keycode(key)])
        }
    }
}

const MAX_QUEUED_INPUT_COMMANDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QueuedInput {
    pub(super) line: String,
    pub(super) coalesceable: bool,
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

pub(super) fn enqueue_input_command(
    queue: &mut VecDeque<QueuedInput>,
    item: QueuedInput,
    max_len: usize,
) {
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
    let mut command = androplay_platform::no_window_command(adb_path);
    if !serial.trim().is_empty() {
        command.arg("-s").arg(serial);
    }
    command
        .arg("shell")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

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
        let had_pending = {
            let mut guard = self.state.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            guard.queue.retain(|item| !item.coalesceable);
            let pending = !guard.queue.is_empty();
            self.state.cv.notify_all();
            pending
        };
        // Give the worker a short window to flush non-coalesceable MotionAction::Up events
        // so virtual fingers don't remain stuck DOWN on Android.
        if had_pending {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
            while std::time::Instant::now() < deadline {
                let empty = self
                    .state
                    .inner
                    .lock()
                    .map(|g| g.queue.is_empty())
                    .unwrap_or(true);
                if empty {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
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
