//! Main `eframe` application state and UI panels for AndroPlay.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use androplay_core::{
    format_duration_hms, format_last_used, probe_host_hardware, AppConfig, BackendKind,
    CpuAffinityMode, DeviceProfile, FpsCap, GpuBackend, HostHardwareInfo, InstanceConfig,
    Orientation, ThemeConfig,
};
use chrono::Utc;
use androplay_input::KeymapperEngine;
use androplay_vmm::{
    build_launch_plan, create_avd_if_missing, discover_runtimes, generate_avd_config_ini,
    install_qemu_via_winget, AdbClient, AdbDevice, InstanceManager, RuntimeDiscovery,
};
use egui::{
    Color32, FontFamily, FontId, Layout, Pos2, Rect, RichText, Rounding, Sense, Stroke, Ui, Vec2,
};
use sysinfo::System;

use crate::keymapper_view::KeymapperView;
use crate::theme_apply::{apply_theme, color32_to_rgba, contrasting_text, rgba_to_color32};
use crate::ui_kit::{
    accent_button, card_frame, compact_gpu_label, core_affinity_grid, draw_nav_icon,
    paint_card_glow, phone_silhouette_preview, pill_badge, section_header, sparkline,
    subtle_divider, NavIcon,
};

const TELEMETRY_HISTORY_LEN: usize = 60;
const AMBER: Color32 = Color32::from_rgb(245, 166, 35);
const GREEN: Color32 = Color32::from_rgb(46, 213, 115);
const RED: Color32 = Color32::from_rgb(235, 87, 87);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Instances,
    Tuning,
    Keymapper,
    Themes,
    RuntimesAndLogs,
}

/// Root `eframe::App` state for the AndroPlay desktop application.
pub struct AndroPlayApp {
    config: AppConfig,
    config_path: PathBuf,
    theme: ThemeConfig,
    applied_theme_snapshot: Option<ThemeConfig>,
    host_info: HostHardwareInfo,
    runtimes: RuntimeDiscovery,
    adb_devices: Vec<AdbDevice>,
    instance_manager: InstanceManager,
    selected_instance: usize,
    active_tab: NavTab,
    keymapper: KeymapperView,
    package_to_launch: String,
    custom_affinity_hex: String,
    activity_log: Vec<String>,
    sys_monitor: System,
    last_telemetry_poll: Instant,
    telemetry_ticks: u64,
    cpu_history: Vec<f32>,
    ram_history: Vec<f32>,
    current_cpu_pct: f32,
    used_ram_gb: f32,
    total_ram_gb: f32,
    show_config_preview: bool,
    keymapper_engine: Option<KeymapperEngine>,
    qemu_install_rx: Option<Receiver<Result<String, String>>>,
    status_banner: Option<(StatusLevel, String)>,
    logo_texture: Option<egui::TextureHandle>,
}

impl AndroPlayApp {
    /// Initializes the application from persisted `AppConfig`, probes host hardware,
    /// and discovers available Android runtimes.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config_path = AppConfig::default_config_path();
        let mut logs = Vec::new();

        let config = match AppConfig::load_or_default(&config_path) {
            Ok(cfg) => {
                logs.push(format!("Loaded config from {}", config_path.display()));
                cfg
            }
            Err(err) => {
                logs.push(format!("Failed to load config ({err}); using defaults"));
                AppConfig::default()
            }
        };

        let theme = ThemeConfig::by_name(&config.active_theme_name).unwrap_or_default();
        apply_theme(&cc.egui_ctx, &theme);
        let logo_texture = crate::ui_kit::load_logo_texture(&cc.egui_ctx);

        let host_info = probe_host_hardware();
        let runtimes = discover_runtimes();
        let adb_devices = AdbClient::from_discovery(&runtimes)
            .and_then(|client| client.devices())
            .unwrap_or_default();

        let custom_affinity_hex = config
            .instances
            .first()
            .map(|inst| match inst.cpu_affinity {
                CpuAffinityMode::CustomMask(mask) => format!("{mask:X}"),
                _ => "FF".to_string(),
            })
            .unwrap_or_else(|| "FF".to_string());

        let mut sys_monitor = System::new();
        sys_monitor.refresh_cpu_usage();
        sys_monitor.refresh_memory();
        let total_ram_gb = sys_monitor.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let used_ram_gb = sys_monitor.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_pct = if total_ram_gb > 0.0 {
            (used_ram_gb / total_ram_gb) * 100.0
        } else {
            0.0
        };

        logs.push(format!(
            "Host: {} ({}P/{}L cores, {} MB RAM, {} Hz, WHPX={})",
            host_info.cpu_brand,
            host_info.physical_cores,
            host_info.logical_cores,
            host_info.total_ram_mb,
            host_info.primary_refresh_hz,
            if host_info.whpx_supported { "Yes" } else { "No" }
        ));

