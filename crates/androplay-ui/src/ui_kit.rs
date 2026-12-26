//! Reusable UI primitives, telemetry widgets, and procedural icon generator for AndroPlay.

use androplay_core::ThemeConfig;
use egui::{
    Color32, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response, RichText, Rounding, Sense,
    Shape, Stroke, Ui, Vec2,
};

use crate::theme_apply::{card_radius, contrasting_text, rgba_to_color32, widget_radius};

/// Embedded AndroPlay PNG logo bytes (`assets/logo.png`).
pub const LOGO_PNG_BYTES: &[u8] = include_bytes!("../../../assets/logo.png");

/// Loads the embedded AndroPlay logo as a 64x64 RGBA [`egui::IconData`] for the OS window/taskbar.
pub fn generate_app_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    if let Ok(img) = image::load_from_memory(LOGO_PNG_BYTES) {
        let resized = img
            .resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        return egui::IconData {
            rgba: resized.into_raw(),
            width: SIZE,
            height: SIZE,
        };
    }

    egui::IconData {
        rgba: vec![0u8; (SIZE * SIZE * 4) as usize],
        width: SIZE,
        height: SIZE,
    }
}

/// Loads the embedded AndroPlay logo as an [`egui::TextureHandle`] for rendering inside the UI.
pub fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(LOGO_PNG_BYTES).ok()?;
    let resized = img
        .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [resized.width() as usize, resized.height() as usize],
        resized.as_raw(),
    );
    Some(ctx.load_texture("androplay_logo", color_image, egui::TextureOptions::LINEAR))
}

/// Returns an elevated surface card [`egui::Frame`] with a crisp 1.0px border
/// (or 1.5px `accent` border when `selected`).
pub fn card_frame(theme: &ThemeConfig, selected: bool) -> Frame {
    let surface = rgba_to_color32(theme.bg_surface);
    let accent = rgba_to_color32(theme.accent);
    let muted = rgba_to_color32(theme.text_muted);

    let border = if selected {
        Stroke::new(1.5_f32, accent)
    } else {
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(
                muted.r(),
                muted.g(),
                muted.b(),
                if theme.dark_mode { 55 } else { 75 },
            ),
        )
    };

    Frame::none()
        .fill(surface)
        .stroke(border)
        .rounding(Rounding::same(card_radius(theme)))
        .inner_margin(Margin::symmetric(14.0, 12.0))
}

/// Renders a high-contrast primary action button filled with `theme.accent`
/// and bold foreground text computed via [`contrasting_text`].
pub fn accent_button(ui: &mut Ui, theme: &ThemeConfig, label: &str) -> Response {
    let accent = rgba_to_color32(theme.accent);
    let fg = contrasting_text(accent);
    let rounding = Rounding::same(widget_radius(theme));
    let btn = egui::Button::new(RichText::new(label).color(fg).strong())
        .fill(accent)
        .stroke(Stroke::new(1.0_f32, rgba_to_color32(theme.accent_hover)))
        .rounding(rounding);
    ui.add(btn)
}

/// Renders a compact monospace status pill badge.
pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32, filled: bool) {
    status_badge(ui, "", text, color, filled);
}

/// Renders a status badge combining an explicit glyph, text label, and color with a `4px` radius.
pub fn status_badge(ui: &mut Ui, glyph: &str, label: &str, color: Color32, filled: bool) {
    let (fill, stroke_col, text_col) = if filled {
        (color, color, contrasting_text(color))
    } else {
        (
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28),
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 170),
            color,
        )
    };

    let content = if glyph.is_empty() {
        label.to_string()
    } else {
        format!("{glyph} {label}")
    };

    Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_col))
        .rounding(Rounding::same(4.0))
        .inner_margin(Margin::symmetric(7.0, 2.5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(content)
                    .font(FontId::new(11.0, FontFamily::Monospace))
                    .color(text_col)
                    .strong(),
            );
        });
}

/// Renders a clean H1 page title and muted subtitle without bracketed tags.
pub fn page_header(ui: &mut Ui, theme: &ThemeConfig, title: &str, subtitle: &str) {
    let primary = rgba_to_color32(theme.text_primary);
    let muted = rgba_to_color32(theme.text_muted);
    let scale = theme.font_scale.clamp(0.75, 1.75);

    ui.vertical(|ui| {
        ui.label(
            RichText::new(title)
                .size(21.0 * scale)
                .color(primary)
                .strong(),
        );
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).size(12.5 * scale).color(muted));
        }
    });
}

