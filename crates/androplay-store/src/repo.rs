//! Repository management, index parsing, caching, and search for AndroPlay Store.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use androplay_core::AppConfig;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
                format!("failed to create repo config directory {}", parent.display())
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

/// Normalizes an F-Droid index URL into the base repository URL ending with `/`.
fn normalize_fdroid_base_url(base_url: &str) -> String {
    let trimmed = base_url.trim();
    for suffix in ["index-v1.json", "index-v2.json", "index.jar", "index.xml"] {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            return format!("{}/", prefix.trim_end_matches('/'));
        }
    }
    format!("{}/", trimmed.trim_end_matches('/'))
}

/// Joins a normalized F-Droid base URL with a relative APK path.
fn join_fdroid_url(base: &str, relative: &str) -> String {
    let rel = relative.trim_start_matches('/');
    format!("{base}{rel}")
}

/// Extracts a localized string from either a plain JSON string or a locale map (e.g. `{"en-US": "..."}`).
fn extract_localized_text(val: Option<&Value>) -> String {
    let Some(v) = val else {
        return String::new();
    };
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(obj) = v.as_object() {
        for key in ["en-US", "en", "en-GB"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str) {
                return s.to_string();
            }
        }
        if let Some(s) = obj.values().find_map(Value::as_str) {
            return s.to_string();
        }
    }
    String::new()
}

/// Parses an F-Droid `index-v1.json` or `index-v2.json` payload into `StoreEntry` items.
pub fn parse_fdroid_index(json: &str, repo_name: &str, base_url: &str) -> Result<Vec<StoreEntry>> {
    let root: Value = serde_json::from_str(json).context("invalid F-Droid JSON index")?;
    let base = normalize_fdroid_base_url(base_url);

    if root.get("apps").and_then(Value::as_array).is_some() {
        parse_fdroid_v1(&root, repo_name, &base)
    } else if root.get("packages").and_then(Value::as_object).is_some() {
        parse_fdroid_v2(&root, repo_name, &base)
    } else {
        bail!("unrecognized F-Droid index format: missing 'apps' (v1) or 'packages' (v2)");
    }
}

#[derive(Deserialize)]
struct FDroidV1App {
    #[serde(rename = "packageName")]
    package_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    localized: HashMap<String, FDroidV1Locale>,
}

#[derive(Deserialize)]
struct FDroidV1Locale {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    summary: Option<String>,
}

