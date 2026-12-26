//! Hardware, display, graphics, and device spoofing tuning workspace.

use androplay_core::{
    BackendKind, CpuAffinityMode, DeviceProfile, FpsCap, GpuBackend, Orientation,
};
use androplay_vmm::{build_launch_plan, generate_avd_config_ini};
use egui::{FontFamily, FontId, RichText, Ui};

use crate::state::{AppState, NavTab, StatusLevel};
use crate::theme_apply::rgba_to_color32;
use crate::ui_kit::{
    accent_button, card_frame, core_affinity_grid, p_core_mask, page_header, section_header,
    segmented_pill, subtle_divider,
};

/// Renders the Instance Tuning workspace with compute/core pinning, display/frame pacing,
/// graphics/virtualization, and device spoofing cards.
pub fn render_tuning_view(state: &mut AppState, ui: &mut Ui) {
    let subtitle = state
        .current_instance()
        .map(|inst| format!("Tuning '{}' ({})", inst.name, inst.backend))
        .unwrap_or_else(|| {
            "Configure CPU pinning, RAM, display geometry, GPU backend, and device spoofing"
                .to_string()
        });

    page_header(ui, &state.theme, "Instance Tuning", &subtitle);
    ui.add_space(10.0);

    if state.config.instances.is_empty() {
        state.selected_instance = 0;
        card_frame(&state.theme, false).show(ui, |ui| {
            let muted = rgba_to_color32(state.theme.text_muted);
            ui.label(
                RichText::new("No Android instances exist yet. Create or deploy one first.")
                    .color(muted),
            );
            ui.add_space(8.0);
            if accent_button(ui, &state.theme, "Go to Instances").clicked() {
                state.active_tab = NavTab::Instances;
            }
        });
        return;
    }

    if state.selected_instance >= state.config.instances.len() {
        state.selected_instance = state.config.instances.len() - 1;
    }

    // Quick instance switcher strip
    ui.horizontal_wrapped(|ui| {
        for idx in 0..state.config.instances.len() {
            let label = state.config.instances[idx].name.clone();
            if segmented_pill(ui, &state.theme, state.selected_instance == idx, &label).clicked() {
                state.selected_instance = idx;
                if let CpuAffinityMode::CustomMask(mask) = state.config.instances[idx].cpu_affinity {
                    state.custom_affinity_hex = format!("{mask:X}");
                }
            }
        }
    });
    ui.add_space(10.0);

    let theme = state.theme.clone();
    let runtimes = state.runtimes.clone();
    let physical_cores = state.host_info.physical_cores;
    let logical_cores = state.host_info.logical_cores.max(1);
    let max_cores = (logical_cores as u32).max(1);
    let max_ram_mb = max_tunable_ram_mb(state.host_info.total_ram_mb);

    let mut action_notify: Option<(StatusLevel, String)> = None;

    egui::ScrollArea::vertical()
        .id_salt("tuning_scroll")
        .show(ui, |ui| {
            let inst = &mut state.config.instances[state.selected_instance];
            let accounts = &state.account_store.accounts;
            let custom_hex = &mut state.custom_affinity_hex;
            let show_preview = &mut state.show_config_preview;

            ui.columns(2, |cols| {
                // LEFT COLUMN: Card 1 (Compute) + Card 3 (Graphics)
                let left = &mut cols[0];
                card_frame(&theme, false).show(left, |ui| {
                    section_header(ui, &theme, "CPU", "Compute & Hybrid Core Pinning");
                    subtle_divider(ui, &theme);

                    egui::Grid::new("tuning_compute_grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Instance Name:");
                            ui.text_edit_singleline(&mut inst.name);
                            ui.end_row();

                            ui.label("Backend:");
                            egui::ComboBox::from_id_salt("tuning_backend_combo")
                                .selected_text(inst.backend.to_string())
                                .show_ui(ui, |ui| {
                                    for b in [
                                        BackendKind::QemuWhpx,
                                        BackendKind::AndroidSdk,
                                        BackendKind::WsaAdb,
                                        BackendKind::CrosvmCustom,
                                    ] {
                                        ui.selectable_value(&mut inst.backend, b, b.to_string());
                                    }
                                });
                            ui.end_row();

                            ui.label("CPU Cores:");
                            ui.add(egui::Slider::new(&mut inst.cpu_cores, 1..=max_cores));
                            ui.end_row();

                            ui.label("Process Priority:");
                            ui.checkbox(&mut inst.high_priority, "High Priority Class");
                            ui.end_row();

                            ui.label("RAM (MB):");
                            ui.add(
                                egui::Slider::new(&mut inst.ram_mb, 1024..=max_ram_mb)
                                    .step_by(512.0),
                            );
                            ui.end_row();

                            ui.label("Disk (GB):");
                            ui.add(egui::Slider::new(&mut inst.disk_gb, 16..=256));
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.label("CPU Affinity:");
                    ui.horizontal_wrapped(|ui| {
                        let is_auto = matches!(inst.cpu_affinity, CpuAffinityMode::Auto);
                        let is_perf =
                            matches!(inst.cpu_affinity, CpuAffinityMode::PerformanceCoresOnly);
                        let is_custom = matches!(inst.cpu_affinity, CpuAffinityMode::CustomMask(_));

                        if segmented_pill(ui, &theme, is_auto, "Auto").clicked() {
                            inst.cpu_affinity = CpuAffinityMode::Auto;
                        }
                        if segmented_pill(ui, &theme, is_perf, "P-Cores Only").clicked() {
                            inst.cpu_affinity = CpuAffinityMode::PerformanceCoresOnly;
                        }
                        if segmented_pill(ui, &theme, is_custom, "Custom Mask").clicked() {
                            let parsed = parse_affinity_hex(custom_hex)
                                .unwrap_or_else(|| p_core_mask(physical_cores, logical_cores));
                            *custom_hex = format!("{parsed:X}");
                            inst.cpu_affinity = CpuAffinityMode::CustomMask(parsed);
                        }
                    });

                    if let CpuAffinityMode::CustomMask(ref mut mask) = inst.cpu_affinity {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Select P-Cores").clicked() {
                                let p_mask = p_core_mask(physical_cores, logical_cores);
                                *mask = p_mask;
                                *custom_hex = format!("{p_mask:X}");
                            }

                            ui.label("Hex Mask: 0x");
                            let hex_resp = ui.add(
                                egui::TextEdit::singleline(custom_hex)
                                    .desired_width(110.0)
                                    .font(FontId::new(12.0, FontFamily::Monospace)),
                            );
                            if hex_resp.changed() {
                                if let Some(parsed) = parse_affinity_hex(custom_hex) {
                                    *mask = parsed;
                                }
                            }
                        });

                        ui.add_space(6.0);
                        let before_grid = *mask;
                        core_affinity_grid(ui, &theme, logical_cores, mask);
                        if *mask != before_grid {
                            *custom_hex = format!("{:X}", *mask);
                        }

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Active Mask: 0x{:X}", *mask))
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .color(rgba_to_color32(theme.accent)),
                        );
                    }
                });

                left.add_space(10.0);

                // Card 3: Graphics & Virtualization
                card_frame(&theme, false).show(left, |ui| {
                    section_header(ui, &theme, "GPU", "Graphics & Virtualization");
                    subtle_divider(ui, &theme);

                    egui::Grid::new("tuning_gpu_grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("GPU Backend:");
                            egui::ComboBox::from_id_salt("tuning_gpu_combo")
                                .selected_text(inst.gpu.to_string())
                                .show_ui(ui, |ui| {
                                    for g in [
                                        GpuBackend::VulkanHost,
                                        GpuBackend::AngleD3d11,
                                        GpuBackend::OpenGlHost,
                                        GpuBackend::VirtioGpu,
                                        GpuBackend::Auto,
                                    ] {
                                        ui.selectable_value(&mut inst.gpu, g, g.to_string());
                                    }
                                });
                            ui.end_row();

                            ui.label("AVD / Image Path:");
                            ui.horizontal(|ui| {
                                let mut path_buf =
                                    inst.avd_or_image_path.clone().unwrap_or_default();
                                if ui.text_edit_singleline(&mut path_buf).changed() {
                                    inst.avd_or_image_path = if path_buf.trim().is_empty() {
                                        None
                                    } else {
                                        Some(path_buf)
                                    };
                                }
                                if ui.button("Browse Image...").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter(
                                            "Disk / ISO Images",
                                            &["qcow2", "img", "raw", "iso"],
                                        )
                                        .pick_file()
                                    {
                                        inst.avd_or_image_path = Some(path.display().to_string());
                                    }
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut inst.arm_translation, "ARM Translation");
                        ui.checkbox(&mut inst.root_enabled, "Root / Magisk");
                        ui.checkbox(&mut inst.play_store, "Play Store");
                    });
                });

                // RIGHT COLUMN: Card 2 (Display) + Card 4 (Spoofing & Config Preview)
                let right = &mut cols[1];
                card_frame(&theme, false).show(right, |ui| {
                    section_header(ui, &theme, "DISP", "Display & Frame Pacing");
                    subtle_divider(ui, &theme);

                    ui.label("Quick Resolution Presets:");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (label, w, h, orient) in [
                            ("1080×1920", 1080, 1920, Orientation::Portrait),
                            ("1440×2560", 1440, 2560, Orientation::Portrait),
                            ("1920×1080", 1920, 1080, Orientation::Landscape),
                            ("2560×1440", 2560, 1440, Orientation::Landscape),
                            ("720×1280", 720, 1280, Orientation::Portrait),
                        ] {
                            let active = inst.width == w && inst.height == h;
                            if segmented_pill(ui, &theme, active, label).clicked() {
                                inst.width = w;
                                inst.height = h;
                                inst.orientation = orient;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Width:");
                        ui.add(egui::DragValue::new(&mut inst.width).range(480..=3840));
                        ui.label("Height:");
                        ui.add(egui::DragValue::new(&mut inst.height).range(480..=3840));
                        ui.label("DPI:");
                        ui.add(egui::DragValue::new(&mut inst.dpi).range(120..=640));
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Orientation:");
                        if segmented_pill(
                            ui,
                            &theme,
                            inst.orientation == Orientation::Portrait,
                            "Portrait",
                        )
                        .clicked()
                        {
                            inst.orientation = Orientation::Portrait;
                        }
                        if segmented_pill(
                            ui,
                            &theme,
                            inst.orientation == Orientation::Landscape,
                            "Landscape",
                        )
                        .clicked()
                        {
                            inst.orientation = Orientation::Landscape;
                        }
                    });

                    ui.add_space(8.0);
                    ui.label("FPS Cap:");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (cap, label) in [
                            (FpsCap::Fps30, "30"),
                            (FpsCap::Fps60, "60"),
                            (FpsCap::Fps120, "120"),
                            (FpsCap::Fps165, "165"),
                            (FpsCap::Fps240, "240"),
                            (FpsCap::Unlimited, "∞"),
                        ] {
                            if segmented_pill(ui, &theme, inst.fps_cap == cap, label).clicked() {
                                inst.fps_cap = cap;
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.checkbox(&mut inst.vsync, "VSync");
                });

                right.add_space(10.0);

                // Card 4: Device Spoofing & Config Preview
                card_frame(&theme, false).show(right, |ui| {
                    section_header(ui, &theme, "SPOOF", "Device Spoofing & Config Preview");
                    subtle_divider(ui, &theme);

                    ui.horizontal_wrapped(|ui| {
                        for (preset_name, preset) in DeviceProfile::presets()
                            .into_iter()
                            .filter(|(name, _)| *name != "Custom")
                        {
                            if ui.small_button(preset_name).clicked() {
                                inst.device_profile = preset;
                            }
                        }
                        if ui.small_button("New Android ID").clicked() {
                            inst.device_profile.android_id = DeviceProfile::generate_android_id();
                        }
                    });

                    ui.add_space(8.0);
                    egui::Grid::new("tuning_spoof_grid")
                        .num_columns(2)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Manufacturer:");
                            ui.text_edit_singleline(&mut inst.device_profile.manufacturer);
                            ui.end_row();

                            ui.label("Model:");
                            ui.text_edit_singleline(&mut inst.device_profile.model);
                            ui.end_row();

                            ui.label("Brand:");
                            ui.text_edit_singleline(&mut inst.device_profile.brand);
                            ui.end_row();

                            ui.label("Device:");
                            ui.text_edit_singleline(&mut inst.device_profile.device);
                            ui.end_row();

                            ui.label("GPU Renderer:");
                            ui.text_edit_singleline(&mut inst.device_profile.gpu_renderer);
                            ui.end_row();

                            ui.label("Android ID:");
                            ui.add(
                                egui::TextEdit::singleline(&mut inst.device_profile.android_id)
                                    .font(FontId::new(12.0, FontFamily::Monospace)),
                            );
                            ui.end_row();

                            ui.label("Assigned Google Account:");
                            let selected_acc_label = inst
                                .account_id
                                .and_then(|id| accounts.iter().find(|a| a.id == id))
                                .map(|a| format!("{} ({})", a.label, a.email))
                                .unwrap_or_else(|| "None".to_string());
                            egui::ComboBox::from_id_salt("tuning_assigned_account_combo")
                                .selected_text(selected_acc_label)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut inst.account_id, None, "None");
                                    for acc in accounts {
                                        let label = format!("{} ({})", acc.label, acc.email);
                                        ui.selectable_value(
                                            &mut inst.account_id,
                                            Some(acc.id),
                                            label,
                                        );
                                    }
                                });
                            ui.end_row();
                        });

                    subtle_divider(ui, &theme);

                    let ini = generate_avd_config_ini(inst);
                    ui.horizontal_wrapped(|ui| {
                        let toggle_label = if *show_preview {
                            "Hide config.ini"
                        } else {
                            "Show config.ini"
                        };
                        if ui.button(toggle_label).clicked() {
                            *show_preview = !*show_preview;
                        }
                        if ui.button("Copy config.ini").clicked() {
                            ui.ctx().copy_text(ini.clone());
                            action_notify = Some((
                                StatusLevel::Success,
                                "Copied AVD config.ini to clipboard".to_string(),
                            ));
                        }
                        if ui.button("Export config.ini").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("INI", &["ini"])
                                .set_file_name("config.ini")
                                .save_file()
                            {
                                match std::fs::write(&path, &ini) {
                                    Ok(()) => {
                                        action_notify = Some((
                                            StatusLevel::Success,
                                            format!(
                                                "Exported AVD config.ini to {}",
                                                path.display()
                                            ),
                                        ));
                                    }
                                    Err(err) => {
                                        action_notify = Some((
                                            StatusLevel::Error,
                                            format!("Failed to export config.ini: {err}"),
                                        ));
                                    }
                                }
                            }
                        }
                    });

                    if *show_preview {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(ini)
                                .font(FontId::new(11.0, FontFamily::Monospace)),
                        );
                        if let Ok(plan) = build_launch_plan(inst, &runtimes) {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "CMD: {} {}",
                                    plan.program.display(),
                                    plan.args.join(" ")
                                ))
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .color(rgba_to_color32(theme.accent)),
                            );
                        }
                    }
                });
            });
        });

    if let Some((level, msg)) = action_notify {
        state.notify(level, msg);
    }
}

