//! Instances master-detail view, quick-deploy blueprints, and ADB/LaunchPlan inspector drawer.

use androplay_core::{
    format_duration_hms, format_last_used, BackendKind, CpuAffinityMode, FpsCap, InstanceConfig,
    Orientation,
};
use androplay_vmm::{build_launch_plan, clone_avd_data, sanitize_avd_name, LaunchPlan};
use egui::{
    Align, Color32, FontFamily, FontId, Frame, Layout, Margin, RichText, Rounding, Sense, Stroke,
    Ui, Vec2,
};
use uuid::Uuid;

use crate::state::{
    preset_bliss_qemu, preset_landscape_16_9, preset_wsa_bridge, AppState, InspectorTab, NavTab,
    StatusLevel, AMBER, GREEN, RED,
};
use crate::theme_apply::{contrasting_text, rgba_to_color32, widget_radius};
use crate::ui_kit::{
    accent_button, card_frame, metric_tile, page_header, paint_card_glow, phone_silhouette_preview,
    segmented_pill, status_badge, subtle_divider,
};

/// Renders the Android Instances management workspace with a master-detail layout
/// and a fixed right-hand ADB Bridge / Launch Plan inspector drawer.
pub fn render_instances_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Android Instances",
        "Manage virtual machines, resource allocation, and live ADB bridging",
    );
    ui.add_space(10.0);

    // Ensure selected_instance stays valid and clear stale delete confirmation if selection disappeared.
    if state.config.instances.is_empty() {
        state.selected_instance = 0;
        state.confirm_delete_id = None;
    } else if state.selected_instance >= state.config.instances.len() {
        state.selected_instance = state.config.instances.len() - 1;
        state.confirm_delete_id = None;
    }

    render_action_toolbar(state, ui);
    ui.add_space(6.0);
    render_batch_toolbar(state, ui);
    ui.add_space(10.0);

    let total_w = ui.available_width();
    let gap = 12.0;
    let inspector_w = 350.0_f32.min((total_w - 260.0 - gap).max(240.0));
    let left_w = (total_w - inspector_w - gap).max(240.0);
    let panel_h = ui.available_height().max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(left_w);
                if state.config.instances.is_empty() {
                    render_empty_blueprints(state, ui);
                } else {
                    render_master_pane(state, ui);
                }
            },
        );

        ui.add_space(gap);

        ui.allocate_ui_with_layout(
            Vec2::new(inspector_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(inspector_w);
                ui.set_max_width(inspector_w);
                render_inspector_drawer(state, ui);
            },
        );
    });
}

fn render_action_toolbar(state: &mut AppState, ui: &mut Ui) {
    let wide_enough = ui.available_width() >= 900.0;

    if wide_enough {
        ui.horizontal(|ui| {
            render_toolbar_left(state, ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_toolbar_trailing_rtl(state, ui);
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            render_toolbar_left(state, ui);
            ui.separator();
            render_toolbar_trailing_ltr(state, ui);
        });
    }
}

fn render_batch_toolbar(state: &mut AppState, ui: &mut Ui) {
    let muted = rgba_to_color32(state.theme.text_muted);
    let total = state.config.instances.len();
    let running_count = state.instance_manager.active_instances().len();
    let stopped_count = total.saturating_sub(running_count);

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("BATCH")
                .font(FontId::new(10.5, FontFamily::Monospace))
                .color(muted)
                .strong(),
        );
        if ui
            .add_enabled(stopped_count > 0, egui::Button::new("Launch All"))
            .clicked()
        {
            state.launch_all_instances();
        }
        if ui
            .add_enabled(running_count > 0, egui::Button::new("Stop All"))
            .clicked()
        {
            state.stop_all_instances();
        }
        if ui
            .add_enabled(running_count > 0, egui::Button::new("Arrange Grid"))
            .clicked()
        {
            state.arrange_running_grid();
        }
        ui.label(
            RichText::new(format!("{running_count}/{total} running"))
                .font(FontId::new(11.0, FontFamily::Monospace))
                .color(muted),
        );
    });
}