#[derive(Deserialize)]
struct FDroidV1Package {
    #[serde(rename = "versionName", default)]
    version_name: String,
    #[serde(rename = "versionCode", default)]
    version_code: i64,
    #[serde(rename = "apkName")]
    apk_name: String,
    #[serde(default)]
    hash: Option<String>,
    #[serde(rename = "hashType", default)]
    hash_type: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

fn parse_fdroid_v1(root: &Value, repo_name: &str, base: &str) -> Result<Vec<StoreEntry>> {
    let apps_val = root
        .get("apps")
        .cloned()
        .context("F-Droid v1 index missing 'apps'")?;
    let apps: Vec<FDroidV1App> =
        serde_json::from_value(apps_val).context("invalid 'apps' array in F-Droid v1 index")?;

    let packages_val = root.get("packages").cloned().unwrap_or(Value::Object(Default::default()));
    let packages_map: HashMap<String, Vec<FDroidV1Package>> =
        serde_json::from_value(packages_val)
            .context("invalid 'packages' map in F-Droid v1 index")?;

    let mut entries = Vec::with_capacity(apps.len());
    for app in apps {
        let Some(pkg_list) = packages_map.get(&app.package_name) else {
            continue;
        };
        let Some(latest) = pkg_list.iter().max_by_key(|p| p.version_code) else {
            continue;
        };

        let locale = app
            .localized
            .get("en-US")
            .or_else(|| app.localized.get("en"))
            .or_else(|| app.localized.values().next());

        let title = app
            .name
            .clone()
            .or_else(|| locale.and_then(|l| l.name.clone()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| app.package_name.clone());

        let summary = app
            .summary
            .clone()
            .or_else(|| locale.and_then(|l| l.summary.clone()))
            .unwrap_or_default();

        let sha256 = match (latest.hash_type.as_deref(), latest.hash.as_ref()) {
            (Some(ht), Some(h)) if ht.eq_ignore_ascii_case("sha256") => Some(h.clone()),
            (None, Some(h)) if h.len() == 64 => Some(h.clone()),
            _ => None,
        };

        let category = app
            .categories
            .first()
            .cloned()
            .unwrap_or_else(|| "App".to_string());

        entries.push(StoreEntry {
            package_name: app.package_name,
            title,
            summary,
            version: latest.version_name.clone(),
            size_bytes: latest.size,
            sha256,
            download_url: join_fdroid_url(base, &latest.apk_name),
            repo_name: repo_name.to_string(),
            category,
        });
    }

    Ok(entries)
}

fn parse_fdroid_v2(root: &Value, repo_name: &str, base: &str) -> Result<Vec<StoreEntry>> {
    let packages = root
        .get("packages")
        .and_then(Value::as_object)
        .context("F-Droid v2 index missing 'packages' object")?;

    let mut entries = Vec::with_capacity(packages.len());
    for (package_name, pkg_obj) in packages {
        let metadata = pkg_obj.get("metadata");
        let versions = match pkg_obj.get("versions").and_then(Value::as_object) {
            Some(v) => v,
            None => continue,
        };

        let best_version = versions.values().max_by_key(|v| {
            v.get("manifest")
                .and_then(|m| m.get("versionCode"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
        });
        let Some(ver) = best_version else {
            continue;
        };

        let file = match ver.get("file") {
            Some(f) => f,
            None => continue,
        };
        let Some(file_name) = file.get("name").and_then(Value::as_str) else {
            continue;
        };

        let title = {
            let t = extract_localized_text(metadata.and_then(|m| m.get("name")));
            if t.is_empty() {
                package_name.clone()
            } else {
                t
            }
        };
        let summary = extract_localized_text(metadata.and_then(|m| m.get("summary")));
        let category = metadata
            .and_then(|m| m.get("categories"))
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .unwrap_or("App")
            .to_string();

        let version = ver
            .get("manifest")
            .and_then(|m| m.get("versionName"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let sha256 = file
            .get("sha256")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let size_bytes = file.get("size").and_then(Value::as_u64);

        entries.push(StoreEntry {
            package_name: package_name.clone(),
            title,
            summary,
            version,
            size_bytes,
            sha256,
            download_url: join_fdroid_url(base, file_name),
            repo_name: repo_name.to_string(),
            category,
        });
    }

    Ok(entries)
}

#[derive(Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

fn is_android_package_asset(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".apk") || lower.ends_with(".xapk") || lower.ends_with(".apkm")
}

/// Parses a GitHub release JSON payload (single release object or array of releases) for `.apk`/`.xapk`/`.apkm` assets.
pub fn parse_github_release(json: &str, repo_name: &str) -> Result<Vec<StoreEntry>> {
    let value: Value = serde_json::from_str(json).context("invalid GitHub release JSON")?;
    let releases: Vec<GitHubRelease> = if value.is_array() {
        serde_json::from_value(value).context("invalid GitHub releases array")?
    } else {
        vec![serde_json::from_value(value).context("invalid GitHub release object")?]
    };

    let mut entries = Vec::new();
    for release in releases {
        let version = release.tag_name.trim_start_matches('v').to_string();
        let release_title = release
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&release.tag_name)
            .to_string();
        let summary = release
            .body
            .as_deref()
            .and_then(|b| b.lines().find(|l| !l.trim().is_empty()))
            .unwrap_or(&release_title)
            .trim()
            .chars()
            .take(180)
            .collect::<String>();

        for asset in release.assets {
            if !is_android_package_asset(&asset.name) {
                continue;
            }
            let stem = asset
                .name
                .rsplit_once('.')
                .map(|(s, _)| s)
                .unwrap_or(&asset.name)
                .to_string();

            entries.push(StoreEntry {
                package_name: stem.clone(),
                title: if release_title.is_empty() {
                    stem
                } else {
                    format!("{release_title} ({})", asset.name)
                },
                summary: summary.clone(),
                version: version.clone(),
                size_bytes: asset.size,
                sha256: None,
                download_url: asset.browser_download_url,
                repo_name: repo_name.to_string(),
                category: "GitHub Release".to_string(),
            });
        }
    }

    Ok(entries)
}

#[derive(Deserialize)]
struct CustomCatalogWrapper {
    apps: Vec<CustomCatalogItem>,
}

#[derive(Deserialize)]
struct CustomCatalogItem {
    #[serde(alias = "packageName")]
    package_name: String,
    #[serde(alias = "name")]
    title: String,
    #[serde(default, alias = "description")]
    summary: String,
    #[serde(default)]
    version: String,
    #[serde(default, alias = "size")]
    size_bytes: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(alias = "url")]
    download_url: String,
    #[serde(default)]
    category: Option<String>,
}

/// Parses a custom JSON catalog (`{ "apps": [...] }` or `[...]`) into `StoreEntry` items.
pub fn parse_custom_json_catalog(json: &str, repo_name: &str) -> Result<Vec<StoreEntry>> {
    let value: Value = serde_json::from_str(json).context("invalid custom JSON catalog")?;
    let items: Vec<CustomCatalogItem> = if value.is_array() {
        serde_json::from_value(value).context("invalid custom JSON catalog array")?
    } else {
        let wrapper: CustomCatalogWrapper =
            serde_json::from_value(value).context("invalid custom JSON catalog object")?;
        wrapper.apps
    };

    Ok(items
        .into_iter()
        .map(|item| StoreEntry {
            package_name: item.package_name,
            title: item.title,
            summary: item.summary,
            version: item.version,
            size_bytes: item.size_bytes,
            sha256: item.sha256,
            download_url: item.download_url,
            repo_name: repo_name.to_string(),
            category: item.category.unwrap_or_else(|| "Custom".to_string()),
        })
        .collect())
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

        let entries =
            parse_fdroid_index(json, "F-Droid Main", "https://f-droid.org/repo/index-v1.json")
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
