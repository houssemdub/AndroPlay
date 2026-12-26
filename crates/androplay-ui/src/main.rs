//! Native GPU-accelerated Windows desktop UI for AndroPlay.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod components;
mod keymapper_view;
mod state;
mod theme_apply;
mod ui_kit;
mod views;

use std::sync::Arc;

use app::AndroPlayApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let icon = Arc::new(ui_kit::generate_app_icon());

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AndroPlay — Android Gaming Emulator")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 640.0])
            .with_icon(icon),
        multisampling: 0,
        ..Default::default()
    };

    eframe::run_native(
        "AndroPlay",
        native_options,
        Box::new(|cc| Ok(Box::new(AndroPlayApp::new(cc)))),
    )
}
