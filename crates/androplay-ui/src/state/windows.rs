//! Host window management (resize, snap, fullscreen, always-on-top, GPU pinning).

use super::*;

impl AppState {
    /// Tiles all visible running instance windows into a non-overlapping grid on the
    /// primary monitor's work area.
    pub fn tile_running_instances(&mut self) {
        let pids: Vec<u32> = self
            .instance_manager
            .active_instances()
            .into_iter()
            .map(|r| r.pid)
            .collect();
        if pids.is_empty() {
            self.notify(StatusLevel::Info, "No running instances to tile.");
            return;
        }
        match androplay_platform::arrange_windows_grid(&pids) {
            Ok(0) => self.notify(
                StatusLevel::Warning,
                "Could not find any visible emulator windows to tile.",
            ),
            Ok(count) => self.notify(
                StatusLevel::Success,
                format!("Tiled {count} running instance window(s)."),
            ),
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to tile windows: {err}")),
        }
    }

    /// Re-enumerates connected host display monitors and their usable work areas.
    pub fn refresh_monitors(&mut self) {
        self.monitors = enumerate_monitors();
    }

    pub(super) fn find_instance_hwnd(&mut self, id: Uuid) -> Option<isize> {
        let Some(running) = self.instance_manager.running_info(id) else {
            self.notify(StatusLevel::Warning, "Instance is not running");
            return None;
        };
        let Some(hwnd) = find_main_window_by_pid(running.pid) else {
            self.notify(
                StatusLevel::Warning,
                format!("Could not find main window for PID {}", running.pid),
            );
            return None;
        };
        Some(hwnd)
    }

    pub(super) fn persist_window_bounds_quiet(&mut self) {
        if let Err(err) = self.config.save(&self.config_path) {
            self.log(format!("Failed to persist window bounds: {err}"));
        } else {
            self.saved_config = self.config.clone();
        }
    }

