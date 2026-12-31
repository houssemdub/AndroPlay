//! Converts [`androplay_core::ThemeConfig`] into `egui::Visuals`, `egui::Style`, and native fonts.

use std::path::Path;
use std::sync::Arc;

use androplay_core::{AppearanceMode, ThemeConfig};
use androplay_platform::detect_windows_dark_mode;
use egui::{
    Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Rounding, Stroke, Style,
    TextStyle, Vec2, Visuals,
};

const FIGTREE_FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Figtree-Variable.ttf");
const GEIST_MONO_FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/GeistMono-Variable.ttf");

const PROPORTIONAL_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\SegUIVar.ttf",
    r"C:\Windows\Fonts\segoeui.ttf",
];
const MONOSPACE_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\CascadiaMono.ttf",
    r"C:\Windows\Fonts\consola.ttf",
];

/// Returns the clamped outer card corner radius for `theme` (square `0.0` px in ArtCraft style).
pub fn card_radius(theme: &ThemeConfig) -> f32 {
    let _ = theme;
    0.0
}

/// Returns the widget/button corner radius (square `0.0` px in ArtCraft style).
#[allow(dead_code)]
pub fn widget_radius(theme: &ThemeConfig) -> f32 {
    let _ = theme;
    0.0
}

/// Installs the embedded ArtCraft typography (`Figtree` + `GeistMono`) with native Windows fallbacks.
pub fn install_native_fonts(ctx: &egui::Context) {
    let mut fonts =
        build_native_font_definitions(PROPORTIONAL_FONT_CANDIDATES, MONOSPACE_FONT_CANDIDATES);
    fonts.font_data.insert(
        "figtree".to_owned(),
        Arc::new(FontData::from_static(FIGTREE_FONT_BYTES)),
    );
    fonts.font_data.insert(
        "geist_mono".to_owned(),
        Arc::new(FontData::from_static(GEIST_MONO_FONT_BYTES)),
    );
    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        list.insert(0, "figtree".to_owned());
    }
    if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
        list.insert(0, "geist_mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

fn build_native_font_definitions(
    proportional_candidates: &[&str],
    monospace_candidates: &[&str],
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    prepend_first_available_font(
        &mut fonts,
        FontFamily::Proportional,
        "native_proportional",
        proportional_candidates,
    );
    prepend_first_available_font(
        &mut fonts,
        FontFamily::Monospace,
        "native_monospace",
        monospace_candidates,
    );
    fonts
}

fn prepend_first_available_font(
    fonts: &mut FontDefinitions,
    family: FontFamily,
    font_key: &str,
    candidates: &[&str],
) {
    for candidate in candidates {
        let path = Path::new(candidate);
        if !path.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        if !is_valid_font_header(&bytes) {
            continue;
        }
        fonts
            .font_data
            .insert(font_key.to_owned(), Arc::new(FontData::from_owned(bytes)));
        if let Some(list) = fonts.families.get_mut(&family) {
            list.insert(0, font_key.to_owned());
        }
        break;
    }
}

fn is_valid_font_header(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    matches!(
        &bytes[..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"ttcf" | b"true"
    )
}

/// Converts an `[R, G, B, A]` byte array into an [`egui::Color32`].
pub fn rgba_to_color32(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Converts an [`egui::Color32`] back into an `[R, G, B, A]` byte array.
#[allow(dead_code)]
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

/// Resolved neutral graphite (dark) or clean light color palette tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Window background (`#1B1C1F` in dark mode).
    pub bg: Color32,
    /// Panels, cards, and menus (`#25272B` in dark mode).
    pub surface: Color32,
    /// Hover and selected rows (`#2F3237` in dark mode).
    pub raised: Color32,
    /// Input borders and slider rails (`#7D828C`).
    pub outline: Color32,
    /// Primary foreground text (`#ECEDEF` in dark mode).
    pub text: Color32,
    /// Secondary/muted text (`#A9ADB5` in dark mode).
    pub muted: Color32,
    /// Focus ring and selection highlight (`#8AB0FF` in dark mode).
    pub focus: Color32,
}

/// Extended ArtCraft Launcher surface, border, and accent tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtCraftTokens {
    /// Top header bar fill (`#111216` dark / `#FFFFFF` light).
    pub top_bar: Color32,
    /// Sunken wells, inputs, badges, and nav rail (`#161920` dark / `#F7F8FA` light).
    pub sunken: Color32,
    /// Toolbar/control fill (`#1B1F27` dark / `#F7F8FA` light).
    pub control: Color32,
    /// Hover fill (`#222733` dark / `#EEF1F6` light).
    pub hover: Color32,
    /// Strong border on buttons/dialogs (`#404957` dark / `#C9D0DD` light).
    pub line_strong: Color32,
    /// Hovered control border (`#525D70` dark / `#AEB7C8` light).
    pub hover_border: Color32,
    /// Active segment / tab fill (`#1E222D` dark / `#FFFFFF` light).
    pub segment_selected: Color32,
    /// Brand accent indicator (`#5468FF` dark / `#3B55E6` light).
    pub accent: Color32,
    /// High-contrast solid primary CTA fill (`#4F5EFF` dark / `#3B55E6` light).
    pub accent_fill: Color32,
    /// Faint text / footer meta (`#7D8390` dark / `#6D717E` light).
    pub faint: Color32,
    /// Divider hairline (`#222630` dark / `#E7EBFA` light).
    pub divider: Color32,
}

/// Returns the ArtCraft Launcher token set for `theme.dark_mode`.
pub fn artcraft(theme: &ThemeConfig) -> ArtCraftTokens {
    if theme.dark_mode {
        ArtCraftTokens {
            top_bar: Color32::from_rgb(0x11, 0x12, 0x16),
            sunken: Color32::from_rgb(0x16, 0x19, 0x20),
            control: Color32::from_rgb(0x1B, 0x1F, 0x27),
            hover: Color32::from_rgb(0x22, 0x27, 0x33),
            line_strong: Color32::from_rgb(0x40, 0x49, 0x57),
            hover_border: Color32::from_rgb(0x52, 0x5D, 0x70),
            segment_selected: Color32::from_rgb(0x1E, 0x22, 0x2D),
            accent: Color32::from_rgb(0x54, 0x68, 0xFF),
            accent_fill: Color32::from_rgb(0x4F, 0x5E, 0xFF),
            faint: Color32::from_rgb(0x7D, 0x83, 0x90),
            divider: Color32::from_rgb(0x22, 0x26, 0x30),
        }
    } else {
        ArtCraftTokens {
            top_bar: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            sunken: Color32::from_rgb(0xF7, 0xF8, 0xFA),
            control: Color32::from_rgb(0xF7, 0xF8, 0xFA),
            hover: Color32::from_rgb(0xEE, 0xF1, 0xF6),
            line_strong: Color32::from_rgb(0xC9, 0xD0, 0xDD),
            hover_border: Color32::from_rgb(0xAE, 0xB7, 0xC8),
            segment_selected: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            accent: Color32::from_rgb(0x3B, 0x55, 0xE6),
            accent_fill: Color32::from_rgb(0x3B, 0x55, 0xE6),
            faint: Color32::from_rgb(0x6D, 0x71, 0x7E),
            divider: Color32::from_rgb(0xE7, 0xEB, 0xF1),
        }
    }
}

/// Returns the active [`Palette`] for `theme.dark_mode` (ArtCraft Launcher palette).
pub fn palette(theme: &ThemeConfig) -> Palette {
    if theme.dark_mode {
        Palette {
            bg: Color32::from_rgb(0x0D, 0x0E, 0x11),
            surface: Color32::from_rgb(0x14, 0x16, 0x1B),
            raised: Color32::from_rgb(0x1B, 0x1F, 0x27),
            outline: Color32::from_rgb(0x2B, 0x30, 0x39),
            text: Color32::from_rgb(0xF2, 0xF3, 0xF5),
            muted: Color32::from_rgb(0xA0, 0xA3, 0xAC),
            focus: Color32::from_rgb(0x8E, 0xA2, 0xFF),
        }
    } else {
        Palette {
            bg: Color32::from_rgb(0xF5, 0xF6, 0xF8),
            surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            raised: Color32::from_rgb(0xEE, 0xF1, 0xF6),
            outline: Color32::from_rgb(0xD3, 0xD8, 0xE2),
            text: Color32::from_rgb(0x1A, 0x1D, 0x24),
            muted: Color32::from_rgb(0x5B, 0x5F, 0x69),
            focus: Color32::from_rgb(0x3B, 0x55, 0xE6),
        }
    }
}

/// Contrast-aware semantic status colors for Dark and Light themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticColors {
    /// Positive / running / ready state color.
    pub running: Color32,
    /// Warning / caution / mismatch notice color.
    pub warn: Color32,
    /// Error / failure / destructive action color.
    pub danger: Color32,
    /// Informational / active focus accent color.
    pub focus: Color32,
}

