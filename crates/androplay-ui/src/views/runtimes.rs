//! Settings view combining Appearance preferences, System Doctor diagnostics,
//! discovered virtualization/ADB runtimes, and the activity log console.

use std::path::{Path, PathBuf};
use std::process::Command;

use androplay_core::{AppearanceMode, HostHardwareInfo};
use androplay_vmm::{CheckStatus, DoctorReport};
use egui::{Color32, FontFamily, FontId, Layout, RichText, TextEdit, Ui};

use crate::state::{AppState, LogFilter, StatusLevel, AMBER, GREEN, RED};
use crate::theme_apply::rgba_to_color32;
use crate::ui_kit::{
    accent_button, card_frame, compact_gpu_label, page_header, pill_badge, section_header,
    segmented_pill, status_badge, subtle_divider,
};

/// Semantic severity category derived from an activity log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSeverity {
    /// Error or failure entry (rendered in red).
    Error,
    /// Warning or missing dependency entry (rendered in amber).
    Warning,
    /// Lifecycle / ready / saved confirmation (rendered in theme accent).
    Highlight,
    /// Standard informational log line.
    Normal,
}

/// Renders the Settings page (Appearance, System Doctor diagnostics, Runtimes, and Logs).
pub fn render_settings_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Settings",
        "Appearance, system diagnostics, runtimes, and logs",
    );
    ui.add_space(10.0);

    egui::ScrollArea::vertical()
        .id_salt("settings_page_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            render_appearance_card(state, ui);
            ui.add_space(10.0);

            render_system_doctor_card(state, ui);
            ui.add_space(10.0);

            render_runtime_health_matrix(state, ui);
            ui.add_space(10.0);

            render_terminal_log_console(state, ui);
        });
}

fn render_appearance_card(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let muted = rgba_to_color32(theme.text_muted);
    let mut selected_mode: Option<AppearanceMode> = None;
    let mut selected_zoom: Option<f32> = None;
    let mut remember_changed = false;

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, &theme, "", "Appearance");
            ui.add_space(8.0);
            ui.label(
                RichText::new("Choose light or dark surfaces for the manager")
                    .size(12.0)
                    .color(muted),
            );

            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                for (mode, label) in [
                    (AppearanceMode::Dark, "Dark"),
                    (AppearanceMode::Light, "Light"),
                    (AppearanceMode::System, "System"),
                ] {
                    if segmented_pill(ui, &theme, state.appearance_mode == mode, label).clicked() {
                        selected_mode = Some(mode);
                    }
                }
            });
        });

        ui.add_space(8.0);
        subtle_divider(ui, &theme);
        ui.add_space(8.0);

        section_header(ui, &theme, "", "Window & Zoom");
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Window Size").size(12.5).color(muted));
            ui.add_space(6.0);
            for (w, h, label) in [
                (1120.0_f32, 720.0_f32, "1120×720"),
                (1280.0_f32, 800.0_f32, "1280×800"),
                (1600.0_f32, 960.0_f32, "1600×960"),
            ] {
                if segmented_pill(ui, &theme, false, label).clicked() {
                    if state.manager_fullscreen {
                        state.manager_fullscreen = false;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    }
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                }
            }
            if segmented_pill(ui, &theme, false, "Maximize").clicked() {
                if state.manager_fullscreen {
                    state.manager_fullscreen = false;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            if segmented_pill(
                ui,
                &theme,
                state.manager_fullscreen,
                "Fullscreen (F11)",
            )
            .clicked()
            {
                state.manager_fullscreen = !state.manager_fullscreen;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                    state.manager_fullscreen,
                ));
            }
        });

        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Interface Zoom").size(12.5).color(muted));
            ui.add_space(6.0);
            let current_scale = state.config.clamped_ui_scale();
            for (scale, label) in [
                (0.85_f32, "85%"),
                (1.00_f32, "100%"),
                (1.15_f32, "115%"),
                (1.25_f32, "125%"),
                (1.50_f32, "150%"),
            ] {
                let active = (current_scale - scale).abs() < 0.01;
                if segmented_pill(ui, &theme, active, label).clicked() {
                    selected_zoom = Some(scale);
                }
            }
        });

        ui.add_space(6.0);

        if ui
            .checkbox(
                &mut state.config.remember_window_bounds,
                "Remember instance window size and position",
            )
            .changed()
        {
            remember_changed = true;
        }
    });

    if let Some(mode) = selected_mode {
        state.set_appearance_mode(mode, ui.ctx());
    }
    if let Some(scale) = selected_zoom {
        state.set_ui_scale(scale, ui.ctx());
    }
    if remember_changed {
        state.save_config();
    }
}

