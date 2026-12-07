//! Conflict card and pre-launch modal for options that clash (see `crate::conflicts`).

use crate::app::LarpLauncherApp;
use crate::conflicts::{self, Fix, Severity};
use crate::i18n::tr;
use crate::tf;
use crate::theme::{card, pal};
use egui::{Align2, Color32, CornerRadius, Margin, Stroke, Ui, Vec2};

fn sev_color(s: Severity) -> Color32 {
    match s {
        Severity::Block => pal::DANGER,
        Severity::Warn => pal::GOLD,
    }
}

fn detail(app: &LarpLauncherApp, id: &str) -> Option<String> {
    let f = &app.conflict_facts;
    match id {
        "optifg_vs_larp_fg" => Some(tf!("OptiScaler: {0} • larp: {1}", f.optiscaler_fg_text, f.larp_fg_source)),
        "optifg_vs_mfg" => Some(tf!("OptiScaler: {0}", f.optiscaler_fg_text)),
        "two_optiscaler" => Some(f.optiscaler_other_copies.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")),
        "no_mods_vs_mods" => Some(tf!("mods\\: {0}", f.active_mods.join(", "))),
        _ => None,
    }
}

/// Draws the hits and returns the fix button pressed.
fn hits_body(app: &LarpLauncherApp, ui: &mut Ui) -> Option<Fix> {
    let mut chosen = None;
    let hits = app.conflict_hits.clone();
    for h in &hits {
        let c = sev_color(h.rule.severity);
        ui.horizontal_wrapped(|ui| {
            let tag = if h.rule.severity == Severity::Block { tr("Başlatma engelli") } else { tr("Uyarı") };
            crate::theme::status_pill(ui, tag, c);
        });
        ui.add(egui::Label::new(egui::RichText::new(tr(h.rule.message)).color(pal::TEXT_PRIMARY)).wrap());
        if let Some(d) = detail(app, h.rule.id) {
            ui.add(egui::Label::new(egui::RichText::new(d).color(pal::TEXT_SECONDARY).small()).wrap());
        }
        ui.horizontal_wrapped(|ui| {
            for (fix, label) in h.rule.fixes {
                if ui.button(tr(label)).clicked() {
                    chosen = Some(*fix);
                }
            }
        });
        ui.add_space(6.0);
    }
    chosen
}

fn run_fix(app: &mut LarpLauncherApp, fix: Fix) {
    match conflicts::apply_fix(&mut app.config, fix) {
        Ok(m) => {
            app.save_config();
            app.push_toast(m, false);
        }
        Err(e) => app.push_toast(e, true),
    }
    app.refresh_conflicts(true);
    app.mods.dirty = true;
}

/// Card on the dashboard, only when something clashes.
pub fn conflict_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    app.refresh_conflicts(false);
    if app.conflict_hits.is_empty() {
        return;
    }
    let mut chosen = None;
    card(ui, Some(pal::GOLD), |ui| {
        ui.label(egui::RichText::new(tr("Çakışan ayarlar")).strong().color(pal::TEXT_PRIMARY));
        ui.add_space(4.0);
        chosen = hits_body(app, ui);
    });
    if let Some(f) = chosen {
        run_fix(app, f);
    }
    ui.add_space(12.0);
}

/// Modal shown when Play is pressed while a blocking conflict exists.
pub fn show_conflict_modal(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    let Some(preload_only) = app.conflict_prompt else {
        return;
    };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.conflict_prompt = None;
        return;
    }
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("conflict_modal_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(175));
        });

    let mut chosen = None;
    let mut close = false;
    let mut launch = false;
    egui::Area::new(egui::Id::new("conflict_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(pal::BG_CARD)
                .stroke(Stroke::new(1.2, pal::DANGER))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.label(egui::RichText::new(tr("Çakışan ayarlar var, oyun başlatılmadı")).strong().size(16.0).color(pal::TEXT_PRIMARY));
                    ui.add_space(8.0);
                    chosen = hits_body(app, ui);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let blocked = conflicts::blocks(&app.conflict_hits);
                        if ui.add_enabled(!blocked, egui::Button::new(tr("Oyunu başlat"))).clicked() {
                            launch = true;
                        }
                        if ui.button(tr("Vazgeç")).clicked() {
                            close = true;
                        }
                    });
                });
        });
    if let Some(f) = chosen {
        run_fix(app, f);
    }
    if close {
        app.conflict_prompt = None;
    }
    if launch {
        app.conflict_prompt = None;
        app.launch_game(preload_only);
    }
}