fn render_toolbar_left(state: &mut AppState, ui: &mut Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut state.instance_search)
            .hint_text("Filter instances...")
            .desired_width(180.0),
    );
    if !state.instance_search.is_empty() && ui.small_button("×").clicked() {
        state.instance_search.clear();
    }

    if accent_button(ui, &state.theme, "+ Gaming Portrait").clicked() {
        let name = format!("Gaming Portrait {}", state.config.instances.len() + 1);
        state.add_instance(InstanceConfig::create_preset_gaming_portrait(name));
        state.confirm_delete_id = None;
    }
    if ui.button("+ Landscape 16:9").clicked() {
        let name = format!("Landscape 16:9 {}", state.config.instances.len() + 1);
        state.add_instance(preset_landscape_16_9(name));
        state.confirm_delete_id = None;
    }
    if ui.button("+ Bliss QEMU").clicked() {
        let name = format!("Bliss QEMU {}", state.config.instances.len() + 1);
        state.add_instance(preset_bliss_qemu(name));
        state.confirm_delete_id = None;
    }
    if ui.button("+ WSA Bridge").clicked() {
        let name = format!("WSA Bridge {}", state.config.instances.len() + 1);
        state.add_instance(preset_wsa_bridge(name));
        state.confirm_delete_id = None;
    }
    if ui
        .button("Import Fleet...")
        .on_hover_text("Import instances from a declarative fleet.toml file")
        .clicked()
    {
        state.import_fleet_file();
    }
    if ui
        .button("Doctor")
        .on_hover_text("Open System Doctor diagnostics in Runtimes & Logs")
        .clicked()
    {
        state.active_tab = NavTab::RuntimesAndLogs;
    }
}

fn render_toolbar_trailing_rtl(state: &mut AppState, ui: &mut Ui) {
    let selected = state.current_instance().cloned();
    let has_sel = selected.is_some();
    let confirming = selected
        .as_ref()
        .is_some_and(|inst| state.confirm_delete_id == Some(inst.id));

    if confirming {
        if ui.button("Cancel").clicked() {
            state.confirm_delete_id = None;
        }
        if confirm_delete_button(ui, &state.theme).clicked() {
            if let Some(inst) = selected.as_ref() {
                perform_delete_instance(state, inst.id, &inst.name);
            }
        }
    } else if ui
        .add_enabled(has_sel, egui::Button::new("Delete"))
        .clicked()
    {
        state.confirm_delete_id = selected.as_ref().map(|inst| inst.id);
    }

    if ui
        .add_enabled(has_sel, egui::Button::new("Clone"))
        .clicked()
    {
        if let Some(inst) = selected {
            perform_clone_instance(state, &inst);
        }
    }
}

fn render_toolbar_trailing_ltr(state: &mut AppState, ui: &mut Ui) {
    let selected = state.current_instance().cloned();
    let has_sel = selected.is_some();
    let confirming = selected
        .as_ref()
        .is_some_and(|inst| state.confirm_delete_id == Some(inst.id));

    if ui
        .add_enabled(has_sel, egui::Button::new("Clone"))
        .clicked()
    {
        if let Some(inst) = selected.clone() {
            perform_clone_instance(state, &inst);
        }
    }

    if confirming {
        if confirm_delete_button(ui, &state.theme).clicked() {
            if let Some(inst) = selected.as_ref() {
                perform_delete_instance(state, inst.id, &inst.name);
            }
        }
        if ui.button("Cancel").clicked() {
            state.confirm_delete_id = None;
        }
    } else if ui
        .add_enabled(has_sel, egui::Button::new("Delete"))
        .clicked()
    {
        state.confirm_delete_id = selected.as_ref().map(|inst| inst.id);
    }
}

fn confirm_delete_button(ui: &mut Ui, theme: &androplay_core::ThemeConfig) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new("Confirm Delete?")
            .color(contrasting_text(RED))
            .strong(),
    )
    .fill(RED)
    .stroke(Stroke::new(1.0_f32, AMBER))
    .rounding(Rounding::same(widget_radius(theme)));
    ui.add(btn)
}

