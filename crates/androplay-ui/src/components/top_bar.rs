//! Sleek 44px top command bar with branding, breadcrumbs, hardware status badges, and Save CTA.

use androplay_core::AdmissionEstimate;
use egui::{Align, Color32, Frame, Label, Layout, Margin, RichText, Sense, Stroke, Vec2};

use crate::state::{AppState, NavTab, AMBER, GREEN, RED};
use crate::theme_apply::rgba_to_color32;
use crate::ui_kit::{accent_button, compact_gpu_label, pill_badge, status_badge};

/// Renders the fixed 44px top command bar with right-anchored actions and left-aligned branding.
pub fn render_top_bar(state: &mut AppState, ctx: &egui::Context) {
    let bg = rgba_to_color32(state.theme.bg_secondary);
    let primary = rgba_to_color32(state.theme.text_primary);
    let muted = rgba_to_color32(state.theme.text_muted);
    let accent = rgba_to_color32(state.theme.accent);
    let border = Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45);

    egui::TopBottomPanel::top("top_command_bar")
        .exact_height(44.0)
        .frame(
            Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::symmetric(12.0, 6.0)),
        )
        .show(ctx, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if accent_button(ui, &state.theme, "Save")
                    .on_hover_text("Save configuration (Ctrl+S)")
                    .clicked()
                {
                    state.save_config();
                }

                if state.is_dirty() {
                    status_badge(ui, "●", "Unsaved", AMBER, false);
                }

                let (adb_glyph, adb_label, adb_color) = adb_badge_spec(&state.adb_devices, muted);
                status_badge(ui, adb_glyph, &adb_label, adb_color, false);

                let hz = state.host_info.primary_refresh_hz;
                let (hz_glyph, hz_color) = hz_badge_spec(hz, accent);
                let hz_resp = ui.horizontal(|ui| {
                    status_badge(ui, hz_glyph, &format!("{hz} Hz"), hz_color, false);
                });
                if hz <= 60 {
                    ui.interact(
                        hz_resp.response.rect,
                        ui.id().with("top_bar_hz_tooltip"),
                        Sense::hover(),
                    )
                    .on_hover_text(
                        "Monitor supports higher refresh rates in Windows Display Settings",
                    );
                }

                if let Some(gpu_name) = state.host_info.gpu_names.first() {
                    let gpu_label = compact_gpu_label(gpu_name);
                    if !gpu_label.is_empty() {
                        status_badge(ui, "", &gpu_label, muted, false);
                    }
                }

                let admission = state.admission_estimate_for_selected();
                let (adm_glyph, adm_label, adm_color) = admission_badge_spec(&admission);
                let adm_resp = ui.horizontal(|ui| {
                    status_badge(ui, adm_glyph, &adm_label, adm_color, false);
                });
                ui.interact(
                    adm_resp.response.rect,
                    ui.id().with("top_bar_admission_tooltip"),
                    Sense::hover(),
                )
                .on_hover_text(format!(
                    "Admission headroom: ~{} slot(s) at {} MB/instance ({} MB / {} MB RAM free)",
                    admission.estimated_slots,
                    admission.instance_ram_mb,
                    admission.available_ram_mb,
                    admission.total_ram_mb
                ));

                // Allocate remaining left width so branding/breadcrumb truncate cleanly without clipping Save.
                let remaining = ui.available_size();
                ui.allocate_ui_with_layout(
                    remaining,
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 8.0;

                        if let Some(tex) = &state.logo_texture {
                            ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(26.0)));
                        } else {
                            pill_badge(ui, "AP", accent, true);
                        }

                        ui.label(RichText::new("AndroPlay").size(15.0).color(primary).strong());
                        status_badge(ui, "", "v0.1", muted, false);
                        ui.label(RichText::new("·").color(muted));
                        ui.label(
                            RichText::new(state.active_tab.label())
                                .size(12.5)
                                .color(muted),
                        );

                        if matches!(
                            state.active_tab,
                            NavTab::Instances | NavTab::Tuning | NavTab::Graphics
                        ) {
                            if let Some(inst) = state.current_instance() {
                                ui.label(RichText::new("›").size(12.5).color(muted));
                                ui.add(
                                    Label::new(
                                        RichText::new(&inst.name)
                                            .size(12.5)
                                            .color(primary)
                                            .strong(),
                                    )
                                    .truncate(),
                                );
                            }
                        }
                    },
                );
            });
        });
}