/// Renders an elevated metric tile with an uppercase muted label and a crisp monospace/semibold value.
pub fn metric_tile(
    ui: &mut Ui,
    theme: &ThemeConfig,
    label: &str,
    value: &str,
    accent_color: Option<Color32>,
) {
    let bg = rgba_to_color32(theme.bg_primary);
    let primary = rgba_to_color32(theme.text_primary);
    let muted = rgba_to_color32(theme.text_muted);
    let value_color = accent_color.unwrap_or(primary);

    Frame::none()
        .fill(bg)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(
                muted.r(),
                muted.g(),
                muted.b(),
                if theme.dark_mode { 48 } else { 68 },
            ),
        ))
        .rounding(Rounding::same(widget_radius(theme)))
        .inner_margin(Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(label.to_uppercase())
                        .font(FontId::new(10.0, FontFamily::Monospace))
                        .color(muted)
                        .strong(),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(value)
                        .font(FontId::new(14.0, FontFamily::Monospace))
                        .color(value_color)
                        .strong(),
                );
            });
        });
}

/// Renders a single selectable option inside a segmented pill control.
pub fn segmented_pill(ui: &mut Ui, theme: &ThemeConfig, selected: bool, label: &str) -> Response {
    let accent = rgba_to_color32(theme.accent);
    let surface = rgba_to_color32(theme.bg_primary);
    let muted = rgba_to_color32(theme.text_muted);

    let (fill, border, text_col) = if selected {
        (accent, accent, contrasting_text(accent))
    } else {
        (
            surface,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 70),
            muted,
        )
    };

    let btn = egui::Button::new(
        RichText::new(label)
            .font(FontId::new(11.5, FontFamily::Monospace))
            .color(text_col)
            .strong(),
    )
    .fill(fill)
    .stroke(Stroke::new(1.0_f32, border))
    .rounding(Rounding::same(widget_radius(theme)));

    ui.add(btn)
}

/// Renders a monospace `[TAG]` in the theme's accent color followed by a bold section title.
pub fn section_header(ui: &mut Ui, theme: &ThemeConfig, tag: &str, title: &str) {
    let accent = rgba_to_color32(theme.accent);
    let primary = rgba_to_color32(theme.text_primary);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("[{tag}]"))
                .font(FontId::new(12.0, FontFamily::Monospace))
                .color(accent)
                .strong(),
        );
        ui.label(RichText::new(title).size(15.0).color(primary).strong());
    });
}

/// Draws a smooth polyline sparkline with a translucent area fill inside the available width.
pub fn sparkline(ui: &mut Ui, values: &[f32], color: Color32, height: f32, max_val: f32) {
    let width = ui.available_width().max(48.0);
    let (rect, _resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(
        rect,
        Rounding::same(3.0),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 14),
    );
    painter.rect_stroke(
        rect,
        Rounding::same(3.0),
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 50),
        ),
    );

    if values.len() < 2 || max_val <= 0.0 {
        return;
    }

    let inner = rect.shrink2(Vec2::new(2.0, 2.0));
    let count = values.len();
    let step_x = inner.width() / (count - 1) as f32;

    let mut points = Vec::with_capacity(count);
    for (i, &val) in values.iter().enumerate() {
        let norm = (val / max_val).clamp(0.0, 1.0);
        let x = inner.left() + i as f32 * step_x;
        let y = inner.bottom() - norm * inner.height();
        points.push(Pos2::new(x, y));
    }

    let mut fill_poly = Vec::with_capacity(count + 2);
    fill_poly.push(Pos2::new(inner.left(), inner.bottom()));
    fill_poly.extend_from_slice(&points);
    fill_poly.push(Pos2::new(inner.right(), inner.bottom()));

    painter.add(Shape::convex_polygon(
        fill_poly,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36),
        Stroke::NONE,
    ));
    painter.add(Shape::line(points, Stroke::new(1.5_f32, color)));
}

