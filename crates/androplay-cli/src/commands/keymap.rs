//! `keymap-export` command.

use anyhow::Result;

use crate::cli::{CliGame, KeymapExportArgs};

/// Exports a built-in keymap profile via the shared keymapper service.
pub(crate) fn cmd_keymap_export(args: &KeymapExportArgs) -> Result<()> {
    let profile = match args.game {
        CliGame::Archero2 => androplay_input::archero2_default_profile(),
    };
    let format = androplay_app::keymapper::export_profile(&profile, &args.output_path)?;
    let label = match format {
        androplay_app::keymapper::ExportFormat::Json => "JSON",
        androplay_app::keymapper::ExportFormat::Toml => "TOML",
    };
    println!(
        "Exported '{}' keymap ({label}) to {}",
        profile.name,
        args.output_path.display()
    );
    Ok(())
}
