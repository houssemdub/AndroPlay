//! Theme Studio view for selecting presets, previewing live components,
//! importing/exporting TOML themes, and editing palette and geometry tokens.

use androplay_core::ThemeConfig;
use egui::{Color32, Id, RichText, Rounding, Sense, Stroke, TextEdit, Ui, Vec2};

use crate::state::{AppState, StatusLevel, GREEN};
use crate::theme_apply::{color32_to_rgba, rgba_to_color32};
use crate::ui_kit::{
    accent_button, card_frame, metric_tile, page_header, section_header, status_badge,
    subtle_divider,
};

/// Renders the Theme Studio page with preset gallery, live component preview strip,
/// TOML import/export actions, and 2-column token editor.
pub fn render_themes_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Theme Studio",
        "Customize palette tokens, typography scale, and layout density",
    );
    ui.add_space(10.0);

    render_preset_gallery(state, ui);
    ui.add_space(10.0);

    render_live_preview_strip(state, ui);
    ui.add_space(10.0);

    render_import_export_bar(state, ui);
    ui.add_space(10.0);

    render_token_editor(state, ui);
}

/// Returns the 5 representative palette swatch colors for a preset card.
pub fn preset_swatch_colors(preset: &ThemeConfig) -> [[u8; 4]; 5] {
    [
        preset.bg_primary,
        preset.bg_secondary,
        preset.bg_surface,
        preset.accent,
        preset.text_primary,
    ]
}

fn render_preset_gallery(state: &mut AppState, ui: &mut Ui) {
    let presets = ThemeConfig::presets();
    let active_theme = state.theme.clone();
    let muted = rgba_to_color32(active_theme.text_muted);

    ui.columns(presets.len().max(1), |cols| {
        for (idx, preset) in presets.into_iter().enumerate() {
            let is_active = active_theme.name == preset.name;
            let col_ui = &mut cols[idx];

            card_frame(&active_theme, is_active).show(col_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&preset.name)
                            .color(rgba_to_color32(active_theme.text_primary))
                            .strong(),
                    );
                    if is_active {
                        status_badge(
                            ui,
                            "",
                            "ACTIVE",
                            rgba_to_color32(preset.accent),
                            true,
                        );
                    }
                });
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    for rgba in preset_swatch_colors(&preset) {
                        let (swatch_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        ui.painter().rect_filled(
                            swatch_rect,
                            Rounding::same(3.0),
                            rgba_to_color32(rgba),
                        );
                        ui.painter().rect_stroke(
                            swatch_rect,
                            Rounding::same(3.0),
                            Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(
                                    muted.r(),
                                    muted.g(),
                                    muted.b(),
                                    90,
                                ),
                            ),
                        );
                    }
                });
                ui.add_space(8.0);

                if ui.button("Apply Preset").clicked() {
                    state.theme = preset.clone();
                    state.notify(
                        StatusLevel::Success,
                        format!("Applied theme preset '{}'", state.theme.name),
                    );
                }
            });
        }
    });
}

fn render_live_preview_strip(state: &AppState, ui: &mut Ui) {
    let preview_id = Id::new("theme_studio_preview_input");
    let mut preview_input = ui.ctx().data_mut(|d| {
        d.get_temp::<String>(preview_id)
            .unwrap_or_else(|| "com.xq.archeroii".to_string())
    });

    card_frame(&state.theme, false).show(ui, |ui| {
        section_header(ui, &state.theme, "PREV", "Live Component Preview");
        subtle_divider(ui, &state.theme);

        ui.horizontal_wrapped(|ui| {
            status_badge(ui, "●", "Online · 165 FPS", GREEN, false);
            let _ = accent_button(ui, &state.theme, "Primary Action");
            let _ = ui.button("Secondary");
            ui.add(
                TextEdit::singleline(&mut preview_input)
                    .hint_text("Search packages...")
                    .desired_width(160.0),
            );
            metric_tile(
                ui,
                &state.theme,
                "Frame Time",
                "6.1 ms",
                Some(rgba_to_color32(state.theme.accent)),
            );
        });
    });

    ui.ctx()
        .data_mut(|d| d.insert_temp(preview_id, preview_input));
}

