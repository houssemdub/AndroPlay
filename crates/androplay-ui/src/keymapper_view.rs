//! Interactive visual keymapper canvas and macro editor for [`GameInputProfile`].

use androplay_core::ThemeConfig;
use androplay_input::{
    archero2_default_profile, GameInputProfile, GamepadBind, GamepadButton, KeyBindNode,
    MacroSequence, MacroStep, MovementPreset, NormPos,
};
use egui::{
    Align2, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke,
    Ui, Vec2,
};
use uuid::Uuid;

use crate::theme_apply::{palette, rgba_to_color32, semantic};
use crate::ui_kit::{pill_badge, segmented_pill};

const HANDLE_HIT_RADIUS_PX: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleKind {
    Primary,
    SwipeEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DragTarget {
    node_index: usize,
    handle: HandleKind,
}

/// Stateful UI controller for the visual keymapper canvas and macro editor.
pub struct KeymapperView {
    /// Active game input profile being edited.
    pub profile: GameInputProfile,
    /// Currently selected keybind node index.
    pub selected_node: Option<usize>,
    /// Currently selected macro sequence index.
    pub selected_macro: Option<usize>,
    drag_target: Option<DragTarget>,
    new_gamepad_button: GamepadButton,
    new_gamepad_target_key: String,
    new_gamepad_label: String,
    last_feedback_is_error: bool,
    last_feedback_sync_library: bool,
}

impl Default for KeymapperView {
    fn default() -> Self {
        Self::new()
    }
}

impl KeymapperView {
    /// Creates a new [`KeymapperView`] initialized with [`archero2_default_profile`].
    pub fn new() -> Self {
        let profile = archero2_default_profile();
        let selected_node = (!profile.nodes.is_empty()).then_some(0);
        let selected_macro = (!profile.macros.is_empty()).then_some(0);
        Self {
            profile,
            selected_node,
            selected_macro,
            drag_target: None,
            new_gamepad_button: GamepadButton::A,
            new_gamepad_target_key: "Space".to_string(),
            new_gamepad_label: "Action".to_string(),
            last_feedback_is_error: false,
            last_feedback_sync_library: false,
        }
    }

    /// Returns and clears `(is_error, sync_library)` metadata for the most recent toolbar action.
    pub fn take_last_feedback_meta(&mut self) -> (bool, bool) {
        let meta = (self.last_feedback_is_error, self.last_feedback_sync_library);
        self.last_feedback_is_error = false;
        self.last_feedback_sync_library = false;
        meta
    }

    /// Replaces the active [`GameInputProfile`] and resets selection and drag state.
    pub fn load_profile(&mut self, profile: GameInputProfile) {
        self.selected_node = (!profile.nodes.is_empty()).then_some(0);
        self.selected_macro = (!profile.macros.is_empty()).then_some(0);
        self.profile = profile;
        self.drag_target = None;
    }

    /// Renders the keymapper toolbar, interactive phone viewport canvas, and node/macro inspector.
    /// Returns an optional status message for the activity log.
    #[allow(dead_code)]
    pub fn render(
        &mut self,
        ui: &mut Ui,
        theme: &ThemeConfig,
        bg_texture: Option<&egui::TextureHandle>,
    ) -> Option<String> {
        let mut status_log: Option<String> = None;

        ui.columns(2, |columns| {
            status_log = self.render_canvas_pane(&mut columns[0], theme, bg_texture);

            let inspector_ui = &mut columns[1];
            egui::ScrollArea::vertical()
                .id_salt("controls_inspector_scroll")
                .auto_shrink([false, false])
                .show(inspector_ui, |ui| {
                    self.render_inspector_pane(ui, theme);
                });
        });

        status_log
    }

    /// Renders the node toolbar, overlap warnings, interactive viewport canvas, and coordinate readout.
    /// Returns an optional status message for the activity log.
    pub fn render_canvas_pane(
        &mut self,
        ui: &mut Ui,
        theme: &ThemeConfig,
        bg_texture: Option<&egui::TextureHandle>,
    ) -> Option<String> {
        let status_log = self.render_toolbar(ui);
        ui.separator();

        let sem = semantic(theme);
        let warnings =
            detect_joystick_overlaps(&self.profile.nodes, self.profile.orientation_portrait);
        for warning in &warnings {
            ui.label(RichText::new(warning).size(12.0).color(sem.warn));
        }

        self.render_canvas(ui, theme, bg_texture);
        status_log
    }

    /// Renders the Input & Gamepad Tuning, Profile Metadata, Selected Keybind Node, and Macro
    /// Sequences panels.
    pub fn render_inspector_pane(&mut self, ui: &mut Ui, theme: &ThemeConfig) {
        ui.spacing_mut().slider_width = 74.0;
        self.render_input_and_gamepad_tuning(ui, theme);
        ui.add_space(8.0);
        self.render_profile_metadata(ui, theme);
        ui.add_space(8.0);
        self.render_node_inspector(ui, theme);
        ui.add_space(8.0);
        self.render_macro_editor(ui, theme);
    }

    fn render_toolbar(&mut self, ui: &mut Ui) -> Option<String> {
        let mut status_log = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("+ Joystick")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                let center = if self.profile.orientation_portrait {
                    NormPos::new(0.5, 0.78)
                } else {
                    NormPos::new(0.18, 0.74)
                };
                self.profile.nodes.push(KeyBindNode::WasdJoystick {
                    up: "W".to_string(),
                    down: "S".to_string(),
                    left: "A".to_string(),
                    right: "D".to_string(),
                    center,
                    radius: 0.12,
                });
                self.selected_node = Some(self.profile.nodes.len() - 1);
            }
            if ui
                .button("+ Tap")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.nodes.push(KeyBindNode::Tap {
                    key: "Space".to_string(),
                    pos: NormPos::new(0.5, 0.5),
                    label: "Tap".to_string(),
                });
                self.selected_node = Some(self.profile.nodes.len() - 1);
            }
            if ui
                .button("+ Swipe")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.nodes.push(KeyBindNode::Swipe {
                    key: "Shift".to_string(),
                    start: NormPos::new(0.5, 0.65),
                    end: NormPos::new(0.5, 0.45),
                    duration_ms: 90,
                    label: "Swipe".to_string(),
                });
                self.selected_node = Some(self.profile.nodes.len() - 1);
            }
            if ui
                .button("+ SkillShot")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.nodes.push(KeyBindNode::SkillShot {
                    key: "Q".to_string(),
                    origin: NormPos::new(0.78, 0.72),
                    max_radius: 0.14,
                    label: "Skill".to_string(),
                });
                self.selected_node = Some(self.profile.nodes.len() - 1);
            }
            if ui
                .button("+ AimPan")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.nodes.push(KeyBindNode::AimPan {
                    toggle_key: "F1".to_string(),
                    sensitivity: 1.0,
                    anchor: NormPos::new(0.5, 0.45),
                });
                self.selected_node = Some(self.profile.nodes.len() - 1);
            }

            let can_delete = self
                .selected_node
                .is_some_and(|idx| idx < self.profile.nodes.len());
            let del_resp = ui
                .add_enabled(can_delete, egui::Button::new("Delete Node"))
                .on_disabled_hover_text("Select a node on the canvas first.");
            let del_resp = if can_delete {
                del_resp.on_hover_cursor(CursorIcon::PointingHand)
            } else {
                del_resp
            };
            if del_resp.clicked() {
                if let Some(idx) = self.selected_node {
                    self.profile.nodes.remove(idx);
                    self.selected_node = if self.profile.nodes.is_empty() {
                        None
                    } else {
                        Some(idx.min(self.profile.nodes.len() - 1))
                    };
                    self.drag_target = None;
                }
            }

            ui.separator();

            if ui
                .button("WASD")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.set_movement_preset(MovementPreset::Wasd);
                self.last_feedback_is_error = false;
                self.last_feedback_sync_library = false;
                status_log = Some("Switched movement joystick to WASD (QWERTY)".to_string());
            }
            if ui
                .button("ZQSD")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile.set_movement_preset(MovementPreset::Zqsd);
                self.last_feedback_is_error = false;
                self.last_feedback_sync_library = false;
                status_log = Some("Switched movement joystick to ZQSD (AZERTY)".to_string());
            }

            ui.separator();

            if ui
                .button("Load TOML")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("TOML Profile", &["toml"])
                    .pick_file()
                {
                    match GameInputProfile::load_toml(&path) {
                        Ok(loaded) => {
                            self.profile = loaded;
                            self.selected_node = (!self.profile.nodes.is_empty()).then_some(0);
                            self.selected_macro = (!self.profile.macros.is_empty()).then_some(0);
                            self.drag_target = None;
                            self.last_feedback_is_error = false;
                            self.last_feedback_sync_library = true;
                            status_log = Some(format!("Loaded keymap profile: {}", path.display()));
                        }
                        Err(err) => {
                            self.last_feedback_is_error = true;
                            self.last_feedback_sync_library = false;
                            status_log = Some(format!("Failed to load keymap profile: {err}"));
                        }
                    }
                }
            }

            if ui
                .button("Save TOML")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                let default_name = format!(
                    "{}.toml",
                    self.profile.name.to_lowercase().replace(' ', "_")
                );
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("TOML Profile", &["toml"])
                    .set_file_name(&default_name)
                    .save_file()
                {
                    match self.profile.save_toml(&path) {
                        Ok(()) => {
                            self.last_feedback_is_error = false;
                            self.last_feedback_sync_library = true;
                            status_log = Some(format!("Saved keymap profile: {}", path.display()));
                        }
                        Err(err) => {
                            self.last_feedback_is_error = true;
                            self.last_feedback_sync_library = false;
                            status_log = Some(format!("Failed to save keymap profile: {err}"));
                        }
                    }
                }
            }

            if ui
                .button("Archero 2 Default")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.profile = archero2_default_profile();
                self.selected_node = (!self.profile.nodes.is_empty()).then_some(0);
                self.selected_macro = (!self.profile.macros.is_empty()).then_some(0);
                self.drag_target = None;
                self.last_feedback_is_error = false;
                self.last_feedback_sync_library = false;
                status_log = Some("Reset keymap to Archero 2 default profile".to_string());
            }
        });
        status_log
    }

    fn render_canvas(
        &mut self,
        ui: &mut Ui,
        theme: &ThemeConfig,
        bg_texture: Option<&egui::TextureHandle>,
    ) {
        const READOUT_HEIGHT: f32 = 24.0;
        const READOUT_GAP: f32 = 6.0;

        let available = ui.available_rect_before_wrap();
        let viewport_area = Rect::from_min_max(
            available.min,
            Pos2::new(
                available.right(),
                (available.bottom() - READOUT_HEIGHT - READOUT_GAP).max(available.top() + 180.0),
            ),
        );
        let viewport = compute_viewport_rect(viewport_area, self.profile.orientation_portrait);
        let response = ui.allocate_rect(viewport, Sense::click_and_drag());

        self.handle_canvas_pointer(ui, &response, viewport);

        let painter = ui.painter_at(viewport);
        let pal = palette(theme);
        let bg_primary = pal.bg;
        let bg_surface = pal.surface;
        let accent = rgba_to_color32(theme.accent);
        let (canvas_surface, canvas_accent, canvas_text_primary, canvas_text_muted) =
            canvas_overlay_colors(theme, bg_texture.is_some());

        // Phone bezel & screen surface
        painter.rect_filled(viewport, 14.0, bg_primary);
        if let Some(tex) = bg_texture {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(tex.id(), viewport, uv, Color32::WHITE);
            // Subtle dark scrim so keymap nodes pop clearly over the real game screen
            painter.rect_filled(viewport, 14.0, Color32::from_rgba_unmultiplied(0, 0, 0, 90));
        } else {
            draw_tactical_grid(&painter, viewport, accent, pal.muted);
        }
        painter.rect_stroke(viewport, 14.0, Stroke::new(2.0_f32, canvas_accent));

        let min_dim = viewport.width().min(viewport.height());
        for (idx, node) in self.profile.nodes.iter().enumerate() {
            let is_selected = self.selected_node == Some(idx);
            let node_color = if is_selected {
                canvas_accent
            } else {
                Color32::from_rgb(94, 179, 255)
            };
            let fill_color = Color32::from_rgba_unmultiplied(
                canvas_surface.r(),
                canvas_surface.g(),
                canvas_surface.b(),
                220,
            );

            match node {
                KeyBindNode::WasdJoystick {
                    up,
                    down,
                    left,
                    right,
                    center,
                    radius,
                } => {
                    let c = norm_to_screen(*center, viewport);
                    let r_px = (radius * min_dim).max(24.0);
                    painter.circle_filled(
                        c,
                        r_px,
                        Color32::from_rgba_unmultiplied(
                            node_color.r(),
                            node_color.g(),
                            node_color.b(),
                            28,
                        ),
                    );
                    painter.circle_stroke(c, r_px, Stroke::new(2.0_f32, node_color));
                    painter.circle_filled(c, 8.0, node_color);

                    let offset = r_px * 0.72;
                    let font = FontId::proportional(12.0);
                    painter.text(
                        Pos2::new(c.x, c.y - offset),
                        Align2::CENTER_CENTER,
                        up,
                        font.clone(),
                        canvas_text_primary,
                    );
                    painter.text(
                        Pos2::new(c.x, c.y + offset),
                        Align2::CENTER_CENTER,
                        down,
                        font.clone(),
                        canvas_text_primary,
                    );
                    painter.text(
                        Pos2::new(c.x - offset, c.y),
                        Align2::CENTER_CENTER,
                        left,
                        font.clone(),
                        canvas_text_primary,
                    );
                    painter.text(
                        Pos2::new(c.x + offset, c.y),
                        Align2::CENTER_CENTER,
                        right,
                        font,
                        canvas_text_primary,
                    );
                }
                KeyBindNode::Tap { key, pos, label } => {
                    let p = norm_to_screen(*pos, viewport);
                    painter.circle_filled(p, 18.0, fill_color);
                    painter.circle_stroke(p, 18.0, Stroke::new(2.0_f32, node_color));
                    painter.text(
                        p,
                        Align2::CENTER_CENTER,
                        key,
                        FontId::proportional(12.0),
                        canvas_text_primary,
                    );
                    if self.profile.gamepad_enabled {
                        if let Some(gp) = gamepad_badge_for_key(&self.profile.gamepad_bindings, key)
                        {
                            draw_gamepad_badge(
                                &painter,
                                Pos2::new(p.x + 14.0, p.y - 18.0),
                                gp,
                                canvas_surface,
                                canvas_accent,
                            );
                        }
                    }
                    if !label.is_empty() {
                        painter.text(
                            Pos2::new(p.x, p.y + 26.0),
                            Align2::CENTER_TOP,
                            label,
                            FontId::proportional(11.0),
                            canvas_text_muted,
                        );
                    }
                }
                KeyBindNode::Swipe {
                    key,
                    start,
                    end,
                    label,
                    ..
                } => {
                    let s = norm_to_screen(*start, viewport);
                    let e = norm_to_screen(*end, viewport);
                    painter.line_segment([s, e], Stroke::new(2.5_f32, node_color));
                    draw_arrowhead(&painter, s, e, node_color);

                    painter.circle_filled(s, 14.0, fill_color);
                    painter.circle_stroke(s, 14.0, Stroke::new(2.0_f32, node_color));
                    painter.text(
                        s,
                        Align2::CENTER_CENTER,
                        key,
                        FontId::proportional(11.0),
                        canvas_text_primary,
                    );
                    if self.profile.gamepad_enabled {
                        if let Some(gp) = gamepad_badge_for_key(&self.profile.gamepad_bindings, key)
                        {
                            draw_gamepad_badge(
                                &painter,
                                Pos2::new(s.x + 12.0, s.y - 14.0),
                                gp,
                                canvas_surface,
                                canvas_accent,
                            );
                        }
                    }

                    painter.circle_filled(e, 9.0, node_color);
                    if !label.is_empty() {
                        painter.text(
                            Pos2::new(e.x, e.y - 16.0),
                            Align2::CENTER_BOTTOM,
                            label,
                            FontId::proportional(11.0),
                            canvas_text_muted,
                        );
                    }
                }
                KeyBindNode::SkillShot {
                    key,
                    origin,
                    max_radius,
                    label,
                } => {
                    let o = norm_to_screen(*origin, viewport);
                    let r_px = (max_radius * min_dim).max(20.0);
                    painter.circle_stroke(o, r_px, Stroke::new(1.5_f32, node_color));
                    painter.circle_filled(o, 15.0, fill_color);
                    painter.circle_stroke(o, 15.0, Stroke::new(2.0_f32, node_color));
                    painter.text(
                        o,
                        Align2::CENTER_CENTER,
                        key,
                        FontId::proportional(11.0),
                        canvas_text_primary,
                    );
                    if self.profile.gamepad_enabled {
                        if let Some(gp) = gamepad_badge_for_key(&self.profile.gamepad_bindings, key)
                        {
                            draw_gamepad_badge(
                                &painter,
                                Pos2::new(o.x + 13.0, o.y - 15.0),
                                gp,
                                canvas_surface,
                                canvas_accent,
                            );
                        }
                    }
                    if !label.is_empty() {
                        painter.text(
                            Pos2::new(o.x, o.y + 22.0),
                            Align2::CENTER_TOP,
                            label,
                            FontId::proportional(11.0),
                            canvas_text_muted,
                        );
                    }
                }
                KeyBindNode::AimPan {
                    toggle_key, anchor, ..
                } => {
                    let a = norm_to_screen(*anchor, viewport);
                    painter.circle_filled(a, 14.0, fill_color);
                    painter.circle_stroke(a, 14.0, Stroke::new(2.0_f32, node_color));
                    painter.line_segment(
                        [Pos2::new(a.x - 9.0, a.y), Pos2::new(a.x + 9.0, a.y)],
                        Stroke::new(1.5_f32, node_color),
                    );
                    painter.line_segment(
                        [Pos2::new(a.x, a.y - 9.0), Pos2::new(a.x, a.y + 9.0)],
                        Stroke::new(1.5_f32, node_color),
                    );
                    if self.profile.gamepad_enabled {
                        if let Some(gp) =
                            gamepad_badge_for_key(&self.profile.gamepad_bindings, toggle_key)
                        {
                            draw_gamepad_badge(
                                &painter,
                                Pos2::new(a.x + 12.0, a.y - 14.0),
                                gp,
                                canvas_surface,
                                canvas_accent,
                            );
                        }
                    }
                    painter.text(
                        Pos2::new(a.x, a.y + 20.0),
                        Align2::CENTER_TOP,
                        format!("Aim ({toggle_key})"),
                        FontId::proportional(11.0),
                        canvas_text_muted,
                    );
                }
            }
        }

        // Live cursor / dragged node coordinate readout bar at the bottom of the canvas
        let readout_box_w = compute_readout_box_width(ui.available_width(), viewport.width());
        let readout_center_x = viewport.center().x.clamp(
            available.left() + readout_box_w * 0.5,
            (available.right() - readout_box_w * 0.5).max(available.left() + readout_box_w * 0.5),
        );
        let full_readout_rect = Rect::from_center_size(
            Pos2::new(
                readout_center_x,
                viewport.bottom() + READOUT_GAP + READOUT_HEIGHT * 0.5,
            ),
            Vec2::new(readout_box_w, READOUT_HEIGHT),
        );
        ui.allocate_rect(full_readout_rect, Sense::hover());

        let (readout_text, readout_color) = if let Some(target) = self.drag_target {
            if let Some(pos) = node_handle_pos(&self.profile.nodes, target) {
                (
                    format_coord_readout(pos, self.profile.orientation_portrait),
                    accent,
                )
            } else {
                ("Hover or drag on canvas".to_string(), pal.muted)
            }
        } else if response.hovered() {
            if let Some(pointer) = response.hover_pos().filter(|p| viewport.contains(*p)) {
                let norm = screen_to_norm(pointer, viewport);
                (
                    format_coord_readout(norm, self.profile.orientation_portrait),
                    pal.text,
                )
            } else {
                ("Hover or drag on canvas".to_string(), pal.muted)
            }
        } else if let Some(selected_idx) = self.selected_node {
            if let Some(pos) = node_handle_pos(
                &self.profile.nodes,
                DragTarget {
                    node_index: selected_idx,
                    handle: HandleKind::Primary,
                },
            ) {
                (
                    format!(
                        "Selected · {}",
                        format_coord_readout(pos, self.profile.orientation_portrait)
                    ),
                    pal.muted,
                )
            } else {
                ("Hover or drag on canvas".to_string(), pal.muted)
            }
        } else {
            ("Hover or drag on canvas".to_string(), pal.muted)
        };

        let readout_painter = ui.painter_at(full_readout_rect);
        readout_painter.rect_filled(full_readout_rect, Rounding::same(6.0), bg_surface);
        readout_painter.rect_stroke(
            full_readout_rect,
            Rounding::same(6.0),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(pal.muted.r(), pal.muted.g(), pal.muted.b(), 60),
            ),
        );
        readout_painter.text(
            full_readout_rect.center(),
            Align2::CENTER_CENTER,
            readout_text,
            FontId::new(11.5, FontFamily::Monospace),
            readout_color,
        );
    }

    fn handle_canvas_pointer(&mut self, ui: &Ui, response: &egui::Response, viewport: Rect) {
        if response.drag_started() || response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                if let Some(hit) = find_hit_target(&self.profile.nodes, pointer, viewport) {
                    self.selected_node = Some(hit.node_index);
                    if response.drag_started() {
                        self.drag_target = Some(hit);
                    }
                } else if response.clicked() {
                    self.selected_node = None;
                    self.drag_target = None;
                }
            }
        }

        if self.drag_target.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if response.hovered()
            && response.hover_pos().is_some_and(|p| {
                viewport.contains(p) && find_hit_target(&self.profile.nodes, p, viewport).is_some()
            })
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }

        if response.dragged() {
            if let (Some(target), Some(pointer)) =
                (self.drag_target, response.interact_pointer_pos())
            {
                let norm = screen_to_norm(pointer, viewport);
                if let Some(node) = self.profile.nodes.get_mut(target.node_index) {
                    match (node, target.handle) {
                        (KeyBindNode::WasdJoystick { center, .. }, HandleKind::Primary) => {
                            *center = norm;
                        }
                        (KeyBindNode::Tap { pos, .. }, HandleKind::Primary) => {
                            *pos = norm;
                        }
                        (KeyBindNode::Swipe { start, .. }, HandleKind::Primary) => {
                            *start = norm;
                        }
                        (KeyBindNode::Swipe { end, .. }, HandleKind::SwipeEnd) => {
                            *end = norm;
                        }
                        (KeyBindNode::SkillShot { origin, .. }, HandleKind::Primary) => {
                            *origin = norm;
                        }
                        (KeyBindNode::AimPan { anchor, .. }, HandleKind::Primary) => {
                            *anchor = norm;
                        }
                        _ => {}
                    }
                }
            }
        }

        if response.drag_stopped() {
            self.drag_target = None;
        }
    }

    fn render_input_and_gamepad_tuning(&mut self, ui: &mut Ui, theme: &ThemeConfig) {
        let pal = palette(theme);
        let accent = rgba_to_color32(theme.accent);

        egui::CollapsingHeader::new(
            RichText::new("Input & Gamepad Tuning")
                .color(pal.text)
                .strong(),
        )
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("input_gamepad_tuning_grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Polling Rate").color(pal.muted));
                    ui.horizontal(|ui| {
                        if segmented_pill(ui, theme, self.profile.polling_hz == 60, "60 Hz")
                            .clicked()
                        {
                            self.profile.polling_hz = 60;
                        }
                        if segmented_pill(ui, theme, self.profile.polling_hz == 120, "120 Hz")
                            .clicked()
                        {
                            self.profile.polling_hz = 120;
                        }
                    });
                    ui.end_row();

                    ui.label(RichText::new("Stick Deadzone").color(pal.muted));
                    ui.add(
                        egui::Slider::new(&mut self.profile.stick_deadzone, 0.0..=0.45)
                            .fixed_decimals(2),
                    );
                    ui.end_row();

                    ui.label(RichText::new("Aim Sensitivity").color(pal.muted));
                    ui.add(
                        egui::Slider::new(&mut self.profile.aim_sensitivity, 0.1..=5.0)
                            .fixed_decimals(2),
                    );
                    ui.end_row();

                    ui.label(RichText::new("Invert Y").color(pal.muted));
                    ui.checkbox(&mut self.profile.invert_y, "Invert vertical aim");
                    ui.end_row();

                    ui.label(RichText::new("Gamepad").color(pal.muted));
                    ui.checkbox(&mut self.profile.gamepad_enabled, "Enable XInput");
                    ui.end_row();

                    ui.label(RichText::new("Left Stick").color(pal.muted));
                    ui.checkbox(&mut self.profile.left_stick_to_wasd, "Map to WASD");
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.label(RichText::new("Gamepad Bindings").color(pal.text).strong());
            if self.profile.gamepad_bindings.is_empty() {
                ui.label(RichText::new("No gamepad button bindings yet.").color(pal.muted));
            } else {
                let mut remove_idx = None;
                for (idx, bind) in self.profile.gamepad_bindings.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        pill_badge(ui, bind.button.label(), accent, false);
                        ui.label(RichText::new("->").color(pal.muted));
                        ui.label(RichText::new(&bind.target_key).color(pal.text).strong());
                        if !bind.label.is_empty() {
                            ui.label(RichText::new(format!("({})", bind.label)).color(pal.muted));
                        }
                        if ui
                            .small_button("x")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    });
                }
                if let Some(idx) = remove_idx {
                    self.profile.gamepad_bindings.remove(idx);
                }
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("gp_bind_btn_combo")
                    .width(72.0)
                    .selected_text(self.new_gamepad_button.label())
                    .show_ui(ui, |ui| {
                        for btn in GamepadButton::ALL {
                            ui.selectable_value(&mut self.new_gamepad_button, btn, btn.label());
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_gamepad_target_key)
                        .desired_width(54.0)
                        .hint_text("Key"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_gamepad_label)
                        .desired_width(64.0)
                        .hint_text("Label"),
                );
                let can_bind = !self.new_gamepad_target_key.trim().is_empty();
                let bind_resp = ui
                    .add_enabled(can_bind, egui::Button::new("+ Bind").small())
                    .on_disabled_hover_text("Enter a target key first.");
                let bind_resp = if can_bind {
                    bind_resp.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    bind_resp
                };
                if bind_resp.clicked() {
                    let target = self.new_gamepad_target_key.trim().to_string();
                    if !target.is_empty() {
                        self.profile.gamepad_bindings.push(GamepadBind {
                            button: self.new_gamepad_button,
                            target_key: target,
                            label: self.new_gamepad_label.trim().to_string(),
                        });
                    }
                }
            });
        });
    }

    fn render_profile_metadata(&mut self, ui: &mut Ui, theme: &ThemeConfig) {
        let pal = palette(theme);
        egui::CollapsingHeader::new(RichText::new("Profile Metadata").color(pal.text).strong())
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new("keymapper_profile_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Name").color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.profile.name).desired_width(140.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Package").color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.profile.package_name)
                                .desired_width(140.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Orientation").color(pal.muted));
                        ui.horizontal_wrapped(|ui| {
                            if segmented_pill(
                                ui,
                                theme,
                                self.profile.orientation_portrait,
                                "Portrait (9:16)",
                            )
                            .clicked()
                            {
                                self.profile.orientation_portrait = true;
                            }
                            if segmented_pill(
                                ui,
                                theme,
                                !self.profile.orientation_portrait,
                                "Landscape (16:9)",
                            )
                            .clicked()
                            {
                                self.profile.orientation_portrait = false;
                            }
                        });
                        ui.end_row();
                    });
            });
    }

    fn render_node_inspector(&mut self, ui: &mut Ui, theme: &ThemeConfig) {
        let pal = palette(theme);
        egui::CollapsingHeader::new(
            RichText::new("Selected Keybind Node")
                .color(pal.text)
                .strong(),
        )
        .default_open(true)
        .show(ui, |ui| {
            let Some(idx) = self.selected_node else {
                ui.label(
                    RichText::new("Click a node on the canvas to inspect or drag it.")
                        .color(pal.muted),
                );
                return;
            };
            let Some(node) = self.profile.nodes.get_mut(idx) else {
                ui.label(RichText::new("No node selected.").color(pal.muted));
                return;
            };

            egui::Grid::new("node_inspector_grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| match node {
                    KeyBindNode::WasdJoystick {
                        up,
                        down,
                        left,
                        right,
                        center,
                        radius,
                    } => {
                        ui.label(RichText::new("Type").color(pal.muted));
                        ui.label(RichText::new("Movement Joystick").color(pal.text).strong());
                        ui.end_row();
                        ui.label(RichText::new("Preset").color(pal.muted));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button("WASD")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                *up = "W".to_string();
                                *down = "S".to_string();
                                *left = "A".to_string();
                                *right = "D".to_string();
                            }
                            if ui
                                .small_button("ZQSD")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                *up = "Z".to_string();
                                *down = "S".to_string();
                                *left = "Q".to_string();
                                *right = "D".to_string();
                            }
                            if ui
                                .small_button("Arrows")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                *up = "Up".to_string();
                                *down = "Down".to_string();
                                *left = "Left".to_string();
                                *right = "Right".to_string();
                            }
                        });
                        ui.end_row();
                        ui.label(RichText::new("Keys (U/D/L/R)").color(pal.muted));
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::TextEdit::singleline(up).desired_width(26.0));
                            ui.add(egui::TextEdit::singleline(down).desired_width(26.0));
                            ui.add(egui::TextEdit::singleline(left).desired_width(26.0));
                            ui.add(egui::TextEdit::singleline(right).desired_width(26.0));
                        });
                        ui.end_row();
                        edit_norm_pos_row(ui, "Center", center, pal.muted);
                        ui.label(RichText::new("Radius").color(pal.muted));
                        ui.add(egui::Slider::new(radius, 0.04..=0.35));
                        ui.end_row();
                    }
                    KeyBindNode::Tap { key, pos, label } => {
                        ui.label(RichText::new("Type").color(pal.muted));
                        ui.label(RichText::new("Tap").color(pal.text).strong());
                        ui.end_row();
                        ui.label(RichText::new("Key").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(key).desired_width(135.0));
                        ui.end_row();
                        ui.label(RichText::new("Label").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(label).desired_width(135.0));
                        ui.end_row();
                        edit_norm_pos_row(ui, "Position", pos, pal.muted);
                    }
                    KeyBindNode::Swipe {
                        key,
                        start,
                        end,
                        duration_ms,
                        label,
                    } => {
                        ui.label(RichText::new("Type").color(pal.muted));
                        ui.label(RichText::new("Swipe").color(pal.text).strong());
                        ui.end_row();
                        ui.label(RichText::new("Key").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(key).desired_width(135.0));
                        ui.end_row();
                        ui.label(RichText::new("Label").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(label).desired_width(135.0));
                        ui.end_row();
                        edit_norm_pos_row(ui, "Start", start, pal.muted);
                        edit_norm_pos_row(ui, "End", end, pal.muted);
                        ui.label(RichText::new("Duration (ms)").color(pal.muted));
                        ui.add(egui::DragValue::new(duration_ms).range(10..=2000));
                        ui.end_row();
                    }
                    KeyBindNode::SkillShot {
                        key,
                        origin,
                        max_radius,
                        label,
                    } => {
                        ui.label(RichText::new("Type").color(pal.muted));
                        ui.label(RichText::new("SkillShot").color(pal.text).strong());
                        ui.end_row();
                        ui.label(RichText::new("Key").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(key).desired_width(135.0));
                        ui.end_row();
                        ui.label(RichText::new("Label").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(label).desired_width(135.0));
                        ui.end_row();
                        edit_norm_pos_row(ui, "Origin", origin, pal.muted);
                        ui.label(RichText::new("Max Radius").color(pal.muted));
                        ui.add(egui::Slider::new(max_radius, 0.04..=0.40));
                        ui.end_row();
                    }
                    KeyBindNode::AimPan {
                        toggle_key,
                        sensitivity,
                        anchor,
                    } => {
                        ui.label(RichText::new("Type").color(pal.muted));
                        ui.label(RichText::new("AimPan").color(pal.text).strong());
                        ui.end_row();
                        ui.label(RichText::new("Toggle Key").color(pal.muted));
                        ui.add(egui::TextEdit::singleline(toggle_key).desired_width(135.0));
                        ui.end_row();
                        ui.label(RichText::new("Sensitivity").color(pal.muted));
                        ui.add(egui::Slider::new(sensitivity, 0.1..=5.0));
                        ui.end_row();
                        edit_norm_pos_row(ui, "Anchor", anchor, pal.muted);
                    }
                });
        });
    }

    fn render_macro_editor(&mut self, ui: &mut Ui, theme: &ThemeConfig) {
        let pal = palette(theme);
        egui::CollapsingHeader::new(RichText::new("Macro Sequences").color(pal.text).strong())
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("+ New Macro")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.profile.macros.push(MacroSequence {
                            id: Uuid::new_v4(),
                            name: format!("Macro {}", self.profile.macros.len() + 1),
                            trigger_key: "F2".to_string(),
                            repeat_count: 1,
                            steps: vec![
                                MacroStep::Tap {
                                    pos: NormPos::new(0.5, 0.5),
                                },
                                MacroStep::Wait { ms: 100 },
                            ],
                        });
                        self.selected_macro = Some(self.profile.macros.len() - 1);
                    }
                    let can_del = self
                        .selected_macro
                        .is_some_and(|i| i < self.profile.macros.len());
                    let del_macro_resp = ui
                        .add_enabled(can_del, egui::Button::new("Delete Macro"))
                        .on_disabled_hover_text("Select a macro first.");
                    let del_macro_resp = if can_del {
                        del_macro_resp.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        del_macro_resp
                    };
                    if del_macro_resp.clicked() {
                        if let Some(i) = self.selected_macro {
                            self.profile.macros.remove(i);
                            self.selected_macro = if self.profile.macros.is_empty() {
                                None
                            } else {
                                Some(i.min(self.profile.macros.len() - 1))
                            };
                        }
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    for (i, m) in self.profile.macros.iter().enumerate() {
                        let selected = self.selected_macro == Some(i);
                        if segmented_pill(
                            ui,
                            theme,
                            selected,
                            &format!("{} ({})", m.name, m.trigger_key),
                        )
                        .clicked()
                        {
                            self.selected_macro = Some(i);
                        }
                    }
                });

                let Some(m_idx) = self.selected_macro else {
                    ui.label(RichText::new("No macro selected.").color(pal.muted));
                    return;
                };
                let Some(macro_seq) = self.profile.macros.get_mut(m_idx) else {
                    return;
                };

                egui::Grid::new("macro_meta_grid")
                    .num_columns(2)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Name").color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut macro_seq.name).desired_width(135.0),
                        );
                        ui.end_row();
                        ui.label(RichText::new("Trigger Key").color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut macro_seq.trigger_key)
                                .desired_width(135.0),
                        );
                        ui.end_row();
                        ui.label(RichText::new("Repeat Count").color(pal.muted));
                        ui.add(egui::DragValue::new(&mut macro_seq.repeat_count).range(1..=100));
                        ui.end_row();
                    });

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button("+ Tap")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        macro_seq.steps.push(MacroStep::Tap {
                            pos: NormPos::new(0.5, 0.5),
                        });
                    }
                    if ui
                        .small_button("+ Swipe")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        macro_seq.steps.push(MacroStep::Swipe {
                            start: NormPos::new(0.5, 0.65),
                            end: NormPos::new(0.5, 0.45),
                            duration_ms: 90,
                        });
                    }
                    if ui
                        .small_button("+ Wait")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        macro_seq.steps.push(MacroStep::Wait { ms: 100 });
                    }
                    if ui
                        .small_button("+ Key")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        macro_seq.steps.push(MacroStep::KeyPress {
                            key: "Space".to_string(),
                        });
                    }
                });

                let mut remove_step: Option<usize> = None;
                for (s_idx, step) in macro_seq.steps.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{}.", s_idx + 1)).color(pal.muted));
                        match step {
                            MacroStep::Tap { pos } => {
                                ui.label(RichText::new("Tap").color(pal.text));
                                ui.add(
                                    egui::DragValue::new(&mut pos.x)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut pos.y)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                            }
                            MacroStep::Swipe {
                                start,
                                end,
                                duration_ms,
                            } => {
                                ui.label(RichText::new("Swipe").color(pal.text));
                                ui.add(
                                    egui::DragValue::new(&mut start.x)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut start.y)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.label(RichText::new("->").color(pal.muted));
                                ui.add(
                                    egui::DragValue::new(&mut end.x)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut end.y)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(egui::DragValue::new(duration_ms).suffix("ms"));
                            }
                            MacroStep::KeyPress { key } => {
                                ui.label(RichText::new("Key").color(pal.text));
                                ui.add(egui::TextEdit::singleline(key).desired_width(72.0));
                            }
                            MacroStep::Wait { ms } => {
                                ui.label(RichText::new("Wait").color(pal.text));
                                ui.add(egui::DragValue::new(ms).range(1..=10000).suffix("ms"));
                            }
                        }
                        if ui
                            .small_button("x")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            remove_step = Some(s_idx);
                        }
                    });
                }
                if let Some(idx) = remove_step {
                    macro_seq.steps.remove(idx);
                }
            });
    }
}

