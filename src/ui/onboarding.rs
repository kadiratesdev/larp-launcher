//! v1.14.0 release-first onboarding: installing a prebuilt larpcity/larp release is the easy
//! default, building from source stays available (Derleme atölyesi).
//!
//! * Dashboard "Hızlı başlangıç" card: one click = download + verify + activate the newest
//!   stable Windows release, then start the game. Switching back to the source build (or to
//!   the release) is one click too. Only bin\<exe> and bin\shader-replace change; data\, mods\,
//!   cache\ and the launcher settings stay (see `crate::larp_versions::activate`).
//! * First run with no game exe in bin\: a welcome dialog with the two choices.
//! * The guided tour (`crate::ui::tour`) starts once on its own, afterwards from the title bar.

use crate::app::{LarpLauncherApp, NavTab};
use crate::github::GhRelease;
use crate::i18n::tr;
use crate::larp_versions::{self as lv, Active, Target};
use crate::tf;
use crate::theme::{body_font, bold_font, card, display_font, pal, primary_button, status_pill, VectorIcon};
use egui::{Color32, RichText, Ui, Vec2};

#[derive(Default)]
pub struct OnboardingState {
    /// Release tag to start once its install / activation job finishes.
    pub pending_launch: Option<String>,
    pub welcome_open: bool,
    auto_done: bool,
}

fn env_set(k: &str) -> bool {
    std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty())
}

fn capture_mode() -> bool {
    env_set("LARP_CAPTURE_BMP") || env_set("LARP_START_TAB")
}

/// Newest stable Windows release from the list (or `None` while it loads / offline).
fn newest(app: &LarpLauncherApp) -> Option<GhRelease> {
    crate::update_alerts::newest_stable_windows(&app.larp_versions.releases).cloned()
}

fn newest_installed(app: &LarpLauncherApp) -> Option<String> {
    app.larp_versions.installed.first().map(|i| i.meta.tag.clone())
}

fn ensure_data(app: &mut LarpLauncherApp) {
    app.larp_versions.ensure_local(&app.config.paths);
    if app.config.edition.uses_larpcity_releases() {
        let token = app.config.github_token.clone();
        app.larp_versions.ensure_list(&app.config.paths, token);
    }
}

/// Download (if needed) + activate `rel`, then start the game (after "Emin misin?").
pub fn quick_play(app: &mut LarpLauncherApp, ctx: &egui::Context, rel: GhRelease) {
    let installed = app.larp_versions.installed.iter().any(|i| i.meta.tag.eq_ignore_ascii_case(&rel.tag_name));
    let req = crate::confirm::request_for_install_activate(rel, true, installed);
    crate::confirm::ask(app, ctx, req);
}

/// Offline: activate an already downloaded release, then start the game.
fn quick_play_installed(app: &mut LarpLauncherApp, ctx: &egui::Context, tag: String) {
    let req = crate::confirm::request_for_activate(Target::Release(tag), true);
    crate::confirm::ask(app, ctx, req);
}

/// Called when a version job finished (success or not).
pub fn after_version_job(app: &mut LarpLauncherApp, is_err: bool) {
    let Some(tag) = app.onboarding.pending_launch.take() else { return };
    if is_err {
        return;
    }
    let active_ok = matches!(&app.larp_versions.active, Some(Active::Release(t)) if t.eq_ignore_ascii_case(&tag));
    if active_ok && !app.is_game_running() && !app.is_building() {
        app.push_toast(tf!("{0} hazır, oyun başlatılıyor…", tag), false);
        app.launch_game(false);
    }
}

fn size_text(rel: &GhRelease) -> String {
    lv::pick_windows_asset(&rel.assets)
        .filter(|a| a.size > 0)
        .map(|a| crate::archive::format_bytes(a.size))
        .unwrap_or_default()
}

