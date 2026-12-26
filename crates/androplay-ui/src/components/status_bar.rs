//! Persistent bottom notification bar with severity badge, Logs shortcut, and dismiss action.

use egui::{Align, Color32, Frame, Label, Layout, Margin, RichText, Stroke};

use crate::state::{AppState, NavTab, StatusLevel, AMBER, BLUE, GREEN, RED};
use crate::theme_apply::rgba_to_color32;
use crate::ui_kit::status_badge;

/// Renders the bottom status notification banner when `state.status_banner` is present.
pub fn render_status_bar(state: &mut AppState, ctx: &egui::Context) {
    let Some((level, message)) = state.status_banner.clone() else {
        return;
    };

    let bg = rgba_to_color32(state.theme.bg_secondary);
    let primary = rgba_to_color32(state.theme.text_primary);
    let muted = rgba_to_color32(state.theme.text_muted);
    let border = Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45);
    let (glyph, label, color) = status_badge_spec(level);

    egui::TopBottomPanel::bottom("status_bar")
        .frame(
            Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::symmetric(14.0, 6.0)),
        )
        .show(ctx, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if ui
                    .small_button("×")
                    .on_hover_text("Dismiss (Esc)")
                    .clicked()
                {
                    state.status_banner = None;
                }

                if ui
                    .small_button("Logs")
                    .on_hover_text("Open Runtimes & Logs")
                    .clicked()
                {
                    state.active_tab = NavTab::RuntimesAndLogs;
                }

                let remaining = ui.available_size();
                ui.allocate_ui_with_layout(
                    remaining,
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 8.0;
                        status_badge(ui, glyph, label, color, false);
                        ui.add(Label::new(RichText::new(&message).size(12.0).color(primary)).truncate());
                    },
                );
            });
        });
}

fn status_badge_spec(level: StatusLevel) -> (&'static str, &'static str, Color32) {
    match level {
        StatusLevel::Success => ("✓", "OK", GREEN),
        StatusLevel::Warning => ("▲", "WARN", AMBER),
        StatusLevel::Error => ("✕", "ERR", RED),
        StatusLevel::Info => ("ℹ", "INFO", BLUE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_badge_spec_maps_all_severity_levels() {
        assert_eq!(status_badge_spec(StatusLevel::Success), ("✓", "OK", GREEN));
        assert_eq!(status_badge_spec(StatusLevel::Warning), ("▲", "WARN", AMBER));
        assert_eq!(status_badge_spec(StatusLevel::Error), ("✕", "ERR", RED));
        assert_eq!(status_badge_spec(StatusLevel::Info), ("ℹ", "INFO", BLUE));
    }
}
