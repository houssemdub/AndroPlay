//! `probe` and `doctor` commands.

use std::path::Path;

use androplay_platform::{probe_host_hardware, HostHardwareInfo};
use androplay_vmm::{discover_runtimes, CheckStatus, RuntimeDiscovery};
use anyhow::Result;

use crate::cli::*;

pub(crate) fn cmd_probe(args: &ProbeArgs) -> Result<()> {
    let hardware = probe_host_hardware();
    let runtimes = discover_runtimes();

    if args.json {
        let payload = serde_json::json!({
            "hardware": hardware,
            "runtimes": runtimes,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        print_probe_pretty(&hardware, &runtimes);
    }

    Ok(())
}

fn print_probe_pretty(hw: &HostHardwareInfo, rt: &RuntimeDiscovery) {
    println!("=== Host Hardware ===");
    println!("CPU:              {}", hw.cpu_brand);
    println!(
        "Cores:            {} physical / {} logical",
        hw.physical_cores, hw.logical_cores
    );
    println!(
        "RAM:              {} MB total / {} MB available",
        hw.total_ram_mb, hw.available_ram_mb
    );
    println!(
        "GPUs:             {}",
        if hw.gpu_names.is_empty() {
            "None detected".to_string()
        } else {
            hw.gpu_names.join(", ")
        }
    );
    println!("Display Refresh:  {} Hz", hw.primary_refresh_hz);
    println!(
        "WHPX Supported:   {}",
        if hw.whpx_supported { "yes" } else { "no" }
    );

    println!();
    println!("=== Discovered Runtimes ===");
    println!(
        "adb.exe:          {}",
        format_opt_path(rt.adb_path.as_deref())
    );
    println!(
        "emulator.exe:     {}",
        format_opt_path(rt.android_emulator_path.as_deref())
    );
    println!(
        "qemu-system:      {}",
        format_opt_path(rt.qemu_path.as_deref())
    );
    println!(
        "crosvm.exe:       {}",
        format_opt_path(rt.crosvm_path.as_deref())
    );
    println!(
        "WSA Installed:    {}",
        if rt.wsa_installed { "yes" } else { "no" }
    );
}

fn format_opt_path(path: Option<&Path>) -> String {
    path.map(|p| p.display().to_string())
        .unwrap_or_else(|| "not found".to_string())
}

pub(crate) fn cmd_doctor(json: bool) -> Result<()> {
    let (_host, _runtimes, report) = androplay_app::doctor::run_host_doctor();

    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for check in &report.checks {
            let tag = match check.status {
                CheckStatus::Pass => "PASS",
                CheckStatus::Warn => "WARN",
                CheckStatus::Fail => "FAIL",
            };
            println!("[{tag}] {}: {}", check.title, check.detail);
            if let Some(hint) = &check.fix_hint {
                println!("       hint: {hint}");
            }
        }
        println!(
            "Summary: {} passed, {} warned, {} failed",
            report.passed, report.warned, report.failed
        );
    }

    if !report.is_healthy() {
        std::process::exit(1);
    }

    Ok(())
}