fn perform_delete_instance(state: &mut AppState, id: Uuid, name: &str) {
    if state.instance_manager.is_running(id) {
        let _ = state.instance_manager.stop_instance(id);
    }
    if let Some(pos) = state.config.instances.iter().position(|i| i.id == id) {
        state.config.instances.remove(pos);
        if state.selected_instance >= state.config.instances.len()
            && !state.config.instances.is_empty()
        {
            state.selected_instance = state.config.instances.len() - 1;
        }
    }
    state.confirm_delete_id = None;
    state.notify(StatusLevel::Info, format!("Deleted instance '{name}'"));
}

fn perform_clone_instance(state: &mut AppState, inst: &InstanceConfig) {
    let clone_name = format!("{} Copy", inst.name);
    let mut cloned = inst.clone_instance(clone_name.clone());

    if inst.backend == BackendKind::AndroidSdk {
        let src_avd = inst
            .avd_or_image_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&inst.name);
        let dst_avd = sanitize_avd_name(&clone_name);
        match clone_avd_data(src_avd, &dst_avd) {
            Ok(dst_dir) => {
                cloned.avd_or_image_path = Some(dst_avd);
                state.add_instance(cloned);
                state.confirm_delete_id = None;
                state.notify(
                    StatusLevel::Success,
                    format!(
                        "Cloned '{}' with AVD userdata to {}",
                        inst.name,
                        dst_dir.display()
                    ),
                );
                return;
            }
            Err(err) => {
                state.log(format!(
                    "AVD disk clone skipped ({err}); cloned config only"
                ));
            }
        }
    }

    state.add_instance(cloned);
    state.confirm_delete_id = None;
}

fn render_empty_blueprints(state: &mut AppState, ui: &mut Ui) {
    let accent = rgba_to_color32(state.theme.accent);
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);

    ui.label(
        RichText::new("No Android instances configured yet. Click any blueprint to deploy:")
            .color(muted),
    );
    ui.add_space(8.0);

    let blueprints = [
        (
            "PORTRAIT",
            "Gaming Portrait (9:16)",
            "1080×1920 · 420 DPI · 165 FPS · Vulkan · ROG Phone 8",
            InstanceConfig::create_preset_gaming_portrait("Gaming Portrait 1"),
        ),
        (
            "16:9",
            "Landscape 16:9 Gaming",
            "1920×1080 · 320 DPI · 165 FPS · Vulkan · 8C / 8 GB",
            preset_landscape_16_9("Landscape 16:9"),
        ),
        (
            "QEMU",
            "Bliss OS QEMU/WHPX",
            "1920×1080 · VirtIO-GPU · 120 FPS · WHPX Accelerated",
            preset_bliss_qemu("Bliss QEMU"),
        ),
        (
            "WSA",
            "Windows Subsystem for Android",
            "1080×1920 · ANGLE D3D11 · ADB Bridge Mode",
            preset_wsa_bridge("WSA Bridge"),
        ),
    ];

    egui::ScrollArea::vertical()
        .id_salt("empty_blueprints_scroll")
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                for (idx, (tag, title, spec, preset)) in blueprints.into_iter().enumerate() {
                    let col_ui = &mut cols[idx % 2];
                    let card_resp = card_frame(&state.theme, false).show(col_ui, |ui| {
                        ui.horizontal(|ui| {
                            status_badge(ui, "", tag, accent, false);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if accent_button(ui, &state.theme, "Deploy").clicked() {
                                    state.add_instance(preset.clone());
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new(title).size(14.5).color(primary).strong());
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(spec)
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .color(muted),
                        );
                    });

                    if card_resp.response.interact(Sense::click()).clicked() {
                        state.add_instance(preset);
                    }
                    col_ui.add_space(8.0);
                }
            });
        });
}

