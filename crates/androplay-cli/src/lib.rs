//! Library target for `androplay-cli`: clap definitions and command handlers.

pub mod cli;
pub mod commands;

use anyhow::Result;
use clap::Parser;
use tracing_subscriber::EnvFilter;

/// Initializes `tracing` from `RUST_LOG` (default `warn`).
pub fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

/// Parses `std::env::args` and runs the selected subcommand.
pub fn run() -> Result<()> {
    init_tracing();
    commands::run_cli(cli::Cli::parse())
}
