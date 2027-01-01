//! ADB (Android Debug Bridge) client wrapper for device management and guest commands.

use std::fs;
use std::path::{Path, PathBuf};

use androplay_core::{AdvancedGraphicsConfig, FpsCap};
pub mod error;
pub mod snapshots;

use error::ResultExt;
pub use error::{AdbError, Result};

pub use snapshots::{
    delete_avd_snapshot, list_avd_snapshots, load_avd_snapshot, parse_avd_snapshot_list,
    save_avd_snapshot, SnapshotInfo,
};

use serde::{Deserialize, Serialize};

/// Metadata for a connected Android device reported by `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbDevice {
    /// Device serial or `host:port` endpoint.
    pub serial: String,
    /// Connection state (e.g., `"device"`, `"offline"`, `"unauthorized"`).
    pub state: String,
    /// Optional device model name parsed from `model:<name>`.
    pub model: Option<String>,
}

/// Frame-timing telemetry parsed from `adb shell dumpsys gfxinfo <package>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GfxFrameStats {
    /// Total frames rendered in the sampled window.
    pub total_frames: u32,
    /// Number of janky frames that missed the VSync deadline.
    pub janky_frames: u32,
    /// Percentage of frames that were janky (`0.0..=100.0`).
    pub janky_percent: f32,
    /// 50th-percentile frame duration in milliseconds.
    pub p50_ms: f32,
    /// 90th-percentile frame duration in milliseconds.
    pub p90_ms: f32,
    /// 95th-percentile frame duration in milliseconds.
    pub p95_ms: f32,
    /// 99th-percentile frame duration in milliseconds.
    pub p99_ms: f32,
}

/// Wrapper around `adb.exe` for querying devices, installing APKs, and running shell commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbClient {
    adb_path: PathBuf,
}

impl AdbClient {
    /// Creates a new `AdbClient` backed by the given `adb.exe` path.
    pub fn new(adb_path: impl Into<PathBuf>) -> Self {
        Self {
            adb_path: adb_path.into(),
        }
    }

    /// Creates an `AdbClient` from discovered host runtimes.
    pub fn from_optional_path(adb_path: Option<PathBuf>) -> Result<Self> {
        let path = adb_path
            .context("adb.exe was not found in PATH or standard installation directories")?;
        Ok(Self::new(path))
    }

    /// Returns the path to the underlying `adb.exe` binary.
    pub fn path(&self) -> &Path {
        &self.adb_path
    }

    /// Lists connected devices and emulators via `adb devices -l`.
    pub fn devices(&self) -> Result<Vec<AdbDevice>> {
        let stdout = self.run_adb(&["devices", "-l"])?;
        Ok(parse_adb_devices(&stdout))
    }

    /// Installs an APK package onto the target device (`adb -s <serial> install -r <apk_path>`).
    pub fn install_apk(&self, serial: &str, apk_path: &Path) -> Result<String> {
        let apk_str = apk_path
            .to_str()
            .context("APK path contains invalid UTF-8")?;
        self.run_adb(&["-s", serial, "install", "-r", apk_str])
    }