        Self {
            config,
            config_path,
            theme: theme.clone(),
            applied_theme_snapshot: Some(theme),
            host_info,
            runtimes,
            adb_devices,
            instance_manager: InstanceManager::new(),
            selected_instance: 0,
            active_tab: NavTab::Instances,
            keymapper: KeymapperView::new(),
            package_to_launch: "com.xq.archeroii".to_string(),
            custom_affinity_hex,
            activity_log: logs,
            sys_monitor,
            last_telemetry_poll: Instant::now(),
            telemetry_ticks: 0,
            cpu_history: vec![0.0; 12],
            ram_history: vec![ram_pct; 12],
            current_cpu_pct: 0.0,
            used_ram_gb,
            total_ram_gb,
            show_config_preview: false,
            keymapper_engine: None,
            qemu_install_rx: None,
            status_banner: None,
            logo_texture,
        }
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.activity_log.push(msg.into());
        if self.activity_log.len() > 500 {
            let drain_count = self.activity_log.len() - 500;
            self.activity_log.drain(0..drain_count);
        }
    }

    fn notify(&mut self, level: StatusLevel, msg: impl Into<String>) {
        let text = msg.into();
        self.log(text.clone());
        self.status_banner = Some((level, text));
    }

    fn poll_telemetry(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now.duration_since(self.last_telemetry_poll) >= Duration::from_secs(1) {
            self.last_telemetry_poll = now;
            self.sys_monitor.refresh_cpu_usage();
            self.sys_monitor.refresh_memory();

            self.current_cpu_pct = self.sys_monitor.global_cpu_usage().clamp(0.0, 100.0);
            self.total_ram_gb =
                self.sys_monitor.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
            self.used_ram_gb = self.sys_monitor.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
            let ram_pct = if self.total_ram_gb > 0.0 {
                ((self.used_ram_gb / self.total_ram_gb) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };

            push_history(&mut self.cpu_history, self.current_cpu_pct);
            push_history(&mut self.ram_history, ram_pct);

            self.telemetry_ticks = self.telemetry_ticks.wrapping_add(1);
            if self.telemetry_ticks % 5 == 0 {
                if let Ok(client) = AdbClient::from_discovery(&self.runtimes) {
                    if let Ok(devs) = client.devices() {
                        self.adb_devices = devs;
                    }
                }
            }
        }

        let exited = self.instance_manager.take_recently_exited();
        if !exited.is_empty() {
            for (id, elapsed) in exited {
                if let Some(inst) = self.config.instances.iter_mut().find(|i| i.id == id) {
                    inst.total_runtime_secs = inst.total_runtime_secs.saturating_add(elapsed);
                    let name = inst.name.clone();
                    self.log(format!(
                        "Instance '{name}' exited (session {})",
                        format_duration_hms(elapsed)
                    ));
                }
            }
            if let Err(err) = self.config.save(&self.config_path) {
                self.log(format!("Failed to persist runtime on exit: {err}"));
            }
        }

        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn save_config(&mut self) {
        self.config.active_theme_name = self.theme.name.clone();
        match self.config.save(&self.config_path) {
            Ok(()) => self.notify(
                StatusLevel::Success,
                format!("Saved config to {}", self.config_path.display()),
            ),
            Err(err) => self.notify(StatusLevel::Error, format!("Error saving config: {err}")),
        }
    }

    fn sync_theme_if_changed(&mut self, ctx: &egui::Context) {
        if self.applied_theme_snapshot.as_ref() != Some(&self.theme) {
            apply_theme(ctx, &self.theme);
            self.applied_theme_snapshot = Some(self.theme.clone());
        }
    }

    fn current_instance(&self) -> Option<&InstanceConfig> {
        self.config.instances.get(self.selected_instance)
    }

    fn add_instance(&mut self, inst: InstanceConfig) {
        let name = inst.name.clone();
        self.config.instances.push(inst);
        self.selected_instance = self.config.instances.len() - 1;
        self.notify(StatusLevel::Success, format!("Created instance '{name}'"));
    }

    fn refresh_runtimes_and_devices(&mut self) {
        self.runtimes = discover_runtimes();
        let mut adb_err: Option<String> = None;
        self.adb_devices = match AdbClient::from_discovery(&self.runtimes) {
            Ok(client) => match client.devices() {
                Ok(devs) => devs,
                Err(err) => {
                    adb_err = Some(err.to_string());
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        if let Some(err) = adb_err {
            self.notify(StatusLevel::Warning, format!("ADB devices query failed: {err}"));
        } else {
            self.notify(
                StatusLevel::Info,
                format!(
                    "Refreshed runtimes: adb={}, emulator={}, qemu={}, crosvm={}, wsa={}, adb_devices={}",
                    self.runtimes.adb_path.is_some(),
                    self.runtimes.android_emulator_path.is_some(),
                    self.runtimes.qemu_path.is_some(),
                    self.runtimes.crosvm_path.is_some(),
                    self.runtimes.wsa_installed,
                    self.adb_devices.len()
                ),
            );
        }
    }

    fn render_top_hud(&mut self, ctx: &egui::Context) {
        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);
        let primary = rgba_to_color32(self.theme.text_primary);

        egui::TopBottomPanel::top("top_hud_bar")
            .frame(
                egui::Frame::none()
                    .fill(rgba_to_color32(self.theme.bg_secondary))
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45),
                    ))
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if accent_button(ui, &self.theme, "Save").clicked() {
                        self.save_config();
                    }
                    ui.add_space(6.0);

                    ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                        // Brand emblem
                        if let Some(tex) = &self.logo_texture {
                            ui.add(
                                egui::Image::new(tex)
                                    .fit_to_exact_size(Vec2::splat(28.0)),
                            );
                        } else {
                            pill_badge(ui, "AP", accent, true);
                        }
                        ui.label(
                            RichText::new("ANDROPLAY")
                                .size(16.0)
                                .color(primary)
                                .strong(),
                        );
                        ui.label(
                            RichText::new("v0.1 // RUST")
                                .font(FontId::new(11.0, FontFamily::Monospace))
                                .color(muted),
                        );

                        ui.separator();

                        // Live CPU sparkline + RAM %
                        ui.allocate_ui(Vec2::new(68.0, 20.0), |ui| {
                            sparkline(ui, &self.cpu_history, accent, 20.0, 100.0);
                        });
                        ui.label(
                            RichText::new(format!("CPU {:>2.0}%", self.current_cpu_pct))
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .color(primary),
                        );

                        let ram_pct = self.ram_history.last().copied().unwrap_or(0.0);
                        let ram_ratio = (ram_pct / 100.0).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(ram_ratio)
                                .desired_width(52.0)
                                .desired_height(8.0)
                                .fill(Color32::from_rgb(94, 178, 255)),
                        );
                        ui.label(
                            RichText::new(format!("RAM {:>2.0}%", ram_pct))
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .color(primary),
                        );

                        ui.separator();

                        // Hardware pills
                        let gpu_label = self
                            .host_info
                            .gpu_names
                            .first()
                            .map(|g| compact_gpu_label(g))
                            .unwrap_or_else(|| "Unknown GPU".to_string());
                        pill_badge(ui, &gpu_label, muted, false);

                        let hz = self.host_info.primary_refresh_hz;
                        let hz_color = if hz >= 120 {
                            GREEN
                        } else if hz <= 60 {
                            AMBER
                        } else {
                            accent
                        };
                        pill_badge(ui, &format!("{hz} Hz"), hz_color, false);

                        if self.host_info.whpx_supported {
                            pill_badge(ui, "WHPX READY", GREEN, false);
                        } else {
                            pill_badge(ui, "NO WHPX", AMBER, false);
                        }

                        let adb_color = if self.adb_devices.is_empty() {
                            muted
                        } else {
                            accent
                        };
                        pill_badge(
                            ui,
                            &format!("ADB: {}", self.adb_devices.len()),
                            adb_color,
                            false,
                        );
                    });
                });
            });
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let width = self.theme.sidebar_width.clamp(180.0, 320.0);
        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);
        let primary = rgba_to_color32(self.theme.text_primary);
        let surface = rgba_to_color32(self.theme.bg_surface);

        egui::SidePanel::left("nav_sidebar")
            .exact_width(width)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("NAVIGATION")
                        .font(FontId::new(10.5, FontFamily::Monospace))
                        .color(muted)
                        .strong(),
                );
                ui.add_space(6.0);

                let nav_items = [
                    (NavTab::Instances, NavIcon::Monitor, "Instances"),
                    (NavTab::Tuning, NavIcon::Sliders, "Tuning"),
                    (NavTab::Keymapper, NavIcon::Gamepad, "Keymapper"),
                    (NavTab::Themes, NavIcon::Palette, "Themes"),
                    (NavTab::RuntimesAndLogs, NavIcon::Terminal, "Runtimes & Logs"),
                ];

                for (tab, icon, label) in nav_items {
                    let selected = self.active_tab == tab;
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 34.0),
                        Sense::click(),
                    );

                    if selected || resp.hovered() {
                        let fill = if selected {
                            surface
                        } else {
                            Color32::from_rgba_unmultiplied(
                                surface.r(),
                                surface.g(),
                                surface.b(),
                                140,
                            )
                        };
                        ui.painter().rect_filled(rect, Rounding::same(6.0), fill);
                    }

                    if selected {
                        let bar = egui::Rect::from_min_size(
                            Pos2::new(rect.left(), rect.top() + 5.0),
                            Vec2::new(3.0, rect.height() - 10.0),
                        );
                        ui.painter().rect_filled(bar, Rounding::same(2.0), accent);
                    }

                    let icon_col = if selected { accent } else { muted };
                    let text_col = if selected { primary } else { muted };
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(rect.left() + 20.0, rect.center().y),
                        Vec2::splat(14.0),
                    );
                    draw_nav_icon(ui.painter(), icon_rect, icon, icon_col);
                    ui.painter().text(
                        Pos2::new(rect.left() + 36.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        FontId::new(13.5, FontFamily::Proportional),
                        text_col,
                    );

                    if resp.clicked() {
                        self.active_tab = tab;
                    }
                }

                // Bottom Live Telemetry mini-card
                ui.with_layout(Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(8.0);
                    card_frame(&self.theme, false).show(ui, |ui| {
                        ui.label(
                            RichText::new("[LIVE TELEMETRY]")
                                .font(FontId::new(10.5, FontFamily::Monospace))
                                .color(accent)
                                .strong(),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("CPU")
                                    .font(FontId::new(11.0, FontFamily::Monospace))
                                    .color(muted),
                            );
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.1}%", self.current_cpu_pct))
                                        .font(FontId::new(11.5, FontFamily::Monospace))
                                        .color(primary)
                                        .strong(),
                                );
                            });
                        });
                        sparkline(ui, &self.cpu_history, accent, 28.0, 100.0);

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("RAM")
                                    .font(FontId::new(11.0, FontFamily::Monospace))
                                    .color(muted),
                            );
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{:.1}/{:.0} GB",
                                        self.used_ram_gb, self.total_ram_gb
                                    ))
                                    .font(FontId::new(11.0, FontFamily::Monospace))
                                    .color(primary),
                                );
                            });
                        });
                        let ram_ratio = if self.total_ram_gb > 0.0 {
                            (self.used_ram_gb / self.total_ram_gb).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(ram_ratio)
                                .desired_height(5.0)
                                .fill(Color32::from_rgb(94, 178, 255)),
                        );

                        subtle_divider(ui, &self.theme);
                        let active_count = self.instance_manager.active_instances().len();
                        ui.label(
                            RichText::new(format!(
                                "INST: {}  RUN: {}  ADB: {}",
                                self.config.instances.len(),
                                active_count,
                                self.adb_devices.len()
                            ))
                            .font(FontId::new(10.5, FontFamily::Monospace))
                            .color(muted),
                        );
                    });
                });
            });
    }

    fn render_instances_tab(&mut self, ui: &mut Ui) {
        section_header(ui, &self.theme, "VM", "Android Instances");
        ui.add_space(6.0);

        // Action bar
        ui.horizontal_wrapped(|ui| {
            if accent_button(ui, &self.theme, "+ Gaming Portrait").clicked() {
                let name = format!("Gaming Portrait {}", self.config.instances.len() + 1);
                self.add_instance(InstanceConfig::create_preset_gaming_portrait(name));
            }
            if ui.button("+ Landscape 16:9").clicked() {
                let name = format!("Landscape 16:9 {}", self.config.instances.len() + 1);
                self.add_instance(preset_landscape_16_9(name));
            }
            if ui.button("+ Bliss QEMU").clicked() {
                let name = format!("Bliss QEMU {}", self.config.instances.len() + 1);
                self.add_instance(preset_bliss_qemu(name));
            }
            if ui.button("+ WSA Bridge").clicked() {
                let name = format!("WSA Bridge {}", self.config.instances.len() + 1);
                self.add_instance(preset_wsa_bridge(name));
            }

            ui.separator();

            let has_sel = self.current_instance().is_some();
            if ui
                .add_enabled(has_sel, egui::Button::new("Clone"))
                .clicked()
            {
                if let Some(inst) = self.current_instance().cloned() {
                    let clone_name = format!("{} Copy", inst.name);
                    let cloned = inst.clone_instance(clone_name.clone());
                    self.add_instance(cloned);
                }
            }

            if ui
                .add_enabled(has_sel, egui::Button::new("Delete"))
                .clicked()
            {
                if let Some(inst) = self.current_instance().cloned() {
                    if self.instance_manager.is_running(inst.id) {
                        let _ = self.instance_manager.stop_instance(inst.id);
                    }
                    self.config.instances.remove(self.selected_instance);
                    if self.selected_instance >= self.config.instances.len()
                        && !self.config.instances.is_empty()
                    {
                        self.selected_instance = self.config.instances.len() - 1;
                    }
                    self.notify(StatusLevel::Info, format!("Deleted instance '{}'", inst.name));
                }
            }
        });

        ui.add_space(8.0);

        ui.columns(2, |cols| {
            // Left column: Instance Cards or Quick-Deploy Blueprints
            egui::ScrollArea::vertical()
                .id_salt("instances_scroll")
                .show(&mut cols[0], |ui| {
                    if self.config.instances.is_empty() {
                        self.render_quick_deploy_blueprints(ui);
                    } else {
                        self.render_instance_cards(ui);
                    }
                });

            // Right column: Live ADB & Quick-Launch Deck
            egui::ScrollArea::vertical()
                .id_salt("adb_deck_scroll")
                .show(&mut cols[1], |ui| {
                    self.render_adb_quick_launch_deck(ui);
                });
        });
    }

    fn render_quick_deploy_blueprints(&mut self, ui: &mut Ui) {
        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);
        let primary = rgba_to_color32(self.theme.text_primary);

        ui.label(
            RichText::new("No instances configured yet. Quick-deploy a blueprint:")
                .color(muted),
        );
        ui.add_space(6.0);

        let blueprints = [
            (
                "PORTRAIT",
                "Gaming Portrait (9:16)",
                "1080×1920 · 420 DPI · 165 FPS · Vulkan · ROG Phone 8",
                InstanceConfig::create_preset_gaming_portrait("Gaming Portrait 1"),
            ),
            (
                "16:9",
                "Landscape 16:9 Gaming",
                "1920×1080 · 320 DPI · 165 FPS · Vulkan · 8C/8GB",
                preset_landscape_16_9("Landscape 16:9"),
            ),
            (
                "QEMU",
                "Bliss OS QEMU/WHPX",
                "1920×1080 · VirtIO-GPU · 120 FPS · WHPX Accelerated",
                preset_bliss_qemu("Bliss QEMU"),
            ),
            (
                "WSA",
                "Windows Subsystem for Android",
                "1080×1920 · ANGLE D3D11 · ADB Bridge Mode",
                preset_wsa_bridge("WSA Bridge"),
            ),
        ];

        for (tag, title, spec, preset) in blueprints {
            card_frame(&self.theme, false).show(ui, |ui| {
                ui.horizontal(|ui| {
                    pill_badge(ui, tag, accent, false);
                    ui.label(RichText::new(title).color(primary).strong());
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        if accent_button(ui, &self.theme, "Deploy").clicked() {
                            self.add_instance(preset.clone());
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(spec)
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .color(muted),
                );
            });
            ui.add_space(6.0);
        }
    }

    fn render_instance_cards(&mut self, ui: &mut Ui) {
        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);
        let primary = rgba_to_color32(self.theme.text_primary);
        let bg_primary = rgba_to_color32(self.theme.bg_primary);

        let active_list = self.instance_manager.active_instances();
        let count = self.config.instances.len();
        for idx in 0..count {
            let inst = self.config.instances[idx].clone();
            let selected = self.selected_instance == idx;
            let active_info = active_list.iter().find(|r| r.instance_id == inst.id);
            let running = active_info.is_some();

            let resp = card_frame(&self.theme, selected).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let preview_resp = phone_silhouette_preview(
                        ui,
                        &self.theme,
                        inst.orientation == Orientation::Portrait,
                        selected,
                        running,
                    );
                    if preview_resp.clicked() {
                        self.selected_instance = idx;
                        if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
                            self.custom_affinity_hex = format!("{mask:X}");
                        }
                    }
                    ui.add_space(6.0);

                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&inst.name).size(15.0).color(primary).strong());
                            if running {
                                pill_badge(ui, "RUNNING", GREEN, true);
                            } else {
                                pill_badge(ui, "STOPPED", muted, false);
                            }
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                pill_badge(ui, &inst.backend.to_string(), accent, false);
                            });
                        });

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            pill_badge(
                                ui,
                                &format!("{}×{}", inst.width, inst.height),
                                primary,
                                false,
                            );
                            pill_badge(ui, &format!("{} DPI", inst.dpi), muted, false);
                            pill_badge(ui, format_fps(inst.fps_cap), accent, false);
                            pill_badge(
                                ui,
                                &format!("{}C / {} MB", inst.cpu_cores, inst.ram_mb),
                                muted,
                                false,
                            );
                            pill_badge(ui, &inst.gpu.to_string(), muted, false);
                            pill_badge(
                                ui,
                                &format!(
                                    "Spoof: {} {}",
                                    inst.device_profile.manufacturer, inst.device_profile.model
                                ),
                                muted,
                                false,
                            );
                        });

                        ui.add_space(6.0);
                        let live_elapsed = active_info.map(|info| info.elapsed_secs()).unwrap_or(0);
                        let total_playtime = inst.total_runtime_secs.saturating_add(live_elapsed);
                        let uptime_text = if running {
                            format!("Uptime: {}", format_duration_hms(live_elapsed))
                        } else {
                            "Uptime: 00:00:00 (Idle)".to_string()
                        };
                        let last_used_text =
                            format!("Last Used: {}", format_last_used(inst.last_used_at));

                        egui::Frame::none()
                            .fill(bg_primary)
                            .stroke(Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45),
                            ))
                            .rounding(Rounding::same(4.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!(
                                        "Disk: {} GB  |  Total Playtime: {}",
                                        inst.disk_gb,
                                        format_duration_hms(total_playtime)
                                    ))
                                    .font(FontId::new(10.5, FontFamily::Monospace))
                                    .color(primary),
                                );
                                ui.label(
                                    RichText::new(uptime_text)
                                        .font(FontId::new(10.5, FontFamily::Monospace))
                                        .color(if running { GREEN } else { muted }),
                                );
                                ui.label(
                                    RichText::new(last_used_text)
                                        .font(FontId::new(10.5, FontFamily::Monospace))
                                        .color(muted),
                                );
                            });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if running {
                                if ui.button("Stop").clicked() {
                                    match self.instance_manager.stop_instance(inst.id) {
                                        Ok(elapsed) => {
                                            if let Some(cfg_inst) = self
                                                .config
                                                .instances
                                                .iter_mut()
                                                .find(|i| i.id == inst.id)
                                            {
                                                cfg_inst.total_runtime_secs = cfg_inst
                                                    .total_runtime_secs
                                                    .saturating_add(elapsed);
                                            }
                                            if let Err(err) = self.config.save(&self.config_path) {
                                                self.log(format!(
                                                    "Failed to persist total_runtime_secs: {err}"
                                                ));
                                            }
                                            self.notify(
                                                StatusLevel::Info,
                                                format!(
                                                    "Stopped '{}' (session {})",
                                                    inst.name,
                                                    format_duration_hms(elapsed)
                                                ),
                                            );
                                        }
                                        Err(err) => self.notify(
                                            StatusLevel::Error,
                                            format!("Stop failed: {err}"),
                                        ),
                                    }
                                }
                            } else if accent_button(ui, &self.theme, "Launch").clicked() {
                                self.launch_instance_with_bootstrap(&inst);
                            }

                            if ui.button("Tune").clicked() {
                                self.selected_instance = idx;
                                if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
                                    self.custom_affinity_hex = format!("{mask:X}");
                                }
                                self.active_tab = NavTab::Tuning;
                            }

                            if !selected && ui.button("Select").clicked() {
                                self.selected_instance = idx;
                                if let CpuAffinityMode::CustomMask(mask) = inst.cpu_affinity {
                                    self.custom_affinity_hex = format!("{mask:X}");
                                }
                            }
                        });
                    });
                });
            });
            paint_card_glow(ui, resp.response.rect, &self.theme, selected);

            ui.add_space(6.0);
        }
    }

    fn render_adb_quick_launch_deck(&mut self, ui: &mut Ui) {
        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);

        card_frame(&self.theme, false).show(ui, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &self.theme, "ADB", "Live ADB & Quick-Launch Deck");
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh").clicked() {
                        self.refresh_runtimes_and_devices();
                    }
                });
            });
            subtle_divider(ui, &self.theme);

            if self.adb_devices.is_empty() {
                ui.label(
                    RichText::new("No ADB devices online. Start an emulator or connect ADB.")
                        .color(muted),
                );
            } else {
                for dev in &self.adb_devices {
                    ui.horizontal(|ui| {
                        let online = dev.state == "device";
                        pill_badge(
                            ui,
                            if online { "ONLINE" } else { &dev.state },
                            if online { GREEN } else { AMBER },
                            false,
                        );
                        ui.monospace(&dev.serial);
                        if let Some(model) = &dev.model {
                            ui.label(RichText::new(model).color(muted));
                        }
                    });
                }
                if !self.adb_devices.iter().any(|d| d.state == "device") {
                    ui.add_space(4.0);
                    ui.colored_label(
                        AMBER,
                        "Device is offline — start/boot an instance or wait for boot to complete",
                    );
                }
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Package:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.package_to_launch).desired_width(210.0),
                );
                if accent_button(ui, &self.theme, "Launch App").clicked() {
                    self.launch_package_via_adb();
                }
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Install APK...").clicked() {
                    self.install_apk_via_dialog();
                }
                if ui.button("Apply 1080×1920 @ 420 DPI").clicked() {
                    self.apply_adb_display_preset(1080, 1920, 420);
                }
            });

            subtle_divider(ui, &self.theme);
            self.render_keymapper_toggle_bar(ui);
        });

        ui.add_space(8.0);

        // Live LaunchPlan Preview
        card_frame(&self.theme, false).show(ui, |ui| {
            section_header(ui, &self.theme, "PLAN", "Live LaunchPlan Preview");
            subtle_divider(ui, &self.theme);

            let Some(inst) = self.current_instance().cloned() else {
                ui.label(RichText::new("Select an instance to inspect its launch plan.").color(muted));
                return;
            };

            match build_launch_plan(&inst, &self.runtimes) {
                Ok(plan) => {
                    let preview = format!(
                        "Program: {}\nArgs: {}\nNotes:\n{}",
                        plan.program.display(),
                        plan.args.join(" "),
                        if plan.notes.is_empty() {
                            "  (none)".to_string()
                        } else {
                            plan.notes
                                .iter()
                                .map(|n| format!("  - {n}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        }
                    );
                    ui.label(
                        RichText::new(preview)
                            .font(FontId::new(11.5, FontFamily::Monospace))
                            .color(accent),
                    );
                }
                Err(err) => {
                    pill_badge(ui, "RUNTIME MISSING", AMBER, false);
                    ui.add_space(4.0);
                    ui.colored_label(AMBER, format!("{err}"));
                    if self.runtimes.qemu_path.is_none() {
                        ui.add_space(6.0);
                        self.render_qemu_install_button(ui);
                    }
                }
            }
        });
    }

    fn apply_adb_display_preset(&mut self, width: u32, height: u32, dpi: u32) {
        let client = match AdbClient::from_discovery(&self.runtimes) {
            Ok(c) => c,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("Cannot apply ADB display preset: {err}"),
                );
                return;
            }
        };
        let devices = match client.devices() {
            Ok(d) => d,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("ADB devices check failed: {err}"),
                );
                return;
            }
        };
        let Some(target) = devices.iter().find(|d| d.state == "device") else {
            self.notify(
                StatusLevel::Warning,
                "No online ADB device found to apply display preset.",
            );
            return;
        };

        if let Err(err) = client.set_resolution(&target.serial, width, height) {
            self.notify(
                StatusLevel::Error,
                format!("Failed to set resolution: {err}"),
            );
            return;
        }
        if let Err(err) = client.set_density(&target.serial, dpi) {
            self.notify(StatusLevel::Error, format!("Failed to set density: {err}"));
            return;
        }
        self.notify(
            StatusLevel::Success,
            format!("Applied {width}x{height} @ {dpi} DPI on {}", target.serial),
        );
    }

    fn install_apk_via_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Android APK", &["apk"])
            .pick_file()
        else {
            return;
        };

        let client = match AdbClient::from_discovery(&self.runtimes) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot install APK: {err}"));
                return;
            }
        };

        let devices = match client.devices() {
            Ok(d) => d,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("ADB devices check failed: {err}"),
                );
                return;
            }
        };

        let Some(target) = devices.iter().find(|d| d.state == "device") else {
            self.notify(
                StatusLevel::Warning,
                "No online ADB device found for APK install.",
            );
            return;
        };

        match client.install_apk(&target.serial, &path) {
            Ok(out) => self.notify(
                StatusLevel::Success,
                format!("Installed {} on {}: {out}", path.display(), target.serial),
            ),
            Err(err) => self.notify(StatusLevel::Error, format!("APK install failed: {err}")),
        }
    }

    fn launch_package_via_adb(&mut self) {
        let pkg = self.package_to_launch.trim().to_string();
        if pkg.is_empty() {
            self.notify(
                StatusLevel::Warning,
                "Enter an Android package name to launch.",
            );
            return;
        }

        let client = match AdbClient::from_discovery(&self.runtimes) {
            Ok(c) => c,
            Err(err) => {
                self.notify(StatusLevel::Error, format!("Cannot launch package: {err}"));
                return;
            }
        };

        let devices = match client.devices() {
            Ok(d) => d,
            Err(err) => {
                self.notify(
                    StatusLevel::Error,
                    format!("ADB devices check failed: {err}"),
                );
                return;
            }
        };

        let Some(target) = devices.iter().find(|d| d.state == "device") else {
            self.notify(
                StatusLevel::Warning,
                "No online ADB device found to launch package.",
            );
            return;
        };

        match client.launch_package(&target.serial, &pkg) {
            Ok(out) => self.notify(
                StatusLevel::Success,
                format!("Launched {pkg} on {}: {out}", target.serial),
            ),
            Err(err) => self.notify(StatusLevel::Error, format!("Failed to launch {pkg}: {err}")),
        }
    }

    fn render_tuning_tab(&mut self, ui: &mut Ui) {
        section_header(ui, &self.theme, "TUNE", "Hardware & Emulator Tuning");
        ui.add_space(4.0);

        if self.config.instances.is_empty() {
            card_frame(&self.theme, false).show(ui, |ui| {
                ui.label("Create or select an instance in the Instances tab first.");
            });
            return;
        }

        // Quick instance switcher bar
        ui.horizontal_wrapped(|ui| {
            for idx in 0..self.config.instances.len() {
                let name = &self.config.instances[idx].name;
                if ui
                    .selectable_label(self.selected_instance == idx, name)
                    .clicked()
                {
                    self.selected_instance = idx;
                    if let CpuAffinityMode::CustomMask(mask) =
                        self.config.instances[idx].cpu_affinity
                    {
                        self.custom_affinity_hex = format!("{mask:X}");
                    }
                }
            }
        });
        ui.add_space(6.0);

        let max_cores = (self.host_info.logical_cores as u32).max(1);
        let logical_cores = self.host_info.logical_cores.max(1);
        let mut action_status: Option<(StatusLevel, String)> = None;

        egui::ScrollArea::vertical()
            .id_salt("tuning_bento_scroll")
            .show(ui, |ui| {
                let theme = self.theme.clone();
                let runtimes = self.runtimes.clone();
                let inst = &mut self.config.instances[self.selected_instance];

                ui.columns(2, |cols| {
                    // LEFT COLUMN: Compute + Graphics
                    let left = &mut cols[0];
                    card_frame(&theme, false).show(left, |ui| {
                        section_header(ui, &theme, "CPU", "Compute & CPU Pinning");
                        subtle_divider(ui, &theme);

                        egui::Grid::new("tuning_compute_grid")
                            .num_columns(2)
                            .spacing([12.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Instance Name:");
                                ui.text_edit_singleline(&mut inst.name);
                                ui.end_row();

                                ui.label("vCPU Cores:");
                                ui.add(egui::Slider::new(&mut inst.cpu_cores, 1..=max_cores));
                                ui.end_row();

                                ui.label("RAM (MB):");
                                ui.add(
                                    egui::Slider::new(&mut inst.ram_mb, 1024..=32768)
                                        .step_by(512.0),
                                );
                                ui.end_row();

                                ui.label("Disk (GB):");
                                ui.add(egui::Slider::new(&mut inst.disk_gb, 16..=256));
                                ui.end_row();

                                ui.label("Priority:");
                                ui.checkbox(&mut inst.high_priority, "High Priority Class");
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        ui.label("CPU Affinity Policy:");
                        ui.horizontal(|ui| {
                            let is_auto = matches!(inst.cpu_affinity, CpuAffinityMode::Auto);
                            let is_perf =
                                matches!(inst.cpu_affinity, CpuAffinityMode::PerformanceCoresOnly);
                            let is_custom =
                                matches!(inst.cpu_affinity, CpuAffinityMode::CustomMask(_));

                            if ui.selectable_label(is_auto, "Auto").clicked() {
                                inst.cpu_affinity = CpuAffinityMode::Auto;
                            }
                            if ui.selectable_label(is_perf, "P-Cores Only").clicked() {
                                inst.cpu_affinity = CpuAffinityMode::PerformanceCoresOnly;
                            }
                            if ui.selectable_label(is_custom, "Custom Mask").clicked() {
                                let parsed =
                                    u64::from_str_radix(self.custom_affinity_hex.trim(), 16)
                                        .unwrap_or(0xFF)
                                        .max(1);
                                inst.cpu_affinity = CpuAffinityMode::CustomMask(parsed);
                            }
                        });

                        if let CpuAffinityMode::CustomMask(ref mut mask) = inst.cpu_affinity {
                            ui.add_space(6.0);
                            core_affinity_grid(ui, &theme, logical_cores, mask);
                            self.custom_affinity_hex = format!("{:X}", *mask);
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("Bitmask: 0x{:X}", *mask))
                                    .font(FontId::new(11.5, FontFamily::Monospace))
                                    .color(rgba_to_color32(theme.accent)),
                            );
                        }
                    });

                    left.add_space(8.0);

                    card_frame(&theme, false).show(left, |ui| {
                        section_header(ui, &theme, "GPU", "Graphics & Virtualization");
                        subtle_divider(ui, &theme);

                        egui::Grid::new("tuning_gpu_grid")
                            .num_columns(2)
                            .spacing([12.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Backend:");
                                egui::ComboBox::from_id_salt("tuning_backend")
                                    .selected_text(inst.backend.to_string())
                                    .show_ui(ui, |ui| {
                                        for b in [
                                            BackendKind::QemuWhpx,
                                            BackendKind::AndroidSdk,
                                            BackendKind::WsaAdb,
                                            BackendKind::CrosvmCustom,
                                        ] {
                                            ui.selectable_value(&mut inst.backend, b, b.to_string());
                                        }
                                    });
                                ui.end_row();

                                ui.label("GPU Renderer:");
                                egui::ComboBox::from_id_salt("tuning_gpu")
                                    .selected_text(inst.gpu.to_string())
                                    .show_ui(ui, |ui| {
                                        for g in [
                                            GpuBackend::VulkanHost,
                                            GpuBackend::AngleD3d11,
                                            GpuBackend::OpenGlHost,
                                            GpuBackend::VirtioGpu,
                                            GpuBackend::Auto,
                                        ] {
                                            ui.selectable_value(&mut inst.gpu, g, g.to_string());
                                        }
                                    });
                                ui.end_row();

                                ui.label("AVD / Image Path:");
                                ui.horizontal(|ui| {
                                    let mut path_buf =
                                        inst.avd_or_image_path.clone().unwrap_or_default();
                                    if ui.text_edit_singleline(&mut path_buf).changed() {
                                        inst.avd_or_image_path = if path_buf.trim().is_empty() {
                                            None
                                        } else {
                                            Some(path_buf)
                                        };
                                    }
                                    if ui.button("Browse Image...").clicked() {
                                        if let Some(path) = rfd::FileDialog::new()
                                            .add_filter(
                                                "Disk / ISO Images",
                                                &["qcow2", "img", "raw", "iso"],
                                            )
                                            .pick_file()
                                        {
                                            inst.avd_or_image_path =
                                                Some(path.display().to_string());
                                        }
                                    }
                                });
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut inst.vsync, "VSync");
                            ui.checkbox(&mut inst.arm_translation, "ARM Translation");
                            ui.checkbox(&mut inst.root_enabled, "Root");
                            ui.checkbox(&mut inst.play_store, "Play Store");
                        });
                    });

                    // RIGHT COLUMN: Display + Spoofing & Config
                    let right = &mut cols[1];
                    card_frame(&theme, false).show(right, |ui| {
                        section_header(ui, &theme, "DISP", "Display & Frame Pacing");
                        subtle_divider(ui, &theme);

                        ui.horizontal(|ui| {
                            ui.label("Resolution:");
                            ui.add(egui::DragValue::new(&mut inst.width).range(480..=3840));
                            ui.label("×");
                            ui.add(egui::DragValue::new(&mut inst.height).range(480..=3840));
                            ui.label("DPI:");
                            ui.add(egui::DragValue::new(&mut inst.dpi).range(120..=640));
                        });

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (label, w, h, orient) in [
                                ("1080×1920", 1080, 1920, Orientation::Portrait),
                                ("720×1280", 720, 1280, Orientation::Portrait),
                                ("1440×2560", 1440, 2560, Orientation::Portrait),
                                ("1920×1080", 1920, 1080, Orientation::Landscape),
                                ("2560×1440", 2560, 1440, Orientation::Landscape),
                            ] {
                                if ui.small_button(label).clicked() {
                                    inst.width = w;
                                    inst.height = h;
                                    inst.orientation = orient;
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Orientation:");
                            ui.selectable_value(
                                &mut inst.orientation,
                                Orientation::Portrait,
                                "Portrait",
                            );
                            ui.selectable_value(
                                &mut inst.orientation,
                                Orientation::Landscape,
                                "Landscape",
                            );
                        });

                        ui.add_space(6.0);
                        ui.label("FPS Cap:");
                        ui.horizontal_wrapped(|ui| {
                            for (cap, label) in [
                                (FpsCap::Fps30, "30"),
                                (FpsCap::Fps60, "60"),
                                (FpsCap::Fps120, "120"),
                                (FpsCap::Fps165, "165"),
                                (FpsCap::Fps240, "240"),
                                (FpsCap::Unlimited, "∞"),
                            ] {
                                segmented_pill(ui, &theme, inst.fps_cap == cap, label, || {
                                    inst.fps_cap = cap;
                                });
                            }
                        });
                    });

                    right.add_space(8.0);

                    card_frame(&theme, false).show(right, |ui| {
                        section_header(ui, &theme, "SPOOF", "Device Spoofing & Config");
                        subtle_divider(ui, &theme);

                        ui.horizontal_wrapped(|ui| {
                            for (preset_name, preset) in DeviceProfile::presets() {
                                if ui.small_button(preset_name).clicked() {
                                    inst.device_profile = preset;
                                }
                            }
                            if ui.small_button("New Android ID").clicked() {
                                inst.device_profile.android_id =
                                    DeviceProfile::generate_android_id();
                            }
                        });

                        ui.add_space(6.0);
                        egui::Grid::new("device_spoof_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Manufacturer:");
                                ui.text_edit_singleline(&mut inst.device_profile.manufacturer);
                                ui.end_row();
                                ui.label("Model:");
                                ui.text_edit_singleline(&mut inst.device_profile.model);
                                ui.end_row();
                                ui.label("Brand:");
                                ui.text_edit_singleline(&mut inst.device_profile.brand);
                                ui.end_row();
                                ui.label("Device:");
                                ui.text_edit_singleline(&mut inst.device_profile.device);
                                ui.end_row();
                                ui.label("GPU Renderer:");
                                ui.text_edit_singleline(&mut inst.device_profile.gpu_renderer);
                                ui.end_row();
                                ui.label("Android ID:");
                                ui.text_edit_singleline(&mut inst.device_profile.android_id);
                                ui.end_row();
                            });

                        subtle_divider(ui, &theme);
                        let ini = generate_avd_config_ini(inst);
                        ui.horizontal(|ui| {
                            let toggle_label = if self.show_config_preview {
                                "Hide config.ini / Plan"
                            } else {
                                "Show config.ini / Plan"
                            };
                            if ui.button(toggle_label).clicked() {
                                self.show_config_preview = !self.show_config_preview;
                            }
                            if ui.button("Export config.ini").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("INI", &["ini"])
                                    .set_file_name("config.ini")
                                    .save_file()
                                {
                                    match std::fs::write(&path, &ini) {
                                        Ok(()) => {
                                            action_status = Some((
                                                StatusLevel::Success,
                                                format!(
                                                    "Exported AVD config.ini to {}",
                                                    path.display()
                                                ),
                                            ));
                                        }
                                        Err(err) => {
                                            action_status = Some((
                                                StatusLevel::Error,
                                                format!("Failed to export config.ini: {err}"),
                                            ));
                                        }
                                    }
                                }
                            }
                        });

                        if self.show_config_preview {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(ini)
                                    .font(FontId::new(11.0, FontFamily::Monospace)),
                            );
                            if let Ok(plan) = build_launch_plan(inst, &runtimes) {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "CMD: {} {}",
                                        plan.program.display(),
                                        plan.args.join(" ")
                                    ))
                                    .font(FontId::new(11.0, FontFamily::Monospace))
                                    .color(rgba_to_color32(theme.accent)),
                                );
                            }
                        }
                    });
                });
            });

        if let Some((level, msg)) = action_status {
            self.notify(level, msg);
        }
    }

    fn render_themes_tab(&mut self, ui: &mut Ui) {
        section_header(ui, &self.theme, "THME", "Theme Studio");
        ui.add_space(6.0);

        // Theme Preset Cards with mini color swatches
        let presets = ThemeConfig::presets();
        ui.columns(presets.len().max(1), |cols| {
            for (i, preset) in presets.into_iter().enumerate() {
                let is_active = self.theme.name == preset.name;
                let col_ui = &mut cols[i];
                let resp = card_frame(&self.theme, is_active).show(col_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&preset.name).strong());
                        if is_active {
                            pill_badge(ui, "ACTIVE", rgba_to_color32(preset.accent), true);
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for rgba in [
                            preset.bg_primary,
                            preset.bg_secondary,
                            preset.bg_surface,
                            preset.accent,
                            preset.text_primary,
                        ] {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            ui.painter().rect_filled(
                                r,
                                Rounding::same(3.0),
                                rgba_to_color32(rgba),
                            );
                            ui.painter().rect_stroke(
                                r,
                                Rounding::same(3.0),
                                Stroke::new(1.0_f32, Color32::from_white_alpha(40)),
                            );
                        }
                    });
                    ui.add_space(6.0);
                    if ui.button("Apply Preset").clicked() {
                        self.theme = preset.clone();
                        self.notify(
                            StatusLevel::Success,
                            format!("Applied theme preset '{}'", self.theme.name),
                        );
                    }
                });
                if resp.response.interact(Sense::click()).clicked() {
                    self.theme = preset;
                    self.notify(
                        StatusLevel::Success,
                        format!("Applied theme preset '{}'", self.theme.name),
                    );
                }
            }
        });

        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if ui.button("Import Theme TOML").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Theme TOML", &["toml"])
                    .pick_file()
                {
                    match std::fs::read_to_string(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|raw| ThemeConfig::from_toml(&raw))
                    {
                        Ok(loaded) => {
                            self.theme = loaded;
                            self.notify(
                                StatusLevel::Success,
                                format!("Imported theme from {}", path.display()),
                            );
                        }
                        Err(err) => self.notify(
                            StatusLevel::Error,
                            format!("Theme import failed: {err}"),
                        ),
                    }
                }
            }
            if ui.button("Export Theme TOML").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Theme TOML", &["toml"])
                    .set_file_name("theme.toml")
                    .save_file()
                {
                    match self
                        .theme
                        .to_toml()
                        .and_then(|toml_str| Ok(std::fs::write(&path, toml_str)?))
                    {
                        Ok(()) => self.notify(
                            StatusLevel::Success,
                            format!("Exported theme to {}", path.display()),
                        ),
                        Err(err) => self.notify(
                            StatusLevel::Error,
                            format!("Theme export failed: {err}"),
                        ),
                    }
                }
            }
        });

        ui.add_space(8.0);

        let theme_snapshot = self.theme.clone();
        ui.columns(2, |cols| {
            card_frame(&theme_snapshot, false).show(&mut cols[0], |ui| {
                section_header(ui, &theme_snapshot, "COLOR", "Palette Editor");
                subtle_divider(ui, &theme_snapshot);
                egui::Grid::new("theme_colors_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        color_picker_row(ui, "Background Primary:", &mut self.theme.bg_primary);
                        color_picker_row(
                            ui,
                            "Background Secondary:",
                            &mut self.theme.bg_secondary,
                        );
                        color_picker_row(ui, "Surface:", &mut self.theme.bg_surface);
                        color_picker_row(ui, "Accent:", &mut self.theme.accent);
                        color_picker_row(ui, "Accent Hover:", &mut self.theme.accent_hover);
                        color_picker_row(ui, "Text Primary:", &mut self.theme.text_primary);
                        color_picker_row(ui, "Text Muted:", &mut self.theme.text_muted);
                    });
            });

            card_frame(&theme_snapshot, false).show(&mut cols[1], |ui| {
                section_header(ui, &theme_snapshot, "UI", "Geometry & Typography");
                subtle_divider(ui, &theme_snapshot);
                egui::Grid::new("theme_layout_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Theme Name:");
                        ui.text_edit_singleline(&mut self.theme.name);
                        ui.end_row();

                        ui.label("Flags:");
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut self.theme.dark_mode, "Dark Mode");
                            ui.checkbox(&mut self.theme.compact_mode, "Compact Mode");
                            ui.checkbox(&mut self.theme.show_fps_hud, "Show FPS HUD");
                        });
                        ui.end_row();

                        ui.label("Border Radius:");
                        ui.add(egui::Slider::new(&mut self.theme.border_radius, 0.0..=20.0));
                        ui.end_row();

                        ui.label("Font Scale:");
                        ui.add(egui::Slider::new(&mut self.theme.font_scale, 0.8..=1.5));
                        ui.end_row();

                        ui.label("Sidebar Width:");
                        ui.add(egui::Slider::new(
                            &mut self.theme.sidebar_width,
                            180.0..=320.0,
                        ));
                        ui.end_row();
                    });
            });
        });
    }

    fn render_runtimes_and_logs_tab(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            section_header(ui, &self.theme, "SYS", "Runtimes & Activity Log");
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                if accent_button(ui, &self.theme, "Refresh Runtimes").clicked() {
                    self.refresh_runtimes_and_devices();
                }
            });
        });

        ui.add_space(6.0);

        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);

        card_frame(&self.theme, false).show(ui, |ui| {
            section_header(ui, &self.theme, "BIN", "Discovered Runtimes");
            subtle_divider(ui, &self.theme);

            egui::Grid::new("runtimes_status_grid")
                .num_columns(3)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    runtime_row(ui, "adb.exe", self.runtimes.adb_path.as_deref());
                    runtime_row(ui, "crosvm.exe", self.runtimes.crosvm_path.as_deref());
                    runtime_row(
                        ui,
                        "emulator.exe",
                        self.runtimes.android_emulator_path.as_deref(),
                    );
                    runtime_row(
                        ui,
                        "qemu-system-x86_64.exe",
                        self.runtimes.qemu_path.as_deref(),
                    );

                    ui.label(RichText::new("WSA").strong());
                    if self.runtimes.wsa_installed {
                        pill_badge(ui, "INSTALLED", GREEN, false);
                        ui.monospace("Windows Subsystem for Android");
                    } else {
                        pill_badge(ui, "MISSING", AMBER, false);
                        ui.label(RichText::new("Not installed").color(muted));
                    }
                    ui.end_row();
                });

            if self.runtimes.qemu_path.is_none() {
                subtle_divider(ui, &self.theme);
                ui.horizontal(|ui| {
                    self.render_qemu_install_button(ui);
                    ui.label(
                        RichText::new("Installs SoftwareFreedomConservancy.QEMU silently via winget.")
                            .color(muted),
                    );
                });
            }
        });

        ui.add_space(8.0);

        card_frame(&self.theme, false).show(ui, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &self.theme, "LOG", "Terminal Activity Log");
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Clear Log").clicked() {
                        self.activity_log.clear();
                        self.notify(StatusLevel::Info, "Cleared activity log.");
                    }
                });
            });
            subtle_divider(ui, &self.theme);

            egui::ScrollArea::vertical()
                .id_salt("activity_log_scroll")
                .stick_to_bottom(true)
                .max_height(320.0)
                .show(ui, |ui| {
                    for entry in &self.activity_log {
                        ui.label(
                            RichText::new(entry)
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .color(accent),
                        );
                    }
                });
        });
    }

    fn launch_instance_with_bootstrap(&mut self, inst: &InstanceConfig) {
        if inst.backend == BackendKind::QemuWhpx {
            let disk_path = inst
                .avd_or_image_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("android.qcow2");
            if !std::path::Path::new(disk_path).exists() {
                self.notify(
                    StatusLevel::Warning,
                    format!(
                        "QEMU image '{disk_path}' not found. Set a valid disk/ISO path in Tuning -> AVD / Image Path."
                    ),
                );
                return;
            }
        }
        if inst.backend == BackendKind::AndroidSdk {
            match create_avd_if_missing(&self.runtimes, inst) {
                Ok(avd_dir) => self.log(format!("AVD ready at {}", avd_dir.display())),
                Err(err) => {
                    self.notify(
                        StatusLevel::Error,
                        format!("AVD bootstrap failed for '{}': {err}", inst.name),
                    );
                    return;
                }
            }
        }
        match self.instance_manager.launch_instance(inst, &self.runtimes) {
            Ok(info) => {
                if let Some(cfg_inst) = self.config.instances.iter_mut().find(|i| i.id == inst.id) {
                    cfg_inst.last_used_at = Some(Utc::now());
                }
                if let Err(err) = self.config.save(&self.config_path) {
                    self.log(format!("Failed to persist last_used_at: {err}"));
                }
                self.notify(
                    StatusLevel::Success,
                    format!("Started '{}' (PID {})", inst.name, info.pid),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start '{}': {err}", inst.name),
            ),
        }
    }

    fn start_qemu_install(&mut self) {
        if self.qemu_install_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.qemu_install_rx = Some(rx);
        self.notify(
            StatusLevel::Info,
            "Installing QEMU via winget in background...",
        );
        std::thread::Builder::new()
            .name("androplay-qemu-install".to_string())
            .spawn(move || {
                let res = install_qemu_via_winget().map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();
    }

    fn render_qemu_install_button(&mut self, ui: &mut Ui) {
        let installing = self.qemu_install_rx.is_some();
        let label = if installing {
            "Installing QEMU..."
        } else {
            "Install QEMU (winget)"
        };
        if ui
            .add_enabled(!installing, egui::Button::new(label))
            .clicked()
        {
            self.start_qemu_install();
        }
    }

    fn toggle_keymapper(&mut self) {
        let is_active = self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running());

        if is_active {
            if let Some(mut engine) = self.keymapper_engine.take() {
                let total = engine.events_dispatched();
                engine.stop();
                self.notify(
                    StatusLevel::Info,
                    format!("Stopped live keymapper (dispatched {total} events)"),
                );
            }
            return;
        }

        let Some(adb_path) = self.runtimes.adb_path.clone() else {
            self.notify(
                StatusLevel::Error,
                "Cannot enable keymapper: adb.exe not found.",
            );
            return;
        };

        let Some(serial) = self
            .adb_devices
            .iter()
            .find(|d| d.state == "device")
            .map(|d| d.serial.clone())
        else {
            self.notify(
                StatusLevel::Warning,
                "Cannot enable keymapper: no online ADB device.",
            );
            return;
        };

        let (screen_w, screen_h) = self
            .current_instance()
            .map(|inst| (inst.width, inst.height))
            .unwrap_or((1080, 1920));

        match KeymapperEngine::start(
            self.keymapper.profile.clone(),
            adb_path,
            serial.clone(),
            screen_w,
            screen_h,
        ) {
            Ok(engine) => {
                self.keymapper_engine = Some(engine);
                self.notify(
                    StatusLevel::Success,
                    format!(
                        "Enabled live keymapper '{}' on {serial} ({screen_w}x{screen_h})",
                        self.keymapper.profile.name
                    ),
                );
            }
            Err(err) => self.notify(
                StatusLevel::Error,
                format!("Failed to start keymapper: {err}"),
            ),
        }
    }

    fn render_keymapper_toggle_bar(&mut self, ui: &mut Ui) {
        let active_count = self
            .keymapper_engine
            .as_ref()
            .filter(|engine| engine.is_running())
            .map(|engine| engine.events_dispatched());

        ui.horizontal_wrapped(|ui| {
            if let Some(dispatched) = active_count {
                if ui.button("Stop Keymapper").clicked() {
                    self.toggle_keymapper();
                }
                pill_badge(ui, &format!("Dispatched: {dispatched}"), GREEN, false);
            } else if accent_button(ui, &self.theme, "Enable Live Keymapper").clicked() {
                self.toggle_keymapper();
            }
        });
    }

    fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.qemu_install_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(msg)) => {
                    self.qemu_install_rx = None;
                    self.refresh_runtimes_and_devices();
                    self.notify(
                        StatusLevel::Success,
                        format!("QEMU install complete: {msg}"),
                    );
                }
                Ok(Err(err)) => {
                    self.qemu_install_rx = None;
                    self.notify(StatusLevel::Error, format!("QEMU install failed: {err}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.qemu_install_rx = None;
                    self.notify(
                        StatusLevel::Error,
                        "QEMU install worker disconnected unexpectedly.",
                    );
                }
            }
        }

        if self
            .keymapper_engine
            .as_ref()
            .is_some_and(|engine| engine.is_running())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn render_status_bar(&mut self, ctx: &egui::Context) {
        let Some((level, message)) = self.status_banner.clone() else {
            return;
        };

        let accent = rgba_to_color32(self.theme.accent);
        let muted = rgba_to_color32(self.theme.text_muted);
        let primary = rgba_to_color32(self.theme.text_primary);
        let (badge, color) = match level {
            StatusLevel::Info => ("INFO", accent),
            StatusLevel::Success => ("OK", GREEN),
            StatusLevel::Warning => ("WARN", AMBER),
            StatusLevel::Error => ("ERR", RED),
        };

        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(rgba_to_color32(self.theme.bg_secondary))
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 45),
                    ))
                    .inner_margin(egui::Margin::symmetric(14.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    pill_badge(ui, badge, color, false);
                    ui.label(RichText::new(&message).color(primary));
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.status_banner = None;
                        }
                        if ui.small_button("Logs").clicked() {
                            self.active_tab = NavTab::RuntimesAndLogs;
                        }
                    });
                });
            });
    }
}