/// Returns WCAG-compliant [`SemanticColors`] for `theme.dark_mode`.
pub fn semantic(theme: &ThemeConfig) -> SemanticColors {
    semantic_for_dark_mode(theme.dark_mode)
}

/// Returns [`SemanticColors`] for the given `dark_mode` boolean (ArtCraft Launcher semantics).
pub const fn semantic_for_dark_mode(dark_mode: bool) -> SemanticColors {
    if dark_mode {
        SemanticColors {
            running: Color32::from_rgb(0x3F, 0xD6, 0xB8),
            warn: Color32::from_rgb(0xFF, 0xBE, 0x4F),
            danger: Color32::from_rgb(0xF5, 0x8F, 0x99),
            focus: Color32::from_rgb(0x8E, 0xA2, 0xFF),
        }
    } else {
        SemanticColors {
            running: Color32::from_rgb(0x0A, 0x75, 0x63),
            warn: Color32::from_rgb(0x9A, 0x61, 0x00),
            danger: Color32::from_rgb(0xB4, 0x23, 0x35),
            focus: Color32::from_rgb(0x2A, 0x44, 0xB8),
        }
    }
}

/// Resolves the [`ThemeConfig`] for an [`AppearanceMode`], probing the Windows
/// `AppsUseLightTheme` preference when `mode == AppearanceMode::System`.
pub fn resolve_theme_for_appearance(mode: AppearanceMode) -> ThemeConfig {
    match mode {
        AppearanceMode::Light => ThemeConfig::clean_light(),
        AppearanceMode::Dark => ThemeConfig::graphite(),
        AppearanceMode::System => {
            if detect_windows_dark_mode() {
                ThemeConfig::graphite()
            } else {
                ThemeConfig::clean_light()
            }
        }
    }
}