fn render_master_pane(state: &mut AppState, ui: &mut Ui) {
    let active_list = state.instance_manager.active_instances();

    if let Some(inst) = state.current_instance().cloned() {
        let active_info = active_list.iter().find(|r| r.instance_id == inst.id);
        let running_pid = active_info.map(|r| r.pid);
        let live_elapsed = active_info.map(|r| r.elapsed_secs()).unwrap_or(0);
        render_hero_stage(state, ui, &inst, running_pid, live_elapsed);
        ui.add_space(10.0);
    }

    render_instance_switcher_list(state, ui, &active_list);
}

fn render_hero_stage(
    state: &mut AppState,
    ui: &mut Ui,
    inst: &InstanceConfig,
    running_pid: Option<u32>,
    live_elapsed: u64,
) {
    let running = running_pid.is_some();
    let accent = rgba_to_color32(state.theme.accent);
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);

    let resp = card_frame(&state.theme, true).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let _ = phone_silhouette_preview(
                ui,
                &state.theme,
                inst.orientation == Orientation::Portrait,
                true,
                running,
            );
            ui.add_space(10.0);

            ui.vertical(|ui| {
                // Title + Status + Backend badge
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&inst.name).size(17.5).color(primary).strong());
                    if running {
                        status_badge(ui, "●", "RUNNING", GREEN, true);
                    } else {
                        status_badge(ui, "○", "STOPPED", muted, false);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        status_badge(ui, "", backend_badge_label(inst.backend), accent, false);
                    });
                });

                ui.add_space(8.0);

                // 3-column Metric Strip
                let total_playtime = inst.total_runtime_secs.saturating_add(live_elapsed);
                let display_val = format!(
                    "{}×{} · {} DPI · {}",
                    inst.width,
                    inst.height,
                    inst.dpi,
                    format_fps_short(inst.fps_cap)
                );
                let compute_val = format!("{}C · {} MB · {}", inst.cpu_cores, inst.ram_mb, inst.gpu);
                let uptime_val = format!("Uptime: {}", format_duration_hms(live_elapsed));

                ui.horizontal_wrapped(|ui| {
                    metric_tile(ui, &state.theme, "DISPLAY", &display_val, None);
                    metric_tile(ui, &state.theme, "COMPUTE", &compute_val, None);
                    metric_tile(
                        ui,
                        &state.theme,
                        "SESSION",
                        &uptime_val,
                        if running { Some(GREEN) } else { None },
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Total Playtime: {}  ·  Last Used: {}",
                        format_duration_hms(total_playtime),
                        format_last_used(inst.last_used_at)
                    ))
                    .font(FontId::new(11.0, FontFamily::Monospace))
                    .color(muted),
                );

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Spoof: {} {}",
                            inst.device_profile.manufacturer, inst.device_profile.model
                        ))
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .color(muted),
                    );
                    if let Some(account) = inst.account_id.and_then(|id| state.find_account(id)) {
                        status_badge(
                            ui,
                            "",
                            &format!("Account: {}", account.email),
                            accent,
                            false,
                        );
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(pid) = running_pid {
                        let stop_btn = egui::Button::new(
                            RichText::new("■ Stop").color(contrasting_text(RED)).strong(),
                        )
                        .fill(RED)
                        .stroke(Stroke::new(1.0_f32, RED))
                        .rounding(Rounding::same(widget_radius(&state.theme)));
                        if ui.add(stop_btn).clicked() {
                            state.stop_instance(inst.id, &inst.name);
                        }

                        let borderless_label = if state.borderless_instances.contains(&inst.id) {
                            "Windowed"
                        } else {
                            "Borderless"
                        };
                        if ui.button(borderless_label).clicked() {
                            state.toggle_instance_borderless(inst.id, pid);
                        }

                        let efficiency_active = state.efficiency_instances.contains(&inst.id);
                        let efficiency_label = if efficiency_active {
                            "Normal Prio"
                        } else {
                            "Efficiency"
                        };
                        let eff_btn = if efficiency_active {
                            egui::Button::new(
                                RichText::new(efficiency_label).color(AMBER).strong(),
                            )
                            .rounding(Rounding::same(widget_radius(&state.theme)))
                        } else {
                            egui::Button::new(efficiency_label)
                                .rounding(Rounding::same(widget_radius(&state.theme)))
                        };
                        if ui
                            .add(eff_btn)
                            .on_hover_text("Toggle Windows Background Efficiency / EcoQoS mode")
                            .clicked()
                        {
                            state.toggle_efficiency_mode(inst.id);
                        }
                    } else if accent_button(ui, &state.theme, "▶ Launch").clicked() {
                        state.launch_instance_with_bootstrap(inst);
                    }

                    if ui.button("⚙ Tune").clicked() {
                        if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
                            state.custom_affinity_hex = format!("{mask:X}");
                        }
                        state.active_tab = NavTab::Tuning;
                    }
                });
            });
        });
    });

    paint_card_glow(ui, resp.response.rect, &state.theme, true);
}