    /// Installs a split-APK set onto the target device (`adb -s <serial> install-multiple -r <apks...>`).
    pub fn install_multiple_apks(&self, serial: &str, apk_paths: &[PathBuf]) -> Result<String> {
        if apk_paths.is_empty() {
            return Err(AdbError::InvalidInput(
                "no APK files provided for install-multiple".to_string(),
            ));
        }
        let mut args = vec![
            "-s".to_string(),
            serial.to_string(),
            "install-multiple".to_string(),
            "-r".to_string(),
        ];
        for path in apk_paths {
            let s = path.to_str().context("APK path contains invalid UTF-8")?;
            args.push(s.to_string());
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_adb(&refs)
    }

    /// Pushes a local file or directory (such as an `.obb` asset) onto the target device.
    pub fn push_path(&self, serial: &str, local: &Path, remote: &str) -> Result<String> {
        let local_str = local
            .to_str()
            .context("local path contains invalid UTF-8")?;
        self.run_adb(&["-s", serial, "push", local_str, remote])
    }

    /// Overrides the guest display resolution (`wm size <width>x<height>`).
    pub fn set_resolution(&self, serial: &str, width: u32, height: u32) -> Result<String> {
        self.shell(serial, &format!("wm size {width}x{height}"))
    }

    /// Overrides the guest display pixel density (`wm density <dpi>`).
    pub fn set_density(&self, serial: &str, dpi: u32) -> Result<String> {
        self.shell(serial, &format!("wm density {dpi}"))
    }

    /// Locks auto-rotation off and sets the guest display rotation (`0..=3`, i.e. 0°/90°/180°/270°).
    pub fn set_user_rotation(&self, serial: &str, rotation: u8) -> Result<()> {
        if rotation > 3 {
            return Err(AdbError::InvalidInput(format!(
                "invalid Android user_rotation {rotation}: must be 0..=3"
            )));
        }
        self.shell(serial, "settings put system accelerometer_rotation 0")?;
        self.shell(
            serial,
            &format!("settings put system user_rotation {rotation}"),
        )?;
        Ok(())
    }

    /// Resets the guest display resolution and pixel density to hardware defaults.
    pub fn reset_resolution_and_density(&self, serial: &str) -> Result<()> {
        self.shell(serial, "wm size reset")?;
        self.shell(serial, "wm density reset")?;
        Ok(())
    }

    /// Launches an Android application package using its default launcher activity.
    pub fn launch_package(&self, serial: &str, package_name: &str) -> Result<String> {
        let pkg = validate_android_package_name(package_name)?;
        self.shell(
            serial,
            &format!("monkey -p {pkg} -c android.intent.category.LAUNCHER 1"),
        )
    }

    /// Opens the Android "Add Google account" settings screen on the target device.
    pub fn open_google_add_account(&self, serial: &str) -> Result<String> {
        self.shell(
            serial,
            "am start -a android.settings.ADD_ACCOUNT_SETTINGS --esa account_types com.google",
        )
    }

    /// Types text into the currently focused guest input field via `adb shell input text`.
    pub fn input_text(&self, serial: &str, text: &str) -> Result<String> {
        let escaped = escape_adb_input_text(text);
        self.shell(serial, &format!("input text {escaped}"))
    }

    /// Pastes potentially multi-line host clipboard text into the currently focused guest
    /// input field via `adb shell input text`, emitting `KEYCODE_ENTER` between lines.
    pub fn paste_text(&self, serial: &str, text: &str) -> Result<()> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        for (idx, line) in lines.iter().enumerate() {
            if !line.is_empty() {
                self.input_text(serial, line)?;
            }
            if idx + 1 < lines.len() {
                self.shell(serial, "input keyevent 66")?;
            }
        }
        Ok(())
    }

