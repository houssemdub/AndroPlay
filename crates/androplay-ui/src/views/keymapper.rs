//! 3-Column Controls, Profile Manager & Gamepad Studio view.

use androplay_input::{is_button_pressed, GamepadButton};
use egui::{
    Align, Color32, CursorIcon, Layout, Margin, Pos2, RichText, Rounding, Sense, Stroke, Ui, Vec2,
};
use uuid::Uuid;

use crate::state::{AppState, StatusLevel};
use crate::theme_apply::{palette, semantic};
use crate::ui_kit::{
    accent_button, card_frame, page_header, pill_badge, section_header, status_badge,
    subtle_divider,
};

/// Computes responsive `(left_w, center_w, right_w, needs_hscroll)` column dimensions
/// for the 3-column keymapper studio so the right inspector never clips on narrow viewports.
fn compute_studio_column_widths(total_w: f32) -> (f32, f32, f32, bool) {
    let gap = 10.0;
    let left_w = if total_w < 780.0 { 200.0 } else { 230.0 };
    let right_w = 290.0_f32;
    let center_w = (total_w - left_w - right_w - gap * 2.0).max(240.0);
    let needs_hscroll = total_w < 760.0;
    (left_w, center_w, right_w, needs_hscroll)
}

fn can_delete_profile(state: &AppState, active_id: Uuid) -> bool {
    state.profile_library.profiles.len() > 1
        && state
            .profile_library
            .profiles
            .iter()
            .any(|p| p.id == active_id)
}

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
    let (left_w, center_w, right_w, needs_hscroll) = compute_studio_column_widths(total_w);
    let panel_h = ui.available_height().max(320.0);

    if needs_hscroll {
        let inner_h = (panel_h - 14.0).max(300.0);
        egui::ScrollArea::horizontal()
            .id_salt("controls_studio_hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                render_studio_columns(
                    state,
                    ui,
                    selected_instance_id,
                    left_w,
                    center_w,
                    right_w,
                    gap,
                    inner_h,
                );
            });
    } else {
        render_studio_columns(
            state,
            ui,
            selected_instance_id,
            left_w,
            center_w,
            right_w,
            gap,
            panel_h,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_studio_columns(
    state: &mut AppState,
    ui: &mut Ui,
    selected_instance_id: Option<Uuid>,
    left_w: f32,
    center_w: f32,
    right_w: f32,
    gap: f32,
    panel_h: f32,
) {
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
                    let canvas_h = ui.available_height().max(1.0);
                    egui::ScrollArea::both()
                        .id_salt("controls_canvas_scroll")
                        .auto_shrink([false, false])
                        .max_height(canvas_h)
                        .show(ui, |ui| {
                            let bg_texture =
                                selected_instance_id.and_then(|id| state.thumbnails.get(&id));
                            if let Some(msg) =
                                state
                                    .keymapper
                                    .render_canvas_pane(ui, &state.theme, bg_texture)
                            {
                                let (is_error, sync_library) =
                                    state.keymapper.take_last_feedback_meta();
                                if sync_library {
                                    let profile = state.keymapper.profile.clone();
                                    if let Err(err) = state.profile_library.save_profile(&profile) {
                                        state.notify(
                                            StatusLevel::Error,
                                            format!("Profile library sync failed: {err}"),
                                        );
                                    } else {
                                        state.confirm_delete_profile_id = None;
                                    }
                                }
                                let level = if is_error {
                                    StatusLevel::Error
                                } else if sync_library {
                                    StatusLevel::Success
                                } else {
                                    StatusLevel::Info
                                };
                                state.notify(level, msg);
                            }
                        });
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
                    let inspector_h = ui.available_height().max(1.0);
                    egui::ScrollArea::both()
                        .id_salt("controls_inspector_scroll")
                        .auto_shrink([false, false])
                        .max_height(inspector_h)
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
            let sem = semantic(&state.theme);
            if let Some(dispatched) = active_count {
                if ui
                    .button("Controls: On")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    state.toggle_keymapper();
                }
                status_badge(
                    ui,
                    "●",
                    &format!("Dispatched: {dispatched}"),
                    sem.running,
                    false,
                );
            } else {
                if accent_button(ui, &state.theme, "Controls: Off").clicked() {
                    state.toggle_keymapper();
                }
                status_badge(ui, "○", "Dispatched: 0", pal.muted, false);
            }

            let gp_color = if connected_gamepads > 0 {
                sem.running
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
    egui::ScrollArea::vertical()
        .id_salt("controls_left_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            render_profile_library_card(state, ui, library_scroll_h);
            ui.add_space(8.0);
            render_xinput_gamepads_card(state, ui);
        });
}

fn render_profile_library_card(state: &mut AppState, ui: &mut Ui, scroll_h: f32) {
    let theme = state.theme.clone();
    let pal = palette(&theme);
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
            if ui
                .small_button("+ New")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                state.create_blank_input_profile();
            }
            if ui
                .small_button("Save")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                state.save_active_input_profile();
            }
            if ui
                .small_button("Clone")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                state.clone_active_input_profile();
            }
        });

        ui.horizontal_wrapped(|ui| {
            let sem = semantic(&state.theme);
            if state.confirm_delete_profile_id == Some(active_id) {
                if ui
                    .add(egui::Button::new(
                        RichText::new("Confirm Delete").color(sem.danger),
                    ))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    state.delete_input_profile(active_id);
                }
                if ui
                    .small_button("Cancel")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    state.confirm_delete_profile_id = None;
                }
            } else {
                let can_delete = can_delete_profile(state, active_id);
                let del_resp = ui
                    .add_enabled(can_delete, egui::Button::new("Delete").small())
                    .on_disabled_hover_text(
                        "Built-in presets cannot be deleted, or at least 1 profile must remain.",
                    );
                let del_resp = if can_delete {
                    del_resp.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    del_resp
                };
                if del_resp.clicked() {
                    state.confirm_delete_profile_id = Some(active_id);
                }
            }

            if ui
                .small_button("Import")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                state.import_input_profile();
            }
            if ui
                .small_button("Export")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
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
                    let fill = if is_active { pal.raised } else { pal.surface };
                    let border = if is_active {
                        Stroke::new(1.5_f32, pal.focus)
                    } else {
                        Stroke::new(1.0_f32, pal.outline.gamma_multiply(0.35))
                    };
                    let frame_resp = egui::Frame::none()
                        .fill(fill)
                        .stroke(border)
                        .rounding(Rounding::same(6.0))
                        .inner_margin(Margin::symmetric(8.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(RichText::new(&name).color(pal.text).strong())
                                    .selectable(false),
                            );
                            if !pkg.is_empty() {
                                ui.add(
                                    egui::Label::new(RichText::new(&pkg).small().color(pal.muted))
                                        .selectable(false),
                                );
                            }
                        });
                    let resp = ui
                        .interact(
                            frame_resp.response.rect,
                            ui.make_persistent_id(("profile_card", id)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if resp.clicked() {
                        clicked_id = Some(id);
                    }
                    ui.add_space(4.0);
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

        let sem = semantic(theme);
        ui.horizontal_wrapped(|ui| {
            for slot in 0..4_u32 {
                let connected = state
                    .gamepad_snapshots
                    .iter()
                    .find(|s| s.slot == slot)
                    .is_some_and(|s| s.connected);
                let color = if connected { sem.running } else { pal.muted };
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
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 100),
        ),
    );
    painter.line_segment(
        [
            Pos2::new(center.x - radius, center.y),
            Pos2::new(center.x + radius, center.y),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 60),
        ),
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - radius),
            Pos2::new(center.x, center.y + radius),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 60),
        ),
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

#[cfg(test)]
mod tests {
    use super::compute_studio_column_widths;

    #[test]
    fn studio_columns_adapt_and_enable_hscroll_on_narrow_viewports() {
        let (left_wide, center_wide, right_wide, hscroll_wide) =
            compute_studio_column_widths(1020.0);
        assert_eq!((left_wide, right_wide, hscroll_wide), (230.0, 290.0, false));
        assert_eq!(center_wide, 480.0);

        let (left_mid, center_mid, right_mid, hscroll_mid) = compute_studio_column_widths(770.0);
        assert_eq!((left_mid, right_mid, hscroll_mid), (200.0, 290.0, false));
        assert_eq!(center_mid, 260.0);

        let (left_narrow, center_narrow, right_narrow, hscroll_narrow) =
            compute_studio_column_widths(700.0);
        assert_eq!(
            (left_narrow, center_narrow, right_narrow, hscroll_narrow),
            (200.0, 240.0, 290.0, true)
        );
    }
}