fn render_instance_switcher_list(
    state: &mut AppState,
    ui: &mut Ui,
    active_list: &[androplay_vmm::RunningInstance],
) {
    let accent = rgba_to_color32(state.theme.accent);
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);
    let surface = rgba_to_color32(state.theme.bg_surface);

    let query = state.instance_search.clone();
    let filtered_indices: Vec<usize> = state
        .config
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| matches_instance_filter(inst, &query))
        .map(|(idx, _)| idx)
        .collect();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "INSTANCES ({}/{})",
                filtered_indices.len(),
                state.config.instances.len()
            ))
            .font(FontId::new(10.5, FontFamily::Monospace))
            .color(muted)
            .strong(),
        );
    });
    ui.add_space(4.0);

    egui::ScrollArea::vertical()
        .id_salt("instance_list_scroll")
        .show(ui, |ui| {
            if filtered_indices.is_empty() {
                card_frame(&state.theme, false).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("No instances match '{}'.", query.trim()))
                                .color(muted),
                        );
                        if ui.button("Clear Filter").clicked() {
                            state.instance_search.clear();
                        }
                    });
                });
                return;
            }

            for idx in filtered_indices {
                let inst = state.config.instances[idx].clone();
                let selected = state.selected_instance == idx;
                let running = active_list.iter().any(|r| r.instance_id == inst.id);

                let border = if selected {
                    Stroke::new(1.5_f32, accent)
                } else {
                    Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 50),
                    )
                };

                let row_resp = Frame::none()
                    .fill(surface)
                    .stroke(border)
                    .rounding(Rounding::same(widget_radius(&state.theme)))
                    .inner_margin(Margin::symmetric(10.0, 7.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let dot_col = if running { GREEN } else { muted };
                            let dot = if running { "●" } else { "○" };
                            ui.label(RichText::new(dot).color(dot_col).strong());

                            let name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&inst.name).color(primary).strong(),
                                )
                                .sense(Sense::click()),
                            );
                            if name_resp.clicked() {
                                select_instance_by_index(state, idx, &inst);
                            }

                            status_badge(ui, "", backend_badge_label(inst.backend), accent, false);

                            ui.label(
                                RichText::new(format!(
                                    "{}×{} · {}",
                                    inst.width,
                                    inst.height,
                                    format_fps_short(inst.fps_cap)
                                ))
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .color(muted),
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if running {
                                    if ui.small_button("■").on_hover_text("Stop").clicked() {
                                        state.stop_instance(inst.id, &inst.name);
                                    }
                                } else if ui.small_button("▶").on_hover_text("Launch").clicked() {
                                    state.launch_instance_with_bootstrap(&inst);
                                }

                                if !selected && ui.small_button("Select").clicked() {
                                    select_instance_by_index(state, idx, &inst);
                                }
                            });
                        });
                    });

                if row_resp.response.interact(Sense::click()).clicked() {
                    select_instance_by_index(state, idx, &inst);
                }

                ui.add_space(5.0);
            }
        });
}

fn select_instance_by_index(state: &mut AppState, idx: usize, inst: &InstanceConfig) {
    state.selected_instance = idx;
    state.confirm_delete_id = None;
    if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
        state.custom_affinity_hex = format!("{mask:X}");
    }
}

