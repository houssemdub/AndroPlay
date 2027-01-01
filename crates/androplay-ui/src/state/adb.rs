//! ADB-backed actions: snapshots, live display, installs, graphics tweaks.

use super::*;

impl AppState {
    /// Advances `live_rotation_step` modulo 4 and applies `set_user_rotation` on the first online ADB device.
    pub fn rotate_instance_live(&mut self, _id: Uuid) {
        let next_step = next_rotation_step(self.live_rotation_step);
        self.spawn_adb_op("rotate display", move |client, serial| {
            match client.set_user_rotation(&serial, next_step) {
                Ok(()) => AsyncAdbResult::Rotated {
                    step: next_step,
                    serial,
                },
                Err(err) => {
                    AsyncAdbResult::Message(StatusLevel::Error, format!("Rotate failed: {err}"))
                }
            }
        });
    }

    /// Applies a live ADB display resolution and DPI override on the first online device.
    pub fn apply_live_display(&mut self, w: u32, h: u32, dpi: u32) {
        self.spawn_adb_op("apply live display settings", move |client, serial| {
            if let Err(err) = client.set_resolution(&serial, w, h) {
                return AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Set resolution failed: {err}"),
                );
            }
            if let Err(err) = client.set_density(&serial, dpi) {
                return AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Set density failed: {err}"),
                );
            }
            AsyncAdbResult::Message(
                StatusLevel::Success,
                format!("Applied live display {w}×{h} @ {dpi} DPI on {serial}"),
            )
        });
    }

    /// Resets any live ADB display resolution and density overrides on the first online device.
    pub fn reset_live_display(&mut self) {
        self.spawn_adb_op(
            "reset live display settings",
            move |client, serial| match client.reset_resolution_and_density(&serial) {
                Ok(()) => AsyncAdbResult::Message(
                    StatusLevel::Success,
                    format!("Reset live display resolution & density on {serial}"),
                ),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Reset display failed: {err}"),
                ),
            },
        );
    }

    pub(super) fn spawn_adb_op<F>(&mut self, action: &str, f: F) -> bool
    where
        F: FnOnce(AdbClient, String) -> AsyncAdbResult + Send + 'static,
    {
        if self.async_adb_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "Another ADB operation is already in progress...",
            );
            return false;
        }
        let client = match AdbClient::from_optional_path(self.runtimes.adb_path.clone()) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot {action}: {err}"));
                return false;
            }
        };
        let cached_serial = self
            .adb_devices
            .iter()
            .find(|d| d.state == "device")
            .map(|d| d.serial.clone());
        let action_owned = action.to_string();
        let (tx, rx) = mpsc::channel();
        self.async_adb_rx = Some(rx);
        std::thread::Builder::new()
            .name("androplay-adb-op".to_string())
            .spawn(move || {
                let serial = match cached_serial {
                    Some(s) => s,
                    None => match client.devices() {
                        Ok(devices) => match devices.into_iter().find(|d| d.state == "device") {
                            Some(d) => d.serial,
                            None => {
                                let _ = tx.send(AsyncAdbResult::Message(
                                    StatusLevel::Warning,
                                    format!("No online ADB device found to {action_owned}."),
                                ));
                                return;
                            }
                        },
                        Err(err) => {
                            let _ = tx.send(AsyncAdbResult::Message(
                                StatusLevel::Error,
                                format!("ADB devices check failed: {err}"),
                            ));
                            return;
                        }
                    },
                };
                let result = f(client, serial);
                let _ = tx.send(result);
            })
            .ok();
        true
    }

    /// Refreshes the AVD snapshot list from the first online ADB device in the background.
    pub fn refresh_snapshots(&mut self) {
        self.spawn_adb_op(
            "refresh AVD snapshots",
            |client, serial| match list_avd_snapshots(&client, &serial) {
                Ok(list) => AsyncAdbResult::Snapshots(list, serial),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to list snapshots: {err}"),
                ),
            },
        );
    }

    /// Saves a named AVD snapshot on the first online ADB device using `new_snapshot_name`.
    pub fn save_snapshot(&mut self) {
        let name = self.new_snapshot_name.trim().to_string();
        if name.is_empty() {
            self.notify(StatusLevel::Warning, "Enter a snapshot name first.");
            return;
        }
        if self.spawn_adb_op(
            "save AVD snapshot",
            move |client, serial| match save_avd_snapshot(&client, &serial, &name) {
                Ok(_) => {
                    let list = list_avd_snapshots(&client, &serial).ok();
                    AsyncAdbResult::SnapshotSaved { name, serial, list }
                }
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to save snapshot '{name}': {err}"),
                ),
            },
        ) {
            self.new_snapshot_name.clear();
        }
    }

    /// Loads a named AVD snapshot on the first online ADB device.
    pub fn load_snapshot(&mut self, name: &str) {
        let name_owned = name.to_string();
        self.spawn_adb_op(
            "load AVD snapshot",
            move |client, serial| match load_avd_snapshot(&client, &serial, &name_owned) {
                Ok(_) => AsyncAdbResult::Message(
                    StatusLevel::Success,
                    format!("Loaded snapshot '{name_owned}' on {serial}"),
                ),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to load snapshot '{name_owned}': {err}"),
                ),
            },
        );
    }

    /// Deletes a named AVD snapshot from the first online ADB device.
    pub fn delete_snapshot(&mut self, name: &str) {
        let name_owned = name.to_string();
        self.spawn_adb_op(
            "delete AVD snapshot",
            move |client, serial| match delete_avd_snapshot(&client, &serial, &name_owned) {
                Ok(_) => AsyncAdbResult::SnapshotDeleted {
                    name: name_owned,
                    serial,
                },
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to delete snapshot '{name_owned}': {err}"),
                ),
            },
        );
    }

    /// Returns the first online ADB device and its client, or notifies the user if none is ready.
    pub fn online_adb_client(&mut self, action: &str) -> Option<(AdbClient, String)> {
        let client = match AdbClient::from_optional_path(self.runtimes.adb_path.clone()) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot {action}: {err}"));
                return None;
            }
        };
        let devices = match client.devices() {
            Ok(d) => d,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("ADB devices check failed: {err}"),
                );
                return None;
            }
        };
        let Some(target) = devices.iter().find(|d| d.state == "device") else {
            self.notify(
                StatusLevel::Warning,
                format!("No online ADB device found to {action}."),
            );
            return None;
        };
        Some((client, target.serial.clone()))
    }

    /// Opens a file picker for an `.apk` or `.xapk` bundle and installs it asynchronously
    /// on the first online ADB device.
    pub fn install_apk_via_dialog(&mut self) {
        if self.store_install_rx.is_some() {
            self.notify(
                StatusLevel::Warning,
                "An installation is already in progress.",
            );
            return;
        }

        let Some(path) = rfd::FileDialog::new()
            .add_filter("Android Package", &["apk", "xapk", "apkm", "zip"])
            .pick_file()
        else {
            return;
        };

        self.install_bundle_path(path);
    }

    /// Installs a local `.apk` / `.xapk` / `.apkm` / `.zip` bundle onto the active ADB device
    /// in the background (reused by both the file picker and global drag-and-drop).
    pub fn install_bundle_path(&mut self, path: std::path::PathBuf) {
        if self.store_install_rx.is_some() {
            self.notify(
                StatusLevel::Warning,
                "An installation is already in progress.",
            );
            return;
        }
        let Some((client, serial)) = self.online_adb_client("install package") else {
            return;
        };

        let display_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        let is_bundle = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                matches!(ext.to_ascii_lowercase().as_str(), "xapk" | "apkm" | "zip")
            });

        let (tx, rx) = mpsc::channel();
        self.store_install_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Installing '{display_name}' on {serial}..."),
        );

        std::thread::Builder::new()
            .name("androplay-apk-install".to_string())
            .spawn(move || {
                let res = if is_bundle {
                    install_bundle_via_adb(&client, &serial, &path).map_err(|err| err.to_string())
                } else {
                    client
                        .install_apk(&serial, &path)
                        .map_err(|err| err.to_string())
                }
                .map(|out| format!("Installed '{display_name}' on {serial}: {out}"));
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Launches [`AppState::package_to_launch`] via `adb shell monkey` on the first online ADB device,
    /// auto-loading any matching input profile from [`AppState::profile_library`].
    pub fn launch_package_via_adb(&mut self) {
        let pkg = self.package_to_launch.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name to launch.",
            );
            return;
        }

        let matched_profile_name =
            self.profile_library
                .find_by_package(&pkg)
                .cloned()
                .map(|matched| {
                    let name = matched.name.clone();
                    self.keymapper.load_profile(matched);
                    name
                });

        if let Some(name) = matched_profile_name.as_deref() {
            self.log(format!(
                "Auto-loaded input profile '{name}' for package {pkg}"
            ));
        }

        self.spawn_adb_op("launch package", move |client, serial| {
            match client.launch_package(&serial, &pkg) {
                Ok(out) => {
                    let msg = match matched_profile_name {
                        Some(name) => format!(
                            "Launched {pkg} on {serial} (auto-loaded profile '{name}'): {out}"
                        ),
                        None => format!("Launched {pkg} on {serial}: {out}"),
                    };
                    AsyncAdbResult::Message(StatusLevel::Success, msg)
                }
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("Failed to launch {pkg}: {err}"),
                ),
            }
        });
    }

    /// Launches a specific Android `package_name` via ADB on the first online device.
    pub fn launch_store_package(&mut self, package_name: &str) {
        self.package_to_launch = package_name.to_string();
        self.launch_package_via_adb();
    }

    /// Applies the selected instance's [`AdvancedGraphicsConfig`] live via ADB `setprop` commands
    /// on a background thread so the UI never stalls.
    pub fn apply_graphics_tweaks_to_active_adb(&mut self) {
        if self.gfx_tweaks_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "ADB graphics tweak application is already in progress.",
            );
            return;
        }

        let Some((cfg, fps_cap, vsync)) = self
            .current_instance()
            .map(|i| (i.graphics.clone(), i.fps_cap, i.vsync))
        else {
            self.notify(StatusLevel::Warning, "No instance selected.");
            return;
        };

        let adb = match AdbClient::from_optional_path(self.runtimes.adb_path.clone()) {
            Ok(client) => client,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("ADB unavailable: {err}"));
                return;
            }
        };

        let serials: Vec<String> = if !self.sync_serials.is_empty() {
            self.sync_serials.clone()
        } else if let Some(dev) = self.adb_devices.iter().find(|d| d.state == "device") {
            vec![dev.serial.clone()]
        } else {
            Vec::new()
        };

        if serials.is_empty() {
            self.notify(StatusLevel::Warning, "No online ADB device connected.");
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.gfx_tweaks_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Applying live graphics tweaks to {}...", serials.join(", ")),
        );

        std::thread::spawn(move || {
            let mut applied_cmds = 0usize;
            for serial in &serials {
                match adb.apply_graphics_tweaks(serial, &cfg) {
                    Ok(cmds) => {
                        applied_cmds = cmds.len();
                    }
                    Err(err) => {
                        let _ = tx.send(Err(format!("{serial}: {err}")));
                        return;
                    }
                }
                if let Ok(fps_cmds) = adb.apply_fps_tweaks(serial, fps_cap, vsync) {
                    applied_cmds += fps_cmds.len();
                }
            }
            let _ = tx.send(Ok(format!(
                "Applied {applied_cmds} live graphics/FPS prop(s) to {} device(s).",
                serials.len()
            )));
        });
    }

    /// Runs ART AOT compilation (`cmd package compile -m speed-profile -f <pkg>`) on the
    /// active ADB device to eliminate in-game DEX/JIT stutter.
    pub fn optimize_package_aot_via_adb(&mut self) {
        let pkg = self.gfx_stats_package.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name before running AOT optimization.",
            );
            return;
        }
        self.spawn_adb_op("optimize game AOT", move |client, serial| {
            match client.compile_package_aot(&serial, &pkg) {
                Ok(out) => AsyncAdbResult::Message(
                    StatusLevel::Success,
                    format!(
                        "AOT compiled {pkg} on {serial}{}",
                        if out.is_empty() {
                            String::new()
                        } else {
                            format!(": {out}")
                        }
                    ),
                ),
                Err(err) => AsyncAdbResult::Message(
                    StatusLevel::Error,
                    format!("AOT compile failed for {pkg}: {err}"),
                ),
            }
        });
    }

    /// Queries `adb shell dumpsys gfxinfo <package>` on a background thread and updates `gfx_stats`.
    pub fn refresh_gfx_stats(&mut self) {
        if self.gfx_stats_rx.is_some() {
            return;
        }

        let pkg = self.gfx_stats_package.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name before sampling frame times.",
            );
            return;
        }

        let adb = match AdbClient::from_optional_path(self.runtimes.adb_path.clone()) {
            Ok(client) => client,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("ADB unavailable: {err}"));
                return;
            }
        };

        let serial = self.sync_serials.first().cloned().or_else(|| {
            self.adb_devices
                .iter()
                .find(|d| d.state == "device")
                .map(|d| d.serial.clone())
        });

        let Some(serial) = serial else {
            self.notify(StatusLevel::Warning, "No online ADB device connected.");
            return;
        };

        let (tx, rx) = mpsc::channel();
        self.gfx_stats_rx = Some(rx);

        std::thread::spawn(move || {
            let res = adb
                .query_gfxinfo(&serial, &pkg)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(res);
        });
    }
}
