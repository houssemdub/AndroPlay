//! Subcommand implementations; each delegates to `androplay-app` services where possible.

mod adb;
mod instances;
mod keymap;
mod probe;
mod store;
mod update;

use std::path::Path;

use anyhow::Result;

use crate::cli::{Cli, Commands};

/// Dispatches a parsed [`Cli`] to its subcommand handler.
pub fn dispatch(command: Commands, config_path: &Path) -> Result<()> {
    match command {
        Commands::Probe(args) => probe::cmd_probe(&args),
        Commands::Doctor { json } => probe::cmd_doctor(json),
        Commands::List { json } => instances::cmd_list(config_path, json),
        Commands::Ps { json } => instances::cmd_ps(json),
        Commands::Create(args) => instances::cmd_create(config_path, &args),
        Commands::Clone(args) => instances::cmd_clone(config_path, &args),
        Commands::Plan(args) => instances::cmd_plan(config_path, &args),
        Commands::Start(args) => instances::cmd_start(config_path, &args),
        Commands::Stop { target } => instances::cmd_stop(config_path, &target),
        Commands::Snapshot { action } => adb::cmd_snapshot(&action),
        Commands::Up { file } => instances::cmd_up(config_path, &file),
        Commands::Down { file } => instances::cmd_down(config_path, &file),
        Commands::InstallApk(args) => adb::cmd_install_apk(&args),
        Commands::Bench(args) => adb::cmd_bench(&args),
        Commands::OptimizeApp(args) => adb::cmd_optimize_app(&args),
        Commands::KeymapExport(args) => keymap::cmd_keymap_export(&args),
        Commands::Store { action } => store::cmd_store(&action),
        Commands::Update { action } => update::cmd_update(action),
        Commands::CreateBridge { name } => instances::cmd_create_bridge(&name),
        Commands::SetupBlissos(args) => instances::cmd_setup_blissos(config_path, &args),
    }
}

/// Parses nothing; runs an already-parsed CLI invocation.
pub fn run_cli(cli: Cli) -> Result<()> {
    let config_path = cli
        .config
        .unwrap_or_else(androplay_core::AppConfig::default_config_path);
    dispatch(cli.command, &config_path)
}
