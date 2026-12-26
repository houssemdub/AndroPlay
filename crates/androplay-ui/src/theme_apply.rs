//! Converts [`androplay_core::ThemeConfig`] into `egui::Visuals` and `egui::Style`.

use androplay_core::ThemeConfig;
use egui::{Color32, FontFamily, FontId, Margin, Rounding, Stroke, Style, TextStyle, Vec2, Visuals};

/// Converts an `[R, G, B, A]` byte array into an [`egui::Color32`].
pub fn rgba_to_color32(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Converts an [`egui::Color32`] back into an `[R, G, B, A]` byte array.
pub fn color32_to_rgba(color: Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}

/// Returns high-contrast foreground text color (`#0A0E14` or `#F5F8FC`) for `bg`.
pub fn contrasting_text(bg: Color32) -> Color32 {
    let luminance =
        0.299 * f32::from(bg.r()) + 0.587 * f32::from(bg.g()) + 0.114 * f32::from(bg.b());
    if luminance > 135.0 {
        Color32::from_rgb(10, 14, 20)
    } else {
        Color32::from_rgb(245, 248, 252)
    }
}

/// Builds an [`egui::Visuals`] configuration from a [`ThemeConfig`].
pub fn build_visuals(theme: &ThemeConfig) -> Visuals {
    let mut visuals = if theme.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    let bg_primary = rgba_to_color32(theme.bg_primary);
    let bg_secondary = rgba_to_color32(theme.bg_secondary);
    let bg_surface = rgba_to_color32(theme.bg_surface);
    let accent = rgba_to_color32(theme.accent);
    let accent_hover = rgba_to_color32(theme.accent_hover);
    let text_primary = rgba_to_color32(theme.text_primary);
    let text_muted = rgba_to_color32(theme.text_muted);

    let radius = theme.border_radius.clamp(0.0, 24.0);
    let rounding = Rounding::same(radius);
    let inner_rounding = Rounding::same((radius * 0.75).max(2.0));

    let border_subtle = Color32::from_rgba_unmultiplied(
        text_muted.r(),
        text_muted.g(),
        text_muted.b(),
        if theme.dark_mode { 52 } else { 70 },
    );

    visuals.dark_mode = theme.dark_mode;
    visuals.override_text_color = Some(text_primary);
    visuals.panel_fill = bg_secondary;
    visuals.window_fill = bg_primary;
    visuals.faint_bg_color = bg_surface;
    visuals.extreme_bg_color = bg_primary;
    visuals.code_bg_color = bg_surface;
    visuals.hyperlink_color = accent;

    visuals.window_rounding = rounding;
    visuals.menu_rounding = inner_rounding;
    visuals.window_stroke = Stroke::new(1.0_f32, border_subtle);

    visuals.selection.bg_fill = accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, contrasting_text(accent));

    visuals.widgets.noninteractive.bg_fill = bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = bg_secondary;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text_primary);
    visuals.widgets.noninteractive.rounding = inner_rounding;

    visuals.widgets.inactive.bg_fill = bg_surface;
    visuals.widgets.inactive.weak_bg_fill = bg_surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text_primary);
    visuals.widgets.inactive.rounding = inner_rounding;

    visuals.widgets.hovered.bg_fill = bg_surface;
    visuals.widgets.hovered.weak_bg_fill = bg_surface;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, accent_hover);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text_primary);
    visuals.widgets.hovered.rounding = inner_rounding;

    visuals.widgets.active.bg_fill = accent;
    visuals.widgets.active.weak_bg_fill = accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, accent_hover);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, contrasting_text(accent));
    visuals.widgets.active.rounding = inner_rounding;

    visuals.widgets.open.bg_fill = bg_surface;
    visuals.widgets.open.weak_bg_fill = bg_surface;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, text_primary);
    visuals.widgets.open.rounding = inner_rounding;

    visuals
}

/// Applies [`ThemeConfig`] visuals, spacing, and scaled typography to `ctx`.
pub fn apply_theme(ctx: &egui::Context, theme: &ThemeConfig) {
    let mut style: Style = (*ctx.style()).clone();
    style.visuals = build_visuals(theme);

    let scale = theme.font_scale.clamp(0.75, 1.75);
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0 * scale, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.5 * scale, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0 * scale, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5 * scale, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(19.0 * scale, FontFamily::Proportional),
    );

    if theme.compact_mode {
        style.spacing.item_spacing = Vec2::new(6.0, 5.0);
        style.spacing.window_margin = Margin::same(8.0);
        style.spacing.button_padding = Vec2::new(9.0, 4.5);
        style.spacing.interact_size = Vec2::new(36.0, 22.0);
    } else {
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.window_margin = Margin::same(12.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size = Vec2::new(40.0, 26.0);
    }

    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_visuals_applies_dark_and_light_palettes() {
        let dark = ThemeConfig::obsidian_neon();
        let dark_vis = build_visuals(&dark);
        assert!(dark_vis.dark_mode);
        assert_eq!(dark_vis.window_fill, rgba_to_color32(dark.bg_primary));
        assert_eq!(dark_vis.panel_fill, rgba_to_color32(dark.bg_secondary));
        assert_eq!(dark_vis.selection.bg_fill, rgba_to_color32(dark.accent));
        assert_eq!(dark_vis.window_rounding, Rounding::same(dark.border_radius));
        assert_eq!(
            dark_vis.widgets.noninteractive.fg_stroke.color,
            rgba_to_color32(dark.text_primary)
        );

        let light = ThemeConfig::clean_light();
        let light_vis = build_visuals(&light);
        assert!(!light_vis.dark_mode);
        assert_eq!(light_vis.window_fill, rgba_to_color32(light.bg_primary));
        assert_eq!(
            light_vis.override_text_color,
            Some(rgba_to_color32(light.text_primary))
        );
    }

    #[test]
    fn contrasting_text_handles_bright_neon_and_dark_surfaces() {
        let neon_green = Color32::from_rgb(0, 229, 163);
        assert_eq!(contrasting_text(neon_green), Color32::from_rgb(10, 14, 20));

        let deep_bg = Color32::from_rgb(16, 22, 32);
        assert_eq!(contrasting_text(deep_bg), Color32::from_rgb(245, 248, 252));
    }

    #[test]
    fn rgba_roundtrips_cleanly() {
        let rgba = [12, 34, 56, 255];
        assert_eq!(color32_to_rgba(rgba_to_color32(rgba)), rgba);
    }
}
