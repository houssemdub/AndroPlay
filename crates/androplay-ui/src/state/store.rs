//! App store repositories, refresh, and downloads.

use super::*;

impl AppState {
    /// Persists `repo_config` to `repos_path`.
    pub fn save_repo_config(&mut self) {
        if let Err(err) = self.repo_config.save(&self.repos_path) {
            self.notify(
                StatusLevel::Error,
                format!("Failed to save store repos: {err}"),
            );
        }
    }

    /// Adds a custom repository from the draft inputs and persists `repo_config`.
    pub fn add_store_repo(&mut self) {
        let name = self.new_repo_name.trim().to_string();
        let url = self.new_repo_url.trim().to_string();
        if name.is_empty() || url.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter both a repository name and URL.",
            );
            return;
        }
        self.repo_config.repos.push(RepoSource {
            id: Uuid::new_v4(),
            name: name.clone(),
            kind: self.new_repo_kind,
            url,
            enabled: true,
        });
        self.new_repo_name.clear();
        self.new_repo_url.clear();
        self.save_repo_config();
        self.notify(StatusLevel::Success, format!("Added repository '{name}'"));
    }

    /// Removes a custom repository by `repo_id`, persists `repo_config`, and reloads cached entries.
    pub fn remove_store_repo(&mut self, repo_id: Uuid) {
        let Some(pos) = self.repo_config.repos.iter().position(|r| r.id == repo_id) else {
            return;
        };
        let removed = self.repo_config.repos.remove(pos);
        if self.store_repo_filter.as_deref() == Some(removed.name.as_str()) {
            self.store_repo_filter = None;
        }
        self.save_repo_config();
        self.reload_cached_store_entries();
        self.notify(
            StatusLevel::Info,
            format!("Removed repository '{}'", removed.name),
        );
    }

    /// Rebuilds `store_entries` from cached entries of all currently enabled repositories
    /// and clears `store_repo_filter` if the filtered repository is no longer enabled.
    pub fn reload_cached_store_entries(&mut self) {
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for repo in self.repo_config.repos.iter().filter(|r| r.enabled) {
            match load_cached_entries(repo.id) {
                Ok(Some(cached)) => entries.extend(cached),
                Ok(None) => {}
                Err(err) => {
                    errors.push(format!("Failed to load cache for {}: {err}", repo.name));
                }
            }
        }
        self.store_entries = entries;
        for msg in errors {
            self.log(msg);
        }

        if let Some(filter) = self.store_repo_filter.as_deref() {
            let still_enabled = self
                .repo_config
                .repos
                .iter()
                .any(|r| r.enabled && r.name == filter);
            if !still_enabled {
                self.store_repo_filter = None;
            }
        }
    }

    /// Spawns a background thread fetching all enabled `repo_config.repos` via `fetch_repo_entries`.
    pub fn refresh_store_repos(&mut self) {
        if self.store_fetch_rx.is_some() {
            return;
        }
        let enabled_repos: Vec<RepoSource> = self
            .repo_config
            .repos
            .iter()
            .filter(|r| r.enabled)
            .cloned()
            .collect();
        if enabled_repos.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enable at least one repository before refreshing.",
            );
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.store_fetch_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Refreshing {} store repository(s)...", enabled_repos.len()),
        );

        std::thread::Builder::new()
            .name("androplay-store-fetch".to_string())
            .spawn(move || {
                let _ = tx.send(Ok(androplay_app::store::fetch_repos(&enabled_repos)));
            })
            .ok();
    }

    /// Downloads an APK/XAPK from `url` into `%LOCALAPPDATA%\AndroPlay\cache\downloads\`,
    /// optionally verifies `expected_sha256`, and installs it on the first online ADB device.
    pub fn install_store_url(
        &mut self,
        url: String,
        title: String,
        expected_sha256: Option<String>,
    ) {
        if self.store_install_rx.is_some() {
            self.notify(
                StatusLevel::Warning,
                "A store download/install is already in progress.",
            );
            return;
        }

        let trimmed_url = url.trim().to_string();
        if trimmed_url.is_empty() {
            self.notify(StatusLevel::Warning, "Enter a download URL.");
            return;
        }

        let Some((client, serial)) = self.online_adb_client("install store package") else {
            return;
        };

        self.store_cancel.store(false, Ordering::Relaxed);
        if let Ok(mut guard) = self.store_progress.lock() {
            *guard = None;
        }

        let filename = androplay_app::store::download_filename(&trimmed_url);
        let dest_path = AppConfig::default_data_dir()
            .join("cache")
            .join("downloads")
            .join(filename);

        let (tx, rx) = mpsc::channel();
        self.store_install_rx = Some(rx);
        let progress_arc = Arc::clone(&self.store_progress);
        let cancel_arc = Arc::clone(&self.store_cancel);
        let display_title = if title.trim().is_empty() {
            trimmed_url.clone()
        } else {
            title
        };

        self.notify(
            StatusLevel::Info,
            format!("Downloading '{display_title}' for {serial}..."),
        );

        std::thread::Builder::new()
            .name("androplay-store-install".to_string())
            .spawn(move || {
                let res = androplay_app::store::download_verify_install(
                    &client,
                    &serial,
                    &trimmed_url,
                    &dest_path,
                    expected_sha256.as_deref(),
                    &cancel_arc,
                    |prog| {
                        if let Ok(mut guard) = progress_arc.lock() {
                            *guard = Some(prog);
                        }
                    },
                )
                .map(|out| format!("Installed '{display_title}' on {serial}: {out}"))
                .map_err(|e| e.to_string());

                let _ = tx.send(res);
            })
            .ok();
    }
}
