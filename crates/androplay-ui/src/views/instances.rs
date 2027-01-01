//! Instances list, side inspector, and unified per-instance settings view.

use androplay_adb::GfxFrameStats;
use androplay_core::{
    format_last_used, AngleBackend, AstcMode, BackendKind, CpuAffinityMode, DeviceProfile, FpsCap,
    GlEsVersion, GpuBackend, GpuPowerMode, InstanceConfig, NetworkMode, Orientation,
    TextureCompressionMode,
};
use androplay_platform::SnapRegion;
use androplay_platform::{enumerate_tap_adapters, GpuAdapterInfo};
use androplay_vmm::{build_launch_plan, LaunchPlan};
use egui::{
    Align, Color32, FontFamily, FontId, Frame, Layout, Margin, RichText, Rounding, Sense, Stroke,
    Ui, Vec2,
};

use crate::state::{
    apply_new_instance_quality, preset_android_sdk_landscape, preset_android_sdk_portrait,
    preset_bliss_qemu, AppState, InspectorTab, InstanceSettingsTab, NewInstanceKind,
    NewInstanceQuality, StatusLevel,
};
use crate::theme_apply::{palette, semantic, SemanticColors};
use crate::ui_kit::{
    compact_gpu_label, core_affinity_grid, p_core_mask, primary_button, segmented_pill,
    subtle_divider,
};

/// Performance preset options shown at the top of the Performance settings tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerformancePreset {
    /// Balanced cores and memory for general gaming.
    Balanced,
    /// Maximum responsiveness with P-core affinity and high process priority.
    LowLatency,
    /// Compact footprint for running multiple instances side by side.
    ManyInstances,
    /// User-customized CPU/RAM values.
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsAction {
    None,
    PinWindowsGpu,
    ApplyLiveAdb,
    MeasureSmoothness,
    OptimizeAppAot,
    Discard,
    Save,
}

/// Renders either the main Instances master-detail view or the unified Instance Settings view.
pub fn render_instances_view(state: &mut AppState, ui: &mut Ui) {
    clamp_selected_instance(state);

    if state.show_instance_settings {
        render_instance_settings_view(state, ui);
    } else {
        render_main_instances_view(state, ui);
    }
}

fn clamp_selected_instance(state: &mut AppState) {
    if state.config.instances.is_empty() {
        state.selected_instance = 0;
        state.confirm_delete_id = None;
    } else if state.selected_instance >= state.config.instances.len() {
        state.selected_instance = state.config.instances.len() - 1;
        state.confirm_delete_id = None;
    }
}

// ── Main Instances View ───────────────────────────────────────────────────────

fn render_main_instances_view(state: &mut AppState, ui: &mut Ui) {
    render_instances_header(state, ui);
    ui.add_space(8.0);

    if state.recently_deleted.is_some() {
        render_undo_delete_bar(state, ui);
        ui.add_space(8.0);
    }

    if state.config.instances.is_empty() {
        render_empty_instances_state(state, ui);
        return;
    }

    let total_w = ui.available_width();
    let gap = 16.0;
    let inspector_w = 340.0_f32.min((total_w - 280.0 - gap).max(240.0));
    let left_w = (total_w - inspector_w - gap).max(260.0);
    let panel_h = ui.available_height().max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(left_w);
                render_instances_list_pane(state, ui);
            },
        );

        ui.add_space(gap);

        ui.allocate_ui_with_layout(
            Vec2::new(inspector_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(inspector_w);
                ui.set_max_width(inspector_w);
                render_side_inspector(state, ui);
            },
        );
    });
}

fn open_new_instance_modal(state: &mut AppState, kind: NewInstanceKind) {
    state.new_instance_kind = kind;
    state.new_instance_name.clear();
    state.new_instance_quality = NewInstanceQuality::Ultra60;
    state.show_new_instance_modal = true;
}

fn render_instances_header(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Instances")
                .size(20.0)
                .color(pal.text)
                .strong(),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary_button(ui, &state.theme, "+ Add Instance").clicked() {
                open_new_instance_modal(state, NewInstanceKind::BlissOsAuto);
            }

            ui.add_space(8.0);
            if ui
                .button("Import fleet")
                .on_hover_text("Import instances from a fleet.toml manifest")
                .clicked()
            {
                state.import_fleet_file();
            }

            if !state.cached_running.is_empty() {
                ui.add_space(8.0);
                if ui
                    .button("Tile running")
                    .on_hover_text("Arrange running instance windows into a grid")
                    .clicked()
                {
                    state.tile_running_instances();
                }
            }

            if !state.config.instances.is_empty() {
                ui.add_space(8.0);
                if !state.instance_search.is_empty()
                    && ui.small_button("×").on_hover_text("Clear search").clicked()
                {
                    state.instance_search.clear();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut state.instance_search)
                        .hint_text("Search instances...")
                        .desired_width(180.0),
                );
            }
        });
    });
}

fn render_undo_delete_bar(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);
    let Some((orig_idx, deleted_inst)) = state.recently_deleted.clone() else {
        return;
    };

    Frame::none()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.45)))
        .rounding(Rounding::ZERO)
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Deleted '{}'.", deleted_inst.name))
                        .size(13.0)
                        .color(pal.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Dismiss").clicked() {
                        state.recently_deleted = None;
                    }
                    if ui.button("Undo").clicked() {
                        let insert_at = orig_idx.min(state.config.instances.len());
                        let name = deleted_inst.name.clone();
                        state.config.instances.insert(insert_at, deleted_inst);
                        state.selected_instance = insert_at;
                        state.recently_deleted = None;
                        state.save_config();
                        state.notify(StatusLevel::Success, format!("Restored '{name}'."));
                    }
                });
            });
        });
}

fn render_empty_instances_state(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);
    let sem = semantic(&state.theme);
    let provisioning = state.blissos_provision_rx.is_some();

    egui::ScrollArea::vertical()
        .id_salt("empty_instances_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ── Welcome & Host Readiness Strip ────────────────────────────────
            Frame::none()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.45)))
                .rounding(Rounding::ZERO)
                .inner_margin(Margin::same(18.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Welcome to AndroPlay")
                                    .size(18.0)
                                    .color(pal.text)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Pick a 1-click gaming setup below — AndroPlay auto-configures GPU, VSync, and virtual disks for your PC.",
                                )
                                .size(13.0)
                                .color(pal.muted),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("System Doctor").clicked() {
                                state.refresh_doctor();
                            }
                            if state.runtimes.qemu_path.is_none()
                                && state.qemu_install_rx.is_none()
                                && ui.button("Install QEMU").clicked()
                            {
                                state.start_qemu_install();
                            }
                        });
                    });

                    ui.add_space(10.0);
                    subtle_divider(ui, &state.theme);
                    ui.add_space(6.0);

                    let gpu_label = state
                        .host_info
                        .gpu_names
                        .first()
                        .map(|g| compact_gpu_label(g))
                        .unwrap_or_else(|| "Integrated GPU".to_string());
                    let ram_gb = (state.host_info.total_ram_mb / 1024).max(1);
                    let hz = state.host_info.primary_refresh_hz;
                    let whpx_color = if state.host_info.whpx_supported {
                        sem.running
                    } else {
                        sem.danger
                    };

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(if state.host_info.whpx_supported {
                                "WHPX Ready"
                            } else {
                                "WHPX Disabled"
                            })
                            .size(12.0)
                            .color(whpx_color)
                            .strong(),
                        );
                        ui.label(RichText::new("·").color(pal.muted));
                        ui.label(
                            RichText::new(format!(
                                "{gpu_label} · {ram_gb} GB RAM · {hz} Hz display"
                            ))
                            .size(12.0)
                            .color(pal.muted),
                        );
                        ui.label(RichText::new("·").color(pal.muted));
                        let mut runtimes = Vec::new();
                        if state.runtimes.android_emulator_path.is_some() {
                            runtimes.push("Android SDK");
                        }
                        if state.runtimes.qemu_path.is_some() {
                            runtimes.push("QEMU");
                        }
                        if state.runtimes.crosvm_path.is_some() {
                            runtimes.push("crosvm");
                        }
                        let rt_text = if runtimes.is_empty() {
                            "Runtimes: Auto-install ready".to_string()
                        } else {
                            format!("Runtimes: {}", runtimes.join(", "))
                        };
                        ui.label(RichText::new(rt_text).size(12.0).color(pal.muted));
                    });
                });

            ui.add_space(16.0);

            // ── 3 Equal-Width Quick-Start Cards ───────────────────────────────
            let avail_w = ui.available_width();
            let card_h = 220.0;

            let render_card = |ui: &mut Ui,
                               state: &mut AppState,
                               badge: &str,
                               badge_color: Color32,
                               border_color: Color32,
                               border_w: f32,
                               title: &str,
                               desc: &str,
                               specs: &str,
                               btn_label: &str,
                               is_primary: bool,
                               enabled: bool|
             -> bool {
                let mut clicked = false;
                let inner_w = (ui.available_width() - 36.0).max(160.0);
                Frame::none()
                    .fill(pal.surface)
                    .stroke(Stroke::new(border_w, border_color))
                    .rounding(Rounding::ZERO)
                    .inner_margin(Margin::same(18.0))
                    .show(ui, |ui| {
                        ui.set_min_size(Vec2::new(inner_w, card_h - 36.0));
                        ui.set_max_width(inner_w);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.label(
                                RichText::new(badge)
                                    .size(10.5)
                                    .color(badge_color)
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(title)
                                    .size(16.0)
                                    .color(pal.text)
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(RichText::new(desc).size(12.5).color(pal.muted))
                                    .wrap(),
                            );
                            ui.add_space(12.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(specs)
                                        .size(11.5)
                                        .color(pal.muted)
                                        .family(FontFamily::Monospace),
                                )
                                .wrap(),
                            );
                            ui.add_space(16.0);
                            let resp = if is_primary {
                                ui.add_enabled(
                                    enabled,
                                    egui::Button::new(
                                        RichText::new(btn_label)
                                            .size(13.0)
                                            .color(Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(pal.focus)
                                    .min_size(Vec2::new(inner_w, 34.0)),
                                )
                            } else {
                                ui.add_enabled(
                                    enabled,
                                    egui::Button::new(
                                        RichText::new(btn_label).size(13.0).color(pal.text),
                                    )
                                    .min_size(Vec2::new(inner_w, 34.0)),
                                )
                            };
                            if resp.clicked() {
                                clicked = true;
                            }
                        });
                    });
                let _ = state;
                clicked
            };

            let bliss_btn = if provisioning {
                "Provisioning BlissOS..."
            } else {
                "Auto-Setup BlissOS"
            };

            let mut action_bliss = false;
            let mut action_portrait = false;
            let mut action_landscape = false;

            if avail_w >= 820.0 {
                ui.columns(3, |cols| {
                    cols[0].add_space(0.0);
                    if render_card(
                        &mut cols[0],
                        state,
                        "RECOMMENDED · AUTO-DOWNLOAD",
                        pal.focus,
                        pal.focus.gamma_multiply(0.85),
                        1.5,
                        "BlissOS 16 Gaming",
                        "Autonomous 1-click setup: installs QEMU if needed, downloads & verifies official BlissOS 16 (Google Play + x86_64), creates a 64 GB disk, and tunes for smooth 60 FPS.",
                        "QEMU WHPX · 6 cores · 8 GB RAM · 64 GB disk",
                        bliss_btn,
                        true,
                        !provisioning,
                    ) {
                        action_bliss = true;
                    }

                    if render_card(
                        &mut cols[1],
                        state,
                        "INSTANT · PHONE PORTRAIT",
                        sem.running,
                        pal.outline.gamma_multiply(0.45),
                        1.0,
                        "Android 14 Portrait",
                        "Ready-to-boot portrait phone profile tuned for Archero 2 and vertical games with ANGLE D3D11, 4x MSAA, 16x AF, and host-aligned 60 FPS VSync.",
                        "Android SDK · 1080×1920 · 60 FPS · ANGLE D3D11",
                        "Create Portrait Instance",
                        false,
                        true,
                    ) {
                        action_portrait = true;
                    }

                    if render_card(
                        &mut cols[2],
                        state,
                        "INSTANT · WIDESCREEN 16:9",
                        sem.focus,
                        pal.outline.gamma_multiply(0.45),
                        1.0,
                        "Android 14 Landscape",
                        "Widescreen 16:9 gaming tablet profile with ANGLE D3D11, 4x MSAA, and 60 FPS pacing for shooters, MOBAs, and action RPGs.",
                        "Android SDK · 1920×1080 · 60 FPS · ANGLE D3D11",
                        "Create Landscape Instance",
                        false,
                        true,
                    ) {
                        action_landscape = true;
                    }
                });
            } else {
                if render_card(
                    ui,
                    state,
                    "RECOMMENDED · AUTO-DOWNLOAD",
                    pal.focus,
                    pal.focus.gamma_multiply(0.85),
                    1.5,
                    "BlissOS 16 Gaming",
                    "Autonomous 1-click setup: installs QEMU if needed, downloads & verifies official BlissOS 16 (Google Play + x86_64), creates a 64 GB disk, and tunes for smooth 60 FPS.",
                    "QEMU WHPX · 6 cores · 8 GB RAM · 64 GB disk",
                    bliss_btn,
                    true,
                    !provisioning,
                ) {
                    action_bliss = true;
                }
                ui.add_space(12.0);
                if render_card(
                    ui,
                    state,
                    "INSTANT · PHONE PORTRAIT",
                    sem.running,
                    pal.outline.gamma_multiply(0.45),
                    1.0,
                    "Android 14 Portrait",
                    "Ready-to-boot portrait phone profile tuned for Archero 2 and vertical games with ANGLE D3D11, 4x MSAA, 16x AF, and host-aligned 60 FPS VSync.",
                    "Android SDK · 1080×1920 · 60 FPS · ANGLE D3D11",
                    "Create Portrait Instance",
                    false,
                    true,
                ) {
                    action_portrait = true;
                }
                ui.add_space(12.0);
                if render_card(
                    ui,
                    state,
                    "INSTANT · WIDESCREEN 16:9",
                    sem.focus,
                    pal.outline.gamma_multiply(0.45),
                    1.0,
                    "Android 14 Landscape",
                    "Widescreen 16:9 gaming tablet profile with ANGLE D3D11, 4x MSAA, and 60 FPS pacing for shooters, MOBAs, and action RPGs.",
                    "Android SDK · 1920×1080 · 60 FPS · ANGLE D3D11",
                    "Create Landscape Instance",
                    false,
                    true,
                ) {
                    action_landscape = true;
                }
            }

            if action_bliss {
                state.start_blissos_auto_setup();
            } else if action_portrait {
                state.add_instance(preset_android_sdk_portrait(
                    "Gaming Portrait 1",
                    NewInstanceQuality::Ultra60,
                ));
            } else if action_landscape {
                state.add_instance(preset_android_sdk_landscape(
                    "Landscape Gaming 1",
                    NewInstanceQuality::Ultra60,
                ));
            }

            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("More options:").size(12.5).color(pal.muted));
                if ui.button("Custom / Advanced Wizard...").clicked() {
                    open_new_instance_modal(state, NewInstanceKind::CustomVm);
                }
                if ui.button("Import fleet.toml...").clicked() {
                    state.import_fleet_file();
                }
            });
        });
}

