//! Root `eframe::App` shell wiring global shortcuts, telemetry polling, and modular views.

use eframe::egui;

use crate::components::{sidebar, status_bar, top_bar};
use crate::state::{AppState, NavTab};
use crate::theme_apply::rgba_to_color32;
use crate::views;

/// Root `eframe::App` wrapper around [`AppState`].
pub struct AndroPlayApp {
    state: AppState,
}

impl AndroPlayApp {
    /// Initializes [`AndroPlayApp`] and its underlying [`AppState`].
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            state: AppState::new(cc),
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        let (save, toggle_sidebar, esc, tab_idx) = ctx.input(|i| {
            let ctrl = i.modifiers.command || i.modifiers.ctrl;
            let save = ctrl && i.key_pressed(egui::Key::S);
            let toggle_sidebar = ctrl && i.key_pressed(egui::Key::B);
            let esc = i.key_pressed(egui::Key::Escape);
            let tab_idx = if ctrl {
                if i.key_pressed(egui::Key::Num1) {
                    Some(0)
                } else if i.key_pressed(egui::Key::Num2) {
                    Some(1)
                } else if i.key_pressed(egui::Key::Num3) {
                    Some(2)
                } else if i.key_pressed(egui::Key::Num4) {
                    Some(3)
                } else if i.key_pressed(egui::Key::Num5) {
                    Some(4)
                } else if i.key_pressed(egui::Key::Num6) {
                    Some(5)
                } else if i.key_pressed(egui::Key::Num7) {
                    Some(6)
                } else if i.key_pressed(egui::Key::Num8) {
                    Some(7)
                } else {
                    None
                }
            } else {
                None
            };
            (save, toggle_sidebar, esc, tab_idx)
        });

        if save {
            self.state.save_config();
        }
        if toggle_sidebar {
            self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
        }
        if esc {
            self.state.status_banner = None;
            self.state.confirm_delete_id = None;
            self.state.confirm_delete_account_id = None;
        }
        if let Some(idx) = tab_idx {
            if let Some(&tab) = NavTab::ALL.get(idx) {
                self.state.active_tab = tab;
            }
        }
    }
}

impl eframe::App for AndroPlayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.poll_telemetry(ctx);
        self.state.poll_background_tasks(ctx);
        self.state.sync_theme_if_changed(ctx);
        self.handle_shortcuts(ctx);

        top_bar::render_top_bar(&mut self.state, ctx);
        sidebar::render_sidebar(&mut self.state, ctx);
        status_bar::render_status_bar(&mut self.state, ctx);

        let bg_primary = rgba_to_color32(self.state.theme.bg_primary);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(bg_primary)
                    .inner_margin(egui::Margin::symmetric(20.0, 16.0)),
            )
            .show(ctx, |ui| match self.state.active_tab {
                NavTab::Instances => views::instances::render_instances_view(&mut self.state, ui),
                NavTab::Tuning => views::tuning::render_tuning_view(&mut self.state, ui),
                NavTab::Graphics => views::graphics::render_graphics_view(&mut self.state, ui),
                NavTab::Keymapper => views::keymapper::render_keymapper_view(&mut self.state, ui),
                NavTab::Accounts => views::accounts::render_accounts_view(&mut self.state, ui),
                NavTab::Store => views::store::render_store_view(&mut self.state, ui),
                NavTab::Themes => views::themes::render_themes_view(&mut self.state, ui),
                NavTab::RuntimesAndLogs => views::runtimes::render_runtimes_view(&mut self.state, ui),
            });
    }
}
