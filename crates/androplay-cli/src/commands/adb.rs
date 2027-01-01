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

/// Rates frame pacing from gfxinfo stats.
pub(crate) fn bench_verdict(stats: &androplay_adb::GfxFrameStats) -> &'static str {
    if stats.total_frames == 0 {
        "NO DATA (is the game foreground and rendering?)"
    } else if stats.janky_percent <= 2.0 && stats.p99_ms <= 20.0 {
        "EXCELLENT (smooth 60 fps+ pacing)"
    } else if stats.janky_percent <= 8.0 && stats.p95_ms <= 22.0 {
        "GOOD"
    } else {
        "POOR (try higher CPU/RAM, Vulkan/ANGLE d3d11, or lower resolution)"
    }
}

pub(crate) fn cmd_bench(args: &BenchArgs) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let serial = adb_target::resolve_serial(&adb, args.serial.as_deref())?;

    adb.reset_gfxinfo(&serial, &args.package)?;
    if !args.json {
        println!("Sampling {} for {}s on {serial}...", args.package, args.seconds);
    }
    std::thread::sleep(std::time::Duration::from_secs(args.seconds));
    let stats = adb.query_gfxinfo(&serial, &args.package)?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&stats)?);
    } else {
        println!(
            "frames={} janky={} ({:.1}%) p50={:.1}ms p90={:.1}ms p95={:.1}ms p99={:.1}ms",
            stats.total_frames,
            stats.janky_frames,
            stats.janky_percent,
            stats.p50_ms,
            stats.p90_ms,
            stats.p95_ms,
            stats.p99_ms
        );
        println!("Verdict: {}", bench_verdict(&stats));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use androplay_adb::GfxFrameStats;

    #[test]
    fn bench_verdict_rates_frame_pacing() {
        let mut s = GfxFrameStats::default();
        assert!(bench_verdict(&s).starts_with("NO DATA"));
        s.total_frames = 600;
        s.janky_percent = 1.0;
        s.p95_ms = 9.0;
        s.p99_ms = 12.0;
        assert!(bench_verdict(&s).starts_with("EXCELLENT"));
        s.janky_percent = 5.0;
        s.p99_ms = 30.0;
        s.p95_ms = 18.0;
        assert_eq!(bench_verdict(&s), "GOOD");
        s.janky_percent = 20.0;
        assert!(bench_verdict(&s).starts_with("POOR"));
    }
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

pub(crate) fn cmd_optimize_app(args: &OptimizeAppArgs) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let serial = adb_target::resolve_serial(&adb, args.serial.as_deref())?;

    let output = adb.compile_package_aot(&serial, &args.package)?;
    println!(
        "AOT compiled {} on {}{}",
        args.package,
        serial,
        if output.is_empty() {
            String::new()
        } else {
            format!(": {output}")
        }
    );
    Ok(())
}