/// Computes the upper RAM slider bound (in MB) aligned to 512 MB steps from host memory.
pub fn max_tunable_ram_mb(total_ram_mb: u64) -> u32 {
    let aligned = ((total_ram_mb / 512) * 512) as u32;
    aligned.clamp(4096, 65536)
}

/// Parses a hexadecimal CPU affinity mask (with optional `0x` prefix), rejecting `0`.
pub fn parse_affinity_hex(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() {
        return None;
    }
    u64::from_str_radix(hex, 16).ok().filter(|&mask| mask != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_tunable_ram_mb_clamps_and_aligns_to_512_mb() {
        assert_eq!(max_tunable_ram_mb(2048), 4096);
        assert_eq!(max_tunable_ram_mb(16384), 16384);
        assert_eq!(max_tunable_ram_mb(32900), 32768);
        assert_eq!(max_tunable_ram_mb(131_072), 65536);
    }

    #[test]
    fn parse_affinity_hex_handles_prefixes_and_rejects_zero() {
        assert_eq!(parse_affinity_hex("FF"), Some(0xFF));
        assert_eq!(parse_affinity_hex("0x0f0f"), Some(0x0F0F));
        assert_eq!(parse_affinity_hex("0X1A"), Some(0x1A));
        assert_eq!(parse_affinity_hex("0"), None);
        assert_eq!(parse_affinity_hex("0x0"), None);
        assert_eq!(parse_affinity_hex(""), None);
        assert_eq!(parse_affinity_hex("not_hex"), None);
    }
}
