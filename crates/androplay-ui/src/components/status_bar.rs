//! Persistent bottom notification bar with severity badge, Logs shortcut, and dismiss action.

use androplay_core::ThemeConfig;
use egui::{Align, Color32, CursorIcon, Frame, Label, Layout, Margin, RichText, Stroke};

use crate::state::{AppState, NavTab, StatusLevel};
use crate::theme_apply::{palette, semantic};
use crate::ui_kit::status_badge;

/// Renders the bottom status notification banner when `state.status_banner` is present.
pub fn render_status_bar(state: &mut AppState, ctx: &egui::Context) {
    let Some((level, message)) = state.status_banner.clone() else {
        return;
    };

    let pal = palette(&state.theme);
    let border = pal.outline.gamma_multiply(0.35);
    let (glyph, label, color) = status_badge_spec(level, &state.theme);

    egui::TopBottomPanel::bottom("status_bar")
        .frame(
            Frame::none()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::symmetric(14.0, 6.0)),
        )
        .show(ctx, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if ui
                    .small_button("×")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Dismiss (Esc)")
                    .clicked()
                {
                    state.status_banner = None;
                }

                if ui
                    .small_button("Logs")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Open Settings & Diagnostics")
                    .clicked()
                {
                    state.active_tab = NavTab::Settings;
                }

                let remaining = ui.available_size();
                ui.allocate_ui_with_layout(remaining, Layout::left_to_right(Align::Center), |ui| {
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    ui.spacing_mut().item_spacing.x = 8.0;
                    status_badge(ui, glyph, label, color, false);
                    ui.add(
                        Label::new(RichText::new(&message).size(12.0).color(pal.text)).truncate(),
                    );
                });
            });
        });
}

fn status_badge_spec(
    level: StatusLevel,
    theme: &ThemeConfig,
) -> (&'static str, &'static str, Color32) {
    let sem = semantic(theme);
    match level {
        StatusLevel::Success => ("✓", "OK", sem.running),
        StatusLevel::Warning => ("▲", "WARN", sem.warn),
        StatusLevel::Error => ("✕", "ERR", sem.danger),
        StatusLevel::Info => ("ℹ", "INFO", sem.focus),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_badge_spec_maps_all_severity_levels_in_dark_and_light() {
        for theme in [ThemeConfig::graphite(), ThemeConfig::clean_light()] {
            let sem = semantic(&theme);
            assert_eq!(
                status_badge_spec(StatusLevel::Success, &theme),
                ("✓", "OK", sem.running)
            );
            assert_eq!(
                status_badge_spec(StatusLevel::Warning, &theme),
                ("▲", "WARN", sem.warn)
            );
            assert_eq!(
                status_badge_spec(StatusLevel::Error, &theme),
                ("✕", "ERR", sem.danger)
            );
            assert_eq!(
                status_badge_spec(StatusLevel::Info, &theme),
                ("ℹ", "INFO", sem.focus)
            );
        }
    }
}
