//! Telemetry draining and background task polling.

use super::*;

impl AppState {
    /// Drains telemetry & ADB snapshots from the background worker without blocking the UI thread,
    /// polls XInput gamepad state when on the Keymapper studio tab, and updates runtime totals
    /// for any recently exited VM instances.
    pub fn poll_telemetry(&mut self, ctx: &egui::Context) {
        while let Ok(update) = self.telemetry_rx.try_recv() {
            self.current_cpu_pct = update.cpu_pct;
            self.used_ram_gb = update.used_ram_gb;
            self.total_ram_gb = update.total_ram_gb;
            let ram_pct = if self.total_ram_gb > 0.0 {
                ((self.used_ram_gb / self.total_ram_gb) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            push_history(&mut self.cpu_history, self.current_cpu_pct);
            push_history(&mut self.ram_history, ram_pct);
            if let Some(devs) = update.adb_devices {
                self.adb_devices = devs;
            }
        }

        if self.active_tab == NavTab::Controls {
            self.gamepad_snapshots = poll_all_xinput(self.keymapper.profile.stick_deadzone);
            let any_connected = self.gamepad_snapshots.iter().any(|s| s.connected);
            let interval_ms = if any_connected { 16 } else { 100 };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        }

        let exited = self.instance_manager.take_recently_exited_detailed();
        if !exited.is_empty() {
            for (id, elapsed, exit_code) in exited {
                self.pending_full_height.remove(&id);
                self.borderless_instances.remove(&id);
                self.efficiency_instances.remove(&id);
                self.always_on_top_instances.remove(&id);
                self.fullscreen_instances.remove(&id);
                if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                    inst.total_runtime_secs = inst.total_runtime_secs.saturating_add(elapsed);
                    let name = inst.name.clone();
                    let code_label = exit_code
                        .map(|c| format!("code {c}"))
                        .unwrap_or_else(|| "unknown exit code".to_string());
                    if elapsed < 10 || exit_code.is_some_and(|c| c != 0) {
                        self.notify(
                            StatusLevel::Error,
                            format!(
                                "Instance '{name}' closed unexpectedly after {} ({code_label}). Check %LOCALAPPDATA%\\AndroPlay\\logs\\{id}.log",
                                format_duration_hms(elapsed)
                            ),
                        );
                    } else {
                        self.log(format!(
                            "Instance '{name}' exited (session {})",
                            format_duration_hms(elapsed)
                        ));
                    }
                }
            }
            if let Err(err) = self.config.save(&self.config_path) {
                self.log(format!("Failed to persist runtime on exit: {err}"));
            } else {
                self.saved_config = self.config.clone();
            }
        }

        if !self.pending_full_height.is_empty() {
            let pending_ids: Vec<(Uuid, std::time::Instant)> = self
                .pending_full_height
                .iter()
                .map(|(id, ts)| (*id, *ts))
                .collect();
            for (id, started) in pending_ids {
                let Some(running) = self.instance_manager.running_info(id) else {
                    self.pending_full_height.remove(&id);
                    continue;
                };
                // QEMU/WHPX transitions from SeaBIOS/GRUB (640x480) to VirGL (guest res)
                // ~15-30s into boot; keep re-centering asynchronously until it reaches
                // its target guest resolution (or 45s elapse).
                let enforce_secs = if running.backend == BackendKind::QemuWhpx {
                    45
                } else {
                    6
                };
                if started.elapsed() > Duration::from_secs(enforce_secs) {
                    self.pending_full_height.remove(&id);
                    continue;
                }
                if !matches!(
                    running.backend,
                    BackendKind::AndroidSdk | BackendKind::QemuWhpx
                ) {
                    self.pending_full_height.remove(&id);
                    continue;
                }
                let initial_delay_ms = if running.backend == BackendKind::QemuWhpx {
                    1500
                } else {
                    500
                };
                if started.elapsed() < Duration::from_millis(initial_delay_ms) {
                    ctx.request_repaint_after(Duration::from_millis(250));
                    continue;
                }
                if let Some(hwnd) = find_main_window_by_pid(running.pid) {
                    let inst_info = self
                        .config
                        .instances
                        .iter()
                        .find(|i| i.id == id)
                        .map(|i| {
                            (
                                i.window_bounds.as_ref().is_some_and(|b| b.full_height),
                                i.width,
                                i.height,
                            )
                        });
                    let (want_full_height, guest_w, guest_h) =
                        inst_info.unwrap_or((false, 0, 0));

                    if running.backend == BackendKind::QemuWhpx {
                        // NEVER call SetWindowPos on QEMU SDL/OpenGL during SeaBIOS/GRUB/VGA
                        // text mode or VirGL init (it deadlocks WGL/SDL -> "Not Responding").
                        // Poll read-only GetWindowRect until VirGL has already switched to the
                        // target guest resolution, then perform ONE move-only center and stop.
                        if let Ok(bounds) = get_window_bounds(hwnd) {
                            let target_w = (guest_w as i32).max(1024);
                            let target_h = (guest_h as i32).max(600);
                            if bounds.width >= target_w && bounds.height >= target_h {
                                let res = if want_full_height {
                                    self.apply_full_height_to_hwnd(id, hwnd)
                                } else {
                                    self.apply_center_on_spawn_to_hwnd(id, hwnd)
                                };
                                if let Err(err) = res {
                                    self.log(format!(
                                        "Failed to position spawned window for {id}: {err}"
                                    ));
                                }
                                self.pending_full_height.remove(&id);
                                continue;
                            }
                        }
                        ctx.request_repaint_after(Duration::from_millis(500));
                        continue;
                    }

                    let res = if want_full_height {
                        self.apply_full_height_to_hwnd(id, hwnd)
                    } else {
                        self.apply_center_on_spawn_to_hwnd(id, hwnd)
                    };
                    if let Err(err) = res {
                        self.log(format!("Failed to position spawned window for {id}: {err}"));
                    }
                }
                // Keep enforcing until target resolution settles so late framebuffer
                // resizes cannot push the window off-screen.
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        // Dynamic foreground/background EcoQoS scheduler when 2+ instances are running.
        let active = self.instance_manager.active_instances();
        if active.len() >= 2 {
            let fg_pid = androplay_platform::foreground_window_pid();
            let last_id = egui::Id::new("androplay_auto_eco_last_fg");
            let prev_fg = ctx.data(|d| d.get_temp::<Option<u32>>(last_id)).flatten();
            if fg_pid != prev_fg {
                ctx.data_mut(|d| d.insert_temp(last_id, fg_pid));
                for running in active {
                    if self.efficiency_instances.contains(&running.instance_id) {
                        continue;
                    }
                    let is_focused = fg_pid.is_some_and(|pid| pid == running.pid);
                    let _ =
                        androplay_platform::set_process_power_throttling(running.pid, !is_focused);
                }
            }
        }
    }

    /// Polls background worker channels (such as QEMU `winget` install) and active keymapper repaints.
    pub fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.qemu_install_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.qemu_install_rx = None;
                    self.refresh_runtimes_and_devices();
                    self.notify(
                        StatusLevel::Success,
                        format!("QEMU install complete: {msg}"),
                    );
                }
                Ok(Err(err)) => {
                    self.qemu_install_rx = None;
                    self.notify(StatusLevel::Error, format!("QEMU install failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.qemu_install_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "QEMU install worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if self.blissos_provision_rx.is_some() {
            while let Some(rx) = self.blissos_provision_rx.as_ref() {
                match rx.try_recv() {
                    Ok(BlissOsProvisionEvent::Progress(prog)) => {
                        let msg = match prog {
                            ProvisionProgress::Stage(s) => s,
                            ProvisionProgress::Downloading {
                                filename,
                                downloaded_bytes,
                                total_bytes,
                            } => {
                                let dl_mb = downloaded_bytes as f64 / (1024.0 * 1024.0);
                                if let Some(total) = total_bytes {
                                    let tot_mb = total as f64 / (1024.0 * 1024.0);
                                    let pct = (downloaded_bytes as f64 / total.max(1) as f64) * 100.0;
                                    format!("Downloading {filename}: {dl_mb:.0}/{tot_mb:.0} MB ({pct:.0}%)")
                                } else {
                                    format!("Downloading {filename}: {dl_mb:.0} MB")
                                }
                            }
                            ProvisionProgress::Verifying(f) => {
                                format!("Verifying SHA-256 for {f}...")
                            }
                        };
                        self.status_banner = Some((StatusLevel::Info, msg));
                        ctx.request_repaint_after(Duration::from_millis(100));
                    }
                    Ok(BlissOsProvisionEvent::Completed(provisioned)) => {
                        self.blissos_provision_rx = None;
                        self.refresh_runtimes_and_devices();
                        let name = provisioned.instance.name.clone();
                        self.add_instance(provisioned.instance);
                        self.notify(
                            StatusLevel::Success,
                            format!(
                                "BlissOS '{name}' is ready (ISO + 64 GB QCOW2 provisioned). Click Start to boot!"
                            ),
                        );
                        break;
                    }
                    Ok(BlissOsProvisionEvent::Failed(err)) => {
                        self.blissos_provision_rx = None;
                        self.notify(
                            StatusLevel::Error,
                            format!("BlissOS auto-setup failed: {err}"),
                        );
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(200));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.blissos_provision_rx = None;
                        self.notify(
                            StatusLevel::Error,
                            "BlissOS auto-setup worker disconnected unexpectedly.",
                        );
                        break;
                    }
                }
            }
        }

        if let Some(rx) = self.store_fetch_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok((entries, warnings))) => {
                    self.store_fetch_rx = None;
                    let count = entries.len();
                    self.store_entries = entries;
                    for w in &warnings {
                        self.log(format!("Store repo warning: {w}"));
                    }
                    if warnings.is_empty() {
                        self.notify(
                            StatusLevel::Success,
                            format!("Loaded {count} apps from enabled repositories."),
                        );
                    } else if count == 0 {
                        self.notify(
                            StatusLevel::Error,
                            format!("Store refresh failed: {}", warnings.join("; ")),
                        );
                    } else {
                        self.notify(
                            StatusLevel::Warning,
                            format!(
                                "Loaded {count} apps ({} repository warning(s); see logs).",
                                warnings.len()
                            ),
                        );
                    }
                }
                Ok(Err(err)) => {
                    self.store_fetch_rx = None;
                    self.notify(StatusLevel::Error, format!("Store refresh failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.store_fetch_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Store refresh worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.gfx_stats_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(stats)) => {
                    self.gfx_stats_rx = None;
                    let summary = format!(
                        "gfxinfo {}: {} frames, {:.1}% janky (P50 {:.1}ms / P95 {:.1}ms)",
                        self.gfx_stats_package,
                        stats.total_frames,
                        stats.janky_percent,
                        stats.p50_ms,
                        stats.p95_ms
                    );
                    self.gfx_stats = Some(stats);
                    self.notify(StatusLevel::Success, summary);
                }
                Ok(Err(err)) => {
                    self.gfx_stats_rx = None;
                    self.notify(StatusLevel::Error, format!("gfxinfo failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gfx_stats_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "gfxinfo worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.gfx_tweaks_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(StatusLevel::Success, msg);
                }
                Ok(Err(err)) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        format!("ADB graphics tweaks failed: {err}"),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gfx_tweaks_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "ADB graphics tweaks worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.thumbnail_capture_rx.as_ref() {
            match rx.try_recv() {
                Ok((id, Ok(()))) => {
                    self.thumbnail_capture_rx = None;
                    self.thumbnails.remove(&id);
                    self.notify(StatusLevel::Success, "Captured screen thumbnail.");
                }
                Ok((_, Err(err))) => {
                    self.thumbnail_capture_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        format!("Failed to capture screen thumbnail: {err}"),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.thumbnail_capture_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Screen thumbnail worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.tap_create_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(adapter_name)) => {
                    self.tap_create_rx = None;
                    self.tap_adapters = androplay_platform::enumerate_tap_adapters();
                    if let Some(draft) = self.settings_draft.as_mut() {
                        if let NetworkMode::BridgedTap {
                            ref mut interface_name,
                            ..
                        } = draft.network_mode
                        {
                            *interface_name = adapter_name.clone();
                        }
                    }
                    self.notify(
                        StatusLevel::Success,
                        format!("Bridge adapter '{adapter_name}' is ready."),
                    );
                }
                Ok(Err(err)) => {
                    self.tap_create_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        format!("Failed to create bridge adapter: {err}"),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.tap_create_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "Bridge adapter worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.doctor_rx.as_ref() {
            match rx.try_recv() {
                Ok((host, runtimes, report)) => {
                    self.doctor_rx = None;
                    self.host_info = host;
                    self.runtimes = runtimes;
                    let _ = self.telemetry_wake_tx.send(self.runtimes.adb_path.clone());
                    self.doctor_report = report;
                    let level = if self.doctor_report.failed > 0 {
                        StatusLevel::Error
                    } else if self.doctor_report.warned > 0 {
                        StatusLevel::Warning
                    } else {
                        StatusLevel::Success
                    };
                    self.notify(
                        level,
                        format!(
                            "Doctor: {} passed · {} warn · {} fail",
                            self.doctor_report.passed,
                            self.doctor_report.warned,
                            self.doctor_report.failed
                        ),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.doctor_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "System Doctor worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.avd_clone_rx.as_ref() {
            match rx.try_recv() {
                Ok((mut cloned, dst_avd, res)) => {
                    self.avd_clone_rx = None;
                    match res {
                        Ok(dst_dir) => {
                            cloned.avd_or_image_path = Some(dst_avd);
                            self.add_instance(cloned);
                            self.notify(
                                StatusLevel::Success,
                                format!("Cloned AVD userdata to {}", dst_dir.display()),
                            );
                        }
                        Err(err) => {
                            self.log(format!(
                                "AVD disk clone skipped ({err}); cloned config only"
                            ));
                            self.add_instance(cloned);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.avd_clone_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "AVD clone worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.avd_bootstrap_rx.as_ref() {
            match rx.try_recv() {
                Ok((inst, res)) => {
                    self.avd_bootstrap_rx = None;
                    match res {
                        Ok(avd_dir) => {
                            self.log(format!("AVD ready at {}", avd_dir.display()));
                            self.finish_launch_instance(&inst);
                        }
                        Err(err) => {
                            self.notify(
                                StatusLevel::Error,
                                format!("AVD bootstrap failed for '{}': {err}", inst.name),
                            );
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.avd_bootstrap_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "AVD bootstrap worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.async_adb_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.async_adb_rx = None;
                    match res {
                        AsyncAdbResult::Snapshots(list, serial) => {
                            let count = list.len();
                            self.snapshots = list;
                            self.notify(
                                StatusLevel::Info,
                                format!("Loaded {count} snapshot(s) from {serial}"),
                            );
                        }
                        AsyncAdbResult::SnapshotSaved { name, serial, list } => {
                            if let Some(l) = list {
                                self.snapshots = l;
                            }
                            self.notify(
                                StatusLevel::Success,
                                format!("Saved snapshot '{name}' on {serial}"),
                            );
                        }
                        AsyncAdbResult::SnapshotDeleted { name, serial } => {
                            self.snapshots.retain(|s| s.name != name);
                            self.notify(
                                StatusLevel::Info,
                                format!("Deleted snapshot '{name}' on {serial}"),
                            );
                        }
                        AsyncAdbResult::Rotated { step, serial } => {
                            self.live_rotation_step = step;
                            self.notify(
                                StatusLevel::Success,
                                format!("Rotated display to {}° on {serial}", u16::from(step) * 90),
                            );
                        }
                        AsyncAdbResult::Message(level, msg) => {
                            self.notify(level, msg);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.async_adb_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "ADB operation worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.store_install_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(StatusLevel::Success, msg);
                }
                Ok(Err(err)) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(StatusLevel::Error, format!("Install failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.store_install_rx = None;
                    if let Ok(mut guard) = self.store_progress.lock() {
                        *guard = None;
                    }
                    self.notify(
                        StatusLevel::Error,
                        "Store install worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if let Some(rx) = self.update_check_rx.as_ref() {
            match rx.try_recv() {
                Ok((startup, Ok(UpdateCheckResult::UpToDate { current, latest }))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::UpToDate { current, latest };
                    if !startup {
                        self.notify(
                            StatusLevel::Success,
                            format!("AndroPlay v{APP_VERSION} is up to date."),
                        );
                    }
                }
                Ok((startup, Ok(UpdateCheckResult::UpdateAvailable { release, .. }))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Available(release.clone());
                    self.update_prompt_is_startup = startup;
                    if should_show_update_prompt(
                        startup,
                        self.config.skipped_update_version.as_deref(),
                        &release.version,
                    ) {
                        self.show_update_prompt = true;
                    }
                }
                Ok((startup, Err(err))) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Error(err.clone());
                    if startup {
                        self.log(format!("Startup update check failed: {err}"));
                    } else {
                        self.notify(StatusLevel::Warning, format!("Update check failed: {err}"));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.update_check_rx = None;
                    self.update_status = UpdateCheckState::Error(
                        "Update check worker disconnected unexpectedly.".to_string(),
                    );
                }
            }
        }

        if self.update_download_rx.is_some() {
            while let Some(rx) = self.update_download_rx.as_ref() {
                let recv_res = rx.try_recv();
                match recv_res {
                    Ok(UpdateDownloadEvent::Progress(progress)) => {
                        self.update_progress = Some(progress);
                        ctx.request_repaint_after(Duration::from_millis(50));
                    }
                    Ok(UpdateDownloadEvent::Completed(msi_path)) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        match androplay_app::update::launch(&msi_path) {
                            Ok(()) => {
                                self.log(format!(
                                    "Launched MSI installer at {}; closing AndroPlay.",
                                    msi_path.display()
                                ));
                                self.should_quit_for_update = true;
                            }
                            Err(err) => {
                                self.notify(
                                    StatusLevel::Error,
                                    format!("Failed to launch installer: {err:#}"),
                                );
                            }
                        }
                        break;
                    }
                    Ok(UpdateDownloadEvent::Failed(err)) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        self.notify(StatusLevel::Error, format!("Update download failed: {err}"));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.update_download_rx = None;
                        self.update_downloading = false;
                        self.update_progress = None;
                        self.notify(
                            StatusLevel::Error,
                            "Update download worker disconnected unexpectedly.",
                        );
                        break;
                    }
                }
            }
        }

        if self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}