fn job_line(app: &LarpLauncherApp, ui: &mut Ui) -> bool {
    let Some(job) = app.larp_versions.job.clone() else { return false };
    ui.horizontal_wrapped(|ui| {
        ui.spinner();
        ui.label(RichText::new(job).font(body_font(12.5)).color(pal::TEXT_PRIMARY));
        if app.onboarding.pending_launch.is_some() {
            ui.label(RichText::new(tr("Bitince oyun kendiliğinden açılır.")).font(body_font(12.0)).color(pal::TEXT_MUTED));
        }
    });
    if let Some((done, total)) = app.larp_versions.progress_bytes() {
        if total > 0 {
            ui.add(
                egui::ProgressBar::new(done as f32 / total as f32)
                    .desired_height(8.0)
                    .fill(pal::ACCENT)
                    .text(format!("{} / {}", crate::archive::format_bytes(done), crate::archive::format_bytes(total))),
            );
        }
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    true
}

enum Act {
    Play(GhRelease),
    PlayInstalled(String),
    ToSource,
    Build,
    Versions,
}

/// Dashboard card (LarpCity only). Registered as the tour target "quick".
pub fn quick_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if !app.config.edition.uses_larpcity_releases() {
        return;
    }
    ensure_data(app);
    let Some(active) = app.larp_versions.active.clone() else { return };
    let newest = newest(app);
    let installed_newest = newest_installed(app);
    let has_source = app.larp_versions.source.is_some();
    let busy = app.larp_versions.job.is_some() || app.is_game_running() || app.is_building();
    let relation = if matches!(active, Active::Source) { crate::ui::extras_ui::source_relation(app) } else { None };
    let loading = app.larp_versions.loading;
    let mut act: Option<Act> = None;

    let resp = ui.scope(|ui| {
        card(ui, Some(pal::ACCENT), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Hızlı başlangıç")).font(bold_font(14.0)).color(pal::TEXT_PRIMARY));
                match &active {
                    Active::Release(t) => status_pill(ui, &tf!("Hazır sürüm {0}", t), pal::GOLD),
                    Active::Source => status_pill(ui, tr("Kaynak derlemesi"), pal::MINT),
                    Active::None => status_pill(ui, tr("Oyun kurulu değil"), pal::WARNING),
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr("Tüm sürümler →")).clicked() {
                        act = Some(Act::Versions);
                    }
                });
            });
            ui.add_space(6.0);
            if job_line(app, ui) {
                return;
            }
            let w = ui.available_width();
            match &active {
                Active::None => {
                    ui.label(
                        RichText::new(tr("bin\\ içinde oyun exe'si yok. Hazır sürümle dakikalar içinde oynayabilirsin; derleme şart değil."))
                            .font(body_font(12.5))
                            .color(pal::TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);
                    let half = ((w - 10.0) * 0.5).floor().max(200.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                        let (title, sub, enabled) = match (&newest, &installed_newest) {
                            (Some(r), _) => (
                                tr("Hazır sürümü kur ve oyna (önerilen)").to_string(),
                                {
                                    let s = size_text(r);
                                    if s.is_empty() { r.tag_name.clone() } else { format!("{} • {}", r.tag_name, s) }
                                },
                                !busy,
                            ),
                            (None, Some(t)) => (tr("Hazır sürümü etkinleştir ve oyna").to_string(), t.clone(), !busy),
                            (None, None) if loading => (tr("Hazır sürümü kur ve oyna (önerilen)").to_string(), tr("Sürüm listesi alınıyor…").to_string(), false),
                            (None, None) => (tr("Hazır sürümü kur ve oyna (önerilen)").to_string(), tr("Sürüm listesi alınamadı").to_string(), false),
                        };
                        if primary_button(ui, &title, Some(&sub), Vec2::new(half, 60.0), pal::ACCENT, Color32::WHITE, VectorIcon::Download, enabled).clicked() {
                            act = match (&newest, &installed_newest) {
                                (Some(r), _) => Some(Act::Play(r.clone())),
                                (None, Some(t)) => Some(Act::PlayInstalled(t.clone())),
                                _ => None,
                            };
                        }
                        if primary_button(ui, tr("Kaynaktan derle"), Some(tr("Derleme atölyesi • uzun sürer")), Vec2::new(half, 60.0), pal::BG_RAISED, pal::TEXT_SECONDARY, VectorIcon::Hammer, !busy).clicked() {
                            act = Some(Act::Build);
                        }
                    });
                }
                Active::Release(t) => {
                    let newer = newest.as_ref().filter(|r| crate::updater::is_newer(&r.tag_name, t));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                        if let Some(r) = newer {
                            ui.label(RichText::new(tf!("Yeni resmî sürüm: {0}", r.tag_name)).font(body_font(12.5)).color(pal::TEXT_PRIMARY));
                            if ui.add_enabled(!busy, egui::Button::new(RichText::new(tf!("{0} kur ve oyna", r.tag_name)).color(Color32::WHITE)).fill(pal::ACCENT)).clicked() {
                                act = Some(Act::Play(r.clone()));
                            }
                        } else {
                            ui.label(RichText::new(tr("En güncel resmî sürümle oynuyorsun.")).font(body_font(12.5)).color(pal::TEXT_SECONDARY));
                        }
                        if has_source && ui.add_enabled(!busy, egui::Button::new(tr("Kaynak derlemesine geç"))).clicked() {
                            act = Some(Act::ToSource);
                        }
                    });
                }
                Active::Source => {
                    let behind = relation.is_some_and(|r| r.release_is_newer());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                        let text = if behind {
                            tr("Kaynak derlemen en son resmî sürümün gerisinde.")
                        } else {
                            tr("Kendi derlediğin sürümle oynuyorsun. İstersen tek tıkla hazır sürüme geçebilirsin.")
                        };
                        ui.label(RichText::new(text).font(body_font(12.5)).color(pal::TEXT_SECONDARY));
                        match (&newest, &installed_newest) {
                            (Some(r), _) => {
                                let label = if behind { tf!("{0} kur ve oyna (önerilen)", r.tag_name) } else { tf!("{0} hazır sürümüne geç ve oyna", r.tag_name) };
                                if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                                    act = Some(Act::Play(r.clone()));
                                }
                            }
                            (None, Some(t)) => {
                                if ui.add_enabled(!busy, egui::Button::new(tf!("{0} hazır sürümüne geç ve oyna", t))).clicked() {
                                    act = Some(Act::PlayInstalled(t.clone()));
                                }
                            }
                            _ => {}
                        }
                    });
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr("Sürüm değişince ayarların, modların, kayıtların ve shader önbelleğin korunur."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
        });
    });
    crate::ui::tour::mark(ui, "quick", resp.response.rect);
    ui.add_space(10.0);

    match act {
        Some(Act::Play(r)) => quick_play(app, ui.ctx(), r),
        Some(Act::PlayInstalled(t)) => quick_play_installed(app, ui.ctx(), t),
        Some(Act::ToSource) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_activate(Target::Source, false)),
        Some(Act::Build) => app.active_tab = NavTab::Build,
        Some(Act::Versions) => app.active_tab = NavTab::LarpVersions,
        None => {}
    }
}

