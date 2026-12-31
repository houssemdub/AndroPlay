//! Collapsible left navigation rail with vector icons, shortcut hints, and integrated telemetry.

use egui::{
    Align, Align2, Color32, CursorIcon, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect,
    RichText, Rounding, Sense, Stroke, Ui, Vec2,
};

use crate::state::{AppState, NavTab};
use crate::theme_apply::{artcraft, palette, semantic};
use crate::ui_kit::{draw_nav_icon, subtle_divider};

const COLLAPSED_SIDEBAR_WIDTH: f32 = 64.0;

/// Renders the collapsible left navigation sidebar and clean instance summary footer.
pub fn render_sidebar(state: &mut AppState, ctx: &egui::Context) {
    let width = sidebar_panel_width(state.sidebar_collapsed, state.theme.sidebar_width);
    let pal = palette(&state.theme);
    let ac = artcraft(&state.theme);
    let running_count = state.cached_running.len();

    egui::SidePanel::left("nav_sidebar")
        .exact_width(width)
        .resizable(false)
        .frame(
            Frame::none()
                .fill(ac.sunken)
                .stroke(Stroke::new(1.0_f32, pal.outline))
                .inner_margin(Margin::symmetric(10.0, 10.0)),
        )
        .show(ctx, |ui| {
            render_header_row(ui, state, pal.muted);
            ui.add_space(8.0);

            for tab in NavTab::ALL {
                render_nav_button(ui, state, tab);
                ui.add_space(2.0);
            }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                render_summary_footer(ui, state, running_count);
            });
        });
}

fn sidebar_panel_width(collapsed: bool, configured_width: f32) -> f32 {
    if collapsed {
        COLLAPSED_SIDEBAR_WIDTH
    } else {
        configured_width.clamp(190.0, 260.0)
    }
}

fn render_header_row(ui: &mut Ui, state: &mut AppState, muted: Color32) {
    let collapsed = state.sidebar_collapsed;
    let glyph = if collapsed { "»" } else { "«" };
    let toggle = |ui: &mut Ui| {
        if ui
            .add(egui::Button::new(RichText::new(glyph).color(muted).strong()).frame(false))
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Toggle sidebar (Ctrl+B)")
            .clicked()
        {
            state.sidebar_collapsed = !state.sidebar_collapsed;
        }
    };

    if collapsed {
        ui.vertical_centered(toggle);
    } else {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), toggle);
        });
    }
}

fn render_nav_button(ui: &mut Ui, state: &mut AppState, tab: NavTab) {
    let active = state.active_tab == tab;
    let pal = palette(&state.theme);
    let ac = artcraft(&state.theme);
    let rounding = Rounding::ZERO;

    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if active {
        ui.painter()
            .rect_filled(rect, rounding, ac.segment_selected);
        ui.painter()
            .rect_stroke(rect, rounding, Stroke::new(1.0_f32, pal.outline));
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top()),
            Pos2::new(rect.left() + 2.5, rect.bottom()),
        );
        ui.painter().rect_filled(bar, Rounding::ZERO, ac.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, rounding, ac.hover);
    }

    let icon_col = if active {
        pal.focus
    } else if resp.hovered() {
        pal.text
    } else {
        pal.muted
    };
    let text_col = if active || resp.hovered() {
        pal.text
    } else {
        pal.muted
    };
    let icon_x = if state.sidebar_collapsed {
        rect.center().x
    } else {
        rect.left() + 18.0
    };
    let icon_rect = Rect::from_center_size(Pos2::new(icon_x, rect.center().y), Vec2::splat(14.0));
    draw_nav_icon(ui.painter(), icon_rect, tab.icon(), icon_col);

    if state.sidebar_collapsed {
        if resp
            .on_hover_text(format!("{} ({})", tab.label(), tab.shortcut_hint()))
            .clicked()
        {
            state.active_tab = tab;
            state.show_instance_settings = false;
            state.settings_draft = None;
        }
        return;
    }

    ui.painter().text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        tab.label(),
        FontId::new(13.0, FontFamily::Proportional),
        text_col,
    );
    ui.painter().text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        tab.shortcut_hint(),
        FontId::new(10.5, FontFamily::Monospace),
        if active || resp.hovered() {
            pal.text
        } else {
            pal.muted
        },
    );
    if resp.clicked() {
        state.active_tab = tab;
        state.show_instance_settings = false;
        state.settings_draft = None;
    }
}

fn render_summary_footer(ui: &mut Ui, state: &AppState, running_count: usize) {
    let pal = palette(&state.theme);
    let inst_count = state.config.instances.len();
    let noun = if inst_count == 1 {
        "instance"
    } else {
        "instances"
    };
    let summary = format!("{inst_count} {noun} · {running_count} running");

    if state.sidebar_collapsed {
        let dot_col = if running_count > 0 {
            semantic(&state.theme).running
        } else {
            pal.muted
        };
        let block = ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!("{running_count}/{inst_count}"))
                    .size(11.5)
                    .color(dot_col)
                    .strong(),
            );
        });
        ui.interact(
            block.response.rect,
            ui.id().with("collapsed_footer"),
            Sense::hover(),
        )
        .on_hover_text(summary);
        subtle_divider(ui, &state.theme);
        return;
    }

    ui.add_space(4.0);
    ui.label(RichText::new(summary).size(12.0).color(pal.muted));
    ui.add_space(4.0);
    subtle_divider(ui, &state.theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_panel_width_respects_collapse_and_bounds() {
        assert_eq!(sidebar_panel_width(true, 220.0), 64.0);
        assert_eq!(sidebar_panel_width(false, 120.0), 190.0);
        assert_eq!(sidebar_panel_width(false, 225.0), 225.0);
        assert_eq!(sidebar_panel_width(false, 400.0), 260.0);
    }
}