fn edit_norm_pos_row(ui: &mut Ui, label: &str, pos: &mut NormPos, label_color: Color32) {
    ui.label(RichText::new(label).color(label_color));
    ui.horizontal(|ui| {
        ui.label(RichText::new("X").color(label_color));
        ui.add(
            egui::DragValue::new(&mut pos.x)
                .speed(0.005)
                .range(0.0..=1.0),
        );
        ui.label(RichText::new("Y").color(label_color));
        ui.add(
            egui::DragValue::new(&mut pos.y)
                .speed(0.005)
                .range(0.0..=1.0),
        );
    });
    ui.end_row();
}

/// Returns warning messages for any `Tap` or `SkillShot` node whose position
/// sits inside a `WasdJoystick` movement circle.
pub fn detect_joystick_overlaps(nodes: &[KeyBindNode], portrait: bool) -> Vec<String> {
    let (aspect_x, aspect_y) = if portrait {
        (1.0_f32, 16.0_f32 / 9.0_f32)
    } else {
        (16.0_f32 / 9.0_f32, 1.0_f32)
    };

    let joysticks: Vec<(NormPos, f32)> = nodes
        .iter()
        .filter_map(|n| match n {
            KeyBindNode::WasdJoystick { center, radius, .. } => Some((*center, *radius)),
            _ => None,
        })
        .collect();

    if joysticks.is_empty() {
        return Vec::new();
    }

    let mut warnings = Vec::new();
    for node in nodes {
        let (pos, label, key) = match node {
            KeyBindNode::Tap { key, pos, label } => (*pos, label.as_str(), key.as_str()),
            KeyBindNode::SkillShot {
                key, origin, label, ..
            } => (*origin, label.as_str(), key.as_str()),
            _ => continue,
        };
        let display_label = if label.trim().is_empty() { key } else { label };
        let overlaps = joysticks.iter().any(|(center, radius)| {
            let dx = (pos.x - center.x) * aspect_x;
            let dy = (pos.y - center.y) * aspect_y;
            dx.hypot(dy) <= *radius
        });
        if overlaps {
            warnings.push(format!(
                "Warning: '{display_label}' sits inside the movement stick."
            ));
        }
    }
    warnings
}