/// Renders the guided "Add Instance" modal dialog for effortless instance creation.
pub fn render_new_instance_modal(state: &mut AppState, ctx: &egui::Context) {
    let pal = palette(&state.theme);
    let mut open = state.show_new_instance_modal;
    let provisioning = state.blissos_provision_rx.is_some();

    egui::Window::new("Add Instance")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(540.0, 410.0))
        .show(ctx, |ui| {
            ui.label(
                RichText::new("1. Choose a template")
                    .size(13.0)
                    .color(pal.text)
                    .strong(),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (kind, label) in [
                    (NewInstanceKind::BlissOsAuto, "BlissOS 16 (Auto)"),
                    (NewInstanceKind::AndroidSdkPortrait, "Phone Portrait"),
                    (NewInstanceKind::AndroidSdkLandscape, "Widescreen 16:9"),
                    (NewInstanceKind::CustomVm, "Custom VM"),
                ] {
                    if segmented_pill(ui, &state.theme, state.new_instance_kind == kind, label)
                        .clicked()
                    {
                        state.new_instance_kind = kind;
                    }
                }
            });

            ui.add_space(8.0);
            let desc = match state.new_instance_kind {
                NewInstanceKind::BlissOsAuto => {
                    "Autonomously installs QEMU (if missing), downloads & verifies official BlissOS 16 GApps ISO, creates a sparse QCOW2 disk, and registers a 60 FPS instance."
                }
                NewInstanceKind::AndroidSdkPortrait => {
                    "Creates a ready-to-boot Android 14 portrait phone instance (1080×1920, ANGLE D3D11, host-aligned VSync) ideal for Archero 2 and vertical games."
                }
                NewInstanceKind::AndroidSdkLandscape => {
                    "Creates a ready-to-boot Android 14 widescreen tablet instance (1920×1080, ANGLE D3D11, host-aligned VSync) for shooters, MOBAs, and RPGs."
                }
                NewInstanceKind::CustomVm => {
                    "Creates a custom QEMU WHPX, crosvm, or WSA ADB instance. You can attach your own .qcow2, .iso, or kernel image in Settings -> Device."
                }
            };
            ui.label(RichText::new(desc).size(12.5).color(pal.muted));

            ui.add_space(12.0);
            subtle_divider(ui, &state.theme);
            ui.add_space(8.0);

            ui.label(
                RichText::new("2. Name & tuning")
                    .size(13.0)
                    .color(pal.text)
                    .strong(),
            );
            ui.add_space(6.0);

            let default_name = match state.new_instance_kind {
                NewInstanceKind::BlissOsAuto => {
                    format!("BlissOS 16 ({})", state.config.instances.len() + 1)
                }
                NewInstanceKind::AndroidSdkPortrait => {
                    format!("Gaming Portrait {}", state.config.instances.len() + 1)
                }
                NewInstanceKind::AndroidSdkLandscape => {
                    format!("Landscape Gaming {}", state.config.instances.len() + 1)
                }
                NewInstanceKind::CustomVm => {
                    format!("Custom VM {}", state.config.instances.len() + 1)
                }
            };

            egui::Grid::new("new_instance_modal_grid")
                .num_columns(2)
                .spacing([12.0, 10.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Name").color(pal.muted));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_instance_name)
                            .hint_text(&default_name)
                            .desired_width(320.0),
                    );
                    ui.end_row();

                    if state.new_instance_kind == NewInstanceKind::BlissOsAuto {
                        ui.label(RichText::new("Disk size").color(pal.muted));
                        ui.add(
                            egui::Slider::new(&mut state.new_instance_disk_gb, 16..=256)
                                .suffix(" GB (sparse)"),
                        );
                        ui.end_row();
                    } else {
                        ui.label(RichText::new("Quality").color(pal.muted));
                        ui.horizontal_wrapped(|ui| {
                            for (q, label) in [
                                (NewInstanceQuality::Ultra60, "Ultra 60 FPS"),
                                (NewInstanceQuality::Balanced, "Balanced"),
                                (NewInstanceQuality::Lite, "Lite (Multi)"),
                            ] {
                                if segmented_pill(
                                    ui,
                                    &state.theme,
                                    state.new_instance_quality == q,
                                    label,
                                )
                                .clicked()
                                {
                                    state.new_instance_quality = q;
                                }
                            }
                        });
                        ui.end_row();
                    }

                    if state.new_instance_kind == NewInstanceKind::CustomVm {
                        ui.label(RichText::new("Backend").color(pal.muted));
                        ui.horizontal_wrapped(|ui| {
                            for (b, label) in [
                                (BackendKind::QemuWhpx, "QEMU WHPX"),
                                (BackendKind::CrosvmCustom, "crosvm"),
                                (BackendKind::WsaAdb, "WSA ADB"),
                                (BackendKind::AndroidSdk, "Android SDK"),
                            ] {
                                if segmented_pill(
                                    ui,
                                    &state.theme,
                                    state.new_instance_backend == b,
                                    label,
                                )
                                .clicked()
                                {
                                    state.new_instance_backend = b;
                                }
                            }
                        });
                        ui.end_row();
                    }
                });

            ui.add_space(18.0);
            subtle_divider(ui, &state.theme);
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    state.show_new_instance_modal = false;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let final_name = if state.new_instance_name.trim().is_empty() {
                        default_name.clone()
                    } else {
                        state.new_instance_name.trim().to_string()
                    };

                    if state.new_instance_kind == NewInstanceKind::BlissOsAuto {
                        let cta = if provisioning {
                            "Provisioning..."
                        } else {
                            "Start Auto-Setup"
                        };
                        if ui
                            .add_enabled(
                                !provisioning,
                                egui::Button::new(
                                    RichText::new(cta).color(Color32::WHITE).strong(),
                                )
                                .fill(pal.focus),
                            )
                            .clicked()
                        {
                            let disk_gb = state.new_instance_disk_gb;
                            state.show_new_instance_modal = false;
                            state.start_blissos_auto_setup_with(final_name, disk_gb);
                        }
                    } else if primary_button(ui, &state.theme, "Create Instance").clicked() {
                        let inst = match state.new_instance_kind {
                            NewInstanceKind::AndroidSdkPortrait => {
                                preset_android_sdk_portrait(final_name, state.new_instance_quality)
                            }
                            NewInstanceKind::AndroidSdkLandscape => {
                                preset_android_sdk_landscape(final_name, state.new_instance_quality)
                            }
                            NewInstanceKind::CustomVm => {
                                let mut custom = preset_bliss_qemu(final_name);
                                custom.backend = state.new_instance_backend;
                                apply_new_instance_quality(&mut custom, state.new_instance_quality);
                                custom
                            }
                            NewInstanceKind::BlissOsAuto => unreachable!(),
                        };
                        state.show_new_instance_modal = false;
                        state.add_instance(inst);
                    }
                });
            });
        });

    if !open {
        state.show_new_instance_modal = false;
    }
}