fn render_inspector_drawer(state: &mut AppState, ui: &mut Ui) {
    card_frame(&state.theme, false).show(ui, |ui| {
        ui.set_min_height(ui.available_height());

        // Segmented inspector tabs
        ui.horizontal_wrapped(|ui| {
            if segmented_pill(
                ui,
                &state.theme,
                state.inspector_tab == InspectorTab::AdbBridge,
                "ADB Bridge",
            )
            .clicked()
            {
                state.inspector_tab = InspectorTab::AdbBridge;
            }
            if segmented_pill(
                ui,
                &state.theme,
                state.inspector_tab == InspectorTab::LaunchPlan,
                "Launch Plan",
            )
            .clicked()
            {
                state.inspector_tab = InspectorTab::LaunchPlan;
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
        });

        subtle_divider(ui, &state.theme);

        egui::ScrollArea::vertical()
            .id_salt("inspector_drawer_scroll")
            .show(ui, |ui| match state.inspector_tab {
                InspectorTab::AdbBridge => render_adb_bridge_tab(state, ui),
                InspectorTab::LaunchPlan => render_launch_plan_tab(state, ui),
                InspectorTab::Snapshots => render_snapshots_tab(state, ui),
            });
    });
}

fn render_adb_bridge_tab(state: &mut AppState, ui: &mut Ui) {
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);

    ui.horizontal(|ui| {
        ui.label(RichText::new("Connected Devices").color(primary).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                state.refresh_runtimes_and_devices();
            }
        });
    });
    ui.add_space(6.0);

    if state.adb_devices.is_empty() {
        ui.label(
            RichText::new("No ADB devices connected. Launch an instance or connect ADB.")
                .color(muted),
        );
    } else {
        let devices = state.adb_devices.clone();
        for dev in &devices {
            let online = dev.state == "device";
            ui.horizontal(|ui| {
                status_badge(
                    ui,
                    if online { "●" } else { "○" },
                    if online { "ONLINE" } else { &dev.state },
                    if online { GREEN } else { AMBER },
                    false,
                );
                ui.monospace(&dev.serial);
                if let Some(model) = &dev.model {
                    ui.label(RichText::new(model).color(muted));
                }
                if online {
                    let mut synced = state.sync_serials.iter().any(|s| s == &dev.serial);
                    if ui.checkbox(&mut synced, "Sync").changed() {
                        if synced {
                            if !state.sync_serials.iter().any(|s| s == &dev.serial) {
                                state.sync_serials.push(dev.serial.clone());
                            }
                        } else {
                            state.sync_serials.retain(|s| s != &dev.serial);
                        }
                    }
                }
            });
            ui.add_space(3.0);
        }

        if !state.adb_devices.iter().any(|d| d.state == "device") {
            ui.add_space(4.0);
            ui.colored_label(
                AMBER,
                "Device is offline — start/boot an instance or wait for Android boot to finish.",
            );
        }
    }

    subtle_divider(ui, &state.theme);

    ui.label(RichText::new("Package Quick-Launch").color(primary).strong());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.package_to_launch)
                .hint_text("com.xq.archeroii")
                .desired_width(195.0),
        );
        if accent_button(ui, &state.theme, "Launch App").clicked() {
            state.launch_package_via_adb();
        }
    });

    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Install APK...").clicked() {
            state.install_apk_via_dialog();
        }
        if ui.button("Apply 1080×1920 @ 420 DPI").clicked() {
            state.apply_adb_display_preset(1080, 1920, 420);
        }
        if ui.button("Boost Network (ADB)").clicked() {
            if let Some((client, serial)) = state.online_adb_client("optimize guest network") {
                match client.optimize_guest_network(&serial) {
                    Ok(msg) => state.notify(StatusLevel::Success, msg),
                    Err(err) => state.notify(
                        StatusLevel::Error,
                        format!("Failed to optimize network: {err}"),
                    ),
                }
            }
        }
    });

    subtle_divider(ui, &state.theme);

    ui.label(RichText::new("Live Keymapper Hook").color(primary).strong());
    ui.add_space(4.0);
    let active_dispatched = state
        .keymapper_engine
        .as_ref()
        .filter(|engine| engine.is_running())
        .map(|engine| engine.events_dispatched());

    ui.horizontal_wrapped(|ui| {
        if let Some(dispatched) = active_dispatched {
            if ui.button("Stop Keymapper").clicked() {
                state.toggle_keymapper();
            }
            status_badge(
                ui,
                "●",
                &format!("Dispatched: {dispatched}"),
                GREEN,
                false,
            );
        } else if accent_button(ui, &state.theme, "Enable Live Keymapper").clicked() {
            state.toggle_keymapper();
        }
    });
}