/// Computes a centered 9:16 (portrait) or 16:9 (landscape) viewport rectangle inside `available`.
pub fn compute_viewport_rect(available: Rect, portrait: bool) -> Rect {
    let aspect = if portrait { 9.0 / 16.0 } else { 16.0 / 9.0 };
    let pad = 12.0;
    let max_w = (available.width() - pad * 2.0).max(120.0);
    let max_h = (available.height() - pad * 2.0).max(180.0);

    let (w, h) = if max_w / max_h > aspect {
        (max_h * aspect, max_h)
    } else {
        (max_w, max_w / aspect)
    };

    Rect::from_center_size(available.center(), Vec2::new(w, h))
}

/// Converts a normalized [`NormPos`] (`0.0..=1.0`) into screen coordinates inside `viewport`.
pub fn norm_to_screen(pos: NormPos, viewport: Rect) -> Pos2 {
    Pos2::new(
        viewport.left() + pos.x.clamp(0.0, 1.0) * viewport.width(),
        viewport.top() + pos.y.clamp(0.0, 1.0) * viewport.height(),
    )
}

/// Converts a screen coordinate inside `viewport` into a clamped [`NormPos`].
pub fn screen_to_norm(pos: Pos2, viewport: Rect) -> NormPos {
    let nx = if viewport.width() > 0.0 {
        (pos.x - viewport.left()) / viewport.width()
    } else {
        0.5
    };
    let ny = if viewport.height() > 0.0 {
        (pos.y - viewport.top()) / viewport.height()
    } else {
        0.5
    };
    NormPos::new(nx, ny)
}