fn render_instances_list_pane(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);
    let active_list = state.cached_running.clone();
    let query = state.instance_search.clone();

    let filtered_indices: Vec<usize> = state
        .config
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| matches_instance_filter(inst, &query))
        .map(|(idx, _)| idx)
        .collect();

    let footer_h = 34.0;
    let list_h = (ui.available_height() - footer_h).max(120.0);

    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), list_h),
        Layout::top_down(Align::Min),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt("instances_main_list_scroll")
                .show(ui, |ui| {
                    if filtered_indices.is_empty() {
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("No instances match '{}'.", query.trim()))
                                    .size(13.0)
                                    .color(pal.muted),
                            );
                            if ui.button("Clear search").clicked() {
                                state.instance_search.clear();
                            }
                        });
                        return;
                    }

                    for idx in filtered_indices {
                        let inst = state.config.instances[idx].clone();
                        state.load_or_refresh_thumbnail(inst.id, ui.ctx());
                        let active_info = active_list.iter().find(|r| r.instance_id == inst.id);
                        let running_pid = active_info.map(|r| r.pid);
                        render_instance_row(state, ui, idx, &inst, running_pid);
                    }
                });
        },
    );

    subtle_divider(ui, &state.theme);
    let admission = state.admission_estimate_for_selected();
    let free_gb = admission.available_ram_mb / 1024;
    ui.label(
        RichText::new(format!(
            "{free_gb} GB RAM free. Room for {} more.",
            admission.estimated_slots
        ))
        .size(12.0)
        .color(pal.muted),
    );
}

fn render_instance_row(
    state: &mut AppState,
    ui: &mut Ui,
    idx: usize,
    inst: &InstanceConfig,
    running_pid: Option<u32>,
) {
    let pal = palette(&state.theme);
    let sem = semantic(&state.theme);
    let selected = state.selected_instance == idx;
    let running = running_pid.is_some();

    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let mut info_click_resp: Option<egui::Response> = None;

    let row_resp = Frame::none()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::ZERO)
        .inner_margin(Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let right_controls_w = 104.0;
                let left_w = (ui.available_width() - right_controls_w).max(100.0);

                let info_inner = ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 44.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_max_width(left_w);
                        render_instance_thumbnail(state, ui, inst);
                        ui.add_space(10.0);

                        let text_w = ui.available_width().max(40.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(text_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&inst.name)
                                        .size(15.0)
                                        .color(pal.text)
                                        .strong(),
                                )
                                .truncate(),
                            );
                            ui.add_space(2.0);
                            if running {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("●").size(11.0).color(sem.running));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "Running · {} cores, {}",
                                                inst.cpu_cores,
                                                format_ram_gb(inst.ram_mb)
                                            ))
                                            .size(12.0)
                                            .color(pal.muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            } else {
                                let orient = match inst.orientation {
                                    Orientation::Portrait => "Portrait",
                                    Orientation::Landscape => "Landscape",
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{orient} · {}",
                                            format_fps_short(inst.fps_cap)
                                        ))
                                        .size(12.0)
                                        .color(pal.muted),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                    },
                );

                let click_resp = ui
                    .interact(
                        info_inner.response.rect,
                        ui.id().with(("instance_row_info", inst.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                info_click_resp = Some(click_resp);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let menu_resp = ui.menu_button("…", |ui| {
                        if ui.button("Clone").clicked() {
                            perform_clone_instance(state, inst);
                            ui.close_menu();
                        }
                        if let Some(pid) = running_pid {
                            let borderless_label = if state.borderless_instances.contains(&inst.id)
                            {
                                "Windowed"
                            } else {
                                "Borderless"
                            };
                            if ui.button(borderless_label).clicked() {
                                state.toggle_instance_borderless(inst.id, pid);
                                ui.close_menu();
                            }

                            let eff_label = if state.efficiency_instances.contains(&inst.id) {
                                "Normal priority"
                            } else {
                                "Efficiency"
                            };
                            if ui.button(eff_label).clicked() {
                                state.toggle_efficiency_mode(inst.id);
                                ui.close_menu();
                            }
                        }
                        if ui.button("Settings").clicked() {
                            open_instance_settings(state, idx, inst);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .button(RichText::new("Delete").color(sem.danger))
                            .clicked()
                        {
                            perform_delete_instance(state, idx, inst);
                            ui.close_menu();
                        }
                    });
                    menu_resp.response.on_hover_text("More actions");

                    ui.add_space(4.0);
                    if running {
                        if ui
                            .button("Stop")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            state.stop_instance(inst.id, &inst.name);
                        }
                    } else if ui
                        .button("Play")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        state.launch_instance_with_bootstrap(inst);
                    }
                });
            });
        });

    let hovered = info_click_resp.as_ref().is_some_and(|r| r.hovered());
    let (fill, border) = instance_row_style(&pal, selected, hovered);
    ui.painter().set(
        bg_idx,
        egui::Shape::Rect(egui::epaint::RectShape::new(
            row_resp.response.rect,
            Rounding::ZERO,
            fill,
            border,
        )),
    );

    if let Some(interact) = info_click_resp {
        if interact.double_clicked() {
            select_instance_by_index(state, idx, inst);
            if !running {
                state.launch_instance_with_bootstrap(inst);
            }
        } else if interact.clicked() {
            select_instance_by_index(state, idx, inst);
        }
    }
}

fn render_instance_thumbnail(state: &AppState, ui: &mut Ui, inst: &InstanceConfig) {
    let pal = palette(&state.theme);
    let size = thumbnail_box_size(inst.width, inst.height, 44.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

    if let Some(tex) = state.thumbnails.get(&inst.id) {
        egui::Image::new((tex.id(), size))
            .rounding(Rounding::ZERO)
            .paint_at(ui, rect);
        ui.painter().rect_stroke(
            rect,
            Rounding::ZERO,
            Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.45)),
        );
    } else {
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::ZERO, pal.surface);
        painter.rect_stroke(
            rect,
            Rounding::ZERO,
            Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.6)),
        );
        let inner = rect.shrink(3.0);
        painter.rect_filled(inner, Rounding::ZERO, pal.bg);
    }
}

fn render_side_inspector(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);

    Frame::none()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.35)))
        .rounding(Rounding::ZERO)
        .inner_margin(Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_min_height(ui.available_height());

            egui::ScrollArea::vertical()
                .id_salt("side_inspector_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let Some(inst) = state.current_instance().cloned() else {
                        ui.label(
                            RichText::new("Select an instance to inspect its details.")
                                .size(13.0)
                                .color(pal.muted),
                        );
                        return;
                    };

                    let running = state.instance_manager.is_running(inst.id);

                    ui.add(
                        egui::Label::new(
                            RichText::new(&inst.name)
                                .size(16.0)
                                .color(pal.text)
                                .strong(),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    let sem = semantic(&state.theme);
                    ui.horizontal(|ui| {
                        if running {
                            ui.label(RichText::new("●").size(11.0).color(sem.running));
                            ui.label(RichText::new("Running").size(12.0).color(sem.running));
                        } else {
                            ui.label(RichText::new("Stopped").size(12.0).color(pal.muted));
                        }
                    });

                    ui.add_space(12.0);
                    let btn_label = if running { "Stop" } else { "Play" };
                    let play_btn = ui
                        .allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), 32.0),
                            Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| primary_button(ui, &state.theme, btn_label),
                        )
                        .inner;
                    if play_btn.clicked() {
                        if running {
                            state.stop_instance(inst.id, &inst.name);
                        } else {
                            state.launch_instance_with_bootstrap(&inst);
                        }
                    }

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!(
                            "{} cores, {}",
                            inst.cpu_cores,
                            format_ram_gb(inst.ram_mb)
                        ))
                        .size(13.0)
                        .color(pal.text),
                    );
                    ui.label(
                        RichText::new(format!("{} × {}", inst.width, inst.height))
                            .size(13.0)
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Last used: {}",
                            format_last_used(inst.last_used_at)
                        ))
                        .size(12.0)
                        .color(pal.muted),
                    );

                    ui.add_space(12.0);
                    ui.horizontal_wrapped(|ui| {
                        if segmented_pill(
                            ui,
                            &state.theme,
                            state.inspector_tab == InspectorTab::AdbBridge,
                            "Overview",
                        )
                        .clicked()
                        {
                            state.inspector_tab = InspectorTab::AdbBridge;
                        }
                        if segmented_pill(
                            ui,
                            &state.theme,
                            state.inspector_tab == InspectorTab::Snapshots,
                            "Snapshots",
                        )
                        .clicked()
                        {
                            state.inspector_tab = InspectorTab::Snapshots;
                        }
                        if segmented_pill(
                            ui,
                            &state.theme,
                            state.inspector_tab == InspectorTab::LaunchPlan,
                            "Launch plan",
                        )
                        .clicked()
                        {
                            state.inspector_tab = InspectorTab::LaunchPlan;
                        }
                    });

                    subtle_divider(ui, &state.theme);

                    match state.inspector_tab {
                        InspectorTab::AdbBridge => {
                            render_inspector_overview(state, ui, &inst, running);
                        }
                        InspectorTab::Snapshots => render_snapshots_tab(state, ui),
                        InspectorTab::LaunchPlan => render_launch_plan_tab(state, ui, &inst),
                    }
                });
        });
}

fn render_inspector_overview(
    state: &mut AppState,
    ui: &mut Ui,
    inst: &InstanceConfig,
    running: bool,
) {
    let pal = palette(&state.theme);
    let adb_online = state.is_adb_online();

    ui.horizontal_wrapped(|ui| {
        if ui.button("Settings").clicked() {
            open_instance_settings(state, state.selected_instance, inst);
        }
        if ui
            .add_enabled(adb_online, egui::Button::new("Install APK..."))
            .on_disabled_hover_text("Start an instance or connect ADB first.")
            .clicked()
        {
            state.install_apk_via_dialog();
        }
        if ui
            .add_enabled(running && adb_online, egui::Button::new("Capture screen"))
            .on_disabled_hover_text("Instance must be running with ADB connected.")
            .clicked()
        {
            state.capture_running_thumbnail(inst.id);
        }
        if ui
            .add_enabled(running && adb_online, egui::Button::new("Paste clipboard"))
            .on_hover_text("Paste Windows clipboard text into the focused field (or press Ctrl+V / Ctrl+Alt+V inside QEMU).")
            .on_disabled_hover_text("Instance must be running with ADB connected.")
            .clicked()
        {
            state.paste_host_clipboard(inst.id);
        }
    });

    ui.add_space(12.0);
    ui.label(
        RichText::new("Open app by package")
            .size(12.0)
            .color(pal.muted),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.package_to_launch)
                .hint_text("com.xq.archeroii")
                .font(FontId::new(12.0, FontFamily::Monospace))
                .desired_width((ui.available_width() - 62.0).max(100.0)),
        );
        if ui
            .add_enabled(adb_online, egui::Button::new("Open"))
            .on_disabled_hover_text("Start an instance or connect ADB first.")
            .clicked()
        {
            state.launch_package_via_adb();
        }
    });

    render_inspector_window_section(state, ui, inst, running, adb_online);

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Live frame pacing")
                .size(12.0)
                .color(pal.muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let sampling = state.gfx_stats_rx.is_some();
            if ui
                .add_enabled(
                    running && adb_online && !sampling,
                    egui::Button::new(if sampling {
                        "Sampling..."
                    } else {
                        "Sample FPS"
                    }),
                )
                .clicked()
            {
                state.gfx_stats_package = state.package_to_launch.trim().to_string();
                state.refresh_gfx_stats();
            }
        });
    });
    if let Some(stats) = &state.gfx_stats {
        ui.add_space(4.0);
        render_gfx_stats_summary(ui, stats, pal.text, pal.muted, semantic(&state.theme));
    }
}