fn adb_badge_spec(
    devices: &[androplay_vmm::AdbDevice],
    muted: Color32,
) -> (&'static str, String, Color32) {
    let total = devices.len();
    let has_online = devices.iter().any(|d| d.state == "device");
    let (glyph, color) = if has_online {
        ("●", GREEN)
    } else if total > 0 {
        ("○", AMBER)
    } else {
        ("○", muted)
    };
    (glyph, format!("ADB: {total}"), color)
}

fn hz_badge_spec(hz: u32, mid_accent: Color32) -> (&'static str, Color32) {
    let glyph = if hz >= 120 { "✓" } else { "▲" };
    let color = if hz >= 120 {
        GREEN
    } else if hz <= 60 {
        AMBER
    } else {
        mid_accent
    };
    (glyph, color)
}

fn admission_badge_spec(est: &AdmissionEstimate) -> (&'static str, String, Color32) {
    if est.will_swap {
        if est.estimated_slots == 0 {
            ("!", "Swap Risk".to_string(), RED)
        } else {
            ("▲", "Low RAM".to_string(), AMBER)
        }
    } else if est.estimated_slots >= 2 {
        ("●", format!("~{} slots", est.estimated_slots), GREEN)
    } else {
        let noun = if est.estimated_slots == 1 {
            "slot"
        } else {
            "slots"
        };
        ("▲", format!("~{} {noun}", est.estimated_slots), AMBER)
    }
}

#[cfg(test)]
mod tests {
    use androplay_vmm::AdbDevice;

    use super::*;

    fn dev(state: &str) -> AdbDevice {
        AdbDevice {
            serial: "emulator-5554".to_string(),
            state: state.to_string(),
            model: None,
        }
    }

    #[test]
    fn adb_badge_spec_reflects_online_offline_and_empty_states() {
        let muted = Color32::GRAY;
        assert_eq!(adb_badge_spec(&[], muted), ("○", "ADB: 0".into(), muted));
        assert_eq!(
            adb_badge_spec(&[dev("offline")], muted),
            ("○", "ADB: 1".into(), AMBER)
        );
        assert_eq!(
            adb_badge_spec(&[dev("offline"), dev("device")], muted),
            ("●", "ADB: 2".into(), GREEN)
        );
    }

    #[test]
    fn hz_badge_spec_selects_glyph_and_color_by_refresh_rate() {
        let mid = Color32::LIGHT_BLUE;
        assert_eq!(hz_badge_spec(144, mid), ("✓", GREEN));
        assert_eq!(hz_badge_spec(120, mid), ("✓", GREEN));
        assert_eq!(hz_badge_spec(90, mid), ("▲", mid));
        assert_eq!(hz_badge_spec(60, mid), ("▲", AMBER));
    }

    #[test]
    fn admission_badge_spec_handles_headroom_and_swap_risk() {
        let healthy = AdmissionEstimate {
            total_ram_mb: 32768,
            available_ram_mb: 20480,
            host_reserve_mb: 6144,
            instance_ram_mb: 4096,
            estimated_slots: 4,
            will_swap: false,
        };
        assert_eq!(
            admission_badge_spec(&healthy),
            ("●", "~4 slots".to_string(), GREEN)
        );

        let swap_risk = AdmissionEstimate {
            total_ram_mb: 8192,
            available_ram_mb: 1500,
            host_reserve_mb: 6144,
            instance_ram_mb: 4096,
            estimated_slots: 0,
            will_swap: true,
        };
        assert_eq!(
            admission_badge_spec(&swap_risk),
            ("!", "Swap Risk".to_string(), RED)
        );

        let low_ram = AdmissionEstimate {
            total_ram_mb: 8192,
            available_ram_mb: 4500,
            host_reserve_mb: 6144,
            instance_ram_mb: 4096,
            estimated_slots: 1,
            will_swap: true,
        };
        assert_eq!(
            admission_badge_spec(&low_ram),
            ("▲", "Low RAM".to_string(), AMBER)
        );
    }
}
