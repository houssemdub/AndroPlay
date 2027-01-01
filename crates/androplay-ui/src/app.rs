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
        let state = AppState::new(cc);
        cc.egui_ctx.set_zoom_factor(state.config.clamped_ui_scale());
        Self { state }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (esc, f11) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::F11),
            )
        });
        if esc && !ctx.wants_keyboard_input() {
            if self.state.show_new_instance_modal {
                self.state.show_new_instance_modal = false;
            } else if self.state.show_instance_settings {
                self.state.show_instance_settings = false;
                self.state.settings_draft = None;
            } else {
                self.state.status_banner = None;
                self.state.confirm_delete_id = None;
            }
        }
        if f11 {
            self.state.manager_fullscreen = !self.state.manager_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                self.state.manager_fullscreen,
            ));
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        let (save, toggle_sidebar, tab_idx, zoom_delta) = ctx.input(|i| {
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
            let zoom_delta = if ctrl {
                if i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus) {
                    Some(Some(0.10_f32))
                } else if i.key_pressed(egui::Key::Minus) {
                    Some(Some(-0.10_f32))
                } else if i.key_pressed(egui::Key::Num0) {
                    Some(None)
                } else {
                    None
                }
            } else {
                None
            };
            (save, toggle_sidebar, tab_idx, zoom_delta)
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
        if let Some(delta_opt) = zoom_delta {
            match delta_opt {
                Some(delta) => {
                    let next = self.state.config.clamped_ui_scale() + delta;
                    self.state.set_ui_scale(next, ctx);
                }
                None => self.state.set_ui_scale(1.0, ctx),
            }
        }
    }
}

impl eframe::App for AndroPlayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.poll_telemetry(ctx);
        self.state.poll_background_tasks(ctx);
        self.state.refresh_cached_running();
        self.state.sync_theme_if_changed(ctx);
        self.handle_shortcuts(ctx);

        if self.state.should_quit_for_update {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let dropped_bundle = ctx.input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                let p = f.path.as_ref()?;
                let ext = p.extension()?.to_str()?.to_ascii_lowercase();
                if matches!(ext.as_str(), "apk" | "xapk" | "apkm" | "zip") {
                    Some(p.clone())
                } else {
                    None
                }
            })
        });
        if let Some(path) = dropped_bundle {
            self.state.install_bundle_path(path);
        }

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

        if self.state.show_new_instance_modal {
            views::instances::render_new_instance_modal(&mut self.state, ctx);
        }

        if self.state.show_update_prompt {
            views::runtimes::render_update_prompt_modal(&mut self.state, ctx);
        }
    }
}