/// Builds an [`egui::Visuals`] configuration from a [`ThemeConfig`].
pub fn build_visuals(theme: &ThemeConfig) -> Visuals {
    let mut visuals = if theme.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    let pal = palette(theme);
    let ac = artcraft(theme);
    let widget_rounding = Rounding::ZERO;
    let rail_fill = ac.sunken;
    let subtle_border = pal.outline;

    visuals.dark_mode = theme.dark_mode;
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = pal.surface;
    visuals.window_fill = pal.bg;
    visuals.faint_bg_color = ac.sunken;
    visuals.extreme_bg_color = pal.bg;
    visuals.code_bg_color = ac.sunken;
    visuals.hyperlink_color = pal.focus;
    visuals.slider_trailing_fill = true;

    visuals.window_rounding = Rounding::ZERO;
    visuals.menu_rounding = widget_rounding;
    visuals.window_stroke = Stroke::new(1.0_f32, ac.line_strong);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 8.0),
        blur: 24.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if theme.dark_mode { 140 } else { 36 }),
    };

    visuals.selection.bg_fill = ac.accent_fill.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.focus);

    visuals.widgets.noninteractive.bg_fill = pal.surface;
    visuals.widgets.noninteractive.weak_bg_fill = pal.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, subtle_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.noninteractive.rounding = widget_rounding;

    visuals.widgets.inactive.bg_fill = rail_fill;
    visuals.widgets.inactive.weak_bg_fill = ac.control;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, ac.line_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.inactive.rounding = widget_rounding;

    visuals.widgets.hovered.bg_fill = ac.hover;
    visuals.widgets.hovered.weak_bg_fill = ac.hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ac.hover_border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.hovered.rounding = widget_rounding;

    visuals.widgets.active.bg_fill = pal.raised;
    visuals.widgets.active.weak_bg_fill = pal.raised;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, pal.focus);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.active.rounding = widget_rounding;

    visuals.widgets.open.bg_fill = ac.segment_selected;
    visuals.widgets.open.weak_bg_fill = ac.segment_selected;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.focus);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.open.rounding = widget_rounding;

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

    style.spacing.scroll = egui::style::ScrollStyle {
        floating: false,
        bar_width: 4.0,
        handle_min_length: 28.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 3.0,
        ..Default::default()
    };

    ctx.set_theme(if theme.dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style.clone());
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_visuals_applies_dark_and_light_palettes() {
        let dark = ThemeConfig::graphite();
        let dark_vis = build_visuals(&dark);
        let dark_pal = palette(&dark);
        assert!(dark_vis.dark_mode);
        assert!(dark_vis.slider_trailing_fill);
        assert_eq!(dark_vis.window_fill, Color32::from_rgb(0x0D, 0x0E, 0x11));
        assert_eq!(dark_vis.panel_fill, Color32::from_rgb(0x14, 0x16, 0x1B));
        assert_eq!(
            dark_vis.selection.bg_fill,
            artcraft(&dark).accent_fill.gamma_multiply(0.35)
        );
        assert_eq!(
            dark_vis.selection.stroke,
            Stroke::new(1.0_f32, dark_pal.focus)
        );
        assert_eq!(dark_vis.menu_rounding, Rounding::ZERO);
        assert_eq!(
            dark_vis.widgets.inactive.bg_fill,
            Color32::from_rgb(0x16, 0x19, 0x20)
        );

        let light = ThemeConfig::clean_light();
        let light_vis = build_visuals(&light);
        let light_pal = palette(&light);
        assert!(!light_vis.dark_mode);
        assert_eq!(light_vis.window_fill, light_pal.bg);
        assert_eq!(light_vis.override_text_color, Some(light_pal.text));
    }

    #[test]
    fn radius_hierarchy_clamps_cards_and_widgets() {
        let mut theme = ThemeConfig::obsidian_neon();
        theme.border_radius = 0.0;
        assert_eq!(card_radius(&theme), 0.0);
        assert_eq!(widget_radius(&theme), 0.0);

        theme.border_radius = 10.0;
        assert_eq!(card_radius(&theme), 0.0);
        assert_eq!(widget_radius(&theme), 0.0);
    }

    #[test]
    fn install_native_fonts_handles_missing_paths_without_panicking() {
        let missing = &[r"Z:\__nonexistent__\missing_font.ttf"];
        let fonts = build_native_font_definitions(missing, missing);
        assert!(!fonts.font_data.contains_key("native_proportional"));
        assert!(!fonts.font_data.contains_key("native_monospace"));

        let ctx = egui::Context::default();
        install_native_fonts(&ctx);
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

    fn relative_luminance(c: Color32) -> f32 {
        let chan = |v: u8| {
            let s = f32::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * chan(c.r()) + 0.7152 * chan(c.g()) + 0.0722 * chan(c.b())
    }

    fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn semantic_colors_meet_wcag_contrast_in_dark_and_light_modes() {
        for theme in [ThemeConfig::graphite(), ThemeConfig::clean_light()] {
            let pal = palette(&theme);
            let sem = semantic(&theme);
            for c in [sem.running, sem.warn, sem.danger, sem.focus] {
                assert!(
                    wcag_contrast(c, pal.surface) >= 4.5,
                    "semantic color {c:?} failed 4.5:1 on surface {:?} (dark={})",
                    pal.surface,
                    theme.dark_mode
                );
                assert!(
                    wcag_contrast(c, pal.bg) >= 4.5,
                    "semantic color {c:?} failed 4.5:1 on bg {:?} (dark={})",
                    pal.bg,
                    theme.dark_mode
                );
            }
        }
    }

    #[test]
    fn active_widget_visuals_maintain_high_contrast_and_explicit_scrollbars() {
        let theme = ThemeConfig::graphite();
        let pal = palette(&theme);
        let vis = build_visuals(&theme);
        assert_eq!(vis.widgets.active.bg_fill, pal.raised);
        assert_eq!(
            vis.widgets.active.bg_stroke,
            Stroke::new(1.5_f32, pal.focus)
        );
        assert_eq!(vis.widgets.active.fg_stroke, Stroke::new(1.0_f32, pal.text));
        assert!(wcag_contrast(pal.text, pal.raised) >= 4.5);

        let ctx = egui::Context::default();
        apply_theme(&ctx, &theme);
        let style = ctx.style();
        assert!(!style.spacing.scroll.floating);
        assert!((style.spacing.scroll.bar_width - 4.0).abs() < f32::EPSILON);
        assert!((style.spacing.scroll.handle_min_length - 28.0).abs() < f32::EPSILON);
    }

    #[test]
    fn resolve_theme_for_appearance_maps_modes() {
        assert!(!resolve_theme_for_appearance(AppearanceMode::Light).dark_mode);
        assert!(resolve_theme_for_appearance(AppearanceMode::Dark).dark_mode);
        let _ = resolve_theme_for_appearance(AppearanceMode::System);
    }
}
