//! Application update checks, downloads, and URL opening.

use super::*;

impl AppState {
    /// Starts a background check against GitHub Releases for a newer AndroPlay version.
    pub fn check_for_updates(&mut self, startup: bool) {
        if self.update_check_rx.is_some() || self.update_downloading {
            return;
        }
        self.update_status = UpdateCheckState::Checking;
        self.update_prompt_is_startup = startup;
        let (tx, rx) = mpsc::channel();
        self.update_check_rx = Some(rx);

        std::thread::spawn(move || {
            let res = androplay_app::update::check().map_err(|err| format!("{err:#}"));
            let _ = tx.send((startup, res));
        });
    }

    /// Downloads and verifies the `.msi` installer for `release` in the background,
    /// then launches `msiexec.exe` on completion.
    pub fn start_update_download(&mut self, release: ReleaseInfo) {
        if self.update_downloading {
            return;
        }
        let total_bytes = release
            .msi_asset
            .as_ref()
            .map(|a| a.size_bytes)
            .filter(|&s| s > 0);
        self.update_downloading = true;
        self.update_progress = Some(UpdateDownloadProgress {
            downloaded_bytes: 0,
            total_bytes,
        });
        let (tx, rx) = mpsc::channel();
        self.update_download_rx = Some(rx);

        std::thread::spawn(move || {
            let res = androplay_app::update::download(&release, |progress| {
                let _ = tx.send(UpdateDownloadEvent::Progress(progress));
            });
            match res {
                Ok(path) => {
                    let _ = tx.send(UpdateDownloadEvent::Completed(path));
                }
                Err(err) => {
                    let _ = tx.send(UpdateDownloadEvent::Failed(format!("{err:#}")));
                }
            }
        });
    }

    /// Marks `version` as skipped so startup update checks do not prompt for it again.
    pub fn skip_update_version(&mut self, version: String) {
        self.config.skipped_update_version = Some(version.clone());
        self.show_update_prompt = false;
        self.save_config();
        self.notify(StatusLevel::Info, format!("Skipped update v{version}."));
    }

    /// Opens `url` in the default browser via `ShellExecuteW` after validating it is `http(s)`.
    pub fn open_url_in_browser(&mut self, url: &str) {
        match androplay_platform::open_url(url) {
            Ok(()) => {
                self.log(format!("Opened URL in browser: {url}"));
            }
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Failed to open browser: {err}"));
            }
        }
    }
}