fn doctor_health_badge(report: &DoctorReport) -> (&'static str, Color32) {
    if report.failed > 0 {
        ("Issues found", RED)
    } else if report.warned > 0 {
        ("Warnings", AMBER)
    } else {
        ("Healthy", GREEN)
    }
}

fn check_status_badge(status: CheckStatus) -> (&'static str, Color32) {
    match status {
        CheckStatus::Pass => ("Pass", GREEN),
        CheckStatus::Warn => ("Warn", AMBER),
        CheckStatus::Fail => ("Fail", RED),
    }
}

/// Returns the Windows GPU preference button label using the compacted detected discrete GPU name.
pub fn discrete_gpu_button_label(host_info: &HostHardwareInfo) -> String {
    let gpu_name = host_info
        .gpu_adapters
        .iter()
        .find(|g| g.is_discrete)
        .map(|g| g.name.as_str())
        .or_else(|| host_info.gpu_names.first().map(|s| s.as_str()))
        .unwrap_or("discrete GPU");
    let compact = compact_gpu_label(gpu_name);
    format!("Always use {compact}")
}

fn render_system_doctor_card(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let primary = rgba_to_color32(theme.text_primary);
    let muted = rgba_to_color32(theme.text_muted);

    let mut rerun_clicked = false;
    let mut pin_gpu_clicked = false;
    let gpu_btn_label = discrete_gpu_button_label(&state.host_info);

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_header(ui, &theme, "", "System Doctor");
            ui.add_space(6.0);
            let (health_label, health_color) = doctor_health_badge(&state.doctor_report);
            pill_badge(ui, health_label, health_color, true);
            ui.label(
                RichText::new(format!(
                    "{} passed, {} warnings, {} failed",
                    state.doctor_report.passed,
                    state.doctor_report.warned,
                    state.doctor_report.failed
                ))
                .size(12.0)
                .color(muted),
            );

            let est_buttons_width = (gpu_btn_label.len() as f32 * 7.2 + 24.0) + 120.0;
            if ui.available_width() >= est_buttons_width {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if accent_button(ui, &theme, "Re-run checks").clicked() {
                        rerun_clicked = true;
                    }
                    if ui
                        .button(&gpu_btn_label)
                        .on_hover_text("Set Windows High-Performance GPU preference for emulators")
                        .clicked()
                    {
                        pin_gpu_clicked = true;
                    }
                });
            } else {
                if ui
                    .button(&gpu_btn_label)
                    .on_hover_text("Set Windows High-Performance GPU preference for emulators")
                    .clicked()
                {
                    pin_gpu_clicked = true;
                }
                if accent_button(ui, &theme, "Re-run checks").clicked() {
                    rerun_clicked = true;
                }
            }
        });

        subtle_divider(ui, &theme);

        for check in &state.doctor_report.checks {
            let (badge_text, badge_color) = check_status_badge(check.status);
            ui.horizontal_wrapped(|ui| {
                pill_badge(ui, badge_text, badge_color, false);
                ui.label(RichText::new(&check.title).color(primary).strong());
                ui.label(RichText::new("-").color(muted));
                ui.label(RichText::new(&check.detail).color(muted));
            });
            if let Some(hint) = &check.fix_hint {
                ui.horizontal(|ui| {
                    ui.add_space(56.0);
                    ui.label(
                        RichText::new(format!("Fix: {hint}"))
                            .size(11.5)
                            .color(muted),
                    );
                });
            }
            ui.add_space(4.0);
        }
    });

    if rerun_clicked {
        state.refresh_doctor();
    }
    if pin_gpu_clicked {
        state.pin_discrete_gpu_in_windows();
    }
}

