//! Open-source Android app repository indexing, caching, and search.

mod custom;
mod fdroid;
mod github;

pub use custom::parse_custom_json_catalog;
pub use fdroid::parse_fdroid_index;
pub use github::parse_github_release;

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{bail, Result, ResultExt};
use androplay_core::AppConfig;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};
use uuid::Uuid;

const USER_AGENT: &str = "AndroPlay/0.1";

/// Supported repository index formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepoKind {
    /// F-Droid compatible repository (`index-v1.json` or `index-v2.json`).
    FDroidIndex,
    /// GitHub Releases API endpoint (`/releases/latest` or `/releases`).
    GitHubReleases,
    /// Custom JSON catalog (`{ "apps": [...] }` or `[...]`).
    CustomJson,
}

/// Configured application repository source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSource {
    /// Unique stable identifier for the repository (used for cache filenames).
    pub id: Uuid,
    /// Human-readable display name.
    pub name: String,
    /// Repository index format.
    pub kind: RepoKind,
    /// Index or API endpoint URL.
    pub url: String,
    /// Whether this repository is enabled for syncing and search.
    pub enabled: bool,
}

/// Persistent collection of configured application repositories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoConfig {
    /// Configured repository sources.
    pub repos: Vec<RepoSource>,
}

impl Default for RepoConfig {
    fn default() -> Self {
        Self {
            repos: vec![
                RepoSource {
                    id: Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0001),
                    name: "F-Droid Main".to_string(),
                    kind: RepoKind::FDroidIndex,
                    url: "https://f-droid.org/repo/index-v1.json".to_string(),
                    enabled: true,
                },
                RepoSource {
                    id: Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0002),
                    name: "IzzyOnDroid".to_string(),
                    kind: RepoKind::FDroidIndex,
                    url: "https://apt.izzysoft.de/fdroid/repo/index-v1.json".to_string(),
                    enabled: false,
                },
                RepoSource {
                    id: Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0003),
                    name: "GitHub: NewPipe".to_string(),
                    kind: RepoKind::GitHubReleases,
                    url: "https://api.github.com/repos/TeamNewPipe/NewPipe/releases/latest"
                        .to_string(),
                    enabled: true,
                },
                RepoSource {
                    id: Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0004),
                    name: "GitHub: Obtainium".to_string(),
                    kind: RepoKind::GitHubReleases,
                    url: "https://api.github.com/repos/ImranR98/Obtainium/releases/latest"
                        .to_string(),
                    enabled: true,
                },
            ],
        }
    }
}

impl RepoConfig {
    /// Returns the default path for `repos.toml` (`%LOCALAPPDATA%\AndroPlay\repos.toml`).
    pub fn default_repos_path() -> PathBuf {
        AppConfig::default_data_dir().join("repos.toml")
    }

    /// Loads `RepoConfig` from `path`, or returns `RepoConfig::default()` if the file does not exist.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read repo config at {}", path.display()))?;
        let parsed: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse repo config at {}", path.display()))?;
        Ok(parsed)
    }

    /// Persists `RepoConfig` as TOML to `path`, creating parent directories if needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!(
                    "failed to create repo config directory {}",
                    parent.display()
                )
            })?;
        }
        let serialized = toml::to_string_pretty(self).context("failed to serialize RepoConfig")?;
        fs::write(path, serialized)
            .with_context(|| format!("failed to write repo config at {}", path.display()))?;
        Ok(())
    }
}

/// Normalized application entry from any supported repository source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreEntry {
    /// Android package name (e.g. `org.fdroid.fdroid`).
    pub package_name: String,
    /// Display title of the application.
    pub title: String,
    /// Short summary or description.
    pub summary: String,
    /// Latest version string.
    pub version: String,
    /// Optional package size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional expected SHA-256 hex digest.
    pub sha256: Option<String>,
    /// Direct download URL for the `.apk` / `.xapk` / `.apkm` artifact.
    pub download_url: String,
    /// Name of the repository that provided this entry.
    pub repo_name: String,
    /// Primary category label.
    pub category: String,
}

/// Returns the cache directory (`%LOCALAPPDATA%\AndroPlay\cache`).
pub fn cache_dir() -> PathBuf {
    AppConfig::default_data_dir().join("cache")
}

/// Returns the cache file path for a given repository ID.
pub fn cache_path_for(repo_id: Uuid) -> PathBuf {
    cache_dir().join(format!("{repo_id}.json"))
}

