//! 3-Column Controls, Profile Manager & Gamepad Studio view.

use androplay_input::{is_button_pressed, GamepadButton};
use egui::{Align, Color32, Layout, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use uuid::Uuid;

use crate::state::{AppState, StatusLevel, GREEN, RED};
use crate::theme_apply::{contrasting_text, palette};
use crate::ui_kit::{
    accent_button, card_frame, page_header, pill_badge, section_header, status_badge,
    subtle_divider,
};

/// Renders the 3-Column Controls, Profile Manager & Gamepad Studio page.
pub fn render_keymapper_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Controls",
        "Map keyboard and controller inputs onto your game screen",
    );
    ui.add_space(8.0);

    render_studio_control_bar(state, ui);
    ui.add_space(8.0);

    let selected_instance_id = state.current_instance().map(|inst| inst.id);
    if let Some(id) = selected_instance_id {
        state.load_or_refresh_thumbnail(id, ui.ctx());
    }

    let total_w = ui.available_width();
    let gap = 10.0;
    let left_w = 230.0_f32;
    let right_w = 290.0_f32;
    let center_w = (total_w - left_w - right_w - gap * 2.0).max(240.0);
    let panel_h = ui.available_height().max(320.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(left_w);
                ui.set_max_width(left_w);
                render_left_studio_column(state, ui, panel_h);
            },
        );

        ui.add_space(gap);

        ui.allocate_ui_with_layout(
            Vec2::new(center_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(center_w);
                ui.set_max_width(center_w);
                card_frame(&state.theme, false).show(ui, |ui| {
                    ui.set_min_height((panel_h - 16.0).max(280.0));
                    let bg_texture = selected_instance_id.and_then(|id| state.thumbnails.get(&id));
                    if let Some(msg) =
                        state
                            .keymapper
                            .render_canvas_pane(ui, &state.theme, bg_texture)
                    {
                        state.notify(StatusLevel::Info, msg);
                    }
                });
            },
        );

        ui.add_space(gap);

        ui.allocate_ui_with_layout(
            Vec2::new(right_w, panel_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(right_w);
                ui.set_max_width(right_w);
                card_frame(&state.theme, false).show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("controls_inspector_scroll")
                        .auto_shrink([false, false])
                        .max_height((panel_h - 16.0).max(260.0))
                        .show(ui, |ui| {
                            state.keymapper.render_inspector_pane(ui, &state.theme);
                        });
                });
            },
        );
    });
}

fn render_studio_control_bar(state: &mut AppState, ui: &mut Ui) {
    let active_count = state
        .keymapper_engine
        .as_ref()
        .filter(|engine| engine.is_running())
        .map(|engine| engine.events_dispatched());

    let connected_gamepads = state
        .gamepad_snapshots
        .iter()
        .filter(|s| s.connected)
        .count();

    let pal = palette(&state.theme);

    card_frame(&state.theme, active_count.is_some()).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(dispatched) = active_count {
                if ui.button("Controls: On").clicked() {
                    state.toggle_keymapper();
                }
                status_badge(ui, "●", &format!("Dispatched: {dispatched}"), GREEN, false);
            } else {
                if accent_button(ui, &state.theme, "Controls: Off").clicked() {
                    state.toggle_keymapper();
                }
                status_badge(ui, "○", "Dispatched: 0", pal.muted, false);
            }

            let gp_color = if connected_gamepads > 0 {
                GREEN
            } else {
                pal.muted
            };
            let gp_glyph = if connected_gamepads > 0 { "●" } else { "○" };
            status_badge(
                ui,
                gp_glyph,
                &format!("Gamepad: {connected_gamepads}/4"),
                gp_color,
                false,
            );

            ui.label(
                RichText::new(format!(
                    "{} ({}) — {} Hz, {} nodes, {} macros",
                    state.keymapper.profile.name,
                    state.keymapper.profile.package_name,
                    state.keymapper.profile.polling_hz,
                    state.keymapper.profile.nodes.len(),
                    state.keymapper.profile.macros.len(),
                ))
                .color(pal.text),
            );
        });
    });
}

fn render_left_studio_column(state: &mut AppState, ui: &mut Ui, panel_h: f32) {
    let library_scroll_h = (panel_h * 0.36).clamp(120.0, 260.0);
    render_profile_library_card(state, ui, library_scroll_h);
    ui.add_space(8.0);
    render_xinput_gamepads_card(state, ui);
}