    /// Resizes a running instance window to `(width, height)`, optionally locking
    /// the guest display aspect ratio, and persists the bounds when enabled.
    pub fn resize_instance_window(&mut self, id: Uuid, width: u32, height: u32, lock_aspect: bool) {
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((0, 0));

        match resize_window_to_size(hwnd, width, height, guest_w, guest_h, lock_aspect) {
            Ok((applied_w, applied_h)) => {
                self.window_resize_w = applied_w.to_string();
                self.window_resize_h = applied_h.to_string();
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.width = applied_w;
                        bounds.height = applied_h;
                        bounds.aspect_locked = lock_aspect;
                    }
                    self.persist_window_bounds_quiet();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Resized instance window to {applied_w}×{applied_h}"),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to resize window: {err}"),
            ),
        }
    }

    /// Resizes a running instance window to the full usable height of the primary screen
    /// (preserving guest aspect ratio) and persists `full_height = true` when enabled.
    pub fn fit_instance_full_height(&mut self, id: Uuid) {
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        if let Err(err) = self.apply_full_height_to_hwnd(id, hwnd) {
            self.notify(
                StatusLevel::Error,
                format!("Failed to resize window to full height: {err}"),
            );
            return;
        }
        if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
            let bounds = inst
                .window_bounds
                .get_or_insert_with(SavedWindowBounds::default);
            bounds.full_height = true;
            bounds.maximized = false;
        }
        if self.config.remember_window_bounds {
            self.persist_window_bounds_quiet();
        }
        self.notify(
            StatusLevel::Success,
            "Resized instance window to full screen height",
        );
    }

    pub(super) fn apply_full_height_to_hwnd(
        &mut self,
        id: Uuid,
        hwnd: isize,
    ) -> std::result::Result<(), String> {
        let work_rect = self.primary_work_rect();
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((720, 1280));
        let rect = compute_full_height_rect(work_rect, guest_w, guest_h, None);
        set_window_rect(hwnd, rect).map_err(|e| e.to_string())?;
        self.window_resize_w = rect.width.to_string();
        self.window_resize_h = rect.height.to_string();
        if self.config.remember_window_bounds {
            if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                let bounds = inst
                    .window_bounds
                    .get_or_insert_with(SavedWindowBounds::default);
                bounds.x = Some(rect.x);
                bounds.y = Some(rect.y);
                bounds.width = rect.width.max(1) as u32;
                bounds.height = rect.height.max(1) as u32;
                bounds.maximized = false;
            }
            self.persist_window_bounds_quiet();
        }
        Ok(())
    }

    pub(super) fn apply_center_on_spawn_to_hwnd(
        &mut self,
        id: Uuid,
        hwnd: isize,
    ) -> std::result::Result<(), String> {
        let work_rect = self.primary_work_rect();
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((720, 1280));
        let (cur_w, cur_h) = get_window_bounds(hwnd)
            .map(|r| (r.width, r.height))
            .unwrap_or(((guest_w as i32) / 2, (guest_h as i32) / 2));
        // If the backend hasn't sized the window yet or sized it larger than the work area,
        // aspect-fit to 90% of the work area so it never clips outside the screen borders
        // or stretches the framebuffer.
        let (fit_w, fit_h) = if cur_w <= 100
            || cur_h <= 100
            || cur_w > work_rect.width
            || cur_h > work_rect.height
        {
            let max_w = ((work_rect.width.max(320) as u32) * 90) / 100;
            let max_h = ((work_rect.height.max(320) as u32) * 90) / 100;
            let (fw, fh) = androplay_platform::compute_aspect_fitted_size(
                max_w, max_h, guest_w, guest_h, true,
            );
            (fw as i32, fh as i32)
        } else {
            (cur_w, cur_h)
        };
        let rect = androplay_platform::compute_centered_rect(work_rect, fit_w, fit_h);
        if let Ok(existing) = get_window_bounds(hwnd) {
            if (existing.x - rect.x).abs() <= 4
                && (existing.y - rect.y).abs() <= 4
                && (existing.width - rect.width).abs() <= 4
                && (existing.height - rect.height).abs() <= 4
            {
                return Ok(());
            }
            // If size already matches, move only (SWP_NOSIZE) so SDL/OpenGL never receives WM_SIZE.
            if (existing.width - rect.width).abs() <= 4
                && (existing.height - rect.height).abs() <= 4
            {
                androplay_platform::move_window_async(hwnd, rect.x, rect.y)
                    .map_err(|e| e.to_string())?;
                self.window_resize_w = existing.width.to_string();
                self.window_resize_h = existing.height.to_string();
                return Ok(());
            }
        }
        androplay_platform::set_window_rect_async(hwnd, rect).map_err(|e| e.to_string())?;
        self.window_resize_w = rect.width.to_string();
        self.window_resize_h = rect.height.to_string();
        Ok(())
    }

    fn primary_work_rect(&mut self) -> WindowRect {
        if self.monitors.is_empty() {
            self.refresh_monitors();
        }
        self.monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| self.monitors.first())
            .map(|m| m.work_rect)
            .unwrap_or(WindowRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            })
    }

    /// Scales a running instance window by `scale_percent` against the primary monitor's
    /// work area and saves `scale_percent` in `window_bounds` when enabled.
    pub fn scale_instance_window(&mut self, id: Uuid, scale_percent: u16) {
        let work_rect = self.primary_work_rect();
        let (guest_w, guest_h) = self
            .config
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.width, i.height))
            .unwrap_or((720, 1280));
        let (w, h) = compute_scaled_window_size(guest_w, guest_h, scale_percent, work_rect);
        self.resize_instance_window(id, w, h, true);
        if self.config.remember_window_bounds {
            if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                let bounds = inst
                    .window_bounds
                    .get_or_insert_with(SavedWindowBounds::default);
                bounds.scale_percent = scale_percent;
            }
            self.persist_window_bounds_quiet();
        }
    }

    /// Toggles always-on-top (`HWND_TOPMOST`) for a running instance window.
    pub fn toggle_instance_always_on_top(&mut self, id: Uuid) {
        let next_state = !self.always_on_top_instances.contains(&id);
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match set_window_always_on_top(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.always_on_top_instances.insert(id);
                    self.notify(StatusLevel::Success, "Pinned instance window always on top");
                } else {
                    self.always_on_top_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Unpinned instance window from top");
                }
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.always_on_top = next_state;
                    }
                    self.persist_window_bounds_quiet();
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle always-on-top: {err}"),
            ),
        }
    }

    /// Toggles borderless monitor-filling fullscreen for a running instance window.
    pub fn toggle_instance_fullscreen(&mut self, id: Uuid) {
        let next_state = !self.fullscreen_instances.contains(&id);
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match set_window_fullscreen(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.fullscreen_instances.insert(id);
                    self.notify(StatusLevel::Success, "Switched instance to fullscreen");
                } else {
                    self.fullscreen_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Restored instance from fullscreen");
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle fullscreen: {err}"),
            ),
        }
    }

    /// Snaps a running instance window to `region` on `monitor_idx` (or the nearest monitor).
    pub fn snap_instance_window(
        &mut self,
        id: Uuid,
        region: SnapRegion,
        monitor_idx: Option<usize>,
    ) {
        let Some(hwnd) = self.find_instance_hwnd(id) else {
            return;
        };
        match snap_window_to_region(hwnd, region, monitor_idx) {
            Ok(rect) => {
                if self.config.remember_window_bounds {
                    if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                        let bounds = inst
                            .window_bounds
                            .get_or_insert_with(SavedWindowBounds::default);
                        bounds.x = Some(rect.x);
                        bounds.y = Some(rect.y);
                        bounds.width = rect.width.max(1) as u32;
                        bounds.height = rect.height.max(1) as u32;
                        bounds.maximized = region == SnapRegion::MaximizeWorkArea;
                    }
                    self.persist_window_bounds_quiet();
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Snapped instance window ({}×{})", rect.width, rect.height),
                );
            }
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to snap window: {err}")),
        }
    }

    /// Toggles Borderless Play Mode on or off for a running instance window by `pid`.
    pub fn toggle_instance_borderless(&mut self, id: Uuid, pid: u32) {
        let next_state = !self.borderless_instances.contains(&id);
        let Some(hwnd) = find_main_window_by_pid(pid) else {
            self.notify(
                StatusLevel::Warning,
                format!("Could not find main window for PID {pid}"),
            );
            return;
        };

        match toggle_borderless_window(hwnd, next_state) {
            Ok(()) => {
                if next_state {
                    self.borderless_instances.insert(id);
                    self.notify(
                        StatusLevel::Success,
                        "Switched instance to Borderless Play Mode",
                    );
                } else {
                    self.borderless_instances.remove(&id);
                    self.notify(StatusLevel::Info, "Restored instance to Windowed Mode");
                }
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to toggle borderless mode: {err}"),
            ),
        }
    }

    /// Pins discovered emulator executables (`emulator.exe`, `qemu-system-x86_64.exe`, `crosvm.exe`)
    /// to the selected instance's Windows GPU power preference in the Windows Registry.
    pub fn pin_discrete_gpu_in_windows(&mut self) {
        let mode = self
            .current_instance()
            .map(|inst| inst.graphics.gpu_power_mode)
            .unwrap_or_default();

        let paths: Vec<PathBuf> = [
            self.runtimes.android_emulator_path.clone(),
            self.runtimes.qemu_path.clone(),
            self.runtimes.crosvm_path.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();

        if paths.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "No emulator executables discovered to pin in Windows GPU preferences.",
            );
            return;
        }

        let mut pinned = 0usize;
        let mut errors = Vec::new();
        for path in &paths {
            match set_windows_gpu_preference(path, mode) {
                Ok(()) => {
                    pinned += 1;
                    self.log(format!(
                        "Set Windows GPU preference ({mode}) for {}",
                        path.display()
                    ));
                }
                Err(err) => {
                    errors.push(format!("{}: {err}", path.display()));
                }
            }
        }

        if errors.is_empty() {
            self.notify(
                StatusLevel::Success,
                format!("Pinned {pinned} runtime executable(s) to '{mode}' in Windows."),
            );
        } else {
            self.notify(
                StatusLevel::Warning,
                format!(
                    "Pinned {pinned} executable(s), {} failed: {}",
                    errors.len(),
                    errors.join("; ")
                ),
            );
        }
    }
}
