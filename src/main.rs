#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod archive;
mod ayran_install;
mod builder;
mod config;
mod edition;
mod deps;
mod github;
mod release_track;
mod i18n;
mod installer;
mod mods;
mod patch;
mod runner;
mod winchrome;
mod theme;
mod trainer;
mod truekeys;
mod tr_yama;
mod project_import;
mod kerosene;
mod optiscaler;
mod xemfg;
mod bgstatus;
mod watcher;
mod conflicts;
mod larp_versions;
mod saves;
mod save_editor;
mod crash;
mod mod_manage;
mod mod_profiles;
mod discord;
mod update_alerts;
mod shader_cache;
mod commit_compare;
mod confirm;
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

fn maybe_github_smoke() {
    let Ok(out) = std::env::var("LARP_GH_SMOKE") else { return };
    // Does not load or save config.json. Token comes from env or `gh auth token`.
    let mut lines = Vec::new();
    match github::fetch_repo_status("larpcity/larp", "main", "", 0) {
        Ok(st) => {
            let first = st
                .latest_commits
                .first()
                .map(|c| c.short_sha.as_str())
                .unwrap_or("-");
            lines.push(format!(
                "OK commits={} checked_at={} first={} release={:?}",
                st.latest_commits.len(),
                st.checked_at,
                first,
                st.latest_release_tag
            ));
        }
        Err(e) => lines.push(format!("ERR commits: {}", e.message())),
    }
    match github::fetch_latest_release("kadiratesdev/larp-launcher", "", 0) {
        Ok(r) => lines.push(format!("OK latest={}", r.tag_name)),
        Err(e) => lines.push(format!("ERR latest: {}", e.message())),
    }
    let report = lines.join("\n") + "\n";
    let _ = std::fs::write(&out, &report);
    std::process::exit(if lines.iter().all(|l| l.starts_with("OK")) { 0 } else { 1 });
}

fn main() -> eframe::Result<()> {
    maybe_github_smoke();
    let cli = watcher::parse_args(&std::env::args().skip(1).collect::<Vec<_>>());
    match cli.mode {
        // No window and no GPU: just a console that waits for the game / starts it.
        watcher::Mode::Watch { .. } => {
            watcher::run_watch(&cli);
            return Ok(());
        }
        watcher::Mode::Play { .. } => {
            watcher::run_play(&cli);
            return Ok(());
        }
        watcher::Mode::Gui => {}
    }
    watcher::set_startup(cli);
    watcher::claim_gui();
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
