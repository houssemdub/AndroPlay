//! Collapsible left navigation rail with vector icons, shortcut hints, and integrated telemetry.

use egui::{
    Align, Align2, Color32, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect, RichText,
    Rounding, Sense, Stroke, Ui, Vec2,
};

use crate::state::{AppState, NavTab, AMBER, BLUE, GREEN};
use crate::theme_apply::{rgba_to_color32, widget_radius};
use crate::ui_kit::{draw_nav_icon, sparkline, subtle_divider};

const COLLAPSED_SIDEBAR_WIDTH: f32 = 64.0;

/// Renders the collapsible left navigation sidebar and bottom integrated telemetry strip.
pub fn render_sidebar(state: &mut AppState, ctx: &egui::Context) {
    let width = sidebar_panel_width(state.sidebar_collapsed, state.theme.sidebar_width);
    let bg = rgba_to_color32(state.theme.bg_secondary);
    let muted = rgba_to_color32(state.theme.text_muted);
    let border = Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45);
    let running_count = state.instance_manager.active_instances().len();

    egui::SidePanel::left("nav_sidebar")
        .exact_width(width)
        .resizable(false)
        .frame(
            Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::symmetric(10.0, 10.0)),
        )
        .show(ctx, |ui| {
            render_header_row(ui, state, muted);
            ui.add_space(8.0);

            for tab in NavTab::ALL {
                render_nav_button(ui, state, tab);
                ui.add_space(2.0);
            }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                render_telemetry_footer(ui, state, running_count);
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

fn mono(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text)
        .font(FontId::new(size, FontFamily::Monospace))
        .color(color)
}

fn render_header_row(ui: &mut Ui, state: &mut AppState, muted: Color32) {
    let collapsed = state.sidebar_collapsed;
    let glyph = if collapsed { "»" } else { "«" };
    let toggle = |ui: &mut Ui| {
        if ui
            .add(egui::Button::new(RichText::new(glyph).color(muted).strong()).frame(false))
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
            ui.label(mono("NAVIGATION", 10.5, muted).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), toggle);
        });
    }
}

fn render_nav_button(ui: &mut Ui, state: &mut AppState, tab: NavTab) {
    let active = state.active_tab == tab;
    let accent = rgba_to_color32(state.theme.accent);
    let primary = rgba_to_color32(state.theme.text_primary);
    let muted = rgba_to_color32(state.theme.text_muted);
    let surface = rgba_to_color32(state.theme.bg_surface);
    let rounding = Rounding::same(widget_radius(&state.theme));

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    if active || resp.hovered() {
        let fill = if active {
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 26)
        } else {
            Color32::from_rgba_unmultiplied(surface.r(), surface.g(), surface.b(), 160)
        };
        ui.painter().rect_filled(rect, rounding, fill);
    }
    if active {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + 5.0),
            Pos2::new(rect.left() + 3.0, rect.bottom() - 5.0),
        );
        ui.painter().rect_filled(bar, Rounding::same(1.5), accent);
    }

    let icon_col = if active { accent } else if resp.hovered() { primary } else { muted };
    let text_col = if active || resp.hovered() { primary } else { muted };
    let icon_x = if state.sidebar_collapsed { rect.center().x } else { rect.left() + 18.0 };
    let icon_rect = Rect::from_center_size(Pos2::new(icon_x, rect.center().y), Vec2::splat(14.0));
    draw_nav_icon(ui.painter(), icon_rect, tab.icon(), icon_col);

    if state.sidebar_collapsed {
        if resp
            .on_hover_text(format!("{} ({})", tab.label(), tab.shortcut_hint()))
            .clicked()
        {
            state.active_tab = tab;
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
        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 150),
    );
    if resp.clicked() {
        state.active_tab = tab;
    }
}

fn render_telemetry_footer(ui: &mut Ui, state: &AppState, running_count: usize) {
    let accent = rgba_to_color32(state.theme.accent);
    let primary = rgba_to_color32(state.theme.text_primary);
    let muted = rgba_to_color32(state.theme.text_muted);

    if state.sidebar_collapsed {
        let run_col = if running_count > 0 { GREEN } else { muted };
        let tip = format!(
            "CPU {:.0}% · RAM {:.1}/{:.0} GB · Running {running_count}",
            state.current_cpu_pct, state.used_ram_gb, state.total_ram_gb
        );
        let block = ui.vertical_centered(|ui| {
            ui.label(mono(format!("RUN {running_count}"), 10.0, run_col).strong());
            ui.label(mono(format!("{:.0}%", state.current_cpu_pct), 11.0, primary).strong());
            ui.label(mono("CPU", 9.5, muted));
        });
        ui.interact(block.response.rect, ui.id().with("collapsed_tel"), Sense::hover())
            .on_hover_text(tip);
        subtle_divider(ui, &state.theme);
        return;
    }

    let inst_count = state.config.instances.len();
    let adb_online = state.adb_devices.iter().filter(|d| d.state == "device").count();
    let (whpx_text, whpx_col) = if state.host_info.whpx_supported {
        ("WHPX", GREEN)
    } else {
        ("NO WHPX", AMBER)
    };

    // Bottom-up order: status line -> RAM bar -> RAM label -> CPU sparkline -> CPU label -> divider
    ui.horizontal(|ui| {
        ui.label(mono(format!("INST {inst_count} · RUN {running_count} · ADB {adb_online}"), 10.0, muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(mono(whpx_text, 10.0, whpx_col).strong());
        });
    });

    ui.add_space(4.0);
    let ram_ratio = if state.total_ram_gb > 0.0 {
        (state.used_ram_gb / state.total_ram_gb).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
    let track = Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 40);
    ui.painter().rect_filled(bar_rect, Rounding::same(2.5), track);
    let fill_w = (bar_rect.width() * ram_ratio).max(if ram_ratio > 0.0 { 3.0 } else { 0.0 });
    ui.painter()
        .rect_filled(Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, 5.0)), Rounding::same(2.5), BLUE);

    ui.horizontal(|ui| {
        ui.label(mono("RAM", 10.5, muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(mono(format!("{:.1} / {:.0} GB", state.used_ram_gb, state.total_ram_gb), 10.5, primary));
        });
    });

    ui.add_space(4.0);
    sparkline(ui, &state.cpu_history, accent, 24.0, 100.0);
    ui.horizontal(|ui| {
        ui.label(mono("CPU", 10.5, muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(mono(format!("{:.0}%", state.current_cpu_pct), 11.0, primary).strong());
        });
    });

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