/// Converts a normalized [`NormPos`] (`0.0..=1.0`) to reference pixel coordinates
/// (`1080x1920` for portrait, `1920x1080` for landscape).
pub fn norm_to_ref_px(pos: NormPos, portrait: bool) -> (u32, u32) {
    let (w, h) = if portrait {
        (1080.0_f32, 1920.0_f32)
    } else {
        (1920.0_f32, 1080.0_f32)
    };
    let px = (pos.x.clamp(0.0, 1.0) * w).round() as u32;
    let py = (pos.y.clamp(0.0, 1.0) * h).round() as u32;
    (px, py)
}

/// Formats a normalized position and its reference pixel coordinates for the canvas readout.
pub fn format_coord_readout(pos: NormPos, portrait: bool) -> String {
    let clamped = NormPos::new(pos.x, pos.y);
    let (px, py) = norm_to_ref_px(clamped, portrait);
    format!(
        "Norm ({:.2}, {:.2}) · Px ({px}, {py})",
        clamped.x, clamped.y
    )
}

fn draw_tactical_grid(
    painter: &egui::Painter,
    viewport: Rect,
    accent: Color32,
    text_muted: Color32,
) {
    let minor_color =
        Color32::from_rgba_unmultiplied(text_muted.r(), text_muted.g(), text_muted.b(), 18);
    let major_color =
        Color32::from_rgba_unmultiplied(text_muted.r(), text_muted.g(), text_muted.b(), 38);
    let crosshair_color = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 55);

    // 8x8 minor tactical subdivisions + 4x4 major lines
    for step in 1..8 {
        let t = step as f32 / 8.0;
        let color = if step == 4 {
            crosshair_color
        } else if step % 2 == 0 {
            major_color
        } else {
            minor_color
        };
        let x = viewport.left() + viewport.width() * t;
        painter.line_segment(
            [
                Pos2::new(x, viewport.top()),
                Pos2::new(x, viewport.bottom()),
            ],
            Stroke::new(1.0_f32, color),
        );
        let y = viewport.top() + viewport.height() * t;
        painter.line_segment(
            [
                Pos2::new(viewport.left(), y),
                Pos2::new(viewport.right(), y),
            ],
            Stroke::new(1.0_f32, color),
        );
    }

    // Center reticle ticks
    let c = viewport.center();
    let reticle = Stroke::new(
        1.5_f32,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 120),
    );
    painter.line_segment(
        [Pos2::new(c.x - 8.0, c.y), Pos2::new(c.x + 8.0, c.y)],
        reticle,
    );
    painter.line_segment(
        [Pos2::new(c.x, c.y - 8.0), Pos2::new(c.x, c.y + 8.0)],
        reticle,
    );
}

