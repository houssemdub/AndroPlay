//! Dedicated Graphics & Advanced GPU configuration, DXGI adapter pinning, and ADB telemetry view.

use androplay_core::{
    apply_graphics_preset, AngleBackend, AstcMode, GlEsVersion, GpuAdapterInfo, GpuBackend,
    GpuPowerMode, GraphicsPresetKind, InstanceConfig, TextureCompressionMode,
};
use androplay_vmm::{build_launch_plan, generate_avd_config_ini, GfxFrameStats, RuntimeDiscovery};
use egui::{FontFamily, FontId, RichText, Ui};

use crate::state::{AppState, NavTab, AMBER, BLUE, GREEN, RED};
use crate::theme_apply::{contrasting_text, rgba_to_color32, widget_radius};
use crate::ui_kit::{
    accent_button, card_frame, page_header, pill_badge, section_header, segmented_pill,
    subtle_divider,
};

/// Deferred UI action triggered inside closure-borrowed instance cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GraphicsAction {
    None,
    PinWindowsGpu,
    ApplyLiveAdb,
    SaveConfig,
    SampleGfxInfo,
}

/// Renders the dedicated Graphics & Advanced GPU page with DXGI adapter selection,
/// Vulkan/ANGLE pipeline controls, image fidelity, GPU spoofing, and live `gfxinfo` telemetry.
pub fn render_graphics_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Graphics & Advanced GPU",
        "Harness full DXGI GPU hardware, Vulkan/ANGLE pipeline, image fidelity, and frame pacing",
    );
    ui.add_space(10.0);

    if state.config.instances.is_empty() {
        state.selected_instance = 0;
        card_frame(&state.theme, false).show(ui, |ui| {
            let muted = rgba_to_color32(state.theme.text_muted);
            ui.label(
                RichText::new("No Android instances exist yet. Create or deploy one first.")
                    .color(muted),
            );
            ui.add_space(8.0);
            if accent_button(ui, &state.theme, "Go to Instances").clicked() {
                state.active_tab = NavTab::Instances;
            }
        });
        return;
    }

    if state.selected_instance >= state.config.instances.len() {
        state.selected_instance = state.config.instances.len() - 1;
    }

    let theme = state.theme.clone();
    let primary = rgba_to_color32(theme.text_primary);
    let muted = rgba_to_color32(theme.text_muted);
    let accent = rgba_to_color32(theme.accent);

    // Quick instance switcher + 1-click presets bar
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Instance:").color(muted).strong());
        for idx in 0..state.config.instances.len() {
            let label = state.config.instances[idx].name.clone();
            if segmented_pill(ui, &theme, state.selected_instance == idx, &label).clicked() {
                state.selected_instance = idx;
            }
        }
    });
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("1-Click Presets:").color(muted).strong());
        let inst = &mut state.config.instances[state.selected_instance];
        for (preset, label) in [
            (
                GraphicsPresetKind::EsportsLowLatency,
                "Esports Low-Latency",
            ),
            (
                GraphicsPresetKind::MaxFidelity,
                "Max Fidelity (2x + 4x MSAA)",
            ),
            (GraphicsPresetKind::Balanced120Fps, "Balanced 120 FPS"),
            (
                GraphicsPresetKind::MultiInstanceLite,
                "Multi-Instance Lite",
            ),
        ] {
            let btn = egui::Button::new(RichText::new(label).color(primary).size(12.0))
                .rounding(egui::Rounding::same(widget_radius(&theme)));
            if ui.add(btn).clicked() {
                apply_graphics_preset(inst, preset);
            }
        }
    });
    ui.add_space(10.0);

    let gpu_adapters = state.host_info.gpu_adapters.clone();
    let runtimes = state.runtimes.clone();
    let gfx_stats = state.gfx_stats.clone();
    let is_sampling = state.gfx_stats_rx.is_some();
    let is_applying_adb = state.gfx_tweaks_rx.is_some();
    let mut deferred_action = GraphicsAction::None;

    egui::ScrollArea::vertical()
        .id_salt("graphics_view_scroll")
        .show(ui, |ui| {
            let inst = &mut state.config.instances[state.selected_instance];
            let gfx_pkg = &mut state.gfx_stats_package;

            ui.columns(2, |cols| {
                // ── LEFT COLUMN ───────────────────────────────────────────────
                let left = &mut cols[0];

                // Card 1: Host GPU & VRAM Inventory
                card_frame(&theme, false).show(left, |ui| {
                    section_header(ui, &theme, "DXGI", "Host GPU & VRAM Inventory");
                    subtle_divider(ui, &theme);

                    let auto_selected = inst.graphics.gpu_adapter_index.is_none();
                    if segmented_pill(ui, &theme, auto_selected, "Auto (Best Discrete)").clicked() {
                        inst.graphics.gpu_adapter_index = None;
                    }

                    ui.add_space(4.0);
                    if gpu_adapters.is_empty() {
                        ui.label(
                            RichText::new("No DXGI adapters enumerated on this host.").color(muted),
                        );
                    } else {
                        for adapter in &gpu_adapters {
                            render_adapter_row(ui, &theme, adapter, &mut inst.graphics.gpu_adapter_index);
                            ui.add_space(4.0);
                        }
                    }

                    subtle_divider(ui, &theme);
                    ui.label(
                        RichText::new("Windows GPU Power Mode")
                            .color(primary)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for mode in [
                            GpuPowerMode::HighPerformance,
                            GpuPowerMode::Balanced,
                            GpuPowerMode::PowerSaver,
                        ] {
                            let active = inst.graphics.gpu_power_mode == mode;
                            if segmented_pill(ui, &theme, active, &mode.to_string()).clicked() {
                                inst.graphics.gpu_power_mode = mode;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    if accent_button(ui, &theme, "Pin Discrete GPU in Windows").clicked() {
                        deferred_action = GraphicsAction::PinWindowsGpu;
                    }
                });

                left.add_space(10.0);

                // Card 2: Renderer & API Pipeline
                card_frame(&theme, false).show(left, |ui| {
                    section_header(ui, &theme, "API", "Renderer & API Pipeline");
                    subtle_divider(ui, &theme);

                    egui::Grid::new("gfx_pipeline_grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("GPU Backend:").color(primary));
                            egui::ComboBox::from_id_salt("gfx_backend_combo")
                                .selected_text(inst.gpu.to_string())
                                .show_ui(ui, |ui| {
                                    for b in [
                                        GpuBackend::VulkanHost,
                                        GpuBackend::AngleD3d11,
                                        GpuBackend::OpenGlHost,
                                        GpuBackend::VirtioGpu,
                                        GpuBackend::Auto,
                                    ] {
                                        ui.selectable_value(&mut inst.gpu, b, b.to_string());
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("ANGLE Sub-Backend:").color(primary));
                            egui::ComboBox::from_id_salt("gfx_angle_combo")
                                .selected_text(inst.graphics.angle_backend.to_string())
                                .show_ui(ui, |ui| {
                                    for a in [
                                        AngleBackend::Auto,
                                        AngleBackend::D3d11,
                                        AngleBackend::D3d9,
                                        AngleBackend::Vulkan,
                                        AngleBackend::SwiftShader,
                                    ] {
                                        ui.selectable_value(
                                            &mut inst.graphics.angle_backend,
                                            a,
                                            a.to_string(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("OpenGL ES Version:").color(primary));
                            egui::ComboBox::from_id_salt("gfx_gles_combo")
                                .selected_text(inst.graphics.gl_es_version.to_string())
                                .show_ui(ui, |ui| {
                                    for v in [
                                        GlEsVersion::Auto,
                                        GlEsVersion::Es30,
                                        GlEsVersion::Es31,
                                        GlEsVersion::Es32,
                                    ] {
                                        ui.selectable_value(
                                            &mut inst.graphics.gl_es_version,
                                            v,
                                            v.to_string(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Hardware ASTC Decoding:").color(primary));
                            egui::ComboBox::from_id_salt("gfx_astc_combo")
                                .selected_text(inst.graphics.astc_decoding.to_string())
                                .show_ui(ui, |ui| {
                                    for m in [AstcMode::GpuHardware, AstcMode::Cpu, AstcMode::Off] {
                                        ui.selectable_value(
                                            &mut inst.graphics.astc_decoding,
                                            m,
                                            m.to_string(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Texture Compression:").color(primary));
                            egui::ComboBox::from_id_salt("gfx_tex_combo")
                                .selected_text(inst.graphics.texture_compression.to_string())
                                .show_ui(ui, |ui| {
                                    for t in [
                                        TextureCompressionMode::Auto,
                                        TextureCompressionMode::Astc,
                                        TextureCompressionMode::Bptc,
                                        TextureCompressionMode::Etc2,
                                    ] {
                                        ui.selectable_value(
                                            &mut inst.graphics.texture_compression,
                                            t,
                                            t.to_string(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("GPU Shader / Memory Cache:").color(primary));
                            ui.scope(|ui| {
                                ui.spacing_mut().slider_width = 160.0;
                                ui.style_mut().visuals.widgets.inactive.bg_fill =
                                    rgba_to_color32(theme.text_muted).gamma_multiply(0.35);
                                ui.add(
                                    egui::Slider::new(
                                        &mut inst.graphics.gpu_cache_size_mb,
                                        64..=2048,
                                    )
                                    .suffix(" MB"),
                                );
                            });
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut inst.graphics.vulkan_enabled,
                            RichText::new("Enable Vulkan Passthrough").color(primary),
                        );
                        ui.checkbox(
                            &mut inst.graphics.shader_cache,
                            RichText::new("Persistent Shader Cache").color(primary),
                        );
                        ui.checkbox(
                            &mut inst.graphics.hw_video_decode,
                            RichText::new("Hardware Video Decode").color(primary),
                        );
                    });
                });

                // ── RIGHT COLUMN ──────────────────────────────────────────────
                let right = &mut cols[1];

                // Card 3: Image Quality & Frame Pacing
                card_frame(&theme, false).show(right, |ui| {
                    section_header(ui, &theme, "QUAL", "Image Quality & Frame Pacing");
                    subtle_divider(ui, &theme);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Render Scale:").color(primary).strong());
                        ui.label(
                            RichText::new(format_render_scale(inst.graphics.render_scale))
                                .color(accent)
                                .monospace()
                                .strong(),
                        );
                    });
                    ui.scope(|ui| {
                        ui.spacing_mut().slider_width = 220.0;
                        ui.style_mut().visuals.widgets.inactive.bg_fill =
                            rgba_to_color32(theme.text_muted).gamma_multiply(0.35);
                        ui.add(
                            egui::Slider::new(&mut inst.graphics.render_scale, 0.50..=2.00)
                                .step_by(0.05)
                                .suffix("x"),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        for scale in [0.75_f32, 1.00, 1.25, 1.50, 2.00] {
                            let active = (inst.graphics.render_scale - scale).abs() < 0.025;
                            let label = format_render_scale(scale);
                            if segmented_pill(ui, &theme, active, &label).clicked() {
                                inst.graphics.render_scale = scale;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(RichText::new("MSAA Anti-Aliasing:").color(primary).strong());
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        for (samples, label) in [(0_u8, "Off"), (2, "2x"), (4, "4x"), (8, "8x")] {
                            if segmented_pill(
                                ui,
                                &theme,
                                inst.graphics.msaa_samples == samples,
                                label,
                            )
                            .clicked()
                            {
                                inst.graphics.msaa_samples = samples;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Anisotropic Filtering:")
                            .color(primary)
                            .strong(),
                    );
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        for level in [1_u8, 2, 4, 8, 16] {
                            let label = format!("{level}x");
                            if segmented_pill(
                                ui,
                                &theme,
                                inst.graphics.anisotropic_filtering == level,
                                &label,
                            )
                            .clicked()
                            {
                                inst.graphics.anisotropic_filtering = level;
                            }
                        }
                    });

                    subtle_divider(ui, &theme);
                    ui.label(RichText::new("Frame Pacing:").color(primary).strong());
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut inst.graphics.low_latency_present,
                            RichText::new("Low-Latency Present (Queue Depth 1)").color(primary),
                        );
                        ui.checkbox(
                            &mut inst.graphics.vsync,
                            RichText::new("VSync").color(primary),
                        );
                        ui.checkbox(
                            &mut inst.graphics.triple_buffering,
                            RichText::new("Triple Buffering").color(primary),
                        );
                    });
                });

                right.add_space(10.0);

                // Card 4: Mobile GPU Spoofer & Live ADB Telemetry
                card_frame(&theme, false).show(right, |ui| {
                    section_header(
                        ui,
                        &theme,
                        "ADB",
                        "Mobile GPU Spoofer & Live ADB Telemetry",
                    );
                    subtle_divider(ui, &theme);

                    ui.label(RichText::new("Spoof Preset:").color(primary).strong());
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (label, renderer, vendor) in gpu_spoof_presets() {
                            let active = match renderer {
                                None => inst.graphics.spoof_gpu_renderer.is_none(),
                                Some(r) => {
                                    inst.graphics.spoof_gpu_renderer.as_deref() == Some(r)
                                }
                            };
                            if segmented_pill(ui, &theme, active, label).clicked() {
                                inst.graphics.spoof_gpu_renderer = renderer.map(str::to_string);
                                inst.graphics.spoof_gpu_vendor = vendor.map(str::to_string);
                            }
                        }
                    });

                    ui.add_space(8.0);
                    let mut renderer_buf = inst
                        .graphics
                        .spoof_gpu_renderer
                        .clone()
                        .unwrap_or_default();
                    let mut vendor_buf = inst.graphics.spoof_gpu_vendor.clone().unwrap_or_default();

                    egui::Grid::new("gfx_spoof_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Renderer String:").color(primary));
                            if ui.text_edit_singleline(&mut renderer_buf).changed() {
                                inst.graphics.spoof_gpu_renderer = non_empty_opt(&renderer_buf);
                            }
                            ui.end_row();

                            ui.label(RichText::new("Vendor String:").color(primary));
                            if ui.text_edit_singleline(&mut vendor_buf).changed() {
                                inst.graphics.spoof_gpu_vendor = non_empty_opt(&vendor_buf);
                            }
                            ui.end_row();
                        });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let apply_label = if is_applying_adb {
                            "Applying via ADB..."
                        } else {
                            "Apply Live via ADB"
                        };
                        if ui
                            .add_enabled(
                                !is_applying_adb,
                                egui::Button::new(
                                    RichText::new(apply_label)
                                        .color(contrasting_text(accent))
                                        .strong(),
                                )
                                .fill(accent)
                                .rounding(egui::Rounding::same(widget_radius(&theme))),
                            )
                            .clicked()
                        {
                            deferred_action = GraphicsAction::ApplyLiveAdb;
                        }

                        let save_btn = egui::Button::new(
                            RichText::new("Save Config").color(primary).strong(),
                        )
                        .rounding(egui::Rounding::same(widget_radius(&theme)));
                        if ui.add(save_btn).clicked() {
                            deferred_action = GraphicsAction::SaveConfig;
                        }
                    });

                    subtle_divider(ui, &theme);
                    ui.label(
                        RichText::new("Live dumpsys gfxinfo Frame Times")
                            .color(primary)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Package:").color(muted));
                        ui.add(
                            egui::TextEdit::singleline(gfx_pkg)
                                .desired_width(190.0)
                                .hint_text("com.xq.archeroii"),
                        );
                        let sample_label = if is_sampling {
                            "Sampling..."
                        } else {
                            "Sample Frame Times"
                        };
                        if ui
                            .add_enabled(
                                !is_sampling,
                                egui::Button::new(RichText::new(sample_label).color(primary)),
                            )
                            .clicked()
                        {
                            deferred_action = GraphicsAction::SampleGfxInfo;
                        }
                    });

                    if let Some(stats) = &gfx_stats {
                        ui.add_space(6.0);
                        render_gfx_stats_pills(ui, stats);
                    } else {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Click 'Sample Frame Times' with an online ADB device to measure P50–P99 frame pacing.")
                                .color(muted)
                                .size(11.5),
                        );
                    }
                });

                right.add_space(10.0);

                // Card 5: Resolved LaunchPlan & config.ini Graphics Preview
                card_frame(&theme, false).show(right, |ui| {
                    section_header(
                        ui,
                        &theme,
                        "PLAN",
                        "Resolved LaunchPlan & config.ini Graphics Preview",
                    );
                    subtle_divider(ui, &theme);

                    let preview = format_graphics_preview(inst, &runtimes);
                    ui.add(
                        egui::TextEdit::multiline(&mut preview.as_str())
                            .font(FontId::new(11.5, FontFamily::Monospace))
                            .desired_width(f32::INFINITY)
                            .desired_rows(9),
                    );
                });
            });
        });

    match deferred_action {
        GraphicsAction::None => {}
        GraphicsAction::PinWindowsGpu => state.pin_discrete_gpu_in_windows(),
        GraphicsAction::ApplyLiveAdb => state.apply_graphics_tweaks_to_active_adb(),
        GraphicsAction::SaveConfig => state.save_config(),
        GraphicsAction::SampleGfxInfo => state.refresh_gfx_stats(),
    }
}

fn render_adapter_row(
    ui: &mut Ui,
    theme: &androplay_core::ThemeConfig,
    adapter: &GpuAdapterInfo,
    selected_index: &mut Option<u32>,
) {
    let muted = rgba_to_color32(theme.text_muted);
    let is_selected = *selected_index == Some(adapter.index);

    ui.horizontal_wrapped(|ui| {
        if segmented_pill(
            ui,
            theme,
            is_selected,
            &format!("[{}] {}", adapter.index, adapter.name),
        )
        .clicked()
        {
            *selected_index = Some(adapter.index);
        }

        let (kind_label, kind_color) = if adapter.is_software {
            ("Software", AMBER)
        } else if adapter.is_discrete {
            ("Discrete", GREEN)
        } else {
            ("Integrated", BLUE)
        };
        pill_badge(ui, kind_label, kind_color, false);

        let vendor = format_gpu_vendor(adapter.vendor_id);
        pill_badge(ui, &vendor, muted, false);
    });

    ui.label(
        RichText::new(format!(
            "    VRAM: {}  ·  Shared RAM: {}",
            format_vram_mb(adapter.dedicated_vram_mb),
            format_vram_mb(adapter.shared_system_memory_mb)
        ))
        .color(muted)
        .size(11.5),
    );
}

fn render_gfx_stats_pills(ui: &mut Ui, stats: &GfxFrameStats) {
    let jank_color = if stats.janky_percent <= 2.0 {
        GREEN
    } else if stats.janky_percent <= 8.0 {
        AMBER
    } else {
        RED
    };

    ui.horizontal_wrapped(|ui| {
        pill_badge(ui, &format!("Total: {}", stats.total_frames), BLUE, false);
        pill_badge(
            ui,
            &format!("Janky: {:.1}% ({})", stats.janky_percent, stats.janky_frames),
            jank_color,
            false,
        );
        pill_badge(ui, &format!("P50: {:.1} ms", stats.p50_ms), GREEN, false);
        pill_badge(ui, &format!("P90: {:.1} ms", stats.p90_ms), BLUE, false);
        pill_badge(ui, &format!("P95: {:.1} ms", stats.p95_ms), AMBER, false);
        pill_badge(ui, &format!("P99: {:.1} ms", stats.p99_ms), RED, false);
    });
}

fn format_graphics_preview(inst: &InstanceConfig, runtimes: &RuntimeDiscovery) -> String {
    let mut lines = Vec::new();

    match build_launch_plan(inst, runtimes) {
        Ok(plan) => {
            let gpu_args: Vec<String> = plan
                .args
                .iter()
                .filter(|a| {
                    let lower = a.to_ascii_lowercase();
                    lower.contains("gpu")
                        || lower.contains("vulkan")
                        || lower.contains("angle")
                        || lower.contains("gl")
                        || lower.contains("virtio")
                        || lower.contains("display")
                        || lower.contains("feature")
                })
                .cloned()
                .collect();

            lines.push(format!("Program: {}", plan.program.display()));
            if gpu_args.is_empty() {
                lines.push("GPU Args: (none for selected backend)".to_string());
            } else {
                lines.push(format!("GPU Args: {}", gpu_args.join(" ")));
            }

            if plan.env.is_empty() {
                lines.push("GPU Env: (none)".to_string());
            } else {
                lines.push("GPU Env:".to_string());
                for (k, v) in &plan.env {
                    lines.push(format!("  {k}={v}"));
                }
            }
        }
        Err(err) => {
            lines.push(format!("LaunchPlan unavailable: {err}"));
        }
    }

    lines.push(String::new());
    lines.push("config.ini (hw.gpu.* / cache):".to_string());
    for line in generate_avd_config_ini(inst).lines() {
        if line.starts_with("hw.gpu.") || line.starts_with("hw.gl") || line.starts_with("disk.cache")
        {
            lines.push(format!("  {line}"));
        }
    }

    lines.join("\n")
}

/// Formats a PCI vendor ID into a human-readable GPU vendor name.
pub fn format_gpu_vendor(vendor_id: u32) -> String {
    match vendor_id {
        0x10DE => "NVIDIA".to_string(),
        0x1002 | 0x1022 => "AMD".to_string(),
        0x8086 => "Intel".to_string(),
        0x1414 => "Microsoft".to_string(),
        0x5143 => "Qualcomm".to_string(),
        other => format!("0x{other:04X}"),
    }
}

/// Formats megabytes of video/shared memory into `MB` or `GB`.
pub fn format_vram_mb(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

/// Formats a render scale multiplier as a compact `0.75x`..`2.00x` label.
pub fn format_render_scale(scale: f32) -> String {
    format!("{scale:.2}x")
}

fn non_empty_opt(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn gpu_spoof_presets() -> [(&'static str, Option<&'static str>, Option<&'static str>); 5] {
    [
        ("None (Native)", None, None),
        ("Adreno 750", Some("Adreno (TM) 750"), Some("Qualcomm")),
        ("Adreno 740", Some("Adreno (TM) 740"), Some("Qualcomm")),
        ("Mali-G720", Some("Mali-G720"), Some("ARM")),
        ("Immortalis-G720", Some("Immortalis-G720"), Some("ARM")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_gpu_vendor_maps_known_pci_ids_and_hex_fallback() {
        assert_eq!(format_gpu_vendor(0x10DE), "NVIDIA");
        assert_eq!(format_gpu_vendor(0x1002), "AMD");
        assert_eq!(format_gpu_vendor(0x8086), "Intel");
        assert_eq!(format_gpu_vendor(0x1414), "Microsoft");
        assert_eq!(format_gpu_vendor(0x1234), "0x1234");
    }

    #[test]
    fn format_vram_mb_formats_mb_and_gb_cleanly() {
        assert_eq!(format_vram_mb(512), "512 MB");
        assert_eq!(format_vram_mb(1024), "1.0 GB");
        assert_eq!(format_vram_mb(16384), "16.0 GB");
    }

    #[test]
    fn format_render_scale_formats_two_decimals() {
        assert_eq!(format_render_scale(0.75), "0.75x");
        assert_eq!(format_render_scale(1.0), "1.00x");
        assert_eq!(format_render_scale(1.5), "1.50x");
        assert_eq!(format_render_scale(2.0), "2.00x");
    }

    #[test]
    fn gpu_spoof_presets_include_native_and_mobile_gpus() {
        let presets = gpu_spoof_presets();
        assert_eq!(presets.len(), 5);
        assert_eq!(presets[0], ("None (Native)", None, None));
        assert_eq!(
            presets[1],
            ("Adreno 750", Some("Adreno (TM) 750"), Some("Qualcomm"))
        );
    }
}