fn render_import_export_bar(state: &mut AppState, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("Import Theme TOML").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Theme TOML", &["toml"])
                .pick_file()
            {
                match std::fs::read_to_string(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|raw| ThemeConfig::from_toml(&raw))
                {
                    Ok(loaded) => {
                        state.theme = loaded;
                        state.notify(
                            StatusLevel::Success,
                            format!("Imported theme from {}", path.display()),
                        );
                    }
                    Err(err) => state.notify(
                        StatusLevel::Error,
                        format!("Theme import failed: {err}"),
                    ),
                }
            }
        }

        if ui.button("Export Theme TOML").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Theme TOML", &["toml"])
                .set_file_name("theme.toml")
                .save_file()
            {
                match state
                    .theme
                    .to_toml()
                    .and_then(|toml_str| Ok(std::fs::write(&path, toml_str)?))
                {
                    Ok(()) => state.notify(
                        StatusLevel::Success,
                        format!("Exported theme to {}", path.display()),
                    ),
                    Err(err) => state.notify(
                        StatusLevel::Error,
                        format!("Theme export failed: {err}"),
                    ),
                }
            }
        }
    });
}

fn render_token_editor(state: &mut AppState, ui: &mut Ui) {
    let theme_snapshot = state.theme.clone();
    ui.columns(2, |cols| {
        card_frame(&theme_snapshot, false).show(&mut cols[0], |ui| {
            section_header(ui, &theme_snapshot, "COLOR", "Color Palette");
            subtle_divider(ui, &theme_snapshot);

            egui::Grid::new("theme_palette_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    color_picker_row(ui, "Background Primary:", &mut state.theme.bg_primary);
                    color_picker_row(ui, "Background Secondary:", &mut state.theme.bg_secondary);
                    color_picker_row(ui, "Surface:", &mut state.theme.bg_surface);
                    color_picker_row(ui, "Accent:", &mut state.theme.accent);
                    color_picker_row(ui, "Accent Hover:", &mut state.theme.accent_hover);
                    color_picker_row(ui, "Text Primary:", &mut state.theme.text_primary);
                    color_picker_row(ui, "Text Muted:", &mut state.theme.text_muted);

                    ui.label("Appearance:");
                    ui.checkbox(&mut state.theme.dark_mode, "Dark Mode");
                    ui.end_row();
                });
        });

        card_frame(&theme_snapshot, false).show(&mut cols[1], |ui| {
            section_header(ui, &theme_snapshot, "UI", "Geometry & Layout");
            subtle_divider(ui, &theme_snapshot);

            egui::Grid::new("theme_geometry_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Theme Name:");
                    ui.text_edit_singleline(&mut state.theme.name);
                    ui.end_row();

                    ui.label("Border Radius:");
                    ui.add(
                        egui::Slider::new(&mut state.theme.border_radius, 0.0..=20.0)
                            .suffix(" px"),
                    );
                    ui.end_row();

                    ui.label("Font Scale:");
                    ui.add(egui::Slider::new(&mut state.theme.font_scale, 0.8..=1.5).suffix("×"));
                    ui.end_row();

                    ui.label("Sidebar Width:");
                    ui.add(
                        egui::Slider::new(&mut state.theme.sidebar_width, 180.0..=320.0)
                            .suffix(" px"),
                    );
                    ui.end_row();

                    ui.label("Density & HUD:");
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut state.theme.compact_mode, "Compact Mode");
                        ui.checkbox(&mut state.theme.show_fps_hud, "Show FPS HUD");
                    });
                    ui.end_row();
                });
        });
    });
}

fn color_picker_row(ui: &mut Ui, label: &str, rgba: &mut [u8; 4]) {
    ui.label(label);
    let mut color = rgba_to_color32(*rgba);
    if ui.color_edit_button_srgba(&mut color).changed() {
        *rgba = color32_to_rgba(color);
    }
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_swatch_colors_extracts_five_tokens() {
        let preset = ThemeConfig::obsidian_neon();
        let swatches = preset_swatch_colors(&preset);
        assert_eq!(
            swatches,
            [
                preset.bg_primary,
                preset.bg_secondary,
                preset.bg_surface,
                preset.accent,
                preset.text_primary,
            ]
        );
    }
}