fn render_inspector_window_section(
    state: &mut AppState,
    ui: &mut Ui,
    inst: &InstanceConfig,
    running: bool,
    adb_online: bool,
) {
    let pal = palette(&state.theme);
    let disabled_hint = "Start this instance first to control its window.";
    let running_pid = state
        .cached_running
        .iter()
        .find(|r| r.instance_id == inst.id)
        .map(|r| r.pid);
    let saved_bounds = inst.window_bounds.as_ref();
    let current_scale = saved_bounds.map(|b| b.scale_percent).unwrap_or(100);
    let is_maximized = saved_bounds.is_some_and(|b| b.maximized);
    let monitors: Vec<(usize, String)> = state
        .monitors
        .iter()
        .map(|m| (m.index, m.name.clone()))
        .collect();

    subtle_divider(ui, &state.theme);
    ui.label(RichText::new("Window").size(13.0).color(pal.text).strong());
    ui.add_space(6.0);

    ui.add_enabled_ui(running, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Scale").size(12.0).color(pal.muted));
            for (label, pct) in [("50%", 50u16), ("75%", 75), ("100%", 100)] {
                let active = !is_maximized && current_scale == pct;
                if segmented_pill(ui, &state.theme, active, label).clicked() {
                    state.scale_instance_window(inst.id, pct);
                }
            }
            if segmented_pill(ui, &state.theme, is_maximized, "Fit").clicked() {
                state.snap_instance_window(inst.id, SnapRegion::MaximizeWorkArea, None);
            }
            let is_full_height = inst.window_bounds.as_ref().is_some_and(|b| b.full_height);
            if segmented_pill(ui, &state.theme, is_full_height, "Full Height").clicked() {
                state.fit_instance_full_height(inst.id);
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("W").size(12.0).color(pal.muted));
            ui.add(
                egui::TextEdit::singleline(&mut state.window_resize_w)
                    .desired_width(48.0)
                    .font(FontId::new(12.0, FontFamily::Monospace)),
            );
            ui.label(RichText::new("× H").size(12.0).color(pal.muted));
            ui.add(
                egui::TextEdit::singleline(&mut state.window_resize_h)
                    .desired_width(48.0)
                    .font(FontId::new(12.0, FontFamily::Monospace)),
            );
            if ui.button("Resize").clicked() {
                match (
                    state.window_resize_w.trim().parse::<u32>(),
                    state.window_resize_h.trim().parse::<u32>(),
                ) {
                    (Ok(w), Ok(h)) if w > 0 && h > 0 => {
                        state.resize_instance_window(inst.id, w, h, state.window_aspect_locked);
                    }
                    _ => {
                        state.notify(
                            StatusLevel::Warning,
                            "Enter valid numeric width and height.",
                        );
                    }
                }
            }
            ui.checkbox(&mut state.window_aspect_locked, "Lock aspect");
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let pinned = state.always_on_top_instances.contains(&inst.id);
            if segmented_pill(ui, &state.theme, pinned, "Pin on top").clicked() {
                state.toggle_instance_always_on_top(inst.id);
            }

            let borderless = state.borderless_instances.contains(&inst.id);
            if segmented_pill(ui, &state.theme, borderless, "Borderless").clicked() {
                if let Some(pid) = running_pid {
                    state.toggle_instance_borderless(inst.id, pid);
                }
            }

            let fullscreen = state.fullscreen_instances.contains(&inst.id);
            if segmented_pill(ui, &state.theme, fullscreen, "Fullscreen").clicked() {
                state.toggle_instance_fullscreen(inst.id);
            }

            let rotate_hint = if !running {
                disabled_hint
            } else {
                "Instance must be running with ADB connected."
            };
            if ui
                .add_enabled(running && adb_online, egui::Button::new("Rotate 90°"))
                .on_disabled_hover_text(rotate_hint)
                .clicked()
            {
                state.rotate_instance_live(inst.id);
            }
        });

        ui.add_space(6.0);
        ui.menu_button("Snap window", |ui| {
            for (label, region) in [
                ("Center", SnapRegion::Center),
                ("Left Half", SnapRegion::LeftHalf),
                ("Right Half", SnapRegion::RightHalf),
                ("Top Left", SnapRegion::TopLeft),
                ("Top Right", SnapRegion::TopRight),
                ("Bottom Left", SnapRegion::BottomLeft),
                ("Bottom Right", SnapRegion::BottomRight),
            ] {
                if ui.button(label).clicked() {
                    state.snap_instance_window(inst.id, region, None);
                    ui.close_menu();
                }
            }
            if !monitors.is_empty() {
                ui.separator();
                for (mon_idx, mon_name) in &monitors {
                    if ui.button(format!("Send to {mon_name}")).clicked() {
                        state.snap_instance_window(inst.id, SnapRegion::Center, Some(*mon_idx));
                        ui.close_menu();
                    }
                }
            }
        });
    })
    .response
    .on_disabled_hover_text(disabled_hint);
}

fn render_snapshots_tab(state: &mut AppState, ui: &mut Ui) {
    let pal = palette(&state.theme);
    let adb_online = state.is_adb_online();
    let can_save = !state.new_snapshot_name.trim().is_empty() && adb_online;
    let save_disabled_hint = if !adb_online {
        "Start an instance or connect ADB first."
    } else {
        "Enter a snapshot name first."
    };

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.new_snapshot_name)
                .hint_text("Snapshot name")
                .desired_width((ui.available_width() - 125.0).max(90.0)),
        );
        if ui
            .add_enabled(can_save, egui::Button::new("Save"))
            .on_disabled_hover_text(save_disabled_hint)
            .clicked()
        {
            state.save_snapshot();
        }
        if ui
            .add_enabled(adb_online, egui::Button::new("Refresh"))
            .on_disabled_hover_text("Start an instance or connect ADB first.")
            .clicked()
        {
            state.refresh_snapshots();
        }
    });

    subtle_divider(ui, &state.theme);

    if state.snapshots.is_empty() {
        ui.label(
            RichText::new("No snapshots found. Click Refresh or save a snapshot.")
                .size(12.0)
                .color(pal.muted),
        );
        return;
    }

    let snapshots = state.snapshots.clone();
    let right_btns_w = 104.0;
    for snap in &snapshots {
        ui.horizontal(|ui| {
            let left_w = (ui.available_width() - right_btns_w).max(60.0);
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_max_width(left_w);
                    let name_max_w = if snap.size_or_tag.is_empty() {
                        left_w
                    } else {
                        (left_w * 0.62).max(40.0)
                    };
                    ui.allocate_ui_with_layout(
                        Vec2::new(name_max_w, 22.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_max_width(name_max_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&snap.name)
                                        .size(13.0)
                                        .color(pal.text)
                                        .strong(),
                                )
                                .truncate(),
                            );
                        },
                    );
                    if !snap.size_or_tag.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&snap.size_or_tag)
                                    .font(FontId::new(11.5, FontFamily::Monospace))
                                    .color(pal.muted),
                            )
                            .truncate(),
                        );
                    }
                },
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(adb_online, egui::Button::new("Delete").small())
                    .on_disabled_hover_text("Start an instance or connect ADB first.")
                    .clicked()
                {
                    state.delete_snapshot(&snap.name);
                }
                if ui
                    .add_enabled(adb_online, egui::Button::new("Load").small())
                    .on_disabled_hover_text("Start an instance or connect ADB first.")
                    .clicked()
                {
                    state.load_snapshot(&snap.name);
                }
            });
        });
        ui.add_space(4.0);
    }
}

fn render_launch_plan_tab(state: &mut AppState, ui: &mut Ui, inst: &InstanceConfig) {
    let pal = palette(&state.theme);

    match build_launch_plan(inst, &state.runtimes) {
        Ok(plan) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Command").size(13.0).color(pal.text).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(format_launch_command(&plan));
                        state.notify(StatusLevel::Success, "Copied launch command.");
                    }
                });
            });
            ui.add_space(6.0);

            render_plan_field(
                ui,
                "Program",
                &plan.program.display().to_string(),
                pal.text,
                pal.muted,
            );
            render_plan_field(ui, "Args", &plan.args.join(" "), pal.text, pal.muted);

            let env_text = if plan.env.is_empty() {
                "(none)".to_string()
            } else {
                plan.env
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            render_plan_field(ui, "Environment", &env_text, pal.text, pal.muted);

            if !plan.notes.is_empty() {
                let notes_text = plan
                    .notes
                    .iter()
                    .map(|n| format!("• {n}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                render_plan_field(ui, "Notes", &notes_text, pal.muted, pal.muted);
            }
        }
        Err(err) => {
            let sem = semantic(&state.theme);
            ui.colored_label(sem.warn, err.to_string());
            if state.runtimes.qemu_path.is_none() {
                ui.add_space(8.0);
                let installing = state.qemu_install_rx.is_some();
                let label = if installing {
                    "Installing QEMU..."
                } else {
                    "Install QEMU (winget)"
                };
                if ui
                    .add_enabled(!installing, egui::Button::new(label))
                    .clicked()
                {
                    state.start_qemu_install();
                }
            }
        }
    }
}

fn render_plan_field(
    ui: &mut Ui,
    label: &str,
    value: &str,
    value_color: Color32,
    label_color: Color32,
) {
    ui.label(RichText::new(label).size(12.0).color(label_color));
    ui.add_space(2.0);
    ui.label(
        RichText::new(value)
            .font(FontId::new(11.5, FontFamily::Monospace))
            .color(value_color),
    );
    ui.add_space(8.0);
}

// ── Unified Instance Settings View ────────────────────────────────────────────

