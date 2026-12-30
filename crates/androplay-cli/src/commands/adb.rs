//! ADB-backed commands (`snapshot`, `install-apk`).

use androplay_adb::{
    delete_avd_snapshot, list_avd_snapshots, load_avd_snapshot, save_avd_snapshot, AdbClient,
};
use androplay_app::adb_target;
use androplay_vmm::discover_runtimes;
use anyhow::{bail, Result};

use crate::cli::*;

pub(crate) fn cmd_snapshot(action: &SnapshotAction) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;

    match action {
        SnapshotAction::List { serial } => {
            let resolved = adb_target::resolve_serial(&adb, serial.as_deref())?;
            let snapshots = list_avd_snapshots(&adb, &resolved)?;
            if snapshots.is_empty() {
                println!("No snapshots found on {resolved}.");
                return Ok(());
            }
            println!("Snapshots on {resolved} ({}):", snapshots.len());
            for snap in snapshots {
                println!("- {} ({})", snap.name, snap.size_or_tag);
            }
        }
        SnapshotAction::Save { name, serial } => {
            let resolved = adb_target::resolve_serial(&adb, serial.as_deref())?;
            let out = save_avd_snapshot(&adb, &resolved, name)?;
            println!("Saved snapshot '{name}' on {resolved}: {out}");
        }
        SnapshotAction::Load { name, serial } => {
            let resolved = adb_target::resolve_serial(&adb, serial.as_deref())?;
            let out = load_avd_snapshot(&adb, &resolved, name)?;
            println!("Loaded snapshot '{name}' on {resolved}: {out}");
        }
        SnapshotAction::Delete { name, serial } => {
            let resolved = adb_target::resolve_serial(&adb, serial.as_deref())?;
            let out = delete_avd_snapshot(&adb, &resolved, name)?;
            println!("Deleted snapshot '{name}' on {resolved}: {out}");
        }
    }

    Ok(())
}

pub(crate) fn cmd_install_apk(args: &InstallApkArgs) -> Result<()> {
    if !args.apk_path.is_file() {
        bail!("APK file not found: {}", args.apk_path.display());
    }

    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let serial = adb_target::resolve_serial(&adb, args.serial.as_deref())?;

    let output = adb.install_apk(&serial, &args.apk_path)?;
    println!(
        "Installed {} on {}{}",
        args.apk_path.display(),
        serial,
        if output.is_empty() {
            String::new()
        } else {
            format!(": {output}")
        }
    );
    Ok(())
}