    /// Automates the Android Google Sign-In UI via ADB + `uiautomator` (opens Add Account,
    /// skips "Sign in with ease" if shown, enters `email`, and optionally enters `password`).
    pub fn auto_google_signin(
        &self,
        serial: &str,
        email: &str,
        password: Option<&str>,
    ) -> Result<String> {
        self.open_google_add_account(serial)?;
        std::thread::sleep(std::time::Duration::from_millis(1800));

        // Handle "Sign in with ease" / SKIP screen if present, then locate the email field.
        let mut email_coords = None;
        for _ in 0..12 {
            if let Ok(xml) = self.dump_ui_xml(serial) {
                if let Some((sx, sy)) = find_node_center(&xml, "text=\"SKIP\"") {
                    let _ = self.shell(serial, &format!("input tap {sx} {sy}"));
                    std::thread::sleep(std::time::Duration::from_millis(1400));
                    continue;
                }
                if let Some(coords) = find_node_center(&xml, "resource-id=\"identifierId\"")
                    .or_else(|| find_node_center(&xml, "class=\"android.widget.EditText\""))
                {
                    email_coords = Some(coords);
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(800));
        }

        let Some((ex, ey)) = email_coords else {
            return Err(AdbError::DeviceError(format!(
                "timed out waiting for Google Sign-In email field on {serial}"
            )));
        };

        self.shell(serial, &format!("input tap {ex} {ey}"))?;
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.input_text(serial, email)?;
        std::thread::sleep(std::time::Duration::from_millis(300));

        if let Ok(xml) = self.dump_ui_xml(serial) {
            if let Some((nx, ny)) = find_node_center(&xml, "text=\"NEXT\"") {
                let _ = self.shell(serial, &format!("input tap {nx} {ny}"));
            } else {
                let _ = self.shell(serial, "input keyevent 66");
            }
        } else {
            let _ = self.shell(serial, "input keyevent 66");
        }

        let Some(pw) = password.filter(|s| !s.is_empty()) else {
            return Ok(format!(
                "Entered email {email} on {serial}; finish password/2FA on device."
            ));
        };

        std::thread::sleep(std::time::Duration::from_millis(1800));
        let mut pw_coords = None;
        for _ in 0..12 {
            if let Ok(xml) = self.dump_ui_xml(serial) {
                if let Some(coords) = find_node_center(&xml, "password=\"true\"") {
                    pw_coords = Some(coords);
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(800));
        }

        let Some((px, py)) = pw_coords else {
            return Ok(format!(
                "Submitted email {email} on {serial}; password field did not appear automatically (complete on device)."
            ));
        };

        self.shell(serial, &format!("input tap {px} {py}"))?;
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.input_text(serial, pw)?;
        std::thread::sleep(std::time::Duration::from_millis(300));

        if let Ok(xml) = self.dump_ui_xml(serial) {
            if let Some((nx, ny)) = find_node_center(&xml, "text=\"NEXT\"") {
                let _ = self.shell(serial, &format!("input tap {nx} {ny}"));
            } else {
                let _ = self.shell(serial, "input keyevent 66");
            }
        } else {
            let _ = self.shell(serial, "input keyevent 66");
        }

        Ok(format!(
            "Submitted email & password for {email} on {serial}; approve 2FA/terms on device if prompted."
        ))
    }

    fn dump_ui_xml(&self, serial: &str) -> Result<String> {
        self.shell(
            serial,
            "rm -f /sdcard/ap_ui.xml && uiautomator dump /sdcard/ap_ui.xml >/dev/null && cat /sdcard/ap_ui.xml",
        )
    }

    /// Disables simulated HSPA cellular data, Private DNS, captive-portal checks, and Wi-Fi
    /// power-save/scanning overhead so guest traffic routes strictly over fast Wi-Fi.
    pub fn optimize_guest_network(&self, serial: &str) -> Result<String> {
        const CMD: &str = "svc data disable 2>/dev/null || true; \
            settings put global mobile_data 0 2>/dev/null || true; \
            settings put global mobile_data_always_on 0 2>/dev/null || true; \
            settings put global private_dns_mode off 2>/dev/null || true; \
            settings put global captive_portal_mode 0 2>/dev/null || true; \
            settings put global wifi_sleep_policy 2 2>/dev/null || true; \
            settings put global wifi_scan_always_enabled 0 2>/dev/null || true; \
            svc wifi enable 2>/dev/null || true; \
            setprop net.dns1 1.1.1.1 2>/dev/null || true; \
            setprop net.dns2 8.8.8.8 2>/dev/null || true";
        self.shell(serial, CMD)?;
        Ok(format!(
            "Applied guest Wi-Fi/DNS/latency optimizations on {serial}"
        ))
    }

    /// Disables window/transition/animator animations, enables the cached-apps freezer,
    /// and requests Android fixed-performance mode for snappier guest responsiveness.
    pub fn optimize_guest_performance(&self, serial: &str) -> Result<String> {
        const CMD: &str = "settings put global window_animation_scale 0 2>/dev/null || true; \
            settings put global transition_animation_scale 0 2>/dev/null || true; \
            settings put global animator_duration_scale 0 2>/dev/null || true; \
            settings put global cached_apps_freezer enabled 2>/dev/null || true; \
            cmd power set-fixed-performance-mode-enabled true 2>/dev/null || true";
        self.shell(serial, CMD)?;
        Ok(format!(
            "Applied guest animation/freezer/fixed-performance optimizations on {serial}"
        ))
    }

    /// Returns `true` when Android reports `sys.boot_completed == 1`.
    pub fn is_boot_completed(&self, serial: &str) -> bool {
        self.shell(serial, "getprop sys.boot_completed")
            .map(|out| out.trim() == "1")
            .unwrap_or(false)
    }

    /// Runs ART AOT compilation (`cmd package compile -m speed-profile -f <package>`)
    /// to eliminate in-game DEX/JIT compilation stutters.
    pub fn compile_package_aot(&self, serial: &str, package: &str) -> Result<String> {
        let pkg = validate_android_package_name(package)?;
        self.shell(serial, &format!("cmd package compile -m speed-profile -f {pkg}"))
    }

    /// Queries the package name of the currently focused foreground Android application.
    pub fn get_foreground_package(&self, serial: &str) -> Result<Option<String>> {
        let output = self.shell(
            serial,
            "dumpsys window displays 2>/dev/null | grep -E 'mCurrentFocus|mFocusedApp' || dumpsys activity activities 2>/dev/null | grep -E 'topResumedActivity|mResumedActivity' || true",
        )?;
        Ok(parse_foreground_package(&output))
    }

    /// Applies live Android graphics `setprop` tweaks derived from [`AdvancedGraphicsConfig`]
    /// and returns the executed shell commands.
    pub fn apply_graphics_tweaks(
        &self,
        serial: &str,
        cfg: &AdvancedGraphicsConfig,
    ) -> Result<Vec<String>> {
        let commands = build_graphics_tweak_commands(cfg);
        for cmd in &commands {
            self.shell(serial, cmd)?;
        }
        Ok(commands)
    }

    /// Applies live Android frame-pacing and FPS cap `setprop` tweaks derived from
    /// [`FpsCap`] and `vsync` and returns the executed shell commands.
    pub fn apply_fps_tweaks(
        &self,
        serial: &str,
        fps_cap: FpsCap,
        vsync: bool,
    ) -> Result<Vec<String>> {
        let commands = build_fps_tweak_commands(fps_cap, vsync);
        for cmd in &commands {
            self.shell(serial, cmd)?;
        }
        Ok(commands)
    }

    /// Queries frame-timing telemetry for `package` via `dumpsys gfxinfo <package>`.
    pub fn query_gfxinfo(&self, serial: &str, package: &str) -> Result<GfxFrameStats> {
        let pkg = validate_android_package_name(package)?;
        let output = self.shell(serial, &format!("dumpsys gfxinfo {pkg}"))?;
        Ok(parse_gfxinfo_stats(&output))
    }

    /// Clears accumulated `gfxinfo` frame stats for `package` so a fresh window can be sampled.
    pub fn reset_gfxinfo(&self, serial: &str, package: &str) -> Result<()> {
        let pkg = validate_android_package_name(package)?;
        self.shell(serial, &format!("dumpsys gfxinfo {pkg} reset"))?;
        Ok(())
    }

    /// Captures a PNG screenshot from `serial` via `adb -s <serial> exec-out screencap -p`
    /// and writes the bytes atomically to `dest_path`, creating parent directories as needed.
    pub fn capture_screenshot_png(&self, serial: &str, dest_path: &Path) -> Result<()> {
        let args = ["-s", serial, "exec-out", "screencap", "-p"];
        let mut command = androplay_platform::no_window_command(&self.adb_path);
        command.args(args);
        let output = command.output().with_context(|| {
            format!(
                "failed to execute {} with args {:?}",
                self.adb_path.display(),
                args
            )
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(AdbError::CommandFailed(format!(
                "adb screencap failed on {serial} (exit {:?}): {}",
                output.status.code(),
                stderr
            )));
        }
        const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
        if output.stdout.len() < PNG_MAGIC.len() || !output.stdout.starts_with(PNG_MAGIC) {
            return Err(AdbError::DeviceError(format!(
                "adb screencap returned invalid or empty PNG payload for {serial}"
            )));
        }

        write_bytes_atomically(dest_path, &output.stdout)
    }

    /// Executes an arbitrary shell command on the target device (`adb -s <serial> shell <cmd>`).
    pub fn shell(&self, serial: &str, cmd: &str) -> Result<String> {
        self.run_adb(&["-s", serial, "shell", cmd])
    }

    /// Executes an arbitrary ADB command with the given arguments and returns trimmed stdout.
    pub fn run_adb(&self, args: &[&str]) -> Result<String> {
        let mut command = androplay_platform::no_window_command(&self.adb_path);
        command.args(args);
        let output = command.output().with_context(|| {
            format!(
                "failed to execute {} with args {:?}",
                self.adb_path.display(),
                args
            )
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        if !output.status.success() {
            return Err(AdbError::CommandFailed(format!(
                "adb command {:?} failed (exit {:?}): {}",
                args,
                output.status.code(),
                if stderr.is_empty() { &stdout } else { &stderr }
            )));
        }

        Ok(stdout)
    }
}

/// Validates an Android application package identifier before interpolating it into `adb shell`.
pub fn validate_android_package_name(package_name: &str) -> Result<&str> {
    let pkg = package_name.trim();
    if pkg.is_empty()
        || !pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
    {
        return Err(AdbError::InvalidInput(format!(
            "invalid Android package name: '{package_name}'"
        )));
    }
    Ok(pkg)
}

/// Escapes text for safe use with `adb shell input text`.
///
/// Wraps the payload in POSIX single quotes (escaping `'` as `'\''`) and converts spaces to `%s`
/// so symbols like `@`, `#`, `$`, `!`, `(`, and `)` are passed literally to Android `input text`.
pub fn escape_adb_input_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 4);
    escaped.push('\'');
    for ch in text.chars() {
        match ch {
            '\r' | '\n' | '\0' => {}
            ' ' => escaped.push_str("%s"),
            '\'' => escaped.push_str("'\\''"),
            _ => escaped.push(ch),
        }
    }
    escaped.push('\'');
    escaped
}

/// Finds the first `<node ...>` containing `needle` in `uiautomator` XML and returns its `(x, y)` center.
pub fn find_node_center(xml: &str, needle: &str) -> Option<(u32, u32)> {
    for segment in xml.split("<node ") {
        if !segment.contains(needle) {
            continue;
        }
        let Some(bounds_idx) = segment.find("bounds=\"[") else {
            continue;
        };
        let rest = &segment[bounds_idx + 8..];
        let Some(end_quote) = rest.find('"') else {
            continue;
        };
        let bounds_str = &rest[..end_quote];
        let Some((p1, p2)) = bounds_str
            .strip_prefix('[')?
            .strip_suffix(']')?
            .split_once("][")
        else {
            continue;
        };
        let (x1, y1) = p1.split_once(',')?;
        let (x2, y2) = p2.split_once(',')?;
        let x1: u32 = x1.parse().ok()?;
        let y1: u32 = y1.parse().ok()?;
        let x2: u32 = x2.parse().ok()?;
        let y2: u32 = y2.parse().ok()?;
        return Some((x1.saturating_add(x2) / 2, y1.saturating_add(y2) / 2));
    }
    None
}

/// Parses the foreground Android package name from `dumpsys window displays` or
/// `dumpsys activity activities` output.
pub fn parse_foreground_package(output: &str) -> Option<String> {
    fn extract_package_from_line(line: &str) -> Option<String> {
        for token in line.split_whitespace() {
            let clean = token.trim_matches(|c| matches!(c, '{' | '}' | ',' | ')' | '('));
            if let Some((pkg, activity)) = clean.split_once('/') {
                if !pkg.is_empty()
                    && !activity.is_empty()
                    && pkg.contains('.')
                    && validate_android_package_name(pkg).is_ok()
                {
                    return Some(pkg.to_string());
                }
            }
        }
        None
    }

    let mut current_focus = None;
    let mut focused_app = None;
    let mut resumed_activity = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.contains("mCurrentFocus") && current_focus.is_none() {
            current_focus = extract_package_from_line(trimmed);
        } else if trimmed.contains("mFocusedApp") && focused_app.is_none() {
            focused_app = extract_package_from_line(trimmed);
        } else if (trimmed.contains("topResumedActivity") || trimmed.contains("mResumedActivity"))
            && resumed_activity.is_none()
        {
            resumed_activity = extract_package_from_line(trimmed);
        }
    }

    current_focus.or(focused_app).or(resumed_activity)
}

/// Parses the stdout of `adb devices -l` into structured [`AdbDevice`] records.
pub fn parse_adb_devices(output: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") || trimmed.starts_with('*')
        {
            continue;
        }

        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };

        let model = parts
            .find_map(|token| token.strip_prefix("model:"))
            .map(ToString::to_string);

        devices.push(AdbDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
        });
    }
    devices
}