fn render_instance_settings_view(state: &mut AppState, ui: &mut Ui) {
    if state.settings_draft.is_none() {
        let Some(current) = state.current_instance().cloned() else {
            state.show_instance_settings = false;
            return;
        };
        if let CpuAffinityMode::CustomMask(mask) = current.cpu_affinity {
            state.custom_affinity_hex = format!("{mask:X}");
        }
        state.settings_draft = Some(current);
    }

    let Some(mut draft) = state.settings_draft.take() else {
        state.show_instance_settings = false;
        return;
    };

    let pal = palette(&state.theme);
    let mut action = SettingsAction::None;
    let custom_mode_id = egui::Id::new(("perf_custom_selected", draft.id));

    egui::TopBottomPanel::top("instance_settings_header_panel")
        .show_separator_line(false)
        .frame(Frame::none().inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("← Back to Instances")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    action = SettingsAction::Discard;
                }
                ui.add_space(8.0);
                let title = if draft.name.trim().is_empty() {
                    "Unnamed instance"
                } else {
                    draft.name.as_str()
                };
                ui.add(
                    egui::Label::new(RichText::new(title).size(20.0).color(pal.text).strong())
                        .truncate(),
                );
            });
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [
                    (InstanceSettingsTab::Performance, "Performance"),
                    (InstanceSettingsTab::Display, "Display"),
                    (InstanceSettingsTab::Graphics, "Graphics"),
                    (InstanceSettingsTab::Device, "Device"),
                ] {
                    if segmented_pill(ui, &state.theme, state.instance_settings_tab == tab, label)
                        .clicked()
                    {
                        state.instance_settings_tab = tab;
                    }
                }
            });

            subtle_divider(ui, &state.theme);
        });

    egui::TopBottomPanel::bottom("instance_settings_footer_panel")
        .show_separator_line(false)
        .frame(Frame::none().inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            subtle_divider(ui, &state.theme);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Applies next launch.")
                        .size(12.0)
                        .color(pal.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_save = !draft.name.trim().is_empty();
                    let save_resp = ui
                        .add_enabled_ui(can_save, |ui| primary_button(ui, &state.theme, "Save"))
                        .inner
                        .on_disabled_hover_text("Instance name cannot be empty.");
                    if save_resp.clicked() {
                        action = combine_settings_action(action, SettingsAction::Save);
                    }
                    ui.add_space(6.0);
                    if ui.button("Discard").clicked() {
                        action = combine_settings_action(action, SettingsAction::Discard);
                    }
                });
            });
            ui.add_space(4.0);
        });

    egui::CentralPanel::default()
        .frame(Frame::none().inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("instance_settings_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match state.instance_settings_tab {
                    InstanceSettingsTab::Performance => {
                        render_settings_performance(state, ui, &mut draft);
                    }
                    InstanceSettingsTab::Display => {
                        render_settings_display(state, ui, &mut draft);
                    }
                    InstanceSettingsTab::Graphics => {
                        let tab_action = render_settings_graphics(state, ui, &mut draft);
                        action = combine_settings_action(action, tab_action);
                    }
                    InstanceSettingsTab::Device => {
                        render_settings_device(state, ui, &mut draft);
                    }
                });
        });

    match action {
        SettingsAction::None => {
            state.settings_draft = Some(draft);
        }
        SettingsAction::Discard => {
            ui.ctx().data_mut(|d| d.remove::<bool>(custom_mode_id));
            state.settings_draft = None;
            state.show_instance_settings = false;
        }
        SettingsAction::Save => {
            ui.ctx().data_mut(|d| d.remove::<bool>(custom_mode_id));
            draft.name = draft.name.trim().to_string();
            let name = draft.name.clone();
            if let Some(slot) = state.config.instances.get_mut(state.selected_instance) {
                *slot = draft;
            }
            state.settings_draft = None;
            state.show_instance_settings = false;
            state.save_config();
            state.notify(
                StatusLevel::Success,
                format!("Saved settings for '{name}'."),
            );
        }
        SettingsAction::PinWindowsGpu => {
            state.settings_draft = Some(draft);
            state.pin_discrete_gpu_in_windows();
        }
        SettingsAction::ApplyLiveAdb => {
            if let Some(slot) = state.config.instances.get_mut(state.selected_instance) {
                *slot = draft.clone();
            }
            state.settings_draft = Some(draft);
            state.apply_graphics_tweaks_to_active_adb();
        }
        SettingsAction::MeasureSmoothness => {
            state.settings_draft = Some(draft);
            state.refresh_gfx_stats();
        }
        SettingsAction::OptimizeAppAot => {
            state.settings_draft = Some(draft);
            state.optimize_package_aot_via_adb();
        }
    }
}

fn render_settings_performance(state: &mut AppState, ui: &mut Ui, draft: &mut InstanceConfig) {
    let pal = palette(&state.theme);
    let logical_cores = state.host_info.logical_cores.max(1);
    let physical_cores = state.host_info.physical_cores;
    let max_cores = (logical_cores as u32).max(1);
    let max_ram_gb = (state.host_info.total_ram_mb / 1024).clamp(4, 64) as u32;
    let custom_mode_id = egui::Id::new(("perf_custom_selected", draft.id));
    let mut custom_selected = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(custom_mode_id))
        .unwrap_or(false);

    ui.label(RichText::new("Preset").size(13.0).color(pal.text).strong());
    ui.add_space(4.0);
    let detected_preset = detect_performance_preset(draft, max_cores, max_ram_gb);
    let active_preset = if custom_selected {
        PerformancePreset::Custom
    } else {
        detected_preset
    };
    ui.horizontal_wrapped(|ui| {
        for (preset, label) in [
            (PerformancePreset::Balanced, "Balanced"),
            (PerformancePreset::LowLatency, "Low latency"),
            (PerformancePreset::ManyInstances, "Many instances"),
            (PerformancePreset::Custom, "Custom"),
        ] {
            if segmented_pill(ui, &state.theme, active_preset == preset, label).clicked() {
                if preset == PerformancePreset::Custom {
                    custom_selected = true;
                    ui.ctx().data_mut(|d| d.insert_temp(custom_mode_id, true));
                    state.notify(
                        StatusLevel::Info,
                        "Custom performance mode active — adjust CPU cores, memory, or Advanced pinning.",
                    );
                } else {
                    custom_selected = false;
                    ui.ctx().data_mut(|d| d.remove::<bool>(custom_mode_id));
                    apply_performance_preset(draft, preset, max_cores, max_ram_gb);
                }
            }
        }
    });
    if active_preset == PerformancePreset::Custom {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Custom mode: tune CPU cores, memory, or Advanced core pinning below.")
                .size(12.0)
                .color(pal.muted),
        );
    }

    ui.add_space(14.0);
    let mut ram_gb = (draft.ram_mb / 1024).clamp(1, max_ram_gb);
    let avail_gb = state.host_info.available_ram_mb / 1024;
    let leaves_gb = avail_gb.saturating_sub(ram_gb as u64);
    egui::Grid::new("perf_resources_grid")
        .num_columns(3)
        .spacing([12.0, 10.0])
        .show(ui, |ui| {
            ui.label(RichText::new("CPU cores").size(13.0).color(pal.text));
            ui.add(egui::Slider::new(&mut draft.cpu_cores, 1..=max_cores).show_value(false));
            ui.label(
                RichText::new(format!("{} of {} threads", draft.cpu_cores, logical_cores))
                    .size(13.0)
                    .color(pal.muted),
            );
            ui.end_row();

            ui.label(RichText::new("Memory").size(13.0).color(pal.text));
            if ui
                .add(egui::Slider::new(&mut ram_gb, 1..=max_ram_gb).show_value(false))
                .changed()
            {
                draft.ram_mb = ram_gb * 1024;
            }
            ui.label(
                RichText::new(format!("{ram_gb} GB · leaves {leaves_gb} GB free"))
                    .size(13.0)
                    .color(pal.muted),
            );
            ui.end_row();

            ui.label(RichText::new("Disk size").size(13.0).color(pal.text));
            ui.add(egui::Slider::new(&mut draft.disk_gb, 16..=256).show_value(false));
            ui.label(
                RichText::new(format!("{} GB", draft.disk_gb))
                    .size(13.0)
                    .color(pal.muted),
            );
            ui.end_row();
        });

    ui.add_space(14.0);
    egui::CollapsingHeader::new("Advanced (Core pinning, Priority, Network & Boot)")
        .id_salt("perf_advanced_header")
        .default_open(true)
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("Core pinning").size(13.0).color(pal.text));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let is_auto = matches!(draft.cpu_affinity, CpuAffinityMode::Auto);
                let is_perf = matches!(draft.cpu_affinity, CpuAffinityMode::PerformanceCoresOnly);
                let is_custom = matches!(draft.cpu_affinity, CpuAffinityMode::CustomMask(_));

                if segmented_pill(ui, &state.theme, is_auto, "Auto").clicked() {
                    draft.cpu_affinity = CpuAffinityMode::Auto;
                }
                if segmented_pill(ui, &state.theme, is_perf, "Performance cores").clicked() {
                    draft.cpu_affinity = CpuAffinityMode::PerformanceCoresOnly;
                }
                if segmented_pill(ui, &state.theme, is_custom, "Custom").clicked() {
                    let parsed = parse_affinity_hex(&state.custom_affinity_hex)
                        .unwrap_or_else(|| p_core_mask(physical_cores, logical_cores));
                    state.custom_affinity_hex = format!("{parsed:X}");
                    draft.cpu_affinity = CpuAffinityMode::CustomMask(parsed);
                }
            });

            if let CpuAffinityMode::CustomMask(ref mut mask) = draft.cpu_affinity {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Hex mask: 0x");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.custom_affinity_hex)
                                .desired_width(110.0)
                                .font(FontId::new(12.0, FontFamily::Monospace)),
                        )
                        .changed()
                    {
                        if let Some(parsed) = parse_affinity_hex(&state.custom_affinity_hex) {
                            *mask = parsed;
                        }
                    }
                });
                ui.add_space(6.0);
                let before = *mask;
                core_affinity_grid(ui, &state.theme, logical_cores, mask);
                if *mask != before {
                    state.custom_affinity_hex = format!("{:X}", *mask);
                }
            }

            ui.add_space(8.0);
            ui.checkbox(&mut draft.high_priority, "High priority (Windows HIGH_PRIORITY_CLASS)");

            ui.add_space(10.0);
            ui.label(
                RichText::new("Network & Boot")
                    .size(13.0)
                    .color(pal.text)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let is_nat = matches!(draft.network_mode, NetworkMode::NatDefault);
                if segmented_pill(ui, &state.theme, is_nat, "NAT (Default)").clicked() {
                    draft.network_mode = NetworkMode::NatDefault;
                }
                if segmented_pill(ui, &state.theme, !is_nat, "Bridged TAP").clicked() {
                    let default_iface = state
                        .tap_adapters
                        .first()
                        .cloned()
                        .unwrap_or_default();
                    draft.network_mode = NetworkMode::BridgedTap {
                        interface_name: default_iface,
                        mac_address: None,
                    };
                }
            });

            if let NetworkMode::BridgedTap {
                ref mut interface_name,
                ref mut mac_address,
            } = draft.network_mode
            {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("TAP / Bridge").size(12.0).color(pal.muted));
                    egui::ComboBox::from_id_salt("tap_iface_combo")
                        .selected_text(if interface_name.is_empty() {
                            "Select adapter..."
                        } else {
                            interface_name.as_str()
                        })
                        .show_ui(ui, |ui| {
                            for adapter in &state.tap_adapters {
                                ui.selectable_value(
                                    interface_name,
                                    adapter.clone(),
                                    adapter.as_str(),
                                );
                            }
                        });
                    if ui.button("Scan").clicked() {
                        state.tap_adapters = enumerate_tap_adapters();
                    }
                    let creating_tap = state.tap_create_rx.is_some();
                    let btn_label = if creating_tap {
                        "Creating..."
                    } else {
                        "Create Bridge Adapter"
                    };
                    if ui
                        .add_enabled(!creating_tap, egui::Button::new(btn_label))
                        .on_hover_text(
                            "Creates an 'AndroPlay-TAP' bridged adapter (installs OpenVPN TAP-Windows via winget if needed).",
                        )
                        .clicked()
                    {
                        let requested = if interface_name.trim().is_empty()
                            || interface_name.trim().contains(' ')
                        {
                            androplay_platform::DEFAULT_TAP_ADAPTER_NAME.to_string()
                        } else {
                            interface_name.trim().to_string()
                        };
                        state.create_tap_bridge_adapter(requested);
                    }
                });
                if draft.backend == BackendKind::AndroidSdk {
                    let sem = crate::theme_apply::semantic(&state.theme);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Note: Android SDK emulator.exe on Windows uses NAT (Bridged TAP is active on QEMU WHPX).",
                            )
                            .size(11.0)
                            .color(sem.warn),
                        )
                        .wrap(),
                    );
                }
                if state.tap_adapters.is_empty() && interface_name.trim().is_empty() {
                    let sem = crate::theme_apply::semantic(&state.theme);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "No TAP/Bridge adapter detected. Click 'Create Bridge Adapter' to set one up automatically, or leave empty for NAT.",
                            )
                            .size(11.0)
                            .color(sem.warn),
                        )
                        .wrap(),
                    );
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Interface").size(12.0).color(pal.muted));
                    ui.text_edit_singleline(interface_name);
                });
                let mut mac_buf = mac_address.clone().unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Wi-Fi MAC").size(12.0).color(pal.muted));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mac_buf)
                                .hint_text("optional e.g. 00:11:22:33:44:55"),
                        )
                        .changed()
                    {
                        let trimmed = mac_buf.trim();
                        *mac_address = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                    }
                });
            }

            ui.add_space(4.0);
            ui.checkbox(
                &mut draft.auto_optimize_network,
                "Auto-optimize guest network (disable cellular/Private DNS)",
            );
            ui.checkbox(&mut draft.cold_boot, "Cold boot (skip snapshot load)");
        });
}