/// Loads cached `StoreEntry` items for `repo_id`, returning `Ok(None)` if no cache exists.
pub fn load_cached_entries(repo_id: Uuid) -> Result<Option<Vec<StoreEntry>>> {
    let path = cache_path_for(repo_id);
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("failed to read cache file {}", path.display()))?;
    let entries: Vec<StoreEntry> = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse cache file {}", path.display()))?;
    Ok(Some(entries))
}

/// Saves `StoreEntry` items for `repo_id` into the local cache directory atomically.
pub fn save_cached_entries(repo_id: Uuid, entries: &[StoreEntry]) -> Result<()> {
    let path = cache_path_for(repo_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create cache directory {}", parent.display()))?;
    }
    let json = serde_json::to_string(entries).context("failed to serialize cached entries")?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json)
        .with_context(|| format!("failed to write temp cache file {}", tmp_path.display()))?;
    fs::rename(&tmp_path, &path).with_context(|| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to rename cache file {}", path.display())
    })?;
    Ok(())
}

/// Fetches, parses, and caches entries from a remote `RepoSource`.
pub fn fetch_repo_entries(repo: &RepoSource) -> Result<Vec<StoreEntry>> {
    const MAX_INDEX_BYTES: u64 = 256 * 1024 * 1024;
    if !(repo.url.starts_with("https://") || repo.url.starts_with("http://")) {
        bail!("unsupported repository URL scheme: {}", repo.url);
    }
    debug!(repo = %repo.name, url = %repo.url, "fetching repository index");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(30))
        .timeout_write(std::time::Duration::from_secs(30))
        .build();
    let response = agent
        .get(&repo.url)
        .set("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("HTTP request failed for {}", repo.url))?;
    let mut body = String::new();
    response
        .into_reader()
        .take(MAX_INDEX_BYTES + 1)
        .read_to_string(&mut body)
        .with_context(|| format!("failed to read response body from {}", repo.url))?;
    if body.len() as u64 > MAX_INDEX_BYTES {
        bail!(
            "repository index from {} exceeds maximum size ({MAX_INDEX_BYTES} bytes)",
            repo.url
        );
    }

    let entries = match repo.kind {
        RepoKind::FDroidIndex => parse_fdroid_index(&body, &repo.name, &repo.url)?,
        RepoKind::GitHubReleases => parse_github_release(&body, &repo.name)?,
        RepoKind::CustomJson => parse_custom_json_catalog(&body, &repo.name)?,
    };

    if let Err(err) = save_cached_entries(repo.id, &entries) {
        warn!(repo = %repo.name, error = %err, "failed to write repository cache");
    }

    Ok(entries)
}

