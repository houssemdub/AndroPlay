//! Instance and fleet lifecycle commands.

use std::path::Path;

use androplay_adb::AdbClient;
use androplay_app::instances::find_instance;
use androplay_core::{AppConfig, FleetSpec, InstanceConfig, Orientation};
use androplay_platform::{estimate_admission, probe_host_hardware};
use androplay_vmm::{
    build_launch_plan, discover_runtimes, generate_avd_config_ini, InstanceManager,
};
use anyhow::{bail, Result};

use crate::cli::*;

pub(crate) fn cmd_list(config_path: &Path, json: bool) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&config.instances)?);
        return Ok(());
    }

    if config.instances.is_empty() {
        println!(
            "No instances configured in {}. Use `androplay-cli create <name>` to add one.",
            config_path.display()
        );
        return Ok(());
    }

    println!("Configured instances ({}):", config.instances.len());
    for inst in &config.instances {
        let fps = inst
            .fps_cap
            .as_u32()
            .map(|v| format!("{v} FPS"))
            .unwrap_or_else(|| "Unlimited".to_string());
        println!(
            "- {} [{}] | {} | {}x{} @{}dpi | {}c / {}MB | {} | {}",
            inst.name,
            inst.id,
            inst.backend,
            inst.width,
            inst.height,
            inst.dpi,
            inst.cpu_cores,
            inst.ram_mb,
            fps,
            inst.gpu
        );
    }

    Ok(())
}

pub(crate) fn cmd_ps(json: bool) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let devices = adb.devices()?;

    if json {
        println!("{}", serde_json::to_string_pretty(&devices)?);
        return Ok(());
    }

    if devices.is_empty() {
        println!("No connected ADB devices or emulators found.");
        return Ok(());
    }

    println!("Connected ADB devices ({}):", devices.len());
    for dev in &devices {
        let model = dev.model.as_deref().unwrap_or("-");
        println!("- {} | {} | model: {}", dev.serial, dev.state, model);
    }

    Ok(())
}

pub(crate) fn cmd_create(config_path: &Path, args: &CreateArgs) -> Result<()> {
    let mut config = AppConfig::load_or_default(config_path)?;
    if config
        .instances
        .iter()
        .any(|inst| inst.name.eq_ignore_ascii_case(&args.name))
    {
        bail!("an instance named '{}' already exists", args.name);
    }

    let mut instance = InstanceConfig::create_preset_gaming_portrait(&args.name);
    if let Some(width) = args.width {
        instance.width = width;
    }
    if let Some(height) = args.height {
        instance.height = height;
    }
    if let Some(dpi) = args.dpi {
        instance.dpi = dpi;
    }
    if let Some(cores) = args.cores {
        instance.cpu_cores = cores;
    }
    if let Some(ram) = args.ram {
        instance.ram_mb = ram;
    }
    if let Some(fps) = args.fps {
        instance.fps_cap = fps;
    }
    if let Some(backend) = args.backend {
        instance.backend = backend.into();
    }
    if let Some(gpu) = args.gpu {
        instance.gpu = gpu.into();
    }

    instance.orientation = if instance.width > instance.height {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };

    let summary_id = instance.id;
    let summary_name = instance.name.clone();
    config.instances.push(instance);
    config.save(config_path)?;

    println!(
        "Created instance '{}' ({}) and saved to {}",
        summary_name,
        summary_id,
        config_path.display()
    );
    Ok(())
}

pub(crate) fn cmd_clone(config_path: &Path, args: &CloneArgs) -> Result<()> {
    let mut config = AppConfig::load_or_default(config_path)?;
    if config
        .instances
        .iter()
        .any(|inst| inst.name.eq_ignore_ascii_case(&args.new_name))
    {
        bail!("an instance named '{}' already exists", args.new_name);
    }

    let source = find_instance(&config.instances, &args.source_name_or_id)?.clone();
    let cloned = source.clone_instance(&args.new_name);
    let cloned_id = cloned.id;
    config.instances.push(cloned);
    config.save(config_path)?;

    println!(
        "Cloned '{}' -> '{}' ({}) and saved to {}",
        source.name,
        args.new_name,
        cloned_id,
        config_path.display()
    );
    Ok(())
}