fn render_settings_display(state: &mut AppState, ui: &mut Ui, draft: &mut InstanceConfig) {
    let pal = palette(&state.theme);

    ui.label(
        RichText::new("Resolution presets")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (label, w, h, orient) in [
            ("1080×1920", 1080, 1920, Orientation::Portrait),
            ("1440×2560", 1440, 2560, Orientation::Portrait),
            ("1920×1080", 1920, 1080, Orientation::Landscape),
            ("2560×1440", 2560, 1440, Orientation::Landscape),
            ("720×1280", 720, 1280, Orientation::Portrait),
        ] {
            let active = draft.width == w && draft.height == h;
            if segmented_pill(ui, &state.theme, active, label).clicked() {
                draft.width = w;
                draft.height = h;
                draft.orientation = orient;
            }
        }
    });

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Width");
        ui.add(egui::DragValue::new(&mut draft.width).range(480..=3840));
        ui.add_space(8.0);
        ui.label("Height");
        ui.add(egui::DragValue::new(&mut draft.height).range(480..=3840));
        ui.add_space(8.0);
        ui.label("DPI");
        ui.add(egui::DragValue::new(&mut draft.dpi).range(120..=640));
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Orientation").size(13.0).color(pal.text));
        ui.add_space(8.0);
        if segmented_pill(
            ui,
            &state.theme,
            draft.orientation == Orientation::Portrait,
            "Portrait",
        )
        .clicked()
        {
            draft.orientation = Orientation::Portrait;
        }
        if segmented_pill(
            ui,
            &state.theme,
            draft.orientation == Orientation::Landscape,
            "Landscape",
        )
        .clicked()
        {
            draft.orientation = Orientation::Landscape;
        }
    });

    ui.add_space(12.0);
    ui.label(RichText::new("FPS cap").size(13.0).color(pal.text));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (cap, label) in [
            (FpsCap::Fps30, "30"),
            (FpsCap::Fps60, "60"),
            (FpsCap::Fps120, "120"),
            (FpsCap::Fps165, "165"),
            (FpsCap::Fps240, "240"),
            (FpsCap::Unlimited, "Unlimited"),
        ] {
            if segmented_pill(ui, &state.theme, draft.fps_cap == cap, label).clicked() {
                draft.fps_cap = cap;
            }
        }
        let host_hz = state.host_info.primary_refresh_hz;
        if host_hz > 0
            && ui
                .button(format!("Match host ({host_hz} Hz)"))
                .on_hover_text("Match guest FPS cap and VSync to your monitor refresh rate")
                .clicked()
        {
            draft.fps_cap = match host_hz {
                0..=45 => FpsCap::Fps30,
                46..=90 => FpsCap::Fps60,
                91..=144 => FpsCap::Fps120,
                145..=200 => FpsCap::Fps165,
                _ => FpsCap::Fps240,
            };
            draft.vsync = true;
        }
    });

    let host_hz = state.host_info.primary_refresh_hz;
    if let Some(target_fps) = fps_cap_numeric(draft.fps_cap) {
        if host_hz > 0 && target_fps > host_hz {
            let sem = semantic(&state.theme);
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Your screen is {host_hz} Hz, so {target_fps} FPS won't be visible."
                ))
                .size(12.0)
                .color(sem.warn),
            );
        }
    }

    ui.add_space(12.0);
    ui.label(
        RichText::new("Window presentation")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    let bounds = draft.window_bounds.get_or_insert_with(Default::default);
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut draft.vsync, "VSync");
        ui.checkbox(&mut bounds.aspect_locked, "Lock aspect ratio");
        ui.checkbox(&mut bounds.full_height, "Open with full screen height");
        ui.checkbox(&mut bounds.always_on_top, "Always on top");
        ui.checkbox(&mut bounds.borderless, "Borderless");
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Default window scale")
                .size(12.5)
                .color(pal.muted),
        );
        for pct in [50u16, 75, 100, 125] {
            if segmented_pill(
                ui,
                &state.theme,
                bounds.scale_percent == pct,
                &format!("{pct}%"),
            )
            .clicked()
            {
                bounds.scale_percent = pct;
            }
        }
    });

    ui.add_space(12.0);
    let adb_online = state.is_adb_online();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Live guest display")
                .size(13.0)
                .color(pal.text),
        );
        ui.add_space(8.0);
        if ui
            .add_enabled(adb_online, egui::Button::new("Apply now (wm size / dpi)"))
            .on_disabled_hover_text("Start an instance or connect ADB first.")
            .clicked()
        {
            state.apply_live_display(draft.width, draft.height, draft.dpi);
        }
        if ui
            .add_enabled(adb_online, egui::Button::new("Reset to native"))
            .on_disabled_hover_text("Start an instance or connect ADB first.")
            .clicked()
        {
            state.reset_live_display();
        }
    });
}

