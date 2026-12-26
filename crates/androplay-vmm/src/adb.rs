//! ADB (Android Debug Bridge) client wrapper for device management and guest commands.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::discovery::RuntimeDiscovery;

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
    pub fn from_discovery(discovery: &RuntimeDiscovery) -> Result<Self> {
        let path = discovery
            .adb_path
            .clone()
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

    /// Overrides the guest display resolution (`wm size <width>x<height>`).
    pub fn set_resolution(&self, serial: &str, width: u32, height: u32) -> Result<String> {
        self.shell(serial, &format!("wm size {width}x{height}"))
    }

    /// Overrides the guest display pixel density (`wm density <dpi>`).
    pub fn set_density(&self, serial: &str, dpi: u32) -> Result<String> {
        self.shell(serial, &format!("wm density {dpi}"))
    }

    /// Launches an Android application package using its default launcher activity.
    pub fn launch_package(&self, serial: &str, package_name: &str) -> Result<String> {
        self.shell(
            serial,
            &format!("monkey -p {package_name} -c android.intent.category.LAUNCHER 1"),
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

    /// Executes an arbitrary shell command on the target device (`adb -s <serial> shell <cmd>`).
    pub fn shell(&self, serial: &str, cmd: &str) -> Result<String> {
        self.run_adb(&["-s", serial, "shell", cmd])
    }

    fn run_adb(&self, args: &[&str]) -> Result<String> {
        let mut command = Command::new(&self.adb_path);
        command.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = command
            .output()
            .with_context(|| {
                format!(
                    "failed to execute {} with args {:?}",
                    self.adb_path.display(),
                    args
                )
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        if !output.status.success() {
            bail!(
                "adb command {:?} failed (exit {:?}): {}",
                args,
                output.status.code(),
                if stderr.is_empty() { &stdout } else { &stderr }
            );
        }

        Ok(stdout)
    }
}

/// Escapes text for safe use with `adb shell input text`.
///
/// Spaces are converted to `%s` and shell metacharacters are backslash-escaped.
pub fn escape_adb_input_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            ' ' => escaped.push_str("%s"),
            '\\' | '\'' | '"' | '(' | ')' | '&' | ';' | '<' | '>' | '|' | '$' | '`' | '*'
            | '?' | '#' | '@' | '!' | '~' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Parses the stdout of `adb devices -l` into structured [`AdbDevice`] records.
pub fn parse_adb_devices(output: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of devices")
            || trimmed.starts_with('*')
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
            r"player.one+test\@example.com"
        );
        assert_eq!(
            escape_adb_input_text("hello world"),
            "hello%sworld"
        );
    }

    #[test]
    fn escapes_shell_metacharacters_for_adb_input_text() {
        let raw = r#"\'"()&;<>|$`*?#@!~"#;
        let expected = r#"\\\'\"\(\)\&\;\<\>\|\$\`\*\?\#\@\!\~"#;
        assert_eq!(escape_adb_input_text(raw), expected);

        assert_eq!(
            escape_adb_input_text("p@ss!w0rd$1 & (test)"),
            r"p\@ss\!w0rd\$1%s\&%s\(test\)"
        );
    }
}