fn render_runtime_health_matrix(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let muted = rgba_to_color32(theme.text_muted);

    let rows: [(&str, bool, Option<PathBuf>, &str); 6] = [
        (
            "ADB",
            state.runtimes.adb_path.is_some(),
            state.runtimes.adb_path.clone(),
            "Not found on PATH or standard SDK directories",
        ),
        (
            "Android Emulator",
            state.runtimes.android_emulator_path.is_some(),
            state.runtimes.android_emulator_path.clone(),
            "Not found on PATH or standard SDK directories",
        ),
        (
            "QEMU",
            state.runtimes.qemu_path.is_some(),
            state.runtimes.qemu_path.clone(),
            "Not found (install via winget or place on PATH)",
        ),
        (
            "crosvm",
            state.runtimes.crosvm_path.is_some(),
            state.runtimes.crosvm_path.clone(),
            "Not found (optional crosvm runtime)",
        ),
        (
            "SDK Manager",
            state.runtimes.sdkmanager_path.is_some(),
            state.runtimes.sdkmanager_path.clone(),
            "Not found (cmdline-tools/latest/bin/sdkmanager.bat)",
        ),
        (
            "AVD Manager",
            state.runtimes.avdmanager_path.is_some(),
            state.runtimes.avdmanager_path.clone(),
            "Not found (cmdline-tools/latest/bin/avdmanager.bat)",
        ),
    ];

    let mut copy_path_req: Option<PathBuf> = None;
    let mut open_folder_req: Option<PathBuf> = None;
    let mut refresh_clicked = false;
    let mut install_qemu_clicked = false;
    let installing_qemu = state.qemu_install_rx.is_some();
    let qemu_installed = state.runtimes.qemu_path.is_some();
    let can_install_qemu = !installing_qemu && state.runtimes.qemu_path.is_none();
    let install_qemu_tip = if qemu_installed {
        "QEMU is already installed."
    } else {
        "Installing QEMU..."
    };

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, &theme, "", "Runtimes");
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                let install_label = if installing_qemu {
                    "Installing QEMU..."
                } else {
                    "Install QEMU"
                };
                if ui
                    .add_enabled(can_install_qemu, egui::Button::new(install_label))
                    .on_disabled_hover_text(install_qemu_tip)
                    .clicked()
                {
                    install_qemu_clicked = true;
                }
                if accent_button(ui, &theme, "Refresh").clicked() {
                    refresh_clicked = true;
                }
            });
        });

        subtle_divider(ui, &theme);

        let path_width = (ui.available_width() - 420.0).max(120.0);
        egui::ScrollArea::horizontal()
            .id_salt("runtime_health_grid_scroll")
            .show(ui, |ui| {
                egui::Grid::new("runtime_health_matrix_grid")
                    .num_columns(5)
                    .spacing([12.0, 8.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for (name, ready, path, fallback_text) in &rows {
                            ui.label(
                                RichText::new(*name)
                                    .color(rgba_to_color32(theme.text_primary))
                                    .strong(),
                            );

                            if *ready {
                                status_badge(ui, "✓", "Ready", GREEN, false);
                            } else {
                                status_badge(ui, "✕", "Missing", AMBER, false);
                            }

                            let display_text = path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| (*fallback_text).to_string());
                            let text_color = if path.is_some() || *ready {
                                rgba_to_color32(theme.text_primary)
                            } else {
                                muted
                            };
                            ui.allocate_ui_with_layout(
                                egui::Vec2::new(path_width, 20.0),
                                Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(display_text)
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(text_color),
                                        )
                                        .truncate(),
                                    );
                                },
                            );

                            if ui
                                .add_enabled(path.is_some(), egui::Button::new("Copy Path"))
                                .on_disabled_hover_text("Binary not found on this PC.")
                                .clicked()
                            {
                                copy_path_req = path.clone();
                            }

                            if ui
                                .add_enabled(path.is_some(), egui::Button::new("Open Folder"))
                                .on_disabled_hover_text("Binary not found on this PC.")
                                .clicked()
                            {
                                open_folder_req = path.clone();
                            }

                            ui.end_row();
                        }
                    });
            });
    });

    if refresh_clicked {
        state.refresh_runtimes_and_devices();
    }
    if install_qemu_clicked {
        state.start_qemu_install();
    }
    if let Some(path) = copy_path_req {
        let text = path.display().to_string();
        ui.ctx().copy_text(text.clone());
        state.notify(StatusLevel::Info, format!("Copied path: {text}"));
    }
    if let Some(path) = open_folder_req {
        match open_path_in_explorer(&path) {
            Ok(()) => state.notify(
                StatusLevel::Info,
                format!("Opened folder for {}", path.display()),
            ),
            Err(err) => state.notify(
                StatusLevel::Error,
                format!("Failed to open folder: {err}"),
            ),
        }
    }
}

