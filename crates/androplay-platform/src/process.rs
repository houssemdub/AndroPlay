//! Child-process helpers shared by every crate that spawns external tools.

use std::ffi::OsStr;
use std::process::Command;

/// Win32 `CREATE_NO_WINDOW` process creation flag (suppresses console windows).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configures `command` to run without a console window on Windows (no-op elsewhere).
pub fn apply_no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Builds a [`Command`] for `program` that will not flash a console window on Windows.
pub fn no_window_command<S: AsRef<OsStr>>(program: S) -> Command {
    let mut command = Command::new(program);
    apply_no_window(&mut command);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_window_command_preserves_program() {
        let command = no_window_command("adb.exe");
        assert_eq!(command.get_program(), "adb.exe");
    }

    #[test]
    fn apply_no_window_is_chainable() {
        let mut command = Command::new("x");
        apply_no_window(&mut command).arg("y");
        assert_eq!(command.get_args().count(), 1);
    }
}
