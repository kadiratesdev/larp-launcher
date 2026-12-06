#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archive;
mod builder;
mod config;
mod github;
mod i18n;
mod installer;
mod runner;
mod winchrome;
mod theme;
mod updater;
mod ui;

use app::{LarpLauncherApp, load_app_icon};

/// Default window ~85% of the work area (clamped 1100x680..1680x1000), centred; the last
/// size/position is restored from the config when it still fits on screen.
fn initial_window(cfg: &config::LauncherConfig) -> ([f32; 2], Option<[f32; 2]>) {
    let work = winchrome::work_area();
    let (wx, wy, ww, wh) = work.unwrap_or((0.0, 0.0, 1440.0, 860.0));
    let max_w = ww.max(800.0);
    let max_h = wh.max(560.0);
    let saved = &cfg.window;
    let (w, h) = if saved.width >= 1000.0 && saved.height >= 640.0 {
        (saved.width.min(max_w), saved.height.min(max_h))
    } else {
        (
            (ww * 0.85).clamp(1100.0, 1680.0).min(max_w),
            (wh * 0.85).clamp(680.0, 1000.0).min(max_h),
        )
    };
    let centred = [wx + (ww - w) * 0.5, wy + (wh - h) * 0.5];
    let pos = match (saved.x, saved.y) {
        (Some(x), Some(y))
            if saved.width >= 1000.0
                && x >= wx - 8.0
                && y >= wy - 8.0
                && x + 200.0 <= wx + ww
                && y + 100.0 <= wy + wh =>
        {
            [x, y]
        }
        _ => centred,
    };
    ([w, h], Some(pos))
}

fn main() -> eframe::Result<()> {
    let icon = load_app_icon();
    let cfg = config::LauncherConfig::load_or_create();
    let env_size = std::env::var("LARP_WINDOW_SIZE").ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
    });
    let (size, pos) = match env_size {
        Some(s) => (s, None),
        None => initial_window(&cfg),
    };
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Larp Launcher")
        .with_inner_size(size)
        .with_decorations(false)
        .with_resizable(true)
        .with_maximize_button(true)
        .with_transparent(false)
        .with_icon(icon);
    if env_size.is_none() {
        vp = vp.with_min_inner_size([1000.0, 640.0]);
    }
    if let Some(p) = pos {
        vp = vp.with_position(p);
    }
    let options = eframe::NativeOptions {
        viewport: vp,
        ..Default::default()
    };

    eframe::run_native(
        "Larp Launcher",
        options,
        Box::new(|cc| Ok(Box::new(LarpLauncherApp::new(cc)))),
    )
}