/// Computes a 64-bit CPU affinity bitmask selecting P-core logical threads on hybrid CPUs
/// (where `P = logical_cores - physical_cores` SMT threads come first) or all logical cores
/// on uniform architectures.
pub fn p_core_mask(physical_cores: usize, logical_cores: usize) -> u64 {
    let logical = logical_cores.clamp(1, 64);
    let physical = physical_cores.clamp(1, logical);
    let p_threads = if logical > physical {
        (2 * (logical - physical)).clamp(1, logical)
    } else {
        logical
    };
    if p_threads >= 64 {
        u64::MAX
    } else {
        (1u64 << p_threads) - 1
    }
}

/// Interactive clickable grid of CPU core chips (`C0`..`C{N-1}`) to toggle individual
/// cores in a Windows CPU affinity bitmask.
pub fn core_affinity_grid(
    ui: &mut Ui,
    theme: &ThemeConfig,
    logical_cores: usize,
    mask: &mut u64,
) {
    let total = logical_cores.clamp(1, 64);
    let accent = rgba_to_color32(theme.accent);
    let surface = rgba_to_color32(theme.bg_primary);
    let muted = rgba_to_color32(theme.text_muted);

    let cols = 8usize;
    egui::Grid::new("core_affinity_chips_grid")
        .spacing([5.0, 5.0])
        .show(ui, |ui| {
            for idx in 0..total {
                let bit = 1u64 << idx;
                let active = (*mask & bit) != 0;

                let (fill, border, text_col) = if active {
                    (accent, accent, contrasting_text(accent))
                } else {
                    (
                        surface,
                        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 70),
                        muted,
                    )
                };

                let chip = egui::Button::new(
                    RichText::new(format!("C{idx}"))
                        .font(FontId::new(11.0, FontFamily::Monospace))
                        .color(text_col)
                        .strong(),
                )
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, border))
                .rounding(Rounding::same(4.0))
                .min_size(Vec2::new(38.0, 24.0));

                if ui.add(chip).clicked() {
                    let toggled = *mask ^ bit;
                    // Keep at least one core enabled so the affinity mask stays valid.
                    if toggled != 0 {
                        *mask = toggled;
                    }
                }

                if (idx + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
}

/// Formats a compact single-line GPU name for HUD pills.
pub fn compact_gpu_label(gpu_name: &str) -> String {
    let cleaned = gpu_name
        .replace("NVIDIA GeForce ", "")
        .replace("AMD Radeon ", "")
        .replace("Intel(R) ", "");
    let trimmed = cleaned.trim();
    if trimmed.len() > 24 {
        format!("{}…", &trimmed[..23])
    } else {
        trimmed.to_string()
    }
}

/// Helper to draw a subtle 1px horizontal divider inside cards.
pub fn subtle_divider(ui: &mut Ui, theme: &ThemeConfig) {
    let muted = rgba_to_color32(theme.text_muted);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 40),
        ),
    );
}

/// Vector icon variants for the left navigation rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavIcon {
    /// Monitor / VM instances icon.
    Monitor,
    /// Tuning sliders icon.
    Sliders,
    /// GPU / graphics chip icon.
    Gpu,
    /// Gamepad / keymapper icon.
    Gamepad,
    /// Color palette / themes icon.
    Palette,
    /// User / Google accounts icon.
    User,
    /// Storefront / package repository icon.
    Store,
    /// Terminal `>_` / runtimes & logs icon.
    Terminal,
}

