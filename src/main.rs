#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archive;
mod builder;
mod config;
mod github;
mod installer;
mod runner;
mod theme;
mod ui;

use app::{LarpLauncherApp, load_app_icon};

fn main() -> eframe::Result<()> {
    let icon = load_app_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Larp Launcher")
            .with_inner_size([1340.0, 840.0])
            .with_min_inner_size([1040.0, 680.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Larp Launcher",
        options,
        Box::new(|cc| Ok(Box::new(LarpLauncherApp::new(cc)))),
    )
}