pub(crate) fn cmd_plan(config_path: &Path, args: &TargetArgs) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    let instance = find_instance(&config.instances, &args.name_or_id)?;
    let discovery = discover_runtimes();
    let plan = build_launch_plan(instance, &discovery)?;
    let config_ini = generate_avd_config_ini(instance);

    println!(
        "=== LaunchPlan for '{}' ({}) ===",
        instance.name, instance.id
    );
    println!("Binary: {}", plan.program.display());
    println!("Args:   {}", plan.args.join(" "));
    if let Some(dir) = &plan.working_dir {
        println!("CWD:    {}", dir.display());
    }
    if !plan.env.is_empty() {
        println!("Env:");
        for (k, v) in &plan.env {
            println!("  {k}={v}");
        }
    }
    if !plan.notes.is_empty() {
        println!("Notes:");
        for note in &plan.notes {
            println!("  - {note}");
        }
    }

    println!();
    println!("=== Generated AVD config.ini ===");
    print!("{config_ini}");
    Ok(())
}

pub(crate) fn cmd_start(config_path: &Path, args: &TargetArgs) -> Result<()> {
    let config = AppConfig::load_or_default(config_path)?;
    let instance = find_instance(&config.instances, &args.name_or_id)?;
    let discovery = discover_runtimes();
    let mut manager = InstanceManager::new();
    let running = manager.launch_instance(instance, &discovery)?;

    println!(
        "Started '{}' ({}) | backend: {} | PID: {} | started_at: {}",
        instance.name, running.instance_id, running.backend, running.pid, running.started_at
    );
    Ok(())
}

pub(crate) fn cmd_stop(config_path: &Path, target: &str) -> Result<()> {
    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let devices = adb.devices()?;
    let online_emulators: Vec<_> = devices
        .iter()
        .filter(|d| d.state == "device" && d.serial.starts_with("emulator-"))
        .collect();

    if target.eq_ignore_ascii_case("all") {
        if online_emulators.is_empty() {
            println!("No running ADB emulator instances found.");
            return Ok(());
        }
        for dev in &online_emulators {
            adb.run_adb(&["-s", &dev.serial, "emu", "kill"])?;
            println!("Stopped emulator {}", dev.serial);
        }
        return Ok(());
    }

    let serial = if devices.iter().any(|d| d.serial == target) || target.starts_with("emulator-") {
        target.to_string()
    } else {
        let config = AppConfig::load_or_default(config_path)?;
        let instance = find_instance(&config.instances, target)?;
        match online_emulators.len() {
            0 => bail!(
                "instance '{}' resolved, but no running ADB emulator was found",
                instance.name
            ),
            1 => online_emulators[0].serial.clone(),
            n => {
                let list = online_emulators
                    .iter()
                    .map(|d| d.serial.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!(
                    "instance '{}' resolved, but {n} running emulators exist ({list}); pass an explicit serial",
                    instance.name
                );
            }
        }
    };

    adb.run_adb(&["-s", &serial, "emu", "kill"])?;
    println!("Stopped emulator {serial}");
    Ok(())
}

pub(crate) fn cmd_up(config_path: &Path, file: &Path) -> Result<()> {
    let spec = FleetSpec::load_from_file(file)?;
    let fleet_instances = spec.to_instance_configs()?;
    let mut config = AppConfig::load_or_default(config_path)?;

    let mut added = 0usize;
    let mut existing = 0usize;
    for inst in &fleet_instances {
        if config
            .instances
            .iter()
            .any(|cur| cur.name.eq_ignore_ascii_case(&inst.name))
        {
            existing += 1;
        } else {
            config.instances.push(inst.clone());
            added += 1;
        }
    }

    config.save(config_path)?;

    let hw = probe_host_hardware();
    let sample_ram_mb = fleet_instances
        .iter()
        .map(|i| i.ram_mb)
        .max()
        .unwrap_or(4096);
    let admission = estimate_admission(&hw, sample_ram_mb);

    println!(
        "Fleet '{}' provisioned to {}: {} added, {} already present ({} total in spec).",
        spec.fleet.name,
        config_path.display(),
        added,
        existing,
        fleet_instances.len()
    );
    println!(
        "Admission estimate ({} MB/instance): ~{} concurrent slot(s) available (available RAM: {} MB / {} MB total, will_swap: {}).",
        admission.instance_ram_mb,
        admission.estimated_slots,
        admission.available_ram_mb,
        admission.total_ram_mb,
        admission.will_swap
    );
    Ok(())
}

pub(crate) fn cmd_down(config_path: &Path, file: &Path) -> Result<()> {
    let spec = FleetSpec::load_from_file(file)?;
    let mut config = AppConfig::load_or_default(config_path)?;
    let before = config.instances.len();

    config.instances.retain(|inst| {
        !spec
            .instance
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&inst.name))
    });

    let removed = before.saturating_sub(config.instances.len());
    config.save(config_path)?;

    println!(
        "Fleet '{}' down: removed {} instance(s) from {} ({} remaining).",
        spec.fleet.name,
        removed,
        config_path.display(),
        config.instances.len()
    );
    Ok(())
}