fn render_terminal_log_console(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let accent = rgba_to_color32(theme.accent);
    let primary = rgba_to_color32(theme.text_primary);
    let muted = rgba_to_color32(theme.text_muted);

    let mut copy_all_clicked = false;
    let mut clear_clicked = false;

    let filtered: Vec<String> = filter_logs(&state.activity_log, state.log_filter, &state.log_search)
        .into_iter()
        .cloned()
        .collect();

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, &theme, "", "Logs");
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    clear_clicked = true;
                }
                if ui
                    .add_enabled(!filtered.is_empty(), egui::Button::new("Copy all"))
                    .on_disabled_hover_text("No log entries to copy.")
                    .clicked()
                {
                    copy_all_clicked = true;
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (LogFilter::All, "All"),
                (LogFilter::Errors, "Errors"),
                (LogFilter::Adb, "ADB"),
                (LogFilter::Vmm, "VMM"),
            ] {
                if segmented_pill(ui, &theme, state.log_filter == filter, label).clicked() {
                    state.log_filter = filter;
                }
            }

            ui.add(
                TextEdit::singleline(&mut state.log_search)
                    .hint_text("Filter logs...")
                    .desired_width(200.0),
            );
        });

        subtle_divider(ui, &theme);

        egui::ScrollArea::vertical()
            .id_salt("runtimes_terminal_log_scroll")
            .stick_to_bottom(true)
            .min_scrolled_height(220.0)
            .max_height(340.0)
            .show(ui, |ui| {
                if filtered.is_empty() {
                    ui.label(
                        RichText::new("No matching log entries.")
                            .font(FontId::new(11.5, FontFamily::Monospace))
                            .color(muted),
                    );
                } else {
                    for entry in &filtered {
                        let color = log_entry_color(entry, accent, primary);
                        ui.label(
                            RichText::new(entry)
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .color(color),
                        );
                    }
                }
            });
    });

    if copy_all_clicked {
        let joined = filtered.join("\n");
        ui.ctx().copy_text(joined);
        state.notify(
            StatusLevel::Info,
            format!("Copied {} log entries to clipboard.", filtered.len()),
        );
    }
    if clear_clicked {
        state.activity_log.clear();
        state.set_status(StatusLevel::Info, "Cleared activity log.");
    }
}

/// Classifies an activity log entry into a [`LogSeverity`] for terminal color-coding.
pub fn classify_log_severity(entry: &str) -> LogSeverity {
    let lower = entry.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") {
        LogSeverity::Error
    } else if lower.contains("warn") || lower.contains("missing") {
        LogSeverity::Warning
    } else if lower.contains("started") || lower.contains("ready") || lower.contains("saved") {
        LogSeverity::Highlight
    } else {
        LogSeverity::Normal
    }
}

/// Returns the foreground [`Color32`] for a log entry based on [`classify_log_severity`].
pub fn log_entry_color(entry: &str, accent: Color32, primary: Color32) -> Color32 {
    match classify_log_severity(entry) {
        LogSeverity::Error => RED,
        LogSeverity::Warning => AMBER,
        LogSeverity::Highlight => accent,
        LogSeverity::Normal => primary,
    }
}

/// Filters `entries` by [`LogFilter`] category and a case-insensitive substring `query`.
pub fn filter_logs<'a>(entries: &'a [String], filter: LogFilter, query: &str) -> Vec<&'a String> {
    let q = query.trim().to_ascii_lowercase();
    entries
        .iter()
        .filter(|entry| filter.matches(entry))
        .filter(|entry| q.is_empty() || entry.to_ascii_lowercase().contains(&q))
        .collect()
}