/// Draws a crisp 14×14 vector navigation icon inside `rect` using `egui::Painter`.
pub fn draw_nav_icon(painter: &egui::Painter, rect: Rect, icon: NavIcon, color: Color32) {
    let c = rect.center();
    let s = (rect.width().min(rect.height()) / 14.0).max(0.5);
    let stroke = Stroke::new(1.35 * s, color);

    match icon {
        NavIcon::Monitor => {
            let screen = Rect::from_center_size(
                Pos2::new(c.x, c.y - 1.2 * s),
                Vec2::new(11.5 * s, 8.0 * s),
            );
            painter.rect_stroke(screen, Rounding::same(1.5 * s), stroke);
            // Stand stem + base
            painter.line_segment(
                [
                    Pos2::new(c.x, screen.bottom()),
                    Pos2::new(c.x, screen.bottom() + 2.2 * s),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - 3.2 * s, screen.bottom() + 2.4 * s),
                    Pos2::new(c.x + 3.2 * s, screen.bottom() + 2.4 * s),
                ],
                stroke,
            );
        }
        NavIcon::Sliders => {
            let left = c.x - 5.5 * s;
            let right = c.x + 5.5 * s;
            for (dy, knob_t) in [(-3.6, 0.30), (0.0, 0.72), (3.6, 0.45)] {
                let y = c.y + dy * s;
                painter.line_segment([Pos2::new(left, y), Pos2::new(right, y)], stroke);
                let kx = left + (right - left) * knob_t;
                painter.circle_filled(Pos2::new(kx, y), 1.6 * s, color);
            }
        }
        NavIcon::Gamepad => {
            let body = Rect::from_center_size(c, Vec2::new(12.0 * s, 7.6 * s));
            painter.rect_stroke(body, Rounding::same(3.2 * s), stroke);
            // D-pad cross on left
            let dx = c.x - 3.0 * s;
            painter.line_segment(
                [Pos2::new(dx - 1.6 * s, c.y), Pos2::new(dx + 1.6 * s, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(dx, c.y - 1.6 * s), Pos2::new(dx, c.y + 1.6 * s)],
                stroke,
            );
            // Action buttons on right
            painter.circle_filled(Pos2::new(c.x + 2.4 * s, c.y - 1.0 * s), 1.0 * s, color);
            painter.circle_filled(Pos2::new(c.x + 4.0 * s, c.y + 1.0 * s), 1.0 * s, color);
        }
        NavIcon::Palette => {
            painter.circle_stroke(c, 5.6 * s, stroke);
            painter.circle_filled(Pos2::new(c.x - 2.2 * s, c.y - 1.8 * s), 1.1 * s, color);
            painter.circle_filled(Pos2::new(c.x + 1.8 * s, c.y - 2.2 * s), 1.1 * s, color);
            painter.circle_filled(Pos2::new(c.x + 2.6 * s, c.y + 1.2 * s), 1.1 * s, color);
            painter.circle_stroke(Pos2::new(c.x - 1.6 * s, c.y + 2.2 * s), 1.2 * s, stroke);
        }
        NavIcon::User => {
            // Head
            painter.circle_stroke(Pos2::new(c.x, c.y - 2.6 * s), 2.4 * s, stroke);
            // Shoulders arc
            let mut arc = Vec::with_capacity(9);
            for i in 0..=8 {
                let t = std::f32::consts::PI * (i as f32 / 8.0);
                let x = c.x - 4.8 * s * t.cos();
                let y = c.y + 4.8 * s - 3.3 * s * t.sin();
                arc.push(Pos2::new(x, y));
            }
            painter.add(Shape::line(arc, stroke));
        }
        NavIcon::Store => {
            // Storefront awning
            let awning = Rect::from_center_size(
                Pos2::new(c.x, c.y - 3.2 * s),
                Vec2::new(11.6 * s, 2.8 * s),
            );
            painter.rect_stroke(awning, Rounding::same(1.0 * s), stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - 1.8 * s, awning.top()),
                    Pos2::new(c.x - 1.8 * s, awning.bottom()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + 1.8 * s, awning.top()),
                    Pos2::new(c.x + 1.8 * s, awning.bottom()),
                ],
                stroke,
            );
            // Store body & doorway
            let body = Rect::from_min_max(
                Pos2::new(c.x - 5.0 * s, awning.bottom()),
                Pos2::new(c.x + 5.0 * s, c.y + 5.2 * s),
            );
            painter.rect_stroke(body, Rounding::same(1.0 * s), stroke);
            let door = Rect::from_min_max(
                Pos2::new(c.x - 1.6 * s, c.y + 1.2 * s),
                Pos2::new(c.x + 1.6 * s, body.bottom()),
            );
            painter.rect_stroke(door, Rounding::same(0.5 * s), stroke);
        }
        NavIcon::Terminal => {
            let box_rect = Rect::from_center_size(c, Vec2::new(12.0 * s, 9.5 * s));
            painter.rect_stroke(box_rect, Rounding::same(1.8 * s), stroke);
            // '>' chevron
            let gx = c.x - 3.6 * s;
            painter.line_segment(
                [
                    Pos2::new(gx, c.y - 2.0 * s),
                    Pos2::new(gx + 2.4 * s, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(gx + 2.4 * s, c.y),
                    Pos2::new(gx, c.y + 2.0 * s),
                ],
                stroke,
            );
            // '_' cursor
            painter.line_segment(
                [
                    Pos2::new(c.x + 0.4 * s, c.y + 2.0 * s),
                    Pos2::new(c.x + 3.6 * s, c.y + 2.0 * s),
                ],
                stroke,
            );
        }
        NavIcon::Gpu => {
            // GPU chip / card body
            let chip = Rect::from_center_size(c, Vec2::new(9.2 * s, 9.2 * s));
            painter.rect_stroke(chip, Rounding::same(1.6 * s), stroke);
            // Inner GPU core / fan circle
            painter.circle_stroke(c, 2.3 * s, stroke);
            // Top & bottom chip pins
            for dx in [-2.6, 0.0, 2.6] {
                let x = c.x + dx * s;
                painter.line_segment(
                    [Pos2::new(x, chip.top() - 1.9 * s), Pos2::new(x, chip.top())],
                    stroke,
                );
                painter.line_segment(
                    [
                        Pos2::new(x, chip.bottom()),
                        Pos2::new(x, chip.bottom() + 1.9 * s),
                    ],
                    stroke,
                );
            }
            // Left & right chip pins
            for dy in [-2.2, 2.2] {
                let y = c.y + dy * s;
                painter.line_segment(
                    [Pos2::new(chip.left() - 1.9 * s, y), Pos2::new(chip.left(), y)],
                    stroke,
                );
                painter.line_segment(
                    [
                        Pos2::new(chip.right(), y),
                        Pos2::new(chip.right() + 1.9 * s, y),
                    ],
                    stroke,
                );
            }
        }
    }
}