pub(crate) fn cmd_create_bridge(name: &str) -> Result<()> {
    let created = androplay_bootstrap::ensure_tap_adapter(name)?;
    println!("Bridge adapter ready: {created}");
    Ok(())
}

pub(crate) fn cmd_setup_blissos(config_path: &Path, args: &SetupBlissosArgs) -> Result<()> {
    let provisioned = androplay_bootstrap::provision_blissos_instance(
        &args.name,
        args.disk_gb,
        args.iso_url.as_deref(),
        |progress| match progress {
            androplay_bootstrap::ProvisionProgress::Stage(msg) => println!("{msg}"),
            androplay_bootstrap::ProvisionProgress::Downloading {
                filename,
                downloaded_bytes,
                total_bytes,
            } => {
                let dl_mb = downloaded_bytes as f64 / (1024.0 * 1024.0);
                if let Some(total) = total_bytes {
                    let tot_mb = total as f64 / (1024.0 * 1024.0);
                    let pct = (downloaded_bytes as f64 / total.max(1) as f64) * 100.0;
                    println!("Downloading {filename}: {dl_mb:.1} / {tot_mb:.1} MB ({pct:.0}%)");
                } else {
                    println!("Downloading {filename}: {dl_mb:.1} MB");
                }
            }
            androplay_bootstrap::ProvisionProgress::Verifying(filename) => {
                println!("Verifying SHA-256 checksum for {filename}...");
            }
        },
    )?;

    let mut config = AppConfig::load_or_default(config_path)?;
    let name = provisioned.instance.name.clone();
    if let Some(slot) = config
        .instances
        .iter_mut()
        .find(|i| i.name.eq_ignore_ascii_case(&name))
    {
        *slot = provisioned.instance.clone();
    } else {
        config.instances.push(provisioned.instance.clone());
    }
    config.save(config_path)?;

    println!(
        "BlissOS instance '{}' is ready! Disk: {} | ISO: {} ({})",
        name,
        provisioned.disk_path.display(),
        provisioned.iso_path.display(),
        if provisioned.downloaded_iso {
            "downloaded & verified"
        } else {
            "reused from cache"
        }
    );
    println!("Launch via `androplay-cli start \"{name}\"` or AndroPlay UI.");
    Ok(())
}
