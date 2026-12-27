//! Root `eframe::App` shell wiring global shortcuts, telemetry polling, and modular views.

use eframe::egui;

use crate::components::{sidebar, status_bar, top_bar};
use crate::state::{AppState, NavTab};
use crate::theme_apply::palette;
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
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if esc {
            if self.state.show_instance_settings {
                self.state.show_instance_settings = false;
                self.state.settings_draft = None;
            } else {
                self.state.status_banner = None;
                self.state.confirm_delete_id = None;
            }
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        let (save, toggle_sidebar, tab_idx) = ctx.input(|i| {
            let ctrl = i.modifiers.command || i.modifiers.ctrl;
            let save = ctrl && i.key_pressed(egui::Key::S);
            let toggle_sidebar = ctrl && i.key_pressed(egui::Key::B);
            let tab_idx = if ctrl {
                if i.key_pressed(egui::Key::Num1) {
                    Some(0)
                } else if i.key_pressed(egui::Key::Num2) {
                    Some(1)
                } else if i.key_pressed(egui::Key::Num3) {
                    Some(2)
                } else if i.key_pressed(egui::Key::Num4) {
                    Some(3)
                } else {
                    None
                }
            } else {
                None
            };
            (save, toggle_sidebar, tab_idx)
        });

        if save {
            self.state.save_config();
        }
        if toggle_sidebar {
            self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
        }
        if let Some(idx) = tab_idx {
            if let Some(&tab) = NavTab::ALL.get(idx) {
                self.state.active_tab = tab;
                self.state.show_instance_settings = false;
                self.state.settings_draft = None;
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

        let bg_primary = palette(&self.state.theme).bg;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(bg_primary)
                    .inner_margin(egui::Margin::symmetric(20.0, 16.0)),
            )
            .show(ctx, |ui| match self.state.active_tab {
                NavTab::Instances => views::instances::render_instances_view(&mut self.state, ui),
                NavTab::Controls => views::keymapper::render_keymapper_view(&mut self.state, ui),
                NavTab::Apps => views::store::render_store_view(&mut self.state, ui),
                NavTab::Settings => views::runtimes::render_settings_view(&mut self.state, ui),
            });
    }
}
