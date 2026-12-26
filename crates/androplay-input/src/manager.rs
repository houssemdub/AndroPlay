//! Persistent TOML-backed profile library for managing game input profiles.

use crate::profile::{
    archero2_default_profile, fps_shooter_preset, moba_brawl_preset, GameInputProfile, ProfileError,
};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::warn;
use uuid::Uuid;

/// Persistent directory-backed collection of [`GameInputProfile`]s stored as `*.toml` files.
#[derive(Debug, Clone)]
pub struct ProfileLibrary {
    /// Loaded profiles in memory.
    pub profiles: Vec<GameInputProfile>,
    /// Directory where profile `.toml` files are persisted.
    pub dir: PathBuf,
}

impl ProfileLibrary {
    /// Returns the default profiles directory (`%LOCALAPPDATA%\AndroPlay\profiles`,
    /// falling back to `.androplay/profiles`).
    pub fn default_profiles_dir() -> PathBuf {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let trimmed = local_app_data.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("AndroPlay").join("profiles");
            }
        }
        PathBuf::from(".androplay").join("profiles")
    }

    /// Loads all `*.toml` profiles from `dir`, creating `dir` if needed.
    /// If no profiles exist in `dir`, seeds the built-in Archero 2, MOBA/Brawl,
    /// and FPS Shooter presets and writes them to disk.
    pub fn load_or_init(dir: PathBuf) -> Result<Self, ProfileError> {
        fs::create_dir_all(&dir)?;

        let mut toml_paths = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("toml") {
                toml_paths.push(path);
            }
        }
        toml_paths.sort();

        let mut profiles = Vec::new();
        for path in toml_paths {
            match GameInputProfile::load_toml(&path) {
                Ok(profile) => profiles.push(profile),
                Err(err) => {
                    warn!(path = %path.display(), error = %err, "skipping unreadable profile file");
                }
            }
        }

        let mut library = Self { profiles, dir };
        if library.profiles.is_empty() {
            for preset in [
                archero2_default_profile(),
                moba_brawl_preset(),
                fps_shooter_preset(),
            ] {
                library.save_profile(&preset)?;
            }
        } else {
            library.profiles.sort_by(|a, b| a.name.cmp(&b.name));
        }

        Ok(library)
    }

    /// Saves `profile` to `<dir>/<id>.toml` and updates or inserts it in memory.
    pub fn save_profile(&mut self, profile: &GameInputProfile) -> Result<PathBuf, ProfileError> {
        fs::create_dir_all(&self.dir)?;
        let path = self.profile_path(profile.id);
        profile.save_toml(&path)?;

        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile.clone();
        } else {
            self.profiles.push(profile.clone());
        }
        Ok(path)
    }

    /// Deletes the profile with `id` from memory and removes its `.toml` file.
    pub fn delete_profile(&mut self, id: Uuid) -> Result<(), ProfileError> {
        let Some(pos) = self.profiles.iter().position(|p| p.id == id) else {
            return Err(ProfileError::NotFound(id));
        };

        let path = self.profile_path(id);
        if path.exists() {
            fs::remove_file(&path)?;
        } else if let Some(found_path) = find_profile_file_by_id(&self.dir, id)? {
            fs::remove_file(found_path)?;
        }

        self.profiles.remove(pos);
        Ok(())
    }

    /// Clones an existing profile with `id`, assigns a new [`Uuid`] and `new_name`,
    /// persists it to disk, and returns the cloned profile.
    pub fn clone_profile(
        &mut self,
        id: Uuid,
        new_name: String,
    ) -> Result<GameInputProfile, ProfileError> {
        let mut cloned = self
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or(ProfileError::NotFound(id))?;

        cloned.id = Uuid::new_v4();
        cloned.name = new_name;
        self.save_profile(&cloned)?;
        Ok(cloned)
    }

    /// Finds the first profile matching `package_name`.
    pub fn find_by_package(&self, package_name: &str) -> Option<&GameInputProfile> {
        self.profiles
            .iter()
            .find(|p| p.package_name == package_name)
    }

    fn profile_path(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.toml"))
    }
}

fn find_profile_file_by_id(dir: &Path, id: Uuid) -> Result<Option<PathBuf>, ProfileError> {
    if !dir.exists() {
        return Ok(None);
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("toml") {
            if let Ok(profile) = GameInputProfile::load_toml(&path) {
                if profile.id == id {
                    return Ok(Some(path));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::blank_portrait_preset;

    fn temp_profiles_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "androplay_input_test_{}_{}",
            label,
            Uuid::new_v4()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn load_or_init_seeds_presets_and_reloads_from_disk() {
        let dir = temp_profiles_dir("seed");
        let lib = ProfileLibrary::load_or_init(dir.clone()).expect("init should seed presets");
        assert_eq!(lib.profiles.len(), 3);
        assert!(lib.find_by_package("com.xq.archeroii").is_some());
        assert!(lib.find_by_package("com.androplay.preset.moba").is_some());
        assert!(lib.find_by_package("com.androplay.preset.fps").is_some());

        // Reloading from the same directory preserves the exact seeded IDs.
        let reloaded = ProfileLibrary::load_or_init(dir.clone()).expect("reload should succeed");
        assert_eq!(reloaded.profiles.len(), 3);
        assert_eq!(
            reloaded
                .find_by_package("com.xq.archeroii")
                .map(|p| p.id),
            lib.find_by_package("com.xq.archeroii").map(|p| p.id)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_clone_lookup_and_delete_profile() {
        let dir = temp_profiles_dir("crud");
        let mut lib = ProfileLibrary::load_or_init(dir.clone()).expect("init should succeed");

        let mut custom = blank_portrait_preset("Custom RPG");
        custom.package_name = "com.example.rpg".to_string();
        let saved_path = lib.save_profile(&custom).expect("save should succeed");
        assert!(saved_path.exists());
        assert_eq!(lib.profiles.len(), 4);
        assert_eq!(
            lib.find_by_package("com.example.rpg").map(|p| p.name.as_str()),
            Some("Custom RPG")
        );

        // Clone profile
        let cloned = lib
            .clone_profile(custom.id, "Custom RPG Copy".to_string())
            .expect("clone should succeed");
        assert_ne!(cloned.id, custom.id);
        assert_eq!(cloned.name, "Custom RPG Copy");
        assert_eq!(cloned.package_name, "com.example.rpg");
        assert_eq!(lib.profiles.len(), 5);

        // Delete original profile
        lib.delete_profile(custom.id).expect("delete should succeed");
        assert!(!saved_path.exists());
        assert_eq!(lib.profiles.len(), 4);
        assert!(matches!(
            lib.delete_profile(custom.id),
            Err(ProfileError::NotFound(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
