//! ADB-backed input dispatchers (one-shot, persistent shell, and multi-target sync).

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EvdevTouchDevice {
    pub(super) path: String,
    pub(super) min_x: i32,
    pub(super) max_x: i32,
    pub(super) min_y: i32,
    pub(super) max_y: i32,
    pub(super) screen_width: u32,
    pub(super) screen_height: u32,
}

impl EvdevTouchDevice {
    pub(super) fn scale_xy(&self, px: u32, py: u32) -> (i32, i32) {
        let sx = self.screen_width.max(1) as i64;
        let sy = self.screen_height.max(1) as i64;
        let span_x = (self.max_x - self.min_x) as i64;
        let span_y = (self.max_y - self.min_y) as i64;
        let ax = (self.min_x as i64 + (px as i64 * span_x) / sx)
            .clamp(self.min_x as i64, self.max_x as i64) as i32;
        let ay = (self.min_y as i64 + (py as i64 * span_y) / sy)
            .clamp(self.min_y as i64, self.max_y as i64) as i32;
        (ax, ay)
    }

    pub(super) fn format_motionevent_line(&self, action: MotionAction, px: u32, py: u32) -> String {
        let (ax, ay) = self.scale_xy(px, py);
        let d = &self.path;
        match action {
            MotionAction::Down => format!(
                "sendevent {d} 3 47 0; sendevent {d} 3 57 1; sendevent {d} 3 53 {ax}; sendevent {d} 3 54 {ay}; sendevent {d} 1 330 1; sendevent {d} 0 0 0\n"
            ),
            MotionAction::Move => format!(
                "sendevent {d} 3 47 0; sendevent {d} 3 53 {ax}; sendevent {d} 3 54 {ay}; sendevent {d} 0 0 0\n"
            ),
            MotionAction::Up => format!(
                "sendevent {d} 3 47 0; sendevent {d} 3 57 -1; sendevent {d} 1 330 0; sendevent {d} 0 0 0\n"
            ),
        }
    }
}

pub(super) fn parse_motion_line(line: &str) -> Option<(MotionAction, u32, u32)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "input" || parts.next()? != "motionevent" {
        return None;
    }
    let action = match parts.next()? {
        "DOWN" => MotionAction::Down,
        "MOVE" => MotionAction::Move,
        "UP" => MotionAction::Up,
        _ => return None,
    };
    let x = parts.next()?.parse::<u32>().ok()?;
    let y = parts.next()?.parse::<u32>().ok()?;
    Some((action, x, y))
}

fn parse_abs_min_max(line: &str) -> Option<(i32, i32)> {
    let min_idx = line.find("min ")?;
    let min_rest = &line[min_idx + 4..];
    let min_val: i32 = min_rest.split([',', ' ']).next()?.trim().parse().ok()?;
    let max_idx = line.find("max ")?;
    let max_rest = &line[max_idx + 4..];
    let max_val: i32 = max_rest.split([',', ' ']).next()?.trim().parse().ok()?;
    Some((min_val, max_val))
}

fn parse_wm_size_dims(line: &str) -> Option<(u32, u32)> {
    let (_, dims) = line.split_once(':')?;
    let (w_str, h_str) = dims.trim().split_once('x')?;
    let w = w_str.trim().parse::<u32>().ok()?;
    let h = h_str.trim().parse::<u32>().ok()?;
    if w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}

pub(super) fn parse_evdev_probe_output(output: &str) -> Option<EvdevTouchDevice> {
    let mut physical_size: Option<(u32, u32)> = None;
    let mut override_size: Option<(u32, u32)> = None;
    let mut writable: HashSet<&str> = HashSet::new();

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Physical size:") {
            physical_size = parse_wm_size_dims(trimmed);
        } else if trimmed.starts_with("Override size:") {
            override_size = parse_wm_size_dims(trimmed);
        } else if let Some(dev_path) = trimmed.strip_prefix("WRITABLE:") {
            writable.insert(dev_path.trim());
        }
    }

    let (screen_width, screen_height) = override_size.or(physical_size)?;
    if writable.is_empty() {
        return None;
    }

    let mut current_dev: Option<String> = None;
    let mut x_range: Option<(i32, i32)> = None;
    let mut y_range: Option<(i32, i32)> = None;

    let check_candidate = |dev: Option<String>,
                           xr: Option<(i32, i32)>,
                           yr: Option<(i32, i32)>|
     -> Option<EvdevTouchDevice> {
        let path = dev?;
        if !writable.contains(path.as_str()) {
            return None;
        }
        let (min_x, max_x) = xr?;
        let (min_y, max_y) = yr?;
        if max_x <= min_x || max_y <= min_y {
            return None;
        }
        Some(EvdevTouchDevice {
            path,
            min_x,
            max_x,
            min_y,
            max_y,
            screen_width,
            screen_height,
        })
    };

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("add device ") {
            if let Some(found) = check_candidate(current_dev.take(), x_range.take(), y_range.take())
            {
                return Some(found);
            }
            if let Some((_, path)) = trimmed.split_once(':') {
                let path = path.trim();
                if path.starts_with("/dev/input/event") {
                    current_dev = Some(path.to_string());
                }
            }
        } else if current_dev.is_some() {
            if trimmed.contains("ABS_MT_POSITION_X") || trimmed.starts_with("0035") {
                x_range = parse_abs_min_max(trimmed);
            } else if trimmed.contains("ABS_MT_POSITION_Y") || trimmed.starts_with("0036") {
                y_range = parse_abs_min_max(trimmed);
            }
        }
    }

    check_candidate(current_dev, x_range, y_range)
}