/// First-run logic: welcome dialog (no game exe) and the one-time tour.
pub fn auto_start(app: &mut LarpLauncherApp) {
    if app.onboarding.auto_done {
        return;
    }
    if capture_mode() {
        app.onboarding.auto_done = true;
        if env_set("LARP_WELCOME") {
            app.onboarding.welcome_open = true;
        } else if let Ok(n) = std::env::var("LARP_TOUR_STEP") {
            if let Ok(n) = n.trim().parse::<usize>() {
                crate::ui::tour::TourState::start(app);
                app.tour.step = n.saturating_sub(1);
            }
        }
        return;
    }
    if app.tour.active || app.onboarding.welcome_open {
        return;
    }
    // Neo and Larp-Ayran have their own folders and release sources: no larpcity/larp welcome / quick start.
    let neo = !app.config.edition.uses_larpcity_releases();
    if !neo {
        app.larp_versions.ensure_local(&app.config.paths);
        if app.larp_versions.active.is_none() {
            return;
        }
    }
    app.onboarding.auto_done = true;
    let no_game = matches!(app.larp_versions.active, Some(Active::None));
    if !neo && no_game && !app.config.extras.welcome_seen {
        app.onboarding.welcome_open = true;
    } else if !app.config.extras.tour_seen {
        crate::ui::tour::TourState::start(app);
    }
}

