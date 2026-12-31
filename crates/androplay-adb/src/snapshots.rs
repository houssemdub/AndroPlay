//! Android emulator AVD snapshot management via ADB `emu avd snapshot` commands.

use crate::error::{AdbError, Result};
use serde::{Deserialize, Serialize};

use crate::AdbClient;

/// Metadata for an Android Virtual Device (AVD) snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    /// Snapshot name or tag.
    pub name: String,
    /// Snapshot size (e.g., `"512M"`) or secondary tag/identifier.
    pub size_or_tag: String,
}

/// Lists available AVD snapshots on the target emulator (`adb -s <serial> emu avd snapshot list`).
pub fn list_avd_snapshots(adb: &AdbClient, serial: &str) -> Result<Vec<SnapshotInfo>> {
    let stdout = adb.run_adb(&["-s", serial, "emu", "avd", "snapshot", "list"])?;
    Ok(parse_avd_snapshot_list(&stdout))
}

/// Saves the current emulator state to a named AVD snapshot (`adb -s <serial> emu avd snapshot save <name>`).
pub fn save_avd_snapshot(adb: &AdbClient, serial: &str, name: &str) -> Result<String> {
    let name = validate_snapshot_name(name)?;
    adb.run_adb(&["-s", serial, "emu", "avd", "snapshot", "save", name])
}

/// Loads a named AVD snapshot on the target emulator (`adb -s <serial> emu avd snapshot load <name>`).
pub fn load_avd_snapshot(adb: &AdbClient, serial: &str, name: &str) -> Result<String> {
    let name = validate_snapshot_name(name)?;
    adb.run_adb(&["-s", serial, "emu", "avd", "snapshot", "load", name])
}

/// Deletes a named AVD snapshot from the target emulator (`adb -s <serial> emu avd snapshot delete <name>`).
pub fn delete_avd_snapshot(adb: &AdbClient, serial: &str, name: &str) -> Result<String> {
    let name = validate_snapshot_name(name)?;
    adb.run_adb(&["-s", serial, "emu", "avd", "snapshot", "delete", name])
}

fn validate_snapshot_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AdbError::InvalidInput(
            "snapshot name cannot be empty".to_string(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(AdbError::InvalidInput(format!(
            "snapshot name '{trimmed}' may only contain ASCII letters, digits, '.', '_', or '-'"
        )));
    }
    Ok(trimmed)
}

/// Parses the stdout of `adb emu avd snapshot list` into [`SnapshotInfo`] entries.
pub fn parse_avd_snapshot_list(output: &str) -> Vec<SnapshotInfo> {
    let mut snapshots = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.eq_ignore_ascii_case("OK")
            || line.starts_with("List of snapshots")
            || line.starts_with("No snapshots")
            || line.chars().all(|c| c == '-')
        {
            continue;
        }

        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.is_empty() {
            continue;
        }
        // Skip table header row: `ID TAG SIZE DATE VM CLOCK`
        if cols[0].eq_ignore_ascii_case("ID")
            && cols.get(1).is_some_and(|c| c.eq_ignore_ascii_case("TAG"))
        {
            continue;
        }

        let (name, size_or_tag) = if cols.len() >= 3 {
            let tag = if cols[1] == "--" { cols[0] } else { cols[1] };
            (tag.to_string(), cols[2].to_string())
        } else if cols.len() == 2 {
            (cols[1].to_string(), cols[0].to_string())
        } else {
            (cols[0].to_string(), String::new())
        };

        if !name.is_empty() && name != "--" {
            snapshots.push(SnapshotInfo { name, size_or_tag });
        }
    }
    snapshots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_avd_snapshot_list_extracts_names() {
        let sample = "\
List of snapshots present on all disks:
ID        TAG                 SIZE                DATE                      VM CLOCK
--        default_boot        512M                2026-01-15 10:20:30       00:00:42.100
1         raid_boss_farm      1280M               2026-01-16 14:05:00       00:12:03.500
OK
";
        let parsed = parse_avd_snapshot_list(sample);
        assert_eq!(
            parsed,
            vec![
                SnapshotInfo {
                    name: "default_boot".to_string(),
                    size_or_tag: "512M".to_string(),
                },
                SnapshotInfo {
                    name: "raid_boss_farm".to_string(),
                    size_or_tag: "1280M".to_string(),
                },
            ]
        );
    }

    #[test]
    fn validate_snapshot_name_rejects_spaces_and_injection() {
        assert_eq!(
            validate_snapshot_name("snap_1.0-ok").unwrap(),
            "snap_1.0-ok"
        );
        assert!(validate_snapshot_name("").is_err());
        assert!(validate_snapshot_name("bad name").is_err());
        assert!(validate_snapshot_name("bad\nkill").is_err());
    }
}