fn probe_evdev_touch_device(adb_path: &PathBuf, serial: &str) -> Option<EvdevTouchDevice> {
    let mut command = androplay_platform::no_window_command(adb_path);
    if !serial.trim().is_empty() {
        command.arg("-s").arg(serial);
    }
    command
        .arg("shell")
        .arg("wm size 2>/dev/null; getevent -lp 2>/dev/null; for d in /dev/input/event*; do [ -w \"$d\" ] && echo WRITABLE:$d; done");
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let dev = parse_evdev_probe_output(&stdout);
    if let Some(ref d) = dev {
        debug!(
            serial = %serial,
            device = %d.path,
            screen = %format!("{}x{}", d.screen_width, d.screen_height),
            "enabled evdev Type-B multitouch fast-path"
        );
    } else {
        debug!(
            serial = %serial,
            "evdev touch device unavailable or not writable; using input motionevent"
        );
    }
    dev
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

pub(super) fn parse_emulator_console_port(serial: &str) -> Option<u16> {
    let port_str = serial.trim().strip_prefix("emulator-")?;
    let port: u16 = port_str.parse().ok()?;
    (port >= 5554).then_some(port)
}

/// Formats an Android Emulator Console `event send` command for Type-B multitouch
/// injection directly into QEMU's VirtIO input device (works on non-root Play Store AVDs
/// with sub-millisecond latency and zero Android `app_process` forks).
pub(super) fn format_emu_console_touch_line(
    action: MotionAction,
    px: u32,
    py: u32,
    screen_width: u32,
    screen_height: u32,
) -> String {
    const VIRTIO_MT_MAX: i64 = 32767;
    let sx = screen_width.max(1) as i64;
    let sy = screen_height.max(1) as i64;
    let ax = ((px as i64 * VIRTIO_MT_MAX) / sx).clamp(0, VIRTIO_MT_MAX);
    let ay = ((py as i64 * VIRTIO_MT_MAX) / sy).clamp(0, VIRTIO_MT_MAX);
    match action {
        MotionAction::Down => format!(
            "event send EV_ABS:ABS_MT_SLOT:0 EV_ABS:ABS_MT_TRACKING_ID:1 EV_ABS:ABS_MT_POSITION_X:{ax} EV_ABS:ABS_MT_POSITION_Y:{ay} EV_KEY:BTN_TOUCH:1 EV_SYN:SYN_REPORT:0\r\n"
        ),
        MotionAction::Move => format!(
            "event send EV_ABS:ABS_MT_SLOT:0 EV_ABS:ABS_MT_POSITION_X:{ax} EV_ABS:ABS_MT_POSITION_Y:{ay} EV_SYN:SYN_REPORT:0\r\n"
        ),
        MotionAction::Up => {
            "event send EV_ABS:ABS_MT_SLOT:0 EV_ABS:ABS_MT_TRACKING_ID:-1 EV_KEY:BTN_TOUCH:0 EV_SYN:SYN_REPORT:0\r\n"
                .to_string()
        }
    }
}

pub(super) fn parse_tap_line(line: &str) -> Option<(u32, u32)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "input" || parts.next()? != "tap" {
        return None;
    }
    let x = parts.next()?.parse::<u32>().ok()?;
    let y = parts.next()?.parse::<u32>().ok()?;
    Some((x, y))
}

struct EmulatorConsoleClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    screen_width: u32,
    screen_height: u32,
}

