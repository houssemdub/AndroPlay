//! Keymapper Studio page view wrapping [`crate::keymapper_view::KeymapperView`]
//! with a live Windows-hook-to-ADB toggle bar.

use egui::{RichText, Ui};

use crate::state::{AppState, StatusLevel, GREEN};
use crate::theme_apply::rgba_to_color32;
use crate::ui_kit::{accent_button, card_frame, page_header, status_badge};

/// Renders the Keymapper Studio page: header, live keymapper toggle bar, and visual editor.
pub fn render_keymapper_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Keymapper Studio",
        "Resolution-independent touch bindings, WASD movement, and macros",
    );
    ui.add_space(10.0);

    render_live_toggle_bar(state, ui);
    ui.add_space(8.0);

    if let Some(msg) = state.keymapper.ui(ui, &state.theme) {
        state.notify(StatusLevel::Info, msg);
    }
}

fn render_live_toggle_bar(state: &mut AppState, ui: &mut Ui) {
    let active_count = state
        .keymapper_engine
        .as_ref()
        .filter(|engine| engine.is_running())
        .map(|engine| engine.events_dispatched());

    let muted = rgba_to_color32(state.theme.text_muted);

    card_frame(&state.theme, active_count.is_some()).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(dispatched) = active_count {
                if ui.button("Stop Keymapper").clicked() {
                    state.toggle_keymapper();
                }
                status_badge(ui, "●", &format!("Dispatched: {dispatched}"), GREEN, false);
            } else {
                if accent_button(ui, &state.theme, "Enable Live Keymapper").clicked() {
                    state.toggle_keymapper();
                }
                status_badge(ui, "○", "Dispatched: 0", muted, false);
            }

            ui.label(
                RichText::new(format!(
                    "Profile: {} · {} nodes · {} macros",
                    state.keymapper.profile.name,
                    state.keymapper.profile.nodes.len(),
                    state.keymapper.profile.macros.len(),
                ))
                .color(muted),
            );
        });
    });
}