fn node_handle_pos(nodes: &[KeyBindNode], target: DragTarget) -> Option<NormPos> {
    let node = nodes.get(target.node_index)?;
    match (node, target.handle) {
        (KeyBindNode::WasdJoystick { center, .. }, HandleKind::Primary) => Some(*center),
        (KeyBindNode::Tap { pos, .. }, HandleKind::Primary) => Some(*pos),
        (KeyBindNode::Swipe { start, .. }, HandleKind::Primary) => Some(*start),
        (KeyBindNode::Swipe { end, .. }, HandleKind::SwipeEnd) => Some(*end),
        (KeyBindNode::SkillShot { origin, .. }, HandleKind::Primary) => Some(*origin),
        (KeyBindNode::AimPan { anchor, .. }, HandleKind::Primary) => Some(*anchor),
        _ => None,
    }
}

fn canvas_overlay_colors(
    theme: &ThemeConfig,
    has_bg_texture: bool,
) -> (Color32, Color32, Color32, Color32) {
    let pal = palette(theme);
    let accent = rgba_to_color32(theme.accent);
    if has_bg_texture {
        let luminance = 0.299 * f32::from(accent.r())
            + 0.587 * f32::from(accent.g())
            + 0.114 * f32::from(accent.b());
        let bright_accent = if luminance < 120.0 {
            Color32::from_rgb(0x8A, 0xB0, 0xFF)
        } else {
            accent
        };
        (
            Color32::from_rgb(0x25, 0x27, 0x2B),
            bright_accent,
            Color32::from_rgb(0xEC, 0xED, 0xEF),
            Color32::from_rgb(0xA9, 0xAD, 0xB5),
        )
    } else {
        (pal.surface, accent, pal.text, pal.muted)
    }
}

