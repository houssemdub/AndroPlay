//! Keymapper engine and input-profile management.

use super::*;

impl AppState {
    /// Toggles the live Windows keymapper hook engine on or off for selected Sync-Input
    /// targets (or the first online ADB device when `sync_serials` is empty).
    pub fn toggle_keymapper(&mut self) {
        let is_active = self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running());

        if is_active {
            if let Some(mut engine) = self.keymapper_engine.take() {
                let total = engine.events_dispatched();
                engine.stop();
                self.notify(
                    StatusLevel::Info,
                    format!("Stopped live keymapper (dispatched {total} events)"),
                );
            }
            return;
        }

        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot enable keymapper: adb.exe not found.",
            );
            return;
        };

        let targets = resolve_keymapper_targets(&self.adb_devices, &self.sync_serials);
        if targets.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Cannot enable keymapper: no online ADB device.",
            );
            return;
        }

        let (screen_w, screen_h) = self
            .current_instance()
            .map(|inst| (inst.width, inst.height))
            .unwrap_or((1080, 1920));

        match KeymapperEngine::start_multi(
            self.keymapper.profile.clone(),
            adb_path,
            targets.clone(),
            screen_w,
            screen_h,
        ) {
            Ok(engine) => {
                self.keymapper_engine = Some(engine);
                self.notify(
                    StatusLevel::Success,
                    format!(
                        "Enabled live keymapper '{}' on {} ({screen_w}x{screen_h})",
                        self.keymapper.profile.name,
                        targets.join(", ")
                    ),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start keymapper: {err}"),
            ),
        }
    }

    /// Selects a profile from [`AppState::profile_library`] by `id` and loads it into the studio.
    pub fn select_input_profile(&mut self, id: Uuid) {
        if let Some(profile) = self
            .profile_library
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
        {
            let name = profile.name.clone();
            self.keymapper.load_profile(profile);
            self.confirm_delete_profile_id = None;
            self.notify(StatusLevel::Info, format!("Loaded input profile '{name}'"));
        }
    }

    /// Saves the currently active keymapper profile to [`AppState::profile_library`] on disk.
    pub fn save_active_input_profile(&mut self) {
        let profile = self.keymapper.profile.clone();
        match self.profile_library.save_profile(&profile) {
            Ok(path) => self.notify(
                StatusLevel::Success,
                format!("Saved profile '{}' to {}", profile.name, path.display()),
            ),
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to save profile '{}': {err}", profile.name),
            ),
        }
    }

    /// Creates a new blank portrait input profile, persists it, and loads it into the studio.
    pub fn create_blank_input_profile(&mut self) {
        let name = format!("Profile {}", self.profile_library.profiles.len() + 1);
        let profile = blank_portrait_preset(&name);
        match self.profile_library.save_profile(&profile) {
            Ok(_) => {
                self.keymapper.load_profile(profile);
                self.confirm_delete_profile_id = None;
                self.notify(StatusLevel::Success, format!("Created profile '{name}'"));
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to create profile '{name}': {err}"),
            ),
        }
    }

    /// Clones the currently active profile with a new UUID and `"Copy"` suffix, persists it,
    /// and loads it into the studio.
    pub fn clone_active_input_profile(&mut self) {
        let active = self.keymapper.profile.clone();
        let copy_name = format!("{} Copy", active.name);

        let cloned_res = if self
            .profile_library
            .profiles
            .iter()
            .any(|p| p.id == active.id)
        {
            self.profile_library.clone_profile(active.id, copy_name)
        } else {
            let mut copy = active;
            copy.id = Uuid::new_v4();
            copy.name = copy_name;
            self.profile_library.save_profile(&copy).map(|_| copy)
        };

        match cloned_res {
            Ok(cloned) => {
                let name = cloned.name.clone();
                self.keymapper.load_profile(cloned);
                self.confirm_delete_profile_id = None;
                self.notify(StatusLevel::Success, format!("Cloned profile '{name}'"));
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to clone profile: {err}"),
            ),
        }
    }

    /// Deletes the profile with `id` from [`AppState::profile_library`] and switches to another
    /// available profile if the deleted one was active.
    pub fn delete_input_profile(&mut self, id: Uuid) {
        let deleted_name = self
            .profile_library
            .profiles
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string());

        match self.profile_library.delete_profile(id) {
            Ok(()) => {
                self.confirm_delete_profile_id = None;
                if self.keymapper.profile.id == id {
                    let next = self
                        .profile_library
                        .profiles
                        .first()
                        .cloned()
                        .unwrap_or_else(archero2_default_profile);
                    self.keymapper.load_profile(next);
                }
                self.notify(
                    StatusLevel::Info,
                    format!("Deleted profile '{deleted_name}'"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to delete profile '{deleted_name}': {err}"),
            ),
        }
    }

    /// Imports a `.toml` [`GameInputProfile`] from disk into [`AppState::profile_library`].
    pub fn import_input_profile(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("TOML Profile", &["toml"])
            .pick_file()
        {
            match GameInputProfile::load_toml(&path) {
                Ok(profile) => match self.profile_library.save_profile(&profile) {
                    Ok(_) => {
                        let name = profile.name.clone();
                        self.keymapper.load_profile(profile);
                        self.confirm_delete_profile_id = None;
                        self.notify(
                            StatusLevel::Success,
                            format!("Imported profile '{name}' from {}", path.display()),
                        );
                    }
                    Err(err) => self.notify(
                        StatusLevel::Error,
                        format!("Failed to save imported profile: {err}"),
                    ),
                },
                Err(err) => self.notify(
                    StatusLevel::Error,
                    format!("Failed to import profile: {err}"),
                ),
            }
        }
    }

    /// Exports the currently active [`GameInputProfile`] to a user-chosen `.toml` file.
    pub fn export_active_input_profile(&mut self) {
        let default_name = format!(
            "{}.toml",
            self.keymapper.profile.name.to_lowercase().replace(' ', "_")
        );
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("TOML Profile", &["toml"])
            .set_file_name(&default_name)
            .save_file()
        {
            match self.keymapper.profile.save_toml(&path) {
                Ok(()) => self.notify(
                    StatusLevel::Success,
                    format!(
                        "Exported '{}' to {}",
                        self.keymapper.profile.name,
                        path.display()
                    ),
                ),
                Err(err) => self.notify(
                    StatusLevel::Error,
                    format!("Failed to export profile: {err}"),
                ),
            }
        }
    }
}