fn render_profile_library_card(state: &mut AppState, ui: &mut Ui, scroll_h: f32) {
    let theme = state.theme.clone();
    let pal = palette(&theme);
    let accent = crate::theme_apply::rgba_to_color32(theme.accent);
    let active_id = state.keymapper.profile.id;

    card_frame(&theme, false).show(ui, |ui| {
        section_header(ui, &theme, "", "Profiles");
        ui.add_space(4.0);

        ui.add(
            egui::TextEdit::singleline(&mut state.profile_search)
                .desired_width(f32::INFINITY)
                .hint_text("Search name or package..."),
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            if ui.small_button("+ New").clicked() {
                state.create_blank_input_profile();
            }
            if ui.small_button("Save").clicked() {
                state.save_active_input_profile();
            }
            if ui.small_button("Clone").clicked() {
                state.clone_active_input_profile();
            }
        });

        ui.horizontal_wrapped(|ui| {
            if state.confirm_delete_profile_id == Some(active_id) {
                if ui
                    .add(egui::Button::new(RichText::new("Confirm Delete").color(RED)))
                    .clicked()
                {
                    state.delete_input_profile(active_id);
                }
                if ui.small_button("Cancel").clicked() {
                    state.confirm_delete_profile_id = None;
                }
            } else {
                let can_delete = state
                    .profile_library
                    .profiles
                    .iter()
                    .any(|p| p.id == active_id);
                if ui
                    .add_enabled(can_delete, egui::Button::new("Delete").small())
                    .clicked()
                {
                    state.confirm_delete_profile_id = Some(active_id);
                }
            }

            if ui.small_button("Import").clicked() {
                state.import_input_profile();
            }
            if ui.small_button("Export").clicked() {
                state.export_active_input_profile();
            }
        });

        subtle_divider(ui, &theme);

        let query = state.profile_search.trim().to_ascii_lowercase();
        let profiles: Vec<(Uuid, String, String, bool)> = state
            .profile_library
            .profiles
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_ascii_lowercase().contains(&query)
                    || p.package_name.to_ascii_lowercase().contains(&query)
            })
            .map(|p| {
                (
                    p.id,
                    p.name.clone(),
                    p.package_name.clone(),
                    p.id == active_id,
                )
            })
            .collect();

        let mut clicked_id: Option<Uuid> = None;
        egui::ScrollArea::vertical()
            .id_salt("profile_library_scroll")
            .max_height(scroll_h)
            .show(ui, |ui| {
                if profiles.is_empty() {
                    ui.label(RichText::new("No matching profiles.").color(pal.muted));
                }
                for (id, name, pkg, is_active) in profiles {
                    let title_color = if is_active {
                        contrasting_text(accent)
                    } else {
                        pal.text
                    };
                    let resp = ui.selectable_label(
                        is_active,
                        RichText::new(name).color(title_color).strong(),
                    );
                    if !pkg.is_empty() {
                        ui.label(RichText::new(pkg).small().color(pal.muted));
                    }
                    if resp.clicked() {
                        clicked_id = Some(id);
                    }
                    ui.add_space(2.0);
                }
            });

        if let Some(id) = clicked_id {
            state.select_input_profile(id);
        }
    });
}

fn render_xinput_gamepads_card(state: &AppState, ui: &mut Ui) {
    let theme = &state.theme;
    let pal = palette(theme);
    let accent = crate::theme_apply::rgba_to_color32(theme.accent);

    card_frame(theme, false).show(ui, |ui| {
        section_header(ui, theme, "", "Gamepads");
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            for slot in 0..4_u32 {
                let connected = state
                    .gamepad_snapshots
                    .iter()
                    .find(|s| s.slot == slot)
                    .is_some_and(|s| s.connected);
                let color = if connected { GREEN } else { pal.muted };
                let glyph = if connected { "●" } else { "○" };
                status_badge(ui, glyph, &format!("P{}", slot + 1), color, false);
            }
        });

        let active_snap = state
            .gamepad_snapshots
            .iter()
            .find(|s| s.connected)
            .copied();

        let Some(snap) = active_snap else {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Connect an Xbox/XInput controller for live stick & button preview.")
                    .small()
                    .color(pal.muted),
            );
            return;
        };

        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Slot P{}  L({:.2}, {:.2})  R({:.2}, {:.2})",
                snap.slot + 1,
                snap.left_x,
                snap.left_y,
                snap.right_x,
                snap.right_y
            ))
            .small()
            .color(pal.text),
        );
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            draw_stick_crosshair(
                ui,
                "LS",
                snap.left_x,
                snap.left_y,
                pal.bg,
                accent,
                pal.text,
                pal.muted,
            );
            ui.add_space(10.0);
            draw_stick_crosshair(
                ui,
                "RS",
                snap.right_x,
                snap.right_y,
                pal.bg,
                accent,
                pal.text,
                pal.muted,
            );
        });

        ui.add_space(6.0);
        let pressed: Vec<&'static str> = GamepadButton::ALL
            .iter()
            .filter(|btn| is_button_pressed(snap.buttons_mask, **btn))
            .map(|btn| btn.label())
            .collect();

        if pressed.is_empty() {
            ui.label(RichText::new("No buttons pressed").small().color(pal.muted));
        } else {
            ui.horizontal_wrapped(|ui| {
                for label in pressed {
                    pill_badge(ui, label, accent, true);
                }
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_stick_crosshair(
    ui: &mut Ui,
    label: &str,
    x: f32,
    y: f32,
    bg: Color32,
    accent: Color32,
    primary: Color32,
    muted: Color32,
) {
    let size = 64.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size * 0.44;

    painter.circle_filled(center, radius, bg);
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 100)),
    );
    painter.line_segment(
        [Pos2::new(center.x - radius, center.y), Pos2::new(center.x + radius, center.y)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 60)),
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - radius), Pos2::new(center.x, center.y + radius)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 60)),
    );

    let dot = Pos2::new(
        center.x + x.clamp(-1.0, 1.0) * (radius - 4.0),
        center.y - y.clamp(-1.0, 1.0) * (radius - 4.0),
    );
    painter.circle_filled(dot, 4.5, accent);
    painter.text(
        Pos2::new(rect.left() + 4.0, rect.top() + 3.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::proportional(10.0),
        primary,
    );
}
