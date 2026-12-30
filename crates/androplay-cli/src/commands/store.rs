//! `store` commands.

use std::fs;
use std::path::PathBuf;

use androplay_adb::AdbClient;
use androplay_app::adb_target;
use androplay_store::{search_entries, RepoConfig, RepoSource, StoreEntry};
use androplay_vmm::discover_runtimes;
use anyhow::{Context, Result};
use uuid::Uuid;

use crate::cli::*;

pub(crate) fn cmd_store(action: &StoreAction) -> Result<()> {
    match action {
        StoreAction::ListRepos => cmd_store_list_repos(),
        StoreAction::AddRepo { name, kind, url } => cmd_store_add_repo(name, *kind, url),
        StoreAction::Search { query, refresh } => cmd_store_search(query, *refresh),
        StoreAction::Install { target, serial } => cmd_store_install(target, serial.as_deref()),
    }
}

fn cmd_store_list_repos() -> Result<()> {
    let config = RepoConfig::load_or_default(&RepoConfig::default_repos_path())?;
    if config.repos.is_empty() {
        println!("No repositories configured.");
        return Ok(());
    }

    for repo in &config.repos {
        let status = if repo.enabled { "enabled" } else { "disabled" };
        println!(
            "{} [{}] ({:?}) - {} [{}]",
            repo.name, status, repo.kind, repo.url, repo.id
        );
    }
    Ok(())
}

fn cmd_store_add_repo(name: &str, kind: CliRepoKind, url: &str) -> Result<()> {
    let repos_path = RepoConfig::default_repos_path();
    let mut config = RepoConfig::load_or_default(&repos_path)?;
    config.repos.push(RepoSource {
        id: Uuid::new_v4(),
        name: name.to_string(),
        kind: kind.into(),
        url: url.to_string(),
        enabled: true,
    });
    config.save(&repos_path)?;
    println!(
        "Added repository '{}' ({}) to {}",
        name,
        url,
        repos_path.display()
    );
    Ok(())
}

fn cmd_store_search(query: &str, refresh: bool) -> Result<()> {
    let entries = collect_store_entries(refresh)?;
    let matches = search_entries(&entries, query, None);
    if matches.is_empty() {
        println!("No packages found matching '{query}'.");
        return Ok(());
    }

    for entry in matches {
        println!(
            "{} ({}) v{} [{}] - {}",
            entry.title, entry.package_name, entry.version, entry.repo_name, entry.summary
        );
    }
    Ok(())
}

fn cmd_store_install(target: &str, serial: Option<&str>) -> Result<()> {
    if target.starts_with("http://") || target.starts_with("https://") {
        let filename = androplay_app::store::download_filename(target);
        let (resolved_serial, output) =
            download_and_install_bundle(target, &filename, None, serial)?;
        println!(
            "Installed {} on {}{}",
            target,
            resolved_serial,
            if output.is_empty() {
                String::new()
            } else {
                format!(": {output}")
            }
        );
        return Ok(());
    }

    let entries = collect_store_entries(false)?;
    let entry = androplay_app::store::find_entry(&entries, target)
        .cloned()
        .with_context(|| {
            format!("no package found matching '{target}' (try `store search {target} --refresh`)")
        })?;

    let filename = androplay_app::store::download_filename(&entry.download_url);
    let expected_sha = entry.sha256.as_deref().filter(|s| !s.trim().is_empty());
    let (resolved_serial, output) =
        download_and_install_bundle(&entry.download_url, &filename, expected_sha, serial)?;

    println!(
        "Installed {} ({}) v{} on {}{}",
        entry.title,
        entry.package_name,
        entry.version,
        resolved_serial,
        if output.is_empty() {
            String::new()
        } else {
            format!(": {output}")
        }
    );
    Ok(())
}

fn collect_store_entries(refresh: bool) -> Result<Vec<StoreEntry>> {
    androplay_app::store::collect_entries(refresh, |warning| eprintln!("Warning: {warning}"))
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn download_and_install_bundle(
    url: &str,
    filename: &str,
    expected_sha256: Option<&str>,
    serial: Option<&str>,
) -> Result<(String, String)> {
    let dest_path =
        std::env::temp_dir().join(format!("androplay_{}_{}", std::process::id(), filename));
    let _guard = TempFileGuard(dest_path.clone());

    let discovery = discover_runtimes();
    let adb = AdbClient::from_optional_path(discovery.adb_path.clone())?;
    let resolved_serial = adb_target::resolve_serial(&adb, serial)?;

    let cancel = std::sync::atomic::AtomicBool::new(false);
    let output = androplay_app::store::download_verify_install(
        &adb,
        &resolved_serial,
        url,
        &dest_path,
        expected_sha256,
        &cancel,
        |_| {},
    )?;
    Ok((resolved_serial, output))
}
