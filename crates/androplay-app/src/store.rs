//! Store catalog loading, lookup, and download/verify/install pipeline.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use androplay_adb::AdbClient;
use androplay_store::{
    download_file_with_progress, fetch_repo_entries, install_bundle_via_adb, load_cached_entries,
    search_entries, verify_sha256, DownloadProgress, RepoConfig, RepoSource, StoreEntry,
};
use anyhow::{Context, Result};

/// Fetches every repo in `repos`, returning combined entries plus `"<repo>: <error>"` warnings.
pub fn fetch_repos(repos: &[RepoSource]) -> (Vec<StoreEntry>, Vec<String>) {
    let mut combined = Vec::new();
    let mut warnings = Vec::new();
    for repo in repos {
        match fetch_repo_entries(repo) {
            Ok(entries) => combined.extend(entries),
            Err(err) => warnings.push(format!("{}: {err}", repo.name)),
        }
    }
    (combined, warnings)
}

/// Loads entries for all enabled configured repos, using cached indexes unless `refresh`.
/// Per-repo failures are reported through `on_warning` and do not abort the load.
pub fn collect_entries(
    refresh: bool,
    mut on_warning: impl FnMut(String),
) -> Result<Vec<StoreEntry>> {
    let config = RepoConfig::load_or_default(&RepoConfig::default_repos_path())?;
    let mut all_entries = Vec::new();
    for repo in config.repos.iter().filter(|r| r.enabled) {
        let loaded = if refresh {
            fetch_repo_entries(repo)
        } else {
            match load_cached_entries(repo.id) {
                Ok(Some(cached)) => Ok(cached),
                Ok(None) => fetch_repo_entries(repo),
                Err(err) => {
                    on_warning(format!(
                        "corrupt cache for '{}', refetching: {err}",
                        repo.name
                    ));
                    fetch_repo_entries(repo)
                }
            }
        };
        match loaded {
            Ok(entries) => all_entries.extend(entries),
            Err(err) => on_warning(format!("failed to load repository '{}': {err}", repo.name)),
        }
    }
    Ok(all_entries)
}

/// Finds an entry by exact package name, exact title, then best search match.
pub fn find_entry<'a>(entries: &'a [StoreEntry], target: &str) -> Option<&'a StoreEntry> {
    let trimmed = target.trim();
    entries
        .iter()
        .find(|e| e.package_name.eq_ignore_ascii_case(trimmed))
        .or_else(|| {
            entries
                .iter()
                .find(|e| e.title.eq_ignore_ascii_case(trimmed))
        })
        .or_else(|| search_entries(entries, trimmed, None).into_iter().next())
}

/// Derives a safe local filename (alphanumerics, `.`, `-`, `_`) with a bundle extension from `url`.
pub fn download_filename(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    let raw_name = without_query.rsplit('/').next().unwrap_or_default().trim();
    let sanitized: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let lower = sanitized.to_ascii_lowercase();
    if [".apk", ".xapk", ".apkm", ".zip"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        sanitized
    } else if sanitized.is_empty() || sanitized.chars().all(|c| c == '.') {
        "package.apk".to_string()
    } else {
        format!("{sanitized}.apk")
    }
}

/// Downloads `url` to `dest_path`, verifies `expected_sha256` when non-empty, and installs the
/// bundle on `serial`, returning the `adb install` output.
pub fn download_verify_install(
    client: &AdbClient,
    serial: &str,
    url: &str,
    dest_path: &Path,
    expected_sha256: Option<&str>,
    cancel: &AtomicBool,
    on_progress: impl FnMut(DownloadProgress),
) -> Result<String> {
    let downloaded = download_file_with_progress(url, dest_path, cancel, on_progress)
        .with_context(|| format!("failed to download {url}"))?;
    if let Some(expected) = expected_sha256.filter(|s| !s.trim().is_empty()) {
        if let Err(err) = verify_sha256(&downloaded, expected) {
            let _ = std::fs::remove_file(&downloaded);
            return Err(err.into());
        }
    }
    Ok(install_bundle_via_adb(client, serial, &downloaded)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_handles_queries_fragments_and_fallbacks() {
        assert_eq!(
            download_filename("https://e.com/a/Game_4.5.apk?dl=1"),
            "Game_4.5.apk"
        );
        assert_eq!(download_filename("https://e.com/g.xapk#frag"), "g.xapk");
        assert_eq!(
            download_filename("https://e.com/download/latest"),
            "latest.apk"
        );
        assert_eq!(download_filename("https://e.com/"), "package.apk");
        assert_eq!(
            download_filename("https://e.com/..%2f..%2fevil"),
            "..%2f..%2fevil".replace('%', "_") + ".apk"
        );
    }

    #[test]
    fn fetch_repos_with_none_is_empty() {
        let (entries, warnings) = fetch_repos(&[]);
        assert!(entries.is_empty() && warnings.is_empty());
    }
}
