//! Quiet 44px top command bar with breadcrumbs, capacity text, and optional Hz mismatch notice.

use androplay_core::{AdmissionEstimate, FpsCap};
use egui::{Align, FontId, Frame, Label, Layout, Margin, RichText, Stroke, Vec2};

use crate::state::{AppState, NavTab};
use crate::theme_apply::{palette, semantic};

/// Renders the fixed 44px top bar with breadcrumb navigation and quiet capacity info.
pub fn render_top_bar(state: &mut AppState, ctx: &egui::Context) {
    let pal = palette(&state.theme);
    let sem = semantic(&state.theme);
    let border = pal.outline.gamma_multiply(0.35);

    egui::TopBottomPanel::top("top_command_bar")
        .exact_height(44.0)
        .frame(
            Frame::none()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::symmetric(14.0, 6.0)),
        )
        .show(ctx, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                let admission = state.admission_estimate_for_selected();
                let (cap_text, cap_is_warn) = capacity_text(&admission);
                let cap_color = if cap_is_warn { sem.warn } else { pal.muted };
                ui.label(RichText::new(cap_text).size(12.0).color(cap_color))
                    .on_hover_text(format!(
                        "{} MB free of {} MB ({} MB per instance)",
                        admission.available_ram_mb,
                        admission.total_ram_mb,
                        admission.instance_ram_mb,
                    ));

                if let Some(inst) = state.current_instance() {
                    if let Some(notice) =
                        hz_mismatch_notice(inst.fps_cap, state.host_info.primary_refresh_hz)
                    {
                        const MIN_BREADCRUMB_WIDTH: f32 = 250.0;
                        let max_notice_w = (ui.available_width() - MIN_BREADCRUMB_WIDTH).max(0.0);
                        let natural_w = ui
                            .fonts(|f| {
                                f.layout_no_wrap(
                                    notice.clone(),
                                    FontId::proportional(12.0),
                                    sem.warn,
                                )
                                .size()
                                .x
                            });
                        let alloc_w = natural_w.min(max_notice_w);
                        if alloc_w >= 48.0 {
                            ui.allocate_ui(Vec2::new(alloc_w, ui.available_height()), |ui| {
                                ui.add(
                                    Label::new(RichText::new(&notice).size(12.0).color(sem.warn))
                                        .truncate(),
                                )
                                .on_hover_text(&notice);
                            });
                        }
                    }
                }

                // Allocate remaining left width so branding/breadcrumb truncate cleanly.
                let remaining = ui.available_size().max(Vec2::ZERO);
                ui.allocate_ui_with_layout(
                    remaining,
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if let Some(tex) = &state.logo_texture {
                            ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(22.0)));
                        }

                        ui.label(RichText::new("AndroPlay").size(14.5).color(pal.text).strong());
                        ui.label(RichText::new("›").size(13.0).color(pal.muted));
                        ui.label(
                            RichText::new(state.active_tab.label())
                                .size(13.0)
                                .color(pal.muted),
                        );

                        if state.active_tab == NavTab::Instances {
                            if let Some(inst) = state.current_instance() {
                                ui.label(RichText::new("›").size(13.0).color(pal.muted));
                                ui.add(
                                    Label::new(
                                        RichText::new(&inst.name)
                                            .size(13.0)
                                            .color(pal.text)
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

fn capacity_text(est: &AdmissionEstimate) -> (String, bool) {
    if est.estimated_slots == 0 || est.will_swap {
        ("Low free memory".to_string(), true)
    } else {
        (format!("Room for {} more", est.estimated_slots), false)
    }
}

fn hz_mismatch_notice(fps_cap: FpsCap, host_hz: u32) -> Option<String> {
    let fps = fps_cap.as_u32()?;
    if host_hz > 0 && fps > host_hz {
        Some(format!(
            "Your screen is {host_hz} Hz, so {fps} FPS won't be visible"
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_text_formats_slots_and_low_memory() {
        let healthy = AdmissionEstimate {
            total_ram_mb: 32768,
            available_ram_mb: 20480,
            host_reserve_mb: 6144,
            instance_ram_mb: 4096,
            estimated_slots: 2,
            will_swap: false,
        };
        assert_eq!(capacity_text(&healthy), ("Room for 2 more".to_string(), false));

        let low_ram = AdmissionEstimate {
            total_ram_mb: 8192,
            available_ram_mb: 1500,
            host_reserve_mb: 6144,
            instance_ram_mb: 4096,
            estimated_slots: 0,
            will_swap: true,
        };
        assert_eq!(capacity_text(&low_ram), ("Low free memory".to_string(), true));
    }

    #[test]
    fn hz_mismatch_notice_only_triggers_when_cap_exceeds_host() {
        assert_eq!(hz_mismatch_notice(FpsCap::Fps60, 60), None);
        assert_eq!(hz_mismatch_notice(FpsCap::Fps60, 144), None);
        assert_eq!(hz_mismatch_notice(FpsCap::Unlimited, 60), None);
        assert_eq!(
            hz_mismatch_notice(FpsCap::Fps165, 60),
            Some("Your screen is 60 Hz, so 165 FPS won't be visible".to_string())
        );
    }
}
