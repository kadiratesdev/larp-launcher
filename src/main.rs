#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archive;
mod builder;
mod config;
mod github;
mod installer;
mod runner;
mod winchrome;
mod theme;
mod ui;

use app::{LarpLauncherApp, load_app_icon};

fn main() -> eframe::Result<()> {
    let icon = load_app_icon();
    let size = std::env::var("LARP_WINDOW_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
        })
        .unwrap_or([1200.0, 700.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Larp Launcher")
            .with_inner_size(size)
            .with_decorations(false)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_transparent(false)
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Larp Launcher",
        options,
        Box::new(|cc| Ok(Box::new(LarpLauncherApp::new(cc)))),
    )
}