fn compute_readout_box_width(available_width: f32, viewport_width: f32) -> f32 {
    (available_width - 16.0)
        .max(viewport_width)
        .min(available_width)
        .max(1.0)
}

fn find_hit_target(nodes: &[KeyBindNode], pointer: Pos2, viewport: Rect) -> Option<DragTarget> {
    if let Some(hit) = find_nearest_handle(nodes, pointer, viewport) {
        return Some(hit);
    }

    let min_dim = viewport.width().min(viewport.height());
    let mut best: Option<(f32, usize)> = None;
    for (idx, node) in nodes.iter().enumerate() {
        if let KeyBindNode::WasdJoystick { center, radius, .. } = node {
            let r_px = (radius * min_dim).max(24.0);
            let dist = norm_to_screen(*center, viewport).distance(pointer);
            if dist <= r_px && best.is_none_or(|(b_dist, _)| dist < b_dist) {
                best = Some((dist, idx));
            }
        }
    }

    best.map(|(_, node_index)| DragTarget {
        node_index,
        handle: HandleKind::Primary,
    })
}

fn find_nearest_handle(nodes: &[KeyBindNode], pointer: Pos2, viewport: Rect) -> Option<DragTarget> {
    let mut best: Option<(f32, DragTarget)> = None;

    for (idx, node) in nodes.iter().enumerate() {
        let mut consider = |pos: NormPos, handle: HandleKind| {
            let dist = norm_to_screen(pos, viewport).distance(pointer);
            if dist <= HANDLE_HIT_RADIUS_PX && best.is_none_or(|(b_dist, _)| dist < b_dist) {
                best = Some((
                    dist,
                    DragTarget {
                        node_index: idx,
                        handle,
                    },
                ));
            }
        };

        match node {
            KeyBindNode::WasdJoystick { center, .. } => consider(*center, HandleKind::Primary),
            KeyBindNode::Tap { pos, .. } => consider(*pos, HandleKind::Primary),
            KeyBindNode::Swipe { start, end, .. } => {
                consider(*start, HandleKind::Primary);
                consider(*end, HandleKind::SwipeEnd);
            }
            KeyBindNode::SkillShot { origin, .. } => consider(*origin, HandleKind::Primary),
            KeyBindNode::AimPan { anchor, .. } => consider(*anchor, HandleKind::Primary),
        }
    }

    best.map(|(_, target)| target)
}

