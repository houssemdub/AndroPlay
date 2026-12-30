//! GitHub Releases JSON parser.

use crate::error::{Result, ResultExt};
use serde::Deserialize;
use serde_json::Value;

use super::StoreEntry;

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