/// Opens Windows Explorer selecting `path` (or opening its parent directory if not a file).
fn open_path_in_explorer(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if path.is_file() {
            let clean = path.display().to_string().replace('"', "");
            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{clean}\""))
                .spawn()?;
        } else {
            let folder = path.parent().unwrap_or(path);
            Command::new("explorer").arg(folder).spawn()?;
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Command::new("xdg-open").arg(folder).spawn()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_log_severity_detects_levels() {
        assert_eq!(
            classify_log_severity("Error saving config: permission denied"),
            LogSeverity::Error
        );
        assert_eq!(
            classify_log_severity("APK install failed: device offline"),
            LogSeverity::Error
        );
        assert_eq!(
            classify_log_severity("Warning: missing adb binary"),
            LogSeverity::Warning
        );
        assert_eq!(
            classify_log_severity("Started 'Archero' (PID 4242)"),
            LogSeverity::Highlight
        );
        assert_eq!(
            classify_log_severity("AVD ready at C:\\avd"),
            LogSeverity::Highlight
        );
        assert_eq!(
            classify_log_severity("Saved config to C:\\config.toml"),
            LogSeverity::Highlight
        );
        assert_eq!(
            classify_log_severity("Refreshed runtimes: adb=true"),
            LogSeverity::Normal
        );
    }

    #[test]
    fn filter_logs_combines_category_and_search_query() {
        let entries = vec![
            "Loaded config from C:\\config.toml".to_string(),
            "ADB devices query failed: timeout".to_string(),
            "Started 'Pixel' (PID 100)".to_string(),
            "Installed app.apk on emulator-5554".to_string(),
        ];

        let adb_only = filter_logs(&entries, LogFilter::Adb, "");
        assert_eq!(adb_only.len(), 2);

        let adb_install = filter_logs(&entries, LogFilter::Adb, "EMULATOR");
        assert_eq!(adb_install.len(), 1);
        assert_eq!(adb_install[0], "Installed app.apk on emulator-5554");

        let errors = filter_logs(&entries, LogFilter::Errors, "");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0], "ADB devices query failed: timeout");
    }

    #[test]
    fn doctor_health_and_check_badges_map_status_correctly() {
        use androplay_vmm::DoctorCheck;

        let healthy = DoctorReport::from_checks(vec![DoctorCheck {
            id: "whpx".into(),
            title: "WHPX".into(),
            status: CheckStatus::Pass,
            detail: "OK".into(),
            fix_hint: None,
        }]);
        assert_eq!(doctor_health_badge(&healthy), ("Healthy", GREEN));

        let warned = DoctorReport::from_checks(vec![DoctorCheck {
            id: "gpu".into(),
            title: "GPU".into(),
            status: CheckStatus::Warn,
            detail: "Low VRAM".into(),
            fix_hint: None,
        }]);
        assert_eq!(doctor_health_badge(&warned), ("Warnings", AMBER));

        let failed = DoctorReport::from_checks(vec![DoctorCheck {
            id: "whpx".into(),
            title: "WHPX".into(),
            status: CheckStatus::Fail,
            detail: "Disabled".into(),
            fix_hint: Some("Enable WHPX".into()),
        }]);
        assert_eq!(doctor_health_badge(&failed), ("Issues found", RED));

        assert_eq!(check_status_badge(CheckStatus::Pass), ("Pass", GREEN));
        assert_eq!(check_status_badge(CheckStatus::Warn), ("Warn", AMBER));
        assert_eq!(check_status_badge(CheckStatus::Fail), ("Fail", RED));
    }

    #[test]
    fn discrete_gpu_button_label_uses_detected_gpu() {
        use androplay_core::GpuAdapterInfo;

        let mut hw = HostHardwareInfo {
            cpu_brand: "Test CPU".to_string(),
            physical_cores: 8,
            logical_cores: 16,
            total_ram_mb: 16384,
            available_ram_mb: 8192,
            gpu_names: Vec::new(),
            gpu_adapters: Vec::new(),
            primary_refresh_hz: 60,
            whpx_supported: true,
        };
        assert_eq!(discrete_gpu_button_label(&hw), "Always use discrete GPU");

        hw.gpu_adapters.push(GpuAdapterInfo {
            index: 0,
            name: "NVIDIA GeForce RTX 3080".to_string(),
            vendor_id: 0x10DE,
            dedicated_vram_mb: 10240,
            shared_system_memory_mb: 0,
            is_software: false,
            is_discrete: true,
        });
        assert_eq!(
            discrete_gpu_button_label(&hw),
            "Always use RTX 3080"
        );
    }
}