fn gamepad_badge_for_key(bindings: &[GamepadBind], key: &str) -> Option<&'static str> {
    bindings
        .iter()
        .find(|bind| bind.target_key.eq_ignore_ascii_case(key))
        .map(|bind| bind.button.label())
}

fn draw_gamepad_badge(
    painter: &egui::Painter,
    center: Pos2,
    label: &str,
    bg_surface: Color32,
    accent: Color32,
) {
    let text = format!("GP:{label}");
    let width = (text.len() as f32 * 5.6 + 8.0).max(26.0);
    let clip = painter.clip_rect();
    let clamped_center = Pos2::new(
        center.x.clamp(
            clip.left() + width * 0.5 + 3.0,
            (clip.right() - width * 0.5 - 3.0).max(clip.left() + width * 0.5 + 3.0),
        ),
        center.y.clamp(
            clip.top() + 9.0,
            (clip.bottom() - 9.0).max(clip.top() + 9.0),
        ),
    );
    let rect = Rect::from_center_size(clamped_center, Vec2::new(width, 14.0));
    painter.rect_filled(rect, Rounding::same(4.0), bg_surface);
    painter.rect_stroke(rect, Rounding::same(4.0), Stroke::new(1.0_f32, accent));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(9.5),
        accent,
    );
}

