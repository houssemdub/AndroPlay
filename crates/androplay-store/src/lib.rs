//! Application repository indexing, caching, downloading, and ADB installation for AndroPlay.

pub mod error;
pub mod installer;
pub mod repo;

pub use error::{Result, StoreError};

pub use installer::{
    download_file_with_progress, extract_xapk_bundle, install_bundle_via_adb, verify_sha256,
    DownloadProgress, ExtractedBundle,
};
pub use repo::{
    cache_dir, cache_path_for, fetch_repo_entries, load_cached_entries, parse_custom_json_catalog,
    parse_fdroid_index, parse_github_release, save_cached_entries, search_entries, RepoConfig,
    RepoKind, RepoSource, StoreEntry,
};