fn render_settings_graphics(
    state: &mut AppState,
    ui: &mut Ui,
    draft: &mut InstanceConfig,
) -> SettingsAction {
    let pal = palette(&state.theme);
    let mut action = SettingsAction::None;

    ui.label(
        RichText::new("GPU adapter")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if segmented_pill(
            ui,
            &state.theme,
            draft.graphics.gpu_adapter_index.is_none(),
            "Auto",
        )
        .clicked()
        {
            draft.graphics.gpu_adapter_index = None;
        }
        for adapter in &state.host_info.gpu_adapters {
            let selected = draft.graphics.gpu_adapter_index == Some(adapter.index);
            let label = adapter_button_label(adapter);
            if segmented_pill(ui, &state.theme, selected, &label).clicked() {
                draft.graphics.gpu_adapter_index = Some(adapter.index);
            }
        }
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("GPU backend").size(13.0).color(pal.text));
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("settings_gpu_backend_combo")
            .selected_text(draft.gpu.to_string())
            .show_ui(ui, |ui| {
                for b in [
                    GpuBackend::VulkanHost,
                    GpuBackend::AngleD3d11,
                    GpuBackend::OpenGlHost,
                    GpuBackend::VirtioGpu,
                    GpuBackend::Auto,
                ] {
                    ui.selectable_value(&mut draft.gpu, b, b.to_string());
                }
            });
    });

    ui.add_space(12.0);
    ui.label(
        RichText::new("Windows GPU power mode")
            .size(13.0)
            .color(pal.text),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for mode in [
            GpuPowerMode::HighPerformance,
            GpuPowerMode::Balanced,
            GpuPowerMode::PowerSaver,
        ] {
            if segmented_pill(
                ui,
                &state.theme,
                draft.graphics.gpu_power_mode == mode,
                &mode.to_string(),
            )
            .clicked()
            {
                draft.graphics.gpu_power_mode = mode;
            }
        }
    });

    let preferred_gpu = state
        .host_info
        .gpu_adapters
        .iter()
        .find(|a| !a.is_software && a.dedicated_vram_mb > 0)
        .map(|a| compact_gpu_label(&a.name))
        .unwrap_or_else(|| "discrete GPU".to_string());
    ui.add_space(8.0);
    if ui
        .button(format!("Always use the {preferred_gpu}"))
        .clicked()
    {
        action = SettingsAction::PinWindowsGpu;
    }

    ui.add_space(16.0);
    egui::CollapsingHeader::new("Advanced")
        .id_salt("gfx_advanced_header")
        .show(ui, |ui| {
            egui::Grid::new("gfx_advanced_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("ANGLE");
                    egui::ComboBox::from_id_salt("settings_angle_combo")
                        .selected_text(draft.graphics.angle_backend.to_string())
                        .show_ui(ui, |ui| {
                            for a in [
                                AngleBackend::Auto,
                                AngleBackend::D3d11,
                                AngleBackend::D3d9,
                                AngleBackend::Vulkan,
                                AngleBackend::SwiftShader,
                            ] {
                                ui.selectable_value(
                                    &mut draft.graphics.angle_backend,
                                    a,
                                    a.to_string(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("OpenGL ES");
                    egui::ComboBox::from_id_salt("settings_gles_combo")
                        .selected_text(draft.graphics.gl_es_version.to_string())
                        .show_ui(ui, |ui| {
                            for v in [
                                GlEsVersion::Auto,
                                GlEsVersion::Es30,
                                GlEsVersion::Es31,
                                GlEsVersion::Es32,
                            ] {
                                ui.selectable_value(
                                    &mut draft.graphics.gl_es_version,
                                    v,
                                    v.to_string(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("ASTC");
                    egui::ComboBox::from_id_salt("settings_astc_combo")
                        .selected_text(draft.graphics.astc_decoding.to_string())
                        .show_ui(ui, |ui| {
                            for m in [AstcMode::GpuHardware, AstcMode::Cpu, AstcMode::Off] {
                                ui.selectable_value(
                                    &mut draft.graphics.astc_decoding,
                                    m,
                                    m.to_string(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("Texture compression");
                    egui::ComboBox::from_id_salt("settings_tex_combo")
                        .selected_text(draft.graphics.texture_compression.to_string())
                        .show_ui(ui, |ui| {
                            for t in [
                                TextureCompressionMode::Auto,
                                TextureCompressionMode::Astc,
                                TextureCompressionMode::Bptc,
                                TextureCompressionMode::Etc2,
                            ] {
                                ui.selectable_value(
                                    &mut draft.graphics.texture_compression,
                                    t,
                                    t.to_string(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("Render scale");
                    ui.add(
                        egui::Slider::new(&mut draft.graphics.render_scale, 0.50..=2.00)
                            .step_by(0.05)
                            .suffix("x"),
                    );
                    ui.end_row();

                    ui.label("MSAA");
                    ui.horizontal_wrapped(|ui| {
                        for (samples, label) in [(0_u8, "Off"), (2, "2x"), (4, "4x"), (8, "8x")] {
                            if segmented_pill(
                                ui,
                                &state.theme,
                                draft.graphics.msaa_samples == samples,
                                label,
                            )
                            .clicked()
                            {
                                draft.graphics.msaa_samples = samples;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("Anisotropic filtering");
                    ui.horizontal_wrapped(|ui| {
                        for level in [1_u8, 2, 4, 8, 16] {
                            let label = format!("{level}x");
                            if segmented_pill(
                                ui,
                                &state.theme,
                                draft.graphics.anisotropic_filtering == level,
                                &label,
                            )
                            .clicked()
                            {
                                draft.graphics.anisotropic_filtering = level;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("GPU cache MB");
                    ui.add(
                        egui::Slider::new(&mut draft.graphics.gpu_cache_size_mb, 64..=2048)
                            .suffix(" MB"),
                    );
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut draft.graphics.shader_cache, "Shader cache");
                ui.checkbox(
                    &mut draft.graphics.low_latency_present,
                    "Low-latency present",
                );
                ui.checkbox(&mut draft.graphics.hw_video_decode, "HW video decode");
            });

            subtle_divider(ui, &state.theme);
            ui.horizontal_wrapped(|ui| {
                let applying = state.gfx_tweaks_rx.is_some();
                if ui
                    .add_enabled(
                        !applying,
                        egui::Button::new(if applying { "Applying..." } else { "Apply now" }),
                    )
                    .clicked()
                {
                    action = SettingsAction::ApplyLiveAdb;
                }

                ui.add(
                    egui::TextEdit::singleline(&mut state.gfx_stats_package)
                        .hint_text("com.xq.archeroii")
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .desired_width(170.0),
                );
                let sampling = state.gfx_stats_rx.is_some();
                if ui
                    .add_enabled(
                        !sampling,
                        egui::Button::new(if sampling {
                            "Measuring..."
                        } else {
                            "Measure smoothness"
                        }),
                    )
                    .clicked()
                {
                    action = SettingsAction::MeasureSmoothness;
                }
                let adb_busy = state.async_adb_rx.is_some();
                if ui
                    .add_enabled(!adb_busy, egui::Button::new("Optimize game (AOT)"))
                    .on_hover_text(
                        "Runs ART speed-profile compilation on the package above to cut in-game JIT stutter.",
                    )
                    .clicked()
                {
                    action = SettingsAction::OptimizeAppAot;
                }
            });

            if let Some(stats) = &state.gfx_stats {
                ui.add_space(6.0);
                render_gfx_stats_summary(ui, stats, pal.text, pal.muted, semantic(&state.theme));
            }
        });

    action
}

fn render_settings_device(state: &AppState, ui: &mut Ui, draft: &mut InstanceConfig) {
    let pal = palette(&state.theme);

    ui.label(
        RichText::new("Instance")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    egui::Grid::new("settings_instance_identity_grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Instance name").color(pal.muted));
            ui.add(
                egui::TextEdit::singleline(&mut draft.name)
                    .hint_text("My Android Instance")
                    .desired_width(240.0),
            );
            ui.end_row();

            ui.label(RichText::new("Backend").color(pal.muted));
            ui.horizontal_wrapped(|ui| {
                for (kind, label) in [
                    (BackendKind::AndroidSdk, "Android SDK"),
                    (BackendKind::QemuWhpx, "QEMU WHPX"),
                    (BackendKind::WsaAdb, "WSA ADB"),
                    (BackendKind::CrosvmCustom, "crosvm"),
                ] {
                    if segmented_pill(ui, &state.theme, draft.backend == kind, label).clicked() {
                        draft.backend = kind;
                    }
                }
            });
            ui.end_row();

            ui.label(RichText::new("AVD / Image path").color(pal.muted));
            ui.horizontal(|ui| {
                let mut path_buf = draft.avd_or_image_path.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut path_buf)
                            .hint_text("AVD name or path to .qcow2 / .img / .iso")
                            .desired_width(240.0),
                    )
                    .changed()
                {
                    draft.avd_or_image_path = if path_buf.trim().is_empty() {
                        None
                    } else {
                        Some(path_buf)
                    };
                }
                if ui.button("Browse...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Disk / ISO Images", &["qcow2", "img", "raw", "iso"])
                        .pick_file()
                    {
                        draft.avd_or_image_path = Some(path.display().to_string());
                    }
                }
            });
            ui.end_row();

            if matches!(
                draft.backend,
                BackendKind::CrosvmCustom | BackendKind::QemuWhpx
            ) {
                ui.label(RichText::new("Kernel path").color(pal.muted));
                ui.horizontal(|ui| {
                    let mut k_buf = draft.kernel_path.clone().unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut k_buf)
                                .hint_text("Optional bzImage / kernel-ranchu")
                                .desired_width(240.0),
                        )
                        .changed()
                    {
                        draft.kernel_path = if k_buf.trim().is_empty() {
                            None
                        } else {
                            Some(k_buf)
                        };
                    }
                    if ui.button("Browse...").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            draft.kernel_path = Some(path.display().to_string());
                        }
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Initrd / Ramdisk").color(pal.muted));
                ui.horizontal(|ui| {
                    let mut i_buf = draft.initrd_path.clone().unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut i_buf)
                                .hint_text("Optional initrd.img / ramdisk.img")
                                .desired_width(240.0),
                        )
                        .changed()
                    {
                        draft.initrd_path = if i_buf.trim().is_empty() {
                            None
                        } else {
                            Some(i_buf)
                        };
                    }
                    if ui.button("Browse...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Initrd / Ramdisk", &["img", "gz", "lz4"])
                            .pick_file()
                        {
                            draft.initrd_path = Some(path.display().to_string());
                        }
                    }
                });
                ui.end_row();
            }

            if draft.backend == BackendKind::QemuWhpx {
                ui.label(RichText::new("Boot ISO (BlissOS)").color(pal.muted));
                ui.horizontal(|ui| {
                    let mut iso_buf = draft.boot_iso_path.clone().unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut iso_buf)
                                .hint_text("Optional Android-x86 / BlissOS .iso")
                                .desired_width(240.0),
                        )
                        .changed()
                    {
                        draft.boot_iso_path = if iso_buf.trim().is_empty() {
                            None
                        } else {
                            Some(iso_buf)
                        };
                    }
                    if ui.button("Browse...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("ISO Images", &["iso"])
                            .pick_file()
                        {
                            draft.boot_iso_path = Some(path.display().to_string());
                        }
                    }
                    if draft.boot_iso_path.is_some()
                        && ui
                            .button("Eject ISO")
                            .on_hover_text("Detach installer ISO so QEMU boots from the installed QCOW2 disk")
                            .clicked()
                    {
                        draft.boot_iso_path = None;
                    }
                });
                ui.end_row();
            }
        });

    if draft.backend == BackendKind::QemuWhpx {
        let resolved_path = draft
            .avd_or_image_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("android.qcow2");
        if !std::path::Path::new(resolved_path).exists() {
            let sem = semantic(&state.theme);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Disk image '{resolved_path}' not found on disk — browse or enter a valid path."
                ))
                .size(12.0)
                .color(sem.warn),
            );
        }
    }

    ui.add_space(12.0);
    ui.label(
        RichText::new("Test profile")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (preset_name, preset) in DeviceProfile::presets() {
            let active = draft.device_profile.model == preset.model
                && draft.device_profile.manufacturer == preset.manufacturer;
            if segmented_pill(ui, &state.theme, active, preset_name).clicked() {
                draft.device_profile = preset;
                apply_device_screen_defaults(draft, preset_name);
            }
        }
    });

    ui.add_space(12.0);
    egui::Grid::new("settings_device_grid")
        .num_columns(2)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Screen size").color(pal.muted));
            ui.label(RichText::new(format!("{} × {}", draft.width, draft.height)).color(pal.text));
            ui.end_row();

            ui.label(RichText::new("DPI").color(pal.muted));
            ui.label(RichText::new(format!("{} DPI", draft.dpi)).color(pal.text));
            ui.end_row();

            ui.label(RichText::new("Profile").color(pal.muted));
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    draft.device_profile.manufacturer, draft.device_profile.model
                ))
                .color(pal.text),
            );
            ui.end_row();

            ui.label(RichText::new("Locale").color(pal.muted));
            ui.label(RichText::new("en-US (system default)").color(pal.text));
            ui.end_row();
        });

    ui.add_space(12.0);
    ui.label(
        RichText::new("System features")
            .size(13.0)
            .color(pal.text)
            .strong(),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut draft.arm_translation, "ARM translation (libhoudini)");
        ui.checkbox(&mut draft.play_store, "Google Play Store");
        ui.checkbox(&mut draft.root_enabled, "Root access");
    });

    ui.add_space(12.0);
    ui.label(RichText::new("Notes").size(13.0).color(pal.text).strong());
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::multiline(&mut draft.notes)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text("Optional notes for this instance..."),
    );
}

fn render_gfx_stats_summary(
    ui: &mut Ui,
    stats: &GfxFrameStats,
    text_color: Color32,
    muted_color: Color32,
    sem: SemanticColors,
) {
    let jank_col = if stats.janky_percent > 5.0 {
        sem.warn
    } else {
        sem.running
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "{}/{} janky ({:.1}%)",
                stats.janky_frames, stats.total_frames, stats.janky_percent
            ))
            .size(12.0)
            .color(jank_col),
        );
        ui.label(
            RichText::new(format!(
                "P50 {:.1} ms · P95 {:.1} ms · P99 {:.1} ms",
                stats.p50_ms, stats.p95_ms, stats.p99_ms
            ))
            .size(12.0)
            .color(text_color),
        );
        ui.label(
            RichText::new("(ADB dumpsys gfxinfo)")
                .size(11.5)
                .color(muted_color),
        );
    });
}

// ── Actions & Pure Helpers ────────────────────────────────────────────────────

fn open_instance_settings(state: &mut AppState, idx: usize, inst: &InstanceConfig) {
    select_instance_by_index(state, idx, inst);
    state.settings_draft = Some(inst.clone());
    state.show_instance_settings = true;
}

fn select_instance_by_index(state: &mut AppState, idx: usize, inst: &InstanceConfig) {
    state.selected_instance = idx;
    state.confirm_delete_id = None;
    if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
        state.custom_affinity_hex = format!("{mask:X}");
    }
}

fn perform_delete_instance(state: &mut AppState, idx: usize, inst: &InstanceConfig) {
    if state.instance_manager.is_running(inst.id) {
        let _ = state.instance_manager.stop_instance(inst.id);
    }
    if let Some(pos) = state.config.instances.iter().position(|i| i.id == inst.id) {
        let removed = state.config.instances.remove(pos);
        state.recently_deleted = Some((idx, removed));
        if state.selected_instance >= state.config.instances.len()
            && !state.config.instances.is_empty()
        {
            state.selected_instance = state.config.instances.len() - 1;
        }
    }
    state.confirm_delete_id = None;
    state.save_config();
}

fn perform_clone_instance(state: &mut AppState, inst: &InstanceConfig) {
    state.clone_instance_async(inst);
    state.confirm_delete_id = None;
}

fn combine_settings_action(current: SettingsAction, next: SettingsAction) -> SettingsAction {
    if matches!(current, SettingsAction::None) {
        next
    } else {
        current
    }
}

fn instance_row_style(
    pal: &crate::theme_apply::Palette,
    selected: bool,
    hovered: bool,
) -> (Color32, Stroke) {
    if selected {
        (
            pal.raised,
            Stroke::new(1.0_f32, pal.focus.gamma_multiply(0.6)),
        )
    } else if hovered {
        (pal.raised.gamma_multiply(0.65), Stroke::NONE)
    } else {
        (Color32::TRANSPARENT, Stroke::NONE)
    }
}

fn adapter_button_label(adapter: &GpuAdapterInfo) -> String {
    if !adapter.is_software && adapter.dedicated_vram_mb > 0 {
        format!("Adapter: {}", adapter.name)
    } else {
        adapter.name.clone()
    }
}

