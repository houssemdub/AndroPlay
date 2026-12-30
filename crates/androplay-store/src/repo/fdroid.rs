//! F-Droid v1 and v2 index parsers.

use std::collections::HashMap;

use crate::error::{bail, Result, ResultExt};
use serde::Deserialize;
use serde_json::Value;

use super::StoreEntry;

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

    let packages_val = root
        .get("packages")
        .cloned()
        .unwrap_or(Value::Object(Default::default()));
    let packages_map: HashMap<String, Vec<FDroidV1Package>> = serde_json::from_value(packages_val)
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