/// Paints a subtle outer accent glow around `rect` when `selected` is `true`.
pub fn paint_card_glow(ui: &Ui, rect: Rect, theme: &ThemeConfig, selected: bool) {
    if !selected {
        return;
    }
    let accent = rgba_to_color32(theme.accent);
    let rounding = Rounding::same(card_radius(theme) + 2.0);
    let glow_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 42);
    ui.painter()
        .rect_stroke(rect.expand(1.5), rounding, Stroke::new(3.5_f32, glow_col));
}

/// Computes the phone silhouette frame size `(width, height)` for portrait or landscape.
pub fn phone_preview_size(portrait: bool) -> Vec2 {
    if portrait {
        Vec2::new(56.0, 94.0)
    } else {
        Vec2::new(82.0, 54.0)
    }
}

/// Draws a crisp vector phone silhouette preview (rounded bezel, speaker/camera notch,
/// status bar, app grid, and glowing accent border when `selected` or `running`).
pub fn phone_silhouette_preview(
    ui: &mut Ui,
    theme: &ThemeConfig,
    portrait: bool,
    selected: bool,
    running: bool,
) -> egui::Response {
    let size = phone_preview_size(portrait);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect.expand(4.0));

    let bg_primary = rgba_to_color32(theme.bg_primary);
    let bg_surface = rgba_to_color32(theme.bg_surface);
    let accent = rgba_to_color32(theme.accent);
    let muted = rgba_to_color32(theme.text_muted);

    let border_color = if running {
        Color32::from_rgb(46, 213, 115)
    } else if selected {
        accent
    } else {
        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 110)
    };

    if selected || running {
        let glow = Color32::from_rgba_unmultiplied(
            border_color.r(),
            border_color.g(),
            border_color.b(),
            48,
        );
        painter.rect_stroke(
            rect.expand(1.5),
            Rounding::same(10.0),
            Stroke::new(3.0_f32, glow),
        );
    }

    // Outer phone bezel
    painter.rect_filled(rect, Rounding::same(8.5), bg_primary);
    painter.rect_stroke(rect, Rounding::same(8.5), Stroke::new(1.5_f32, border_color));

    // Inner screen
    let screen = rect.shrink(3.5);
    painter.rect_filled(screen, Rounding::same(5.5), bg_surface);

    // Speaker / camera notch
    let notch = Rect::from_center_size(
        Pos2::new(screen.center().x, screen.top() + 3.0),
        Vec2::new(14.0, 3.0),
    );
    painter.rect_filled(notch, Rounding::same(1.5), bg_primary);
    painter.circle_filled(
        Pos2::new(notch.right() - 2.5, notch.center().y),
        1.0,
        border_color,
    );

    // Status bar ticks
    let status_y = screen.top() + 7.5;
    painter.line_segment(
        [
            Pos2::new(screen.left() + 4.0, status_y),
            Pos2::new(screen.left() + 11.0, status_y),
        ],
        Stroke::new(1.0_f32, muted),
    );
    painter.line_segment(
        [
            Pos2::new(screen.right() - 10.0, status_y),
            Pos2::new(screen.right() - 4.0, status_y),
        ],
        Stroke::new(1.0_f32, border_color),
    );

    // App grid
    let (cols, rows) = if portrait { (3, 3) } else { (4, 2) };
    let grid_top = screen.top() + 12.0;
    let grid_rect = Rect::from_min_max(
        Pos2::new(screen.left() + 5.0, grid_top),
        Pos2::new(screen.right() - 5.0, screen.bottom() - 6.0),
    );
    let cell_w = grid_rect.width() / cols as f32;
    let cell_h = grid_rect.height() / rows as f32;
    let icon_size = (cell_w.min(cell_h) * 0.68).max(4.0);

    for r in 0..rows {
        for c_idx in 0..cols {
            let cx = grid_rect.left() + (c_idx as f32 + 0.5) * cell_w;
            let cy = grid_rect.top() + (r as f32 + 0.5) * cell_h;
            let icon_rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::splat(icon_size));
            let is_highlight = (r == 0 && c_idx == 0) || (r == 1 && c_idx == 1);
            let icon_col = if is_highlight {
                Color32::from_rgba_unmultiplied(border_color.r(), border_color.g(), border_color.b(), 190)
            } else {
                Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 70)
            };
            painter.rect_filled(icon_rect, Rounding::same(2.0), icon_col);
        }
    }

    // Bottom home indicator pill
    let home_w = (screen.width() * 0.36).max(10.0);
    painter.line_segment(
        [
            Pos2::new(screen.center().x - home_w * 0.5, screen.bottom() - 2.5),
            Pos2::new(screen.center().x + home_w * 0.5, screen.bottom() - 2.5),
        ],
        Stroke::new(1.3_f32, muted),
    );

    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_app_icon_has_expected_dimensions_and_colors() {
        let icon = generate_app_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);

        let has_neon = icon
            .rgba
            .chunks_exact(4)
            .any(|px| px[1] > 150 && px[1] > px[0].saturating_add(40) && px[3] > 128);
        let has_dark = icon
            .rgba
            .chunks_exact(4)
            .any(|px| px[0] < 35 && px[1] < 35 && px[2] < 45 && px[3] > 200);

        assert!(has_neon, "icon must contain neon green-teal pixels");
        assert!(has_dark, "icon must contain dark inner badge pixels");
    }

    #[test]
    fn compact_gpu_label_strips_vendor_prefix() {
        assert_eq!(
            compact_gpu_label("NVIDIA GeForce RTX 3080"),
            "RTX 3080"
        );
    }

    #[test]
    fn phone_preview_size_respects_orientation() {
        let portrait = phone_preview_size(true);
        let landscape = phone_preview_size(false);
        assert!(portrait.y > portrait.x);
        assert!(landscape.x > landscape.y);
    }

    #[test]
    fn p_core_mask_handles_hybrid_and_uniform_topologies() {
        // Hybrid 13700K: 16 physical (8P+8E), 24 logical (16 P-threads + 8 E-threads)
        assert_eq!(p_core_mask(16, 24), 0x0000_FFFF);
        // Hybrid 12600K: 10 physical (6P+4E), 16 logical (12 P-threads + 4 E-threads)
        assert_eq!(p_core_mask(10, 16), 0x0000_0FFF);
        // Uniform SMT 8C/16T
        assert_eq!(p_core_mask(8, 16), 0x0000_FFFF);
        // Uniform non-SMT 8C/8T
        assert_eq!(p_core_mask(8, 8), 0x0000_00FF);
        // 64-core boundary without shift overflow
        assert_eq!(p_core_mask(64, 64), u64::MAX);
        // Degenerate zero inputs
        assert_eq!(p_core_mask(0, 0), 0x1);
    }
}