fn apply_device_screen_defaults(draft: &mut InstanceConfig, preset_name: &str) {
    match preset_name {
        "Pixel 8 Pro" => {
            draft.width = 1344;
            draft.height = 2992;
            draft.dpi = 480;
            draft.orientation = Orientation::Portrait;
        }
        "ROG Phone 8" => {
            draft.width = 1080;
            draft.height = 2400;
            draft.dpi = 420;
            draft.orientation = Orientation::Portrait;
        }
        "Galaxy S24 Ultra" => {
            draft.width = 1440;
            draft.height = 3120;
            draft.dpi = 560;
            draft.orientation = Orientation::Portrait;
        }
        _ => {}
    }
}

/// Applies a [`PerformancePreset`] to `draft` bounded by host `max_cores` and `max_ram_gb`.
pub fn apply_performance_preset(
    draft: &mut InstanceConfig,
    preset: PerformancePreset,
    max_cores: u32,
    max_ram_gb: u32,
) {
    match preset {
        PerformancePreset::Balanced => {
            draft.cpu_cores = 6.clamp(1, max_cores);
            draft.ram_mb = 8.clamp(1, max_ram_gb) * 1024;
            draft.high_priority = false;
            draft.cpu_affinity = CpuAffinityMode::Auto;
        }
        PerformancePreset::LowLatency => {
            draft.cpu_cores = 8.clamp(1, max_cores);
            draft.ram_mb = 8.clamp(1, max_ram_gb) * 1024;
            draft.high_priority = true;
            draft.cpu_affinity = CpuAffinityMode::PerformanceCoresOnly;
        }
        PerformancePreset::ManyInstances => {
            draft.cpu_cores = 2.clamp(1, max_cores);
            draft.ram_mb = 4.clamp(1, max_ram_gb) * 1024;
            draft.high_priority = false;
            draft.cpu_affinity = CpuAffinityMode::Auto;
        }
        PerformancePreset::Custom => {}
    }
}

/// Detects which [`PerformancePreset`] matches `draft`, returning `Custom` otherwise.
pub fn detect_performance_preset(
    draft: &InstanceConfig,
    max_cores: u32,
    max_ram_gb: u32,
) -> PerformancePreset {
    let ram_gb = draft.ram_mb / 1024;
    if draft.cpu_cores == 6.clamp(1, max_cores)
        && ram_gb == 8.clamp(1, max_ram_gb)
        && !draft.high_priority
        && matches!(draft.cpu_affinity, CpuAffinityMode::Auto)
    {
        PerformancePreset::Balanced
    } else if draft.cpu_cores == 8.clamp(1, max_cores)
        && ram_gb == 8.clamp(1, max_ram_gb)
        && draft.high_priority
        && matches!(draft.cpu_affinity, CpuAffinityMode::PerformanceCoresOnly)
    {
        PerformancePreset::LowLatency
    } else if draft.cpu_cores == 2.clamp(1, max_cores)
        && ram_gb == 4.clamp(1, max_ram_gb)
        && !draft.high_priority
        && matches!(draft.cpu_affinity, CpuAffinityMode::Auto)
    {
        PerformancePreset::ManyInstances
    } else {
        PerformancePreset::Custom
    }
}

/// Computes a proportional thumbnail size fitting within `max_dim` while preserving aspect ratio.
pub fn thumbnail_box_size(width: u32, height: u32, max_dim: f32) -> Vec2 {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let scale = (max_dim / w.max(h)).min(max_dim / h.max(1.0));
    Vec2::new((w * scale).max(16.0), (h * scale).max(16.0))
}

/// Formats megabytes as whole gigabytes (e.g., `"8 GB"`).
pub fn format_ram_gb(ram_mb: u32) -> String {
    let gb = (ram_mb / 1024).max(1);
    format!("{gb} GB")
}

fn fps_cap_numeric(cap: FpsCap) -> Option<u32> {
    match cap {
        FpsCap::Fps30 => Some(30),
        FpsCap::Fps60 => Some(60),
        FpsCap::Fps120 => Some(120),
        FpsCap::Fps165 => Some(165),
        FpsCap::Fps240 => Some(240),
        FpsCap::Unlimited => None,
    }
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

/// Returns a concise backend label suitable for launch plan and inspector display.
pub fn backend_badge_label(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::AndroidSdk => "Android SDK",
        BackendKind::QemuWhpx => "QEMU (WHPX)",
        BackendKind::WsaAdb => "WSA (ADB)",
        BackendKind::CrosvmCustom => "crosvm",
    }
}

/// Formats an [`FpsCap`] into a compact label (e.g., `"165 FPS"` or `"∞ FPS"`).
pub fn format_fps_short(cap: FpsCap) -> &'static str {
    match cap {
        FpsCap::Fps30 => "30 FPS",
        FpsCap::Fps60 => "60 FPS",
        FpsCap::Fps120 => "120 FPS",
        FpsCap::Fps165 => "165 FPS",
        FpsCap::Fps240 => "240 FPS",
        FpsCap::Unlimited => "∞ FPS",
    }
}

/// Returns `true` if `inst` matches the case-insensitive search `query`.
pub fn matches_instance_filter(inst: &InstanceConfig, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }

    let haystack = format!(
        "{} {} {} {} {} {}x{}",
        inst.name,
        backend_badge_label(inst.backend),
        inst.backend,
        inst.device_profile.manufacturer,
        inst.device_profile.model,
        inst.width,
        inst.height
    )
    .to_ascii_lowercase();

    haystack.contains(&needle)
}

/// Formats a [`LaunchPlan`] as a single copyable shell command line.
pub fn format_launch_command(plan: &LaunchPlan) -> String {
    let mut parts = Vec::with_capacity(plan.args.len() + 1);
    let prog = plan.program.display().to_string();
    if prog.contains(' ') {
        parts.push(format!("\"{prog}\""));
    } else {
        parts.push(prog);
    }
    for arg in &plan.args {
        if arg.contains(' ') {
            parts.push(format!("\"{arg}\""));
        } else {
            parts.push(arg.clone());
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn matches_instance_filter_checks_name_backend_and_resolution() {
        let inst = InstanceConfig::create_preset_gaming_portrait("Archero Main");
        assert!(matches_instance_filter(&inst, ""));
        assert!(matches_instance_filter(&inst, "archero"));
        assert!(matches_instance_filter(&inst, "QEMU"));
        assert!(matches_instance_filter(&inst, "1080x1920"));
        assert!(matches_instance_filter(&inst, "asus"));
        assert!(!matches_instance_filter(&inst, "pixel"));
    }

    #[test]
    fn format_launch_command_quotes_paths_with_spaces() {
        let plan = LaunchPlan {
            program: PathBuf::from(r"C:\Program Files\qemu\qemu-system-x86_64.exe"),
            args: vec!["-accel".to_string(), "whpx".to_string()],
            env: Vec::new(),
            working_dir: None,
            notes: Vec::new(),
        };
        assert_eq!(
            format_launch_command(&plan),
            r#""C:\Program Files\qemu\qemu-system-x86_64.exe" -accel whpx"#
        );
    }

    #[test]
    fn backend_badge_label_returns_expected_names() {
        assert_eq!(backend_badge_label(BackendKind::AndroidSdk), "Android SDK");
        assert_eq!(backend_badge_label(BackendKind::QemuWhpx), "QEMU (WHPX)");
        assert_eq!(backend_badge_label(BackendKind::WsaAdb), "WSA (ADB)");
        assert_eq!(backend_badge_label(BackendKind::CrosvmCustom), "crosvm");
    }

    #[test]
    fn performance_preset_round_trips_and_falls_back_to_custom() {
        let mut inst = InstanceConfig::create_preset_gaming_portrait("Test");
        apply_performance_preset(&mut inst, PerformancePreset::Balanced, 20, 32);
        assert_eq!(
            detect_performance_preset(&inst, 20, 32),
            PerformancePreset::Balanced
        );

        apply_performance_preset(&mut inst, PerformancePreset::LowLatency, 20, 32);
        assert_eq!(
            detect_performance_preset(&inst, 20, 32),
            PerformancePreset::LowLatency
        );

        apply_performance_preset(&mut inst, PerformancePreset::ManyInstances, 20, 32);
        assert_eq!(
            detect_performance_preset(&inst, 20, 32),
            PerformancePreset::ManyInstances
        );

        inst.cpu_cores = 5;
        assert_eq!(
            detect_performance_preset(&inst, 20, 32),
            PerformancePreset::Custom
        );
    }

    #[test]
    fn thumbnail_box_size_preserves_aspect_ratio() {
        let portrait = thumbnail_box_size(1080, 1920, 44.0);
        assert!(portrait.y > portrait.x);
        assert!((portrait.y - 44.0).abs() < 0.01);

        let landscape = thumbnail_box_size(1920, 1080, 44.0);
        assert!(landscape.x > landscape.y);
        assert!((landscape.x - 44.0).abs() < 0.01);
    }

    #[test]
    fn parse_affinity_hex_handles_prefixes_and_rejects_zero() {
        assert_eq!(parse_affinity_hex("FF"), Some(0xFF));
        assert_eq!(parse_affinity_hex("0x0f0f"), Some(0x0F0F));
        assert_eq!(parse_affinity_hex("0"), None);
        assert_eq!(parse_affinity_hex(""), None);
    }

    #[test]
    fn combine_settings_action_preserves_back_discard_over_tab_actions() {
        assert_eq!(
            combine_settings_action(SettingsAction::Discard, SettingsAction::None),
            SettingsAction::Discard
        );
        assert_eq!(
            combine_settings_action(SettingsAction::Discard, SettingsAction::PinWindowsGpu),
            SettingsAction::Discard
        );
        assert_eq!(
            combine_settings_action(SettingsAction::None, SettingsAction::ApplyLiveAdb),
            SettingsAction::ApplyLiveAdb
        );
    }

    #[test]
    fn adapter_button_label_uses_adapter_prefix_for_discrete_gpus() {
        let discrete = GpuAdapterInfo {
            index: 0,
            name: "NVIDIA GeForce RTX 4070".to_string(),
            vendor_id: 0x10DE,
            dedicated_vram_mb: 12288,
            shared_system_memory_mb: 16384,
            is_software: false,
            is_discrete: true,
        };
        assert_eq!(
            adapter_button_label(&discrete),
            "Adapter: NVIDIA GeForce RTX 4070"
        );

        let software = GpuAdapterInfo {
            index: 1,
            name: "Microsoft Basic Render Driver".to_string(),
            vendor_id: 0x1414,
            dedicated_vram_mb: 0,
            shared_system_memory_mb: 16384,
            is_software: true,
            is_discrete: false,
        };
        assert_eq!(
            adapter_button_label(&software),
            "Microsoft Basic Render Driver"
        );
    }

    #[test]
    fn instance_row_style_applies_hover_and_selection_fills() {
        let pal = palette(&androplay_core::ThemeConfig::default());
        let (idle_fill, idle_stroke) = instance_row_style(&pal, false, false);
        assert_eq!(idle_fill, Color32::TRANSPARENT);
        assert_eq!(idle_stroke, Stroke::NONE);

        let (hover_fill, hover_stroke) = instance_row_style(&pal, false, true);
        assert_eq!(hover_fill, pal.raised.gamma_multiply(0.65));
        assert_eq!(hover_stroke, Stroke::NONE);

        let (sel_fill, sel_stroke) = instance_row_style(&pal, true, false);
        assert_eq!(sel_fill, pal.raised);
        assert_ne!(sel_stroke, Stroke::NONE);
    }
}