/// Searches `entries` case-insensitively by `query` and optionally filters by `repo_filter`.
pub fn search_entries<'a>(
    entries: &'a [StoreEntry],
    query: &str,
    repo_filter: Option<&str>,
) -> Vec<&'a StoreEntry> {
    let trimmed = query.trim().to_ascii_lowercase();
    let active_repo = repo_filter.filter(|s| !s.trim().is_empty());

    entries
        .iter()
        .filter(|entry| {
            if let Some(repo) = active_repo {
                if entry.repo_name != repo {
                    return false;
                }
            }
            if trimmed.is_empty() {
                return true;
            }
            entry.title.to_ascii_lowercase().contains(&trimmed)
                || entry.package_name.to_ascii_lowercase().contains(&trimmed)
                || entry.summary.to_ascii_lowercase().contains(&trimmed)
                || entry.category.to_ascii_lowercase().contains(&trimmed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fdroid_index_v1_sample() {
        let json = r#"{
            "apps": [
                {
                    "packageName": "org.example.app",
                    "name": "Example App",
                    "summary": "A sample F-Droid app",
                    "categories": ["Utilities"]
                }
            ],
            "packages": {
                "org.example.app": [
                    {
                        "versionName": "1.0.0",
                        "versionCode": 10,
                        "apkName": "org.example.app_10.apk",
                        "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                        "hashType": "sha256",
                        "size": 1024
                    },
                    {
                        "versionName": "1.2.0",
                        "versionCode": 12,
                        "apkName": "org.example.app_12.apk",
                        "hash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "hashType": "sha256",
                        "size": 2048
                    }
                ]
            }
        }"#;

        let entries = parse_fdroid_index(
            json,
            "F-Droid Main",
            "https://f-droid.org/repo/index-v1.json",
        )
        .expect("should parse v1 index");
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.package_name, "org.example.app");
        assert_eq!(e.title, "Example App");
        assert_eq!(e.version, "1.2.0");
        assert_eq!(e.size_bytes, Some(2048));
        assert_eq!(
            e.download_url,
            "https://f-droid.org/repo/org.example.app_12.apk"
        );
        assert_eq!(
            e.sha256.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(e.category, "Utilities");
    }

    #[test]
    fn parse_fdroid_index_v2_sample() {
        let json = r#"{
            "packages": {
                "com.example.v2": {
                    "metadata": {
                        "name": { "en-US": "V2 App" },
                        "summary": { "en-US": "Modern v2 summary" },
                        "categories": ["Games"]
                    },
                    "versions": {
                        "hash1": {
                            "manifest": { "versionName": "2.0.0", "versionCode": 20 },
                            "file": {
                                "name": "/com.example.v2_20.apk",
                                "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                                "size": 4096
                            }
                        }
                    }
                }
            }
        }"#;

        let entries =
            parse_fdroid_index(json, "F-Droid V2", "https://f-droid.org/repo/index-v2.json")
                .expect("should parse v2 index");
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.package_name, "com.example.v2");
        assert_eq!(e.title, "V2 App");
        assert_eq!(e.summary, "Modern v2 summary");
        assert_eq!(e.version, "2.0.0");
        assert_eq!(e.size_bytes, Some(4096));
        assert_eq!(
            e.download_url,
            "https://f-droid.org/repo/com.example.v2_20.apk"
        );
        assert_eq!(e.category, "Games");
    }

    #[test]
    fn parse_github_release_sample() {
        let json = r#"{
            "tag_name": "v4.6.1",
            "name": "Aurora Store 4.6.1",
            "body": "Bug fixes and performance improvements.\nMore details...",
            "assets": [
                {
                    "name": "AuroraStore-4.6.1.apk",
                    "browser_download_url": "https://github.com/whyorean/AuroraStore/releases/download/v4.6.1/AuroraStore-4.6.1.apk",
                    "size": 7500000
                },
                {
                    "name": "checksums.txt",
                    "browser_download_url": "https://github.com/whyorean/AuroraStore/releases/download/v4.6.1/checksums.txt",
                    "size": 128
                }
            ]
        }"#;

        let entries = parse_github_release(json, "GitHub: Aurora Store")
            .expect("should parse GitHub release");
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.version, "4.6.1");
        assert_eq!(e.size_bytes, Some(7500000));
        assert!(e.download_url.ends_with("AuroraStore-4.6.1.apk"));
        assert_eq!(e.repo_name, "GitHub: Aurora Store");
    }

    #[test]
    fn parse_custom_json_catalog_formats() {
        let wrapped = r#"{
            "apps": [
                {
                    "package_name": "com.custom.one",
                    "title": "Custom One",
                    "summary": "First custom app",
                    "version": "1.0",
                    "size_bytes": 512,
                    "download_url": "https://example.com/one.apk",
                    "category": "Tools"
                }
            ]
        }"#;
        let list = r#"[
            {
                "packageName": "com.custom.two",
                "name": "Custom Two",
                "description": "Second custom app",
                "version": "2.0",
                "size": 1024,
                "url": "https://example.com/two.xapk"
            }
        ]"#;

        let e1 = parse_custom_json_catalog(wrapped, "MyRepo").expect("wrapped catalog");
        assert_eq!(e1.len(), 1);
        assert_eq!(e1[0].package_name, "com.custom.one");
        assert_eq!(e1[0].category, "Tools");

        let e2 = parse_custom_json_catalog(list, "MyRepo").expect("array catalog");
        assert_eq!(e2.len(), 1);
        assert_eq!(e2[0].package_name, "com.custom.two");
        assert_eq!(e2[0].title, "Custom Two");
        assert_eq!(e2[0].category, "Custom");
    }

    #[test]
    fn search_entries_filters_by_query_and_repo() {
        let entries = vec![
            StoreEntry {
                package_name: "org.aurora.store".into(),
                title: "Aurora Store".into(),
                summary: "Open-source Play client".into(),
                version: "4.6".into(),
                size_bytes: None,
                sha256: None,
                download_url: "https://example.com/a.apk".into(),
                repo_name: "GitHub".into(),
                category: "Store".into(),
            },
            StoreEntry {
                package_name: "org.retroarch".into(),
                title: "RetroArch".into(),
                summary: "Emulator frontend".into(),
                version: "1.19".into(),
                size_bytes: None,
                sha256: None,
                download_url: "https://example.com/r.apk".into(),
                repo_name: "F-Droid".into(),
                category: "Games".into(),
            },
        ];

        assert_eq!(search_entries(&entries, "aurora", None).len(), 1);
        assert_eq!(search_entries(&entries, "", Some("F-Droid")).len(), 1);
        assert_eq!(search_entries(&entries, "aurora", Some("F-Droid")).len(), 0);
        assert_eq!(search_entries(&entries, "", None).len(), 2);
    }
}
