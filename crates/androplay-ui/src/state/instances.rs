//! Instance lifecycle, runtime discovery, doctor, fleet import, and thumbnails.

use super::*;

impl AppState {
    /// Loads the cached last-screen PNG thumbnail for `id` from disk into `self.thumbnails`
    /// if it is not already cached and the file exists.
    pub fn load_or_refresh_thumbnail(&mut self, id: Uuid, ctx: &egui::Context) {
        if self.thumbnails.contains_key(&id) {
            return;
        }
        let path = instance_thumbnail_path(id);
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            return;
        };
        let rgba = img.to_rgba8();
        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        );
        let tex = ctx.load_texture(
            format!("instance_thumb_{id}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        self.thumbnails.insert(id, tex);
    }

    /// Captures a live screenshot of a running instance via ADB into its thumbnail PNG path
    /// and invalidates the in-memory texture cache so it refreshes on next paint.
    pub fn capture_running_thumbnail(&mut self, id: Uuid) {
        let is_running = self
            .instance_manager
            .active_instances()
            .iter()
            .any(|r| r.instance_id == id);
        if !is_running {
            self.notify(
                StatusLevel::Warning,
                "Instance is not running; start it before capturing a screen thumbnail.",
            );
            return;
        }
        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot capture screen thumbnail: adb.exe not found.",
            );
            return;
        };
        let Some(serial) = self
            .adb_devices
            .iter()
            .find(|d| d.state == "device")
            .map(|d| d.serial.clone())
        else {
            self.notify(
                StatusLevel::Warning,
                "Cannot capture screen thumbnail: no online ADB device.",
            );
            return;
        };

        if self.thumbnail_capture_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "Thumbnail capture already in progress...",
            );
            return;
        }

        let client = AdbClient::new(adb_path);
        let dest = instance_thumbnail_path(id);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("androplay-screencap".to_string())
            .spawn(move || {
                let res = client
                    .capture_screenshot_png(&serial, &dest)
                    .map_err(|err| err.to_string());
                let _ = tx.send((id, res));
            })
            .ok();
        self.thumbnail_capture_rx = Some(rx);
        self.notify(StatusLevel::Info, "Capturing screen thumbnail...");
    }

    /// Pastes the Windows host clipboard text into the currently focused field of a running
    /// instance via ADB (`input text`), supporting multi-line text.
    pub fn paste_host_clipboard(&mut self, id: Uuid) {
        let Some(running) = self.instance_manager.running_info(id) else {
            self.notify(
                StatusLevel::Warning,
                "Instance is not running; start it before pasting clipboard text.",
            );
            return;
        };
        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot paste clipboard: adb.exe not found.",
            );
            return;
        };
        let Some(text) = androplay_platform::read_clipboard_text().filter(|t| !t.is_empty())
        else {
            self.notify(StatusLevel::Warning, "Windows clipboard has no text to paste.");
            return;
        };
        let preferred_serial = running.adb_port.map(|p| format!("127.0.0.1:{p}"));
        let serial = preferred_serial
            .filter(|s| {
                self.adb_devices
                    .iter()
                    .any(|d| d.state == "device" && &d.serial == s)
            })
            .or_else(|| {
                self.adb_devices
                    .iter()
                    .find(|d| d.state == "device")
                    .map(|d| d.serial.clone())
            });
        let Some(serial) = serial else {
            self.notify(
                StatusLevel::Warning,
                "Cannot paste clipboard: no online ADB device.",
            );
            return;
        };

        let char_count = text.chars().count();
        let client = AdbClient::new(adb_path);
        std::thread::Builder::new()
            .name("androplay-ui-paste".to_string())
            .spawn(move || {
                let _ = client.paste_text(&serial, &text);
            })
            .ok();
        self.notify(
            StatusLevel::Success,
            format!("Pasted {char_count} character(s) from host clipboard."),
        );
    }

    /// Appends a new [`InstanceConfig`] and selects it.
    pub fn add_instance(&mut self, inst: InstanceConfig) {
        let name = inst.name.clone();
        self.config.instances.push(inst);
        self.selected_instance = self.config.instances.len() - 1;
        self.save_config();
        self.notify(StatusLevel::Success, format!("Created instance '{name}'"));
    }

    /// Creates a Windows TAP bridge adapter in the background (installing OpenVPN TAP-Windows
    /// via `winget` first if `tapctl.exe` is missing) and refreshes `tap_adapters`.
    pub fn create_tap_bridge_adapter(&mut self, name: String) {
        if self.tap_create_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "Bridge adapter creation is already in progress...",
            );
            return;
        }
        let target = if name.trim().is_empty() {
            androplay_platform::DEFAULT_TAP_ADAPTER_NAME.to_string()
        } else {
            name.trim().to_string()
        };
        let (tx, rx) = mpsc::channel();
        self.tap_create_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Creating network bridge adapter '{target}' (UAC prompt may appear)..."),
        );
        std::thread::Builder::new()
            .name("androplay-tap-create".to_string())
            .spawn(move || {
                let res =
                    androplay_bootstrap::ensure_tap_adapter(&target).map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Re-scans host runtimes (`adb`, `emulator`, `qemu`, `crosvm`, `wsa`) and triggers async ADB refresh.
    pub fn refresh_runtimes_and_devices(&mut self) {
        self.runtimes = discover_runtimes();
        let _ = self.telemetry_wake_tx.send(self.runtimes.adb_path.clone());
        self.notify(
            StatusLevel::Info,
            format!(
                "Refreshed runtimes: adb={}, emulator={}, qemu={}, crosvm={}, wsa={}",
                self.runtimes.adb_path.is_some(),
                self.runtimes.android_emulator_path.is_some(),
                self.runtimes.qemu_path.is_some(),
                self.runtimes.crosvm_path.is_some(),
                self.runtimes.wsa_installed,
            ),
        );
    }

    /// Re-probes host hardware and runtimes in a background thread and updates `doctor_report`.
    pub fn refresh_doctor(&mut self) {
        if self.doctor_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "System Doctor check already in progress...",
            );
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.doctor_rx = Some(rx);
        self.notify(StatusLevel::Info, "Running System Doctor checks...");
        std::thread::Builder::new()
            .name("androplay-doctor".to_string())
            .spawn(move || {
                let _ = tx.send(androplay_app::doctor::run_host_doctor());
            })
            .ok();
    }

    /// Clones an `InstanceConfig` (and its AVD disk data in the background for `AndroidSdk`).
    pub fn clone_instance_async(&mut self, inst: &InstanceConfig) {
        let clone_name = format!("{} Copy", inst.name);
        let cloned = inst.clone_instance(clone_name.clone());

        if inst.backend == BackendKind::AndroidSdk {
            if self.avd_clone_rx.is_some() {
                self.notify(StatusLevel::Info, "AVD clone already in progress...");
                return;
            }
            let src_avd = inst
                .avd_or_image_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&inst.name)
                .to_string();
            let dst_avd = sanitize_avd_name(&clone_name);
            let orig_name = inst.name.clone();
            let (tx, rx) = mpsc::channel();
            self.avd_clone_rx = Some(rx);
            self.notify(
                StatusLevel::Info,
                format!("Cloning '{orig_name}' AVD data in background..."),
            );
            std::thread::Builder::new()
                .name("androplay-avd-clone".to_string())
                .spawn(move || {
                    let res = clone_avd_data(&src_avd, &dst_avd).map_err(|e| e.to_string());
                    let _ = tx.send((cloned, dst_avd, res));
                })
                .ok();
            return;
        }

        self.add_instance(cloned);
    }

    /// Toggles Background Efficiency Mode on or off for a running instance.
    pub fn toggle_efficiency_mode(&mut self, id: Uuid) {
        let enable = !self.efficiency_instances.contains(&id);
        match self
            .instance_manager
            .set_instance_efficiency_mode(id, enable)
        {
            Ok(()) => {
                if enable {
                    self.efficiency_instances.insert(id);
                    self.notify(
                        StatusLevel::Info,
                        "Switched instance to Background Efficiency Mode",
                    );
                } else {
                    self.efficiency_instances.remove(&id);
                    self.notify(StatusLevel::Success, "Restored instance to Normal Priority");
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle efficiency mode: {err}"),
            ),
        }
    }

    /// Opens a file dialog to import a `fleet.toml` [`FleetSpec`], appends its instances, and saves config.
    pub fn import_fleet_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Fleet TOML", &["toml"])
            .pick_file()
        {
            match FleetSpec::load_from_file(&path).and_then(|spec| spec.to_instance_configs()) {
                Ok(instances) => {
                    let count = instances.len();
                    self.config.instances.extend(instances);
                    self.save_config();
                    self.notify(
                        StatusLevel::Success,
                        format!("Imported {count} fleet instance(s) from {}", path.display()),
                    );
                }
                Err(err) => {
                    self.notify(StatusLevel::Error, format!("Failed to import fleet: {err}"))
                }
            }
        }
    }

    /// Estimates host memory admission capacity for the currently selected instance's RAM allocation.
    pub fn admission_estimate_for_selected(&self) -> AdmissionEstimate {
        let selected_ram_mb = self
            .current_instance()
            .map(|inst| inst.ram_mb)
            .unwrap_or(4096);
        estimate_admission(&self.host_info, selected_ram_mb)
    }

    /// Validates backend prerequisites, bootstraps AVDs if needed, and launches `inst`.
    pub fn launch_instance_with_bootstrap(&mut self, inst: &InstanceConfig) {
        if inst.backend == BackendKind::QemuWhpx {
            let disk_path = inst
                .avd_or_image_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("android.qcow2");
            if !std::path::Path::new(disk_path).exists() {
                self.notify(
                    StatusLevel::Warning,
                    format!(
                        "QEMU image '{disk_path}' not found. Set a valid disk/ISO path in Tuning -> AVD / Image Path."
                    ),
                );
                return;
            }
        }
        if inst.backend == BackendKind::AndroidSdk {
            if self.avd_bootstrap_rx.is_some() {
                self.notify(StatusLevel::Info, "AVD bootstrap is already in progress...");
                return;
            }
            let runtimes = self.runtimes.clone();
            let inst_clone = inst.clone();
            let (tx, rx) = mpsc::channel();
            self.avd_bootstrap_rx = Some(rx);
            self.notify(
                StatusLevel::Info,
                format!("Preparing AVD for '{}'...", inst.name),
            );
            std::thread::Builder::new()
                .name("androplay-avd-bootstrap".to_string())
                .spawn(move || {
                    let res = create_avd_if_missing(&runtimes, &inst_clone)
                        .map_err(|err| err.to_string());
                    let _ = tx.send((inst_clone, res));
                })
                .ok();
            return;
        }
        self.finish_launch_instance(inst);
    }

    pub(super) fn finish_launch_instance(&mut self, inst: &InstanceConfig) {
        match self.instance_manager.launch_instance(inst, &self.runtimes) {
            Ok(info) => {
                self.pending_full_height
                    .insert(inst.id, std::time::Instant::now());
                if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == inst.id) {
                    cfg_inst.last_used_at = Some(Utc::now());
                }
                if let Err(err) = self.config.save(&self.config_path) {
                    self.log(format!("Failed to persist last_used_at: {err}"));
                } else {
                    self.saved_config = self.config.clone();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Started '{}' (PID {})", inst.name, info.pid),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start '{}': {err}", inst.name),
            ),
        }
    }

    /// Stops a running instance by `id` and persists accumulated session runtime.
    pub fn stop_instance(&mut self, id: Uuid, name: &str) {
        if self.config.remember_window_bounds {
            if let Some(running) = self.instance_manager.running_info(id) {
                if let Some(hwnd) = find_main_window_by_pid(running.pid) {
                    if let Ok(rect) = get_window_bounds(hwnd) {
                        if let Some(cfg_inst) =
                            self.config.instances.iter_mut().find(|i| i.id == id)
                        {
                            let bounds = cfg_inst
                                .window_bounds
                                .get_or_insert_with(SavedWindowBounds::default);
                            bounds.x = Some(rect.x);
                            bounds.y = Some(rect.y);
                            bounds.width = rect.width.max(1) as u32;
                            bounds.height = rect.height.max(1) as u32;
                            bounds.always_on_top = self.always_on_top_instances.contains(&id);
                            bounds.borderless = self.borderless_instances.contains(&id);
                        }
                    }
                }
            }
        }

        match self.instance_manager.stop_instance(id) {
            Ok(elapsed) => {
                self.borderless_instances.remove(&id);
                self.efficiency_instances.remove(&id);
                self.always_on_top_instances.remove(&id);
                self.fullscreen_instances.remove(&id);
                if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                    cfg_inst.total_runtime_secs =
                        cfg_inst.total_runtime_secs.saturating_add(elapsed);
                }
                if let Err(err) = self.config.save(&self.config_path) {
                    self.log(format!("Failed to persist total_runtime_secs: {err}"));
                } else {
                    self.saved_config = self.config.clone();
                }
                self.notify(
                    StatusLevel::Info,
                    format!(
                        "Stopped '{name}' (session {})",
                        format_duration_hms(elapsed)
                    ),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Stop failed: {err}")),
        }
    }

    /// Starts a background thread to silently install QEMU via `winget`.
    pub fn start_qemu_install(&mut self) {
        if self.qemu_install_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.qemu_install_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            "Installing QEMU via winget in background...",
        );
        std::thread::Builder::new()
            .name("androplay-qemu-install".to_string())
            .spawn(move || {
                let res = install_qemu_via_winget().map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Autonomously installs QEMU (if absent), downloads & verifies the latest official
    /// BlissOS 16 GApps ISO, creates a 64 GB sparse QCOW2 disk, and adds the instance.
    pub fn start_blissos_auto_setup(&mut self) {
        let name = if self
            .config
            .instances
            .iter()
            .any(|i| i.name.eq_ignore_ascii_case("BlissOS 16"))
        {
            format!("BlissOS 16 ({})", self.config.instances.len() + 1)
        } else {
            "BlissOS 16".to_string()
        };
        self.start_blissos_auto_setup_with(name, 64);
    }

    /// Autonomously provisions a BlissOS 16 instance with a custom `name` and sparse `disk_gb`.
    pub fn start_blissos_auto_setup_with(&mut self, name: String, disk_gb: u32) {
        if self.blissos_provision_rx.is_some() {
            self.notify(
                StatusLevel::Info,
                "BlissOS auto-setup is already running in background...",
            );
            return;
        }
        let clean_name = if name.trim().is_empty() {
            "BlissOS 16".to_string()
        } else {
            name.trim().to_string()
        };
        let disk_gb = disk_gb.clamp(8, 512);
        let (tx, rx) = mpsc::channel();
        self.blissos_provision_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            format!("Starting autonomous BlissOS setup for '{clean_name}' ({disk_gb} GB)..."),
        );
        std::thread::Builder::new()
            .name("androplay-blissos-setup".to_string())
            .spawn(move || {
                let progress_tx = tx.clone();
                let res = provision_blissos_instance(&clean_name, disk_gb, None, move |ev| {
                    let _ = progress_tx.send(BlissOsProvisionEvent::Progress(ev));
                });
                match res {
                    Ok(provisioned) => {
                        let _ = tx.send(BlissOsProvisionEvent::Completed(Box::new(provisioned)));
                    }
                    Err(err) => {
                        let _ = tx.send(BlissOsProvisionEvent::Failed(err.to_string()));
                    }
                }
            })
            .ok();
    }
}