impl eframe::App for AndroPlayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_telemetry(ctx);
        self.poll_background_tasks(ctx);
        self.sync_theme_if_changed(ctx);
        self.render_top_hud(ctx);
        self.render_status_bar(ctx);
        self.render_sidebar(ctx);

        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            NavTab::Instances => self.render_instances_tab(ui),
            NavTab::Tuning => self.render_tuning_tab(ui),
            NavTab::Keymapper => {
                self.render_keymapper_toggle_bar(ui);
                ui.add_space(4.0);
                if let Some(msg) = self.keymapper.ui(ui, &self.theme) {
                    self.notify(StatusLevel::Info, msg);
                }
            }
            NavTab::Themes => self.render_themes_tab(ui),
            NavTab::RuntimesAndLogs => self.render_runtimes_and_logs_tab(ui),
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.config.active_theme_name = self.theme.name.clone();
        let _ = self.config.save(&self.config_path);
    }
}

fn push_history(buf: &mut Vec<f32>, val: f32) {
    buf.push(val);
    if buf.len() > TELEMETRY_HISTORY_LEN {
        let excess = buf.len() - TELEMETRY_HISTORY_LEN;
        buf.drain(0..excess);
    }
}

fn segmented_pill(
    ui: &mut Ui,
    theme: &ThemeConfig,
    selected: bool,
    label: &str,
    on_click: impl FnOnce(),
) {
    let accent = rgba_to_color32(theme.accent);
    let surface = rgba_to_color32(theme.bg_primary);
    let muted = rgba_to_color32(theme.text_muted);

    let (fill, border, text_col) = if selected {
        (accent, accent, contrasting_text(accent))
    } else {
        (
            surface,
            Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), 70),
            muted,
        )
    };

    let btn = egui::Button::new(
        RichText::new(label)
            .font(FontId::new(11.5, FontFamily::Monospace))
            .color(text_col)
            .strong(),
    )
    .fill(fill)
    .stroke(Stroke::new(1.0_f32, border))
    .rounding(Rounding::same(4.0));

    if ui.add(btn).clicked() {
        on_click();
    }
}

