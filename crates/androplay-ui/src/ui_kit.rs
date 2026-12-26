//! Reusable UI primitives, telemetry widgets, and procedural icon generator for AndroPlay.

use androplay_core::ThemeConfig;
use egui::{
    Color32, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response, RichText, Rounding, Sense,
    Shape, Stroke, Ui, Vec2,
};

use crate::theme_apply::{contrasting_text, rgba_to_color32};

/// Generates a crisp 64x64 RGBA application icon with a dark rounded-hex badge
/// and neon `#00E5A3` play-triangle + circuit border.
pub fn generate_app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let bg_outer = [10u8, 14, 20, 255];
    let bg_inner = [18u8, 25, 36, 255];
    let neon = [0u8, 229, 163, 255];
    let neon_dim = [0u8, 140, 104, 255];

    let center = 31.5_f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5 - center;
            let py = y as f32 + 0.5 - center;

            // Rounded-octagon/hex SDF for crisp badge silhouette
            let ax = px.abs();
            let ay = py.abs();
            let hex_dist = (ax * 0.866 + ay * 0.5).max(ay);
            let corner_dist = ax.max(ay);
            let dist = hex_dist.max(corner_dist * 0.94);

            let idx = (y * SIZE + x) * 4;
            if dist > 29.5 {
                // Transparent outside badge
                continue;
            }

            let mut col = if dist > 26.8 {
                neon
            } else if dist > 24.8 {
                bg_outer
            } else {
                bg_inner
            };

            // Subtle top/bottom circuit ticks on the inner bezel
            if dist >= 22.0 && dist <= 24.8 && (px.abs() < 2.5 || py.abs() < 2.5) {
                col = neon_dim;
            }

            // Neon play-triangle pointing right, centered slightly right for optical balance
            let tx = px + 5.0;
            if (-8.0..=16.0).contains(&tx) {
                let half_h = (16.0 - tx) * 0.62;
                if py.abs() <= half_h {
                    // Hollow inner core for a circuit-styled play emblem
                    let inner_half_h = (11.5 - tx) * 0.56;
                    if tx > -4.0 && py.abs() < inner_half_h {
                        col = bg_outer;
                    } else {
                        col = neon;
                    }
                }
            }

            rgba[idx..idx + 4].copy_from_slice(&col);
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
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
        .rounding(Rounding::same(theme.border_radius.clamp(0.0, 24.0)))
        .inner_margin(Margin::symmetric(14.0, 12.0))
}

/// Renders a high-contrast primary action button filled with `theme.accent`
/// and bold foreground text computed via [`contrasting_text`].
pub fn accent_button(ui: &mut Ui, theme: &ThemeConfig, label: &str) -> Response {
    let accent = rgba_to_color32(theme.accent);
    let fg = contrasting_text(accent);
    let rounding = Rounding::same((theme.border_radius * 0.75).max(3.0));
    let btn = egui::Button::new(RichText::new(label).color(fg).strong())
        .fill(accent)
        .stroke(Stroke::new(1.0_f32, rgba_to_color32(theme.accent_hover)))
        .rounding(rounding);
    ui.add(btn)
}

/// Renders a compact monospace status pill badge.
pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32, filled: bool) {
    let (fill, stroke_col, text_col) = if filled {
        (color, color, contrasting_text(color))
    } else {
        (
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28),
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 170),
            color,
        )
    };

    Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_col))
        .rounding(Rounding::same(4.0))
        .inner_margin(Margin::symmetric(7.0, 2.5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(FontId::new(11.0, FontFamily::Monospace))
                    .color(text_col)
                    .strong(),
            );
        });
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
    /// Gamepad / keymapper icon.
    Gamepad,
    /// Color palette / themes icon.
    Palette,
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
    }
}

/// Paints a subtle outer accent glow around `rect` when `selected` is `true`.
pub fn paint_card_glow(ui: &Ui, rect: Rect, theme: &ThemeConfig, selected: bool) {
    if !selected {
        return;
    }
    let accent = rgba_to_color32(theme.accent);
    let rounding = Rounding::same(theme.border_radius.clamp(0.0, 24.0) + 2.0);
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
            .any(|px| px[0] == 0 && px[1] == 229 && px[2] == 163 && px[3] == 255);
        let has_dark = icon
            .rgba
            .chunks_exact(4)
            .any(|px| px[0] == 18 && px[1] == 25 && px[2] == 36 && px[3] == 255);

        assert!(has_neon, "icon must contain neon #00E5A3 pixels");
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
}
