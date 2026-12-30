//! Integration tests for the `androplay_cli` library target.

use androplay_cli::cli::{Cli, Commands};
use clap::Parser;

#[test]
fn cli_lib_parses_doctor_and_probe() {
    let doctor = Cli::try_parse_from(["androplay-cli", "doctor", "--json"]).unwrap();
    assert!(matches!(doctor.command, Commands::Doctor { json: true }));

    let probe = Cli::try_parse_from(["androplay-cli", "probe", "--json"]).unwrap();
    assert!(matches!(probe.command, Commands::Probe(args) if args.json));
}