fn preset_landscape_16_9(name: impl Into<String>) -> InstanceConfig {
    let mut inst = InstanceConfig::create_preset_gaming_portrait(name);
    inst.width = 1920;
    inst.height = 1080;
    inst.dpi = 320;
    inst.orientation = Orientation::Landscape;
    inst.cpu_cores = 8;
    inst
}

fn preset_bliss_qemu(name: impl Into<String>) -> InstanceConfig {
    let mut inst = preset_landscape_16_9(name);
    inst.backend = BackendKind::QemuWhpx;
    inst.gpu = GpuBackend::VirtioGpu;
    inst.fps_cap = FpsCap::Fps120;
    inst
}

fn preset_wsa_bridge(name: impl Into<String>) -> InstanceConfig {
    let mut inst = InstanceConfig::create_preset_gaming_portrait(name);
    inst.backend = BackendKind::WsaAdb;
    inst.gpu = GpuBackend::AngleD3d11;
    inst
}

fn format_fps(cap: FpsCap) -> &'static str {
    match cap {
        FpsCap::Fps30 => "30 FPS",
        FpsCap::Fps60 => "60 FPS",
        FpsCap::Fps120 => "120 FPS",
        FpsCap::Fps165 => "165 FPS",
        FpsCap::Fps240 => "240 FPS",
        FpsCap::Unlimited => "∞ FPS",
    }
}

fn color_picker_row(ui: &mut Ui, label: &str, rgba: &mut [u8; 4]) {
    ui.label(label);
    let mut color = rgba_to_color32(*rgba);
    if ui.color_edit_button_srgba(&mut color).changed() {
        *rgba = color32_to_rgba(color);
    }
    ui.end_row();
}

fn runtime_row(ui: &mut Ui, label: &str, path: Option<&std::path::Path>) {
    ui.label(RichText::new(label).strong());
    match path {
        Some(p) => {
            pill_badge(ui, "FOUND", GREEN, false);
            ui.monospace(p.display().to_string());
        }
        None => {
            pill_badge(ui, "MISSING", AMBER, false);
            ui.colored_label(AMBER, "Not found on PATH or standard SDK locations");
        }
    };
    ui.end_row();
}