/// Returns the thumbnail PNG path for `instance_id`
/// (`%LOCALAPPDATA%\AndroPlay\thumbnails\<id>.png`).
pub fn instance_thumbnail_path(instance_id: uuid::Uuid) -> PathBuf {
    androplay_core::AppConfig::default_data_dir()
        .join("thumbnails")
        .join(format!("{instance_id}.png"))
}

fn write_bytes_atomically(dest_path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("failed to create directory {}", parent.display()))?;

    let tmp_path = parent.join(format!(".tmp_{}.png", uuid::Uuid::new_v4()));
    if let Err(err) = fs::write(&tmp_path, bytes) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err).with_context(|| format!("failed to write {}", tmp_path.display()));
    }
    if let Err(err) = fs::rename(&tmp_path, dest_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err).with_context(|| {
            format!(
                "failed to rename {} to {}",
                tmp_path.display(),
                dest_path.display()
            )
        });
    }
    Ok(())
}

/// Builds Android `setprop` shell commands for live graphics tuning from [`AdvancedGraphicsConfig`].
///
/// Keeps `debug.hwui.renderer` on `skiagl` because Android 14's `libhwui` (`VulkanManager`)
/// aborts under Windows `gfxstream` when forced to `skiavk` (missing `VK_KHR_EXTERNAL_SEMAPHORE_FD`).
/// Native Vulkan games still use host Vulkan directly via `libvulkan.so`.
pub fn build_graphics_tweak_commands(cfg: &AdvancedGraphicsConfig) -> Vec<String> {
    vec![
        "setprop debug.hwui.renderer skiagl".to_string(),
        format!(
            "setprop debug.egl.force_msaa {}",
            if cfg.msaa_samples > 0 { 1 } else { 0 }
        ),
        format!(
            "setprop debug.sf.disable_backpressure {}",
            if cfg.low_latency_present { 1 } else { 0 }
        ),
        format!(
            "setprop debug.hwui.use_buffer_age {}",
            if cfg.triple_buffering { 1 } else { 0 }
        ),
    ]
}