fn render_snapshots_tab(state: &mut AppState, ui: &mut Ui) {
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);

    ui.horizontal(|ui| {
        ui.label(RichText::new("AVD Snapshots").color(primary).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                state.refresh_snapshots();
            }
        });
    });
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.new_snapshot_name)
                .hint_text("Snapshot name...")
                .desired_width(180.0),
        );
        if accent_button(ui, &state.theme, "Save Snapshot").clicked() {
            state.save_snapshot();
        }
    });

    subtle_divider(ui, &state.theme);

    if state.snapshots.is_empty() {
        ui.label(
            RichText::new("No snapshots loaded. Click Refresh or save a new snapshot.")
                .color(muted),
        );
        return;
    }

    let snapshots = state.snapshots.clone();
    for snap in &snapshots {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&snap.name).color(primary).strong());
            if !snap.size_or_tag.is_empty() {
                ui.label(
                    RichText::new(&snap.size_or_tag)
                        .font(FontId::new(11.0, FontFamily::Monospace))
                        .color(muted),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Delete").clicked() {
                    state.delete_snapshot(&snap.name);
                }
                if ui.small_button("Load").clicked() {
                    state.load_snapshot(&snap.name);
                }
            });
        });
        ui.add_space(4.0);
    }
}

fn render_launch_plan_tab(state: &mut AppState, ui: &mut Ui) {
    let accent = rgba_to_color32(state.theme.accent);
    let muted = rgba_to_color32(state.theme.text_muted);
    let primary = rgba_to_color32(state.theme.text_primary);

    let Some(inst) = state.current_instance().cloned() else {
        ui.label(RichText::new("Select an instance to inspect its launch plan.").color(muted));
        return;
    };

    match build_launch_plan(&inst, &state.runtimes) {
        Ok(plan) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Resolved Command").color(primary).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Copy Command").clicked() {
                        ui.ctx().copy_text(format_launch_command(&plan));
                        state.notify(
                            StatusLevel::Success,
                            "Copied launch command to clipboard",
                        );
                    }
                });
            });
            ui.add_space(6.0);

            render_plan_field(ui, "Program", &plan.program.display().to_string(), accent, muted);
            render_plan_field(ui, "Args", &plan.args.join(" "), primary, muted);

            let env_text = if plan.env.is_empty() {
                "(none)".to_string()
            } else {
                plan.env
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            render_plan_field(ui, "Env", &env_text, primary, muted);

            let notes_text = if plan.notes.is_empty() {
                "(none)".to_string()
            } else {
                plan.notes
                    .iter()
                    .map(|n| format!("• {n}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            render_plan_field(ui, "Notes", &notes_text, muted, muted);
        }
        Err(err) => {
            status_badge(ui, "!", "RUNTIME MISSING", AMBER, false);
            ui.add_space(6.0);
            ui.colored_label(AMBER, err.to_string());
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
    ui.label(
        RichText::new(label.to_uppercase())
            .font(FontId::new(10.0, FontFamily::Monospace))
            .color(label_color)
            .strong(),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(value)
            .font(FontId::new(11.5, FontFamily::Monospace))
            .color(value_color),
    );
    ui.add_space(6.0);
}

/// Returns a concise backend label suitable for hero and switcher badges.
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
}