fn close_welcome(app: &mut LarpLauncherApp) {
    app.onboarding.welcome_open = false;
    if !app.config.extras.welcome_seen {
        app.config.extras.welcome_seen = true;
        let _ = app.config.save();
    }
    if !app.config.extras.tour_seen && !capture_mode() {
        crate::ui::tour::TourState::start(app);
    }
}

pub fn welcome_modal(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    if !app.onboarding.welcome_open {
        return;
    }
    if !app.config.edition.uses_larpcity_releases() {
        app.onboarding.welcome_open = false;
        return;
    }
    ensure_data(app);
    let newest = newest(app);
    let installed_newest = newest_installed(app);
    let loading = app.larp_versions.loading;
    let mut act: Option<Act> = None;
    let mut later = false;
    egui::Modal::new(egui::Id::new("larp_welcome_modal"))
        .frame(
            egui::Frame::NONE
                .fill(pal::BG_CARD)
                .stroke(egui::Stroke::new(1.0, pal::BORDER_ACTIVE))
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::same(24)),
        )
        .show(ctx, |ui| {
            let w = 520.0;
            ui.set_width(w);
            ui.label(RichText::new(tr("Hoş geldin!")).font(display_font(24.0)).color(pal::TEXT_PRIMARY));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tr("Oyunu iki yoldan kurabilirsin. Çoğu oyuncu için en kolayı hazır sürüm: derleme yok, bekleme yok."))
                        .font(body_font(13.5))
                        .color(pal::TEXT_SECONDARY),
                )
                .wrap(),
            );
            ui.add_space(16.0);
            let (sub, enabled) = match (&newest, &installed_newest) {
                (Some(r), _) => {
                    let s = size_text(r);
                    (if s.is_empty() { tf!("{0} • larpcity/larp resmî sürümü", r.tag_name) } else { tf!("{0} • {1} indirme • larpcity/larp resmî sürümü", r.tag_name, s) }, true)
                }
                (None, Some(t)) => (tf!("{0} • indirilmiş", t), true),
                (None, None) if loading => (tr("Sürüm listesi alınıyor…").to_string(), false),
                (None, None) => (tr("Sürüm listesi alınamadı. İnternet bağlantını kontrol et.").to_string(), false),
            };
            if primary_button(ui, tr("Hazır sürümü kur ve oyna (önerilen)"), Some(&sub), Vec2::new(w, 64.0), pal::ACCENT, Color32::WHITE, VectorIcon::Download, enabled).clicked() {
                act = match (&newest, &installed_newest) {
                    (Some(r), _) => Some(Act::Play(r.clone())),
                    (None, Some(t)) => Some(Act::PlayInstalled(t.clone())),
                    _ => None,
                };
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr("İndirir, doğrular, etkinleştirir ve oyunu açar. Oyunun kendi dosyaları (oyun klasörü) ayrıca gerekir."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
            ui.add_space(14.0);
            if primary_button(ui, tr("Kaynaktan derle"), Some(tr("Derleme atölyesi • en yeni commitler")), Vec2::new(w, 56.0), pal::BG_RAISED, pal::TEXT_SECONDARY, VectorIcon::Hammer, true).clicked() {
                act = Some(Act::Build);
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr("Visual Studio Build Tools, Rust ve CMake kurulur; ilk derleme uzun sürebilir. Derlediğin sürümle hazır sürüm arasında sonra tek tıkla geçebilirsin."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Şimdilik geç")).clicked() {
                    later = true;
                }
                ui.label(
                    RichText::new(tr("Bu seçim Ana ekranda ve Oyun sürümleri sayfasında da var."))
                        .font(body_font(11.5))
                        .color(pal::TEXT_MUTED),
                );
            });
        });
    if let Some(a) = act {
        close_welcome(app);
        match a {
            Act::Play(r) => quick_play(app, ctx, r),
            Act::PlayInstalled(t) => quick_play_installed(app, ctx, t),
            Act::Build => {
                app.active_tab = NavTab::Build;
                if app.tour.active {
                    // come back to the workshop after the tour
                    app.tour.set_return(NavTab::Build);
                }
            }
            _ => {}
        }
    } else if later {
        close_welcome(app);
    }
}