/// Builds Android `setprop` shell commands for frame-pacing and FPS cap tuning.
pub fn build_fps_tweak_commands(fps_cap: FpsCap, vsync: bool) -> Vec<String> {
    let mut cmds = vec![format!(
        "setprop debug.sf.latch_unsignaled {}",
        if !vsync { 1 } else { 0 }
    )];
    if let Some(fps) = fps_cap.as_u32() {
        cmds.push(format!("setprop debug.hwui.fps_limit {fps}"));
    }
    cmds
}

/// Parses `adb shell dumpsys gfxinfo <package>` output into [`GfxFrameStats`].
pub fn parse_gfxinfo_stats(output: &str) -> GfxFrameStats {
    let mut stats = GfxFrameStats::default();
    let mut parsed_janky_pct = false;

    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Total frames rendered:") {
            if let Ok(val) = rest.trim().parse::<u32>() {
                stats.total_frames = val;
            }
        } else if let Some(rest) = trimmed.strip_prefix("Janky frames:") {
            let mut tokens = rest.split_whitespace();
            if let Some(count_str) = tokens.next() {
                if let Ok(count) = count_str.parse::<u32>() {
                    stats.janky_frames = count;
                }
            }
            if let Some(pct_token) = tokens.next() {
                let cleaned = pct_token.trim_matches(|c| c == '(' || c == ')' || c == '%');
                if let Ok(pct) = cleaned.parse::<f32>() {
                    stats.janky_percent = pct;
                    parsed_janky_pct = true;
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("50th percentile:") {
            if let Some(ms) = parse_ms_value(rest) {
                stats.p50_ms = ms;
            }
        } else if let Some(rest) = trimmed.strip_prefix("90th percentile:") {
            if let Some(ms) = parse_ms_value(rest) {
                stats.p90_ms = ms;
            }
        } else if let Some(rest) = trimmed.strip_prefix("95th percentile:") {
            if let Some(ms) = parse_ms_value(rest) {
                stats.p95_ms = ms;
            }
        } else if let Some(rest) = trimmed.strip_prefix("99th percentile:") {
            if let Some(ms) = parse_ms_value(rest) {
                stats.p99_ms = ms;
            }
        }
    }

    if !parsed_janky_pct && stats.total_frames > 0 {
        stats.janky_percent = (stats.janky_frames as f32 / stats.total_frames as f32) * 100.0;
    }

    stats
}

fn parse_ms_value(raw: &str) -> Option<f32> {
    let trimmed = raw.trim().trim_end_matches("ms").trim();
    trimmed.parse::<f32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_list_output() {
        let sample = "\
List of devices attached
* daemon not running; starting now at tcp:5037
* daemon started successfully
emulator-5554          device product:sdk_gphone64_x86_64 model:Pixel_8_Pro device:emu64xa
127.0.0.1:58526        offline
";
        let devices = parse_adb_devices(sample);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].serial, "emulator-5554");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model.as_deref(), Some("Pixel_8_Pro"));
        assert_eq!(devices[1].serial, "127.0.0.1:58526");
        assert_eq!(devices[1].state, "offline");
        assert_eq!(devices[1].model, None);
    }

    #[test]
    fn escapes_email_and_spaces_for_adb_input_text() {
        assert_eq!(
            escape_adb_input_text("player.one+test@example.com"),
            "'player.one+test@example.com'"
        );
        assert_eq!(escape_adb_input_text("hello world"), "'hello%sworld'");
    }

    #[test]
    fn escapes_shell_metacharacters_for_adb_input_text() {
        assert_eq!(
            escape_adb_input_text("p@ss!w0rd$1 & (test)"),
            "'p@ss!w0rd$1%s&%s(test)'"
        );
        assert_eq!(escape_adb_input_text("it's"), "'it'\\''s'");
    }

    #[test]
    fn find_node_center_extracts_midpoint_from_uiautomator_xml() {
        let xml = r#"<hierarchy><node index="0" text="SKIP" bounds="[21,1762][184,1888]" /><node index="1" resource-id="identifierId" bounds="[65,758][1015,900]" /></hierarchy>"#;
        assert_eq!(find_node_center(xml, "text=\"SKIP\""), Some((102, 1825)));
        assert_eq!(
            find_node_center(xml, "resource-id=\"identifierId\""),
            Some((540, 829))
        );
        assert_eq!(find_node_center(xml, "password=\"true\""), None);
    }

    #[test]
    fn parse_gfxinfo_stats_extracts_frame_metrics() {
        let sample = "\
Applications Graphics Acceleration Info:
Uptime: 984231 Realtime: 984231

** Graphics info for pid 4120 [com.example.game] **

Stats since: 123456789ns
Total frames rendered: 1200
Janky frames: 42 (3.50%)
50th percentile: 6ms
90th percentile: 11.5ms
95th percentile: 14ms
99th percentile: 22ms
Number Missed Vsync: 10
";
        let stats = parse_gfxinfo_stats(sample);
        assert_eq!(stats.total_frames, 1200);
        assert_eq!(stats.janky_frames, 42);
        assert!((stats.janky_percent - 3.50).abs() < 0.001);
        assert!((stats.p50_ms - 6.0).abs() < 0.001);
        assert!((stats.p90_ms - 11.5).abs() < 0.001);
        assert!((stats.p95_ms - 14.0).abs() < 0.001);
        assert!((stats.p99_ms - 22.0).abs() < 0.001);
    }

    #[test]
    fn parse_gfxinfo_stats_handles_empty_output() {
        let stats = parse_gfxinfo_stats("");
        assert_eq!(stats, GfxFrameStats::default());
    }

    #[test]
    fn build_graphics_tweak_commands_reflects_advanced_config() {
        let mut cfg = AdvancedGraphicsConfig {
            vulkan_enabled: true,
            msaa_samples: 4,
            low_latency_present: true,
            triple_buffering: true,
            ..Default::default()
        };

        let cmds = build_graphics_tweak_commands(&cfg);
        assert_eq!(
            cmds,
            vec![
                "setprop debug.hwui.renderer skiagl",
                "setprop debug.egl.force_msaa 1",
                "setprop debug.sf.disable_backpressure 1",
                "setprop debug.hwui.use_buffer_age 1",
            ]
        );

        cfg.vulkan_enabled = false;
        cfg.msaa_samples = 0;
        cfg.low_latency_present = false;
        cfg.triple_buffering = false;

        let cmds_off = build_graphics_tweak_commands(&cfg);
        assert_eq!(
            cmds_off,
            vec![
                "setprop debug.hwui.renderer skiagl",
                "setprop debug.egl.force_msaa 0",
                "setprop debug.sf.disable_backpressure 0",
                "setprop debug.hwui.use_buffer_age 0",
            ]
        );
    }

    #[test]
    fn instance_thumbnail_path_targets_thumbnails_dir() {
        let id = uuid::Uuid::nil();
        let path = instance_thumbnail_path(id);
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("00000000-0000-0000-0000-000000000000.png")
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("thumbnails")
        );
    }

    #[test]
    fn write_bytes_atomically_creates_dirs_and_replaces_target() {
        let temp_dir =
            std::env::temp_dir().join(format!("androplay_thumb_test_{}", uuid::Uuid::new_v4()));
        let dest = temp_dir.join("nested").join("thumb.png");

        write_bytes_atomically(&dest, b"first").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"first");

        write_bytes_atomically(&dest, b"second").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"second");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn set_user_rotation_rejects_out_of_range_values() {
        let client = AdbClient::new("nonexistent-adb.exe");
        let err = client.set_user_rotation("emulator-5554", 4).unwrap_err();
        assert!(err.to_string().contains("must be 0..=3"));

        let err2 = client.set_user_rotation("emulator-5554", 255).unwrap_err();
        assert!(err2.to_string().contains("must be 0..=3"));
    }

    #[test]
    fn validate_android_package_name_rejects_shell_metacharacters() {
        assert_eq!(
            validate_android_package_name("com.xq.archeroii").unwrap(),
            "com.xq.archeroii"
        );
        assert!(validate_android_package_name("").is_err());
        assert!(validate_android_package_name("com.foo; rm -rf /").is_err());
        assert!(validate_android_package_name("com.foo && id").is_err());
    }

    #[test]
    fn build_fps_tweak_commands_handles_vsync_and_caps() {
        assert_eq!(
            build_fps_tweak_commands(FpsCap::Fps165, false),
            vec![
                "setprop debug.sf.latch_unsignaled 1",
                "setprop debug.hwui.fps_limit 165",
            ]
        );
        assert_eq!(
            build_fps_tweak_commands(FpsCap::Fps60, true),
            vec![
                "setprop debug.sf.latch_unsignaled 0",
                "setprop debug.hwui.fps_limit 60",
            ]
        );
        assert_eq!(
            build_fps_tweak_commands(FpsCap::Unlimited, false),
            vec!["setprop debug.sf.latch_unsignaled 1"]
        );
        assert_eq!(
            build_fps_tweak_commands(FpsCap::Unlimited, true),
            vec!["setprop debug.sf.latch_unsignaled 0"]
        );
    }

    #[test]
    fn parse_foreground_package_extracts_from_window_and_activity_dumpsys() {
        let window_out = "\
  mCurrentFocus=Window{a1b2c3d u0 com.xq.archeroii/com.unity3d.player.UnityPlayerActivity}
  mFocusedApp=ActivityRecord{98765 u0 com.xq.archeroii/com.unity3d.player.UnityPlayerActivity t12}
";
        assert_eq!(
            parse_foreground_package(window_out).as_deref(),
            Some("com.xq.archeroii")
        );

        let fallback_focus = "\
  mCurrentFocus=Window{12345 u0 StatusBar}
  mFocusedApp=AppWindowToken{abc token=Token{def ActivityRecord{111 u0 com.example.game/.MainActivity t4}}}
";
        assert_eq!(
            parse_foreground_package(fallback_focus).as_deref(),
            Some("com.example.game")
        );

        let activity_out =
            "  topResumedActivity=ActivityRecord{abc u0 com.android.vending/.AssetBrowserActivity t9}";
        assert_eq!(
            parse_foreground_package(activity_out).as_deref(),
            Some("com.android.vending")
        );

        assert_eq!(parse_foreground_package("mCurrentFocus=null\n"), None);
        assert_eq!(parse_foreground_package(""), None);
    }
}
