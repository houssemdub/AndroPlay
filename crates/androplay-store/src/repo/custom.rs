//! Custom JSON catalog parser.

use crate::error::{Result, ResultExt};
use serde::Deserialize;
use serde_json::Value;

use super::StoreEntry;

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
