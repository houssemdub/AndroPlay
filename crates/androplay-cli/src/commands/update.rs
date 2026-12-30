//! `update` commands.

use std::io::{self, Write};

use androplay_updater::UpdateCheckResult;
use anyhow::Result;

use crate::cli::UpdateAction;

pub(crate) fn cmd_update(action: UpdateAction) -> Result<()> {
    match action {
        UpdateAction::Check { json } => {
            let result = androplay_app::update::check()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                match result {
                    UpdateCheckResult::UpToDate { current, .. } => {
                        println!("AndroPlay v{current} is up to date.");
                    }
                    UpdateCheckResult::UpdateAvailable { current, release } => {
                        println!(
                            "Update available: v{current} -> v{} ({})",
                            release.version, release.html_url
                        );
                    }
                }
            }
        }
        UpdateAction::Install { yes } => {
            let result = androplay_app::update::check()?;
            let (current, release) = match result {
                UpdateCheckResult::UpToDate { current, .. } => {
                    println!("AndroPlay v{current} is up to date.");
                    return Ok(());
                }
                UpdateCheckResult::UpdateAvailable { current, release } => (current, release),
            };

            let size_label = release
                .msi_asset
                .as_ref()
                .map(|a| androplay_app::update::format_size_mb(a.size_bytes))
                .unwrap_or_else(|| "unknown size".to_string());
            println!(
                "Update available: v{current} -> {} ({size_label})",
                release.tag_name
            );

            if !yes {
                print!("Download and install update? [y/N]: ");
                io::stdout().flush()?;
                let mut input = String::new();
                io::stdin().read_line(&mut input)?;
                let answer = input.trim().to_ascii_lowercase();
                if answer != "y" && answer != "yes" {
                    println!("Update cancelled.");
                    return Ok(());
                }
            }

            let mut last_pct: Option<u64> = None;
            let msi_path = androplay_app::update::download(&release, |p| {
                if let Some(total) = p.total_bytes.filter(|&t| t > 0) {
                    let pct = (p.downloaded_bytes * 100 / total).min(100);
                    if last_pct != Some(pct) && (pct % 10 == 0 || pct == 100) {
                        last_pct = Some(pct);
                        println!("Downloading: {pct}% ({}/{total} bytes)", p.downloaded_bytes);
                    }
                }
            })?;
            androplay_app::update::launch(&msi_path)?;
            println!("Launched installer: {}", msi_path.display());
        }
    }
    Ok(())
}