impl EmulatorConsoleClient {
    fn connect(port: u16, screen_width: u32, screen_height: u32) -> Option<Self> {
        let auth_path = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|h| PathBuf::from(h).join(".emulator_console_auth_token"))?;
        let token = std::fs::read_to_string(auth_path).ok()?;
        let token = token.trim();
        if token.is_empty() {
            return None;
        }

        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250)).ok()?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut writer = stream;

        // Drain initial greeting lines until "OK".
        let mut line = String::new();
        for _ in 0..16 {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return None,
                Ok(_) if line.trim() == "OK" => break,
                Ok(_) => {}
            }
        }

        writer
            .write_all(format!("auth {token}\r\n").as_bytes())
            .ok()?;
        writer.flush().ok()?;

        let mut authed = false;
        for _ in 0..8 {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line.trim() == "OK" => {
                    authed = true;
                    break;
                }
                Ok(_) if line.trim_start().starts_with("KO") => break,
                Ok(_) => {}
            }
        }

        if !authed {
            return None;
        }

        debug!(
            port,
            screen = %format!("{screen_width}x{screen_height}"),
            "enabled Android Emulator Console direct touch fast-path"
        );
        Some(Self {
            reader,
            writer,
            screen_width: screen_width.max(1),
            screen_height: screen_height.max(1),
        })
    }

    fn send_command(&mut self, cmd: &str) -> bool {
        if self.writer.write_all(cmd.as_bytes()).is_err() || self.writer.flush().is_err() {
            return false;
        }
        let mut line = String::new();
        for _ in 0..4 {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) | Err(_) => return false,
                Ok(_) if line.trim() == "OK" => return true,
                Ok(_) if line.trim_start().starts_with("KO") => return false,
                Ok(_) => {}
            }
        }
        false
    }

    fn send_motion(&mut self, action: MotionAction, px: u32, py: u32) -> bool {
        let cmd = format_emu_console_touch_line(
            action,
            px,
            py,
            self.screen_width,
            self.screen_height,
        );
        self.send_command(&cmd)
    }
}

fn run_persistent_adb_worker(
    adb_path: PathBuf,
    serial: String,
    screen_size: Option<(u32, u32)>,
    state: Arc<PersistentQueueState>,
) {
    let mut writer_opt: Option<BufWriter<ChildStdin>> = None;
    let mut evdev_probed: Option<Option<EvdevTouchDevice>> = None;
    let mut emu_console_probed: Option<Option<EmulatorConsoleClient>> = None;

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

        // Fast-path 1: Android Emulator Console TCP direct VirtIO touch injection
        // (zero Java forks, works on non-root Play Store AVDs).
        if emu_console_probed.is_none() {
            let client = parse_emulator_console_port(&serial).and_then(|port| {
                let (w, h) = screen_size.unwrap_or((1080, 1920));
                EmulatorConsoleClient::connect(port, w, h)
            });
            emu_console_probed = Some(client);
        }

        if let Some(Some(console)) = emu_console_probed.as_mut() {
            if let Some((action, x, y)) = parse_motion_line(&item.line) {
                if console.send_motion(action, x, y) {
                    continue;
                }
                // Connection dropped; fall through to ADB shell fallback.
                emu_console_probed = Some(None);
            } else if let Some((x, y)) = parse_tap_line(&item.line) {
                if console.send_motion(MotionAction::Down, x, y)
                    && console.send_motion(MotionAction::Up, x, y)
                {
                    continue;
                }
                emu_console_probed = Some(None);
            }
        }

        if evdev_probed.is_none() {
            evdev_probed = Some(probe_evdev_touch_device(&adb_path, &serial));
        }

        let payload_line = match evdev_probed.as_ref().and_then(|opt| opt.as_ref()) {
            Some(dev) => match parse_motion_line(&item.line) {
                Some((action, x, y)) => dev.format_motionevent_line(action, x, y),
                None => item.line,
            },
            None => item.line,
        };

        let mut written = false;
        if let Some(writer) = writer_opt.as_mut() {
            let alive = state
                .active_child
                .lock()
                .ok()
                .and_then(|mut g| g.as_mut().map(|c| matches!(c.try_wait(), Ok(None))))
                .unwrap_or(false);
            if alive && writer.write_all(payload_line.as_bytes()).is_ok() && writer.flush().is_ok()
            {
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
                        .write_all(payload_line.as_bytes())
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
    screen_size: Option<(u32, u32)>,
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
            screen_size: None,
            dry_run: false,
            state: Arc::new(PersistentQueueState {
                inner: Mutex::new(PersistentQueueInner::default()),
                cv: Condvar::new(),
                active_child: Mutex::new(None),
            }),
            worker: Mutex::new(None),
        }
    }

    /// Sets the target guest screen dimensions in pixels for direct Emulator Console touch scaling.
    pub fn with_screen_size(mut self, width: u32, height: u32) -> Self {
        if width > 0 && height > 0 {
            self.screen_size = Some((width, height));
        }
        self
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
            let screen_size = self.screen_size;
            let state = Arc::clone(&self.state);
            let handle = thread::Builder::new()
                .name("androplay-adb-input".to_string())
                .spawn(move || run_persistent_adb_worker(adb_path, serial, screen_size, state))?;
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