fn draw_arrowhead(painter: &egui::Painter, start: Pos2, end: Pos2, color: Color32) {
    let dir = end - start;
    let len = dir.length();
    if len < 4.0 {
        return;
    }
    let unit = dir / len;
    let perp = Vec2::new(-unit.y, unit.x);
    let tip = end;
    let left = end - unit * 10.0 + perp * 5.0;
    let right = end - unit * 10.0 - perp * 5.0;
    painter.line_segment([tip, left], Stroke::new(2.0_f32, color));
    painter.line_segment([tip, right], Stroke::new(2.0_f32, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_and_screen_roundtrip_and_clamp() {
        let viewport = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(360.0, 640.0));
        let norm = NormPos::new(0.25, 0.75);
        let screen = norm_to_screen(norm, viewport);
        assert!((screen.x - 190.0).abs() < 1e-4);
        assert!((screen.y - 530.0).abs() < 1e-4);

        let back = screen_to_norm(screen, viewport);
        assert!((back.x - 0.25).abs() < 1e-4);
        assert!((back.y - 0.75).abs() < 1e-4);

        let clamped = screen_to_norm(Pos2::new(-50.0, 9999.0), viewport);
        assert_eq!(clamped, NormPos::new(0.0, 1.0));
    }

    #[test]
    fn viewport_preserves_portrait_and_landscape_aspect() {
        let avail = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 800.0));
        let portrait = compute_viewport_rect(avail, true);
        assert!((portrait.width() / portrait.height() - (9.0 / 16.0)).abs() < 1e-3);

        let landscape = compute_viewport_rect(avail, false);
        assert!((landscape.width() / landscape.height() - (16.0 / 9.0)).abs() < 1e-3);
    }

    #[test]
    fn coord_readout_formats_portrait_and_landscape_pixels() {
        let pos = NormPos::new(0.50, 0.78);
        assert_eq!(norm_to_ref_px(pos, true), (540, 1498));
        assert_eq!(
            format_coord_readout(pos, true),
            "Norm (0.50, 0.78) · Px (540, 1498)"
        );
        assert_eq!(norm_to_ref_px(pos, false), (960, 842));
    }

    #[test]
    fn joystick_overlap_detects_tap_and_skillshot_inside_stick() {
        let nodes = vec![
            KeyBindNode::WasdJoystick {
                up: "W".to_string(),
                down: "S".to_string(),
                left: "A".to_string(),
                right: "D".to_string(),
                center: NormPos::new(0.25, 0.75),
                radius: 0.14,
            },
            KeyBindNode::Tap {
                key: "Space".to_string(),
                pos: NormPos::new(0.26, 0.76),
                label: "Dodge".to_string(),
            },
            KeyBindNode::SkillShot {
                key: "Q".to_string(),
                origin: NormPos::new(0.25, 0.75),
                max_radius: 0.12,
                label: String::new(),
            },
            KeyBindNode::Tap {
                key: "E".to_string(),
                pos: NormPos::new(0.80, 0.80),
                label: "Ultimate".to_string(),
            },
        ];

        let warnings = detect_joystick_overlaps(&nodes, true);
        assert_eq!(
            warnings,
            vec![
                "Warning: 'Dodge' sits inside the movement stick.".to_string(),
                "Warning: 'Q' sits inside the movement stick.".to_string(),
            ]
        );
    }

    #[test]
    fn find_hit_target_detects_joystick_body_and_empty_space() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 640.0));
        let nodes = vec![
            KeyBindNode::WasdJoystick {
                up: "W".to_string(),
                down: "S".to_string(),
                left: "A".to_string(),
                right: "D".to_string(),
                center: NormPos::new(0.5, 0.78),
                radius: 0.14,
            },
            KeyBindNode::Tap {
                key: "Q".to_string(),
                pos: NormPos::new(0.84, 0.76),
                label: "Skill".to_string(),
            },
        ];

        // Inside joystick radius (~50.4 px) but outside 22px handle center
        let stick_center = norm_to_screen(NormPos::new(0.5, 0.78), viewport);
        let stick_body_ptr = Pos2::new(stick_center.x + 35.0, stick_center.y);
        assert_eq!(
            find_hit_target(&nodes, stick_body_ptr, viewport),
            Some(DragTarget {
                node_index: 0,
                handle: HandleKind::Primary,
            })
        );

        // Empty canvas space returns None
        let empty_ptr = norm_to_screen(NormPos::new(0.1, 0.1), viewport);
        assert_eq!(find_hit_target(&nodes, empty_ptr, viewport), None);
    }

    #[test]
    fn canvas_overlay_colors_stay_high_contrast_over_screenshot_in_light_mode() {
        let light = ThemeConfig::clean_light();
        let (surface, accent, text_primary, text_muted) = canvas_overlay_colors(&light, true);
        assert_eq!(surface, Color32::from_rgb(0x25, 0x27, 0x2B));
        assert_eq!(accent, Color32::from_rgb(0x8A, 0xB0, 0xFF));
        assert_eq!(text_primary, Color32::from_rgb(0xEC, 0xED, 0xEF));
        assert_eq!(text_muted, Color32::from_rgb(0xA9, 0xAD, 0xB5));

        let (_, _, light_text, light_muted) = canvas_overlay_colors(&light, false);
        let light_pal = palette(&light);
        assert_eq!(light_text, light_pal.text);
        assert_eq!(light_muted, light_pal.muted);
    }

    #[test]
    fn clamped_readout_width_never_exceeds_available_width() {
        assert_eq!(compute_readout_box_width(400.0, 220.0), 384.0);
        assert_eq!(compute_readout_box_width(200.0, 220.0), 200.0);
        assert_eq!(compute_readout_box_width(0.0, 120.0), 1.0);
    }
}
