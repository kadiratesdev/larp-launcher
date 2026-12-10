//! Turkish patch card on the Modlar page: one-click install / update from emretascii/gta6-tr-yama.
//! No external download links; the launcher downloads the release zip itself and checks its SHA-256.

use crate::app::{LarpLauncherApp, NavTab};
use crate::i18n::tr;
use crate::tf;
use crate::theme::{body_font, bold_font, card, mono_font, pal, status_pill};
use crate::tr_yama::{self, Release};
use egui::{RichText, Ui};

enum Act {
    Install,
    Check,
    GoTrack,
    Disable,
    Enable,
    Remove,
    View,
}

pub fn start_install(app: &mut LarpLauncherApp, replace_existing: bool) {
    let Some(rel) = app.tr_yama.latest.clone() else {
        app.push_toast(tr("Önce sürüm bilgisini denetleyin."), true);
        return;
    };
    let exe = app.config.paths.active_exe_name.clone();
    app.tr_yama.start_install(app.config.paths.clone(), rel, exe, replace_existing);
}

fn relation(st: &tr_yama::Status, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    let tag = st.installed_tag.as_deref()?;
    Some(tag.eq_ignore_ascii_case(&latest.tag))
}

pub fn card_ui(app: &mut LarpLauncherApp, ui: &mut Ui) {
    app.tr_yama.ensure_checked(app.config.github_token.clone(), app.offline);
    let st = app.tr_yama.status.clone();
    let latest = app.tr_yama.latest.clone();
    let blocked = app.is_game_running() || app.is_building();
    let busy = app.tr_yama.busy;
    let up_to_date = relation(&st, latest.as_ref());
    let mut act: Option<Act> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Türkçe yama (gta6-tr-yama)")).font(bold_font(14.0)).color(pal::TEXT_PRIMARY));
            if crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::TrYama) == crate::mod_manage::Presence::Disabled {
                status_pill(ui, tr("Devre dışı"), pal::GOLD);
            } else if !st.game_installed {
                status_pill(ui, tr("Oyun kurulu değil"), pal::DANGER);
            } else if st.new_patch() {
                match up_to_date {
                    Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                    Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                    None => status_pill(ui, tr("Kurulu"), pal::MINT),
                }
            } else if st.other_patch() {
                status_pill(ui, tr("Başka bir Türkçe yama kurulu"), pal::GOLD);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            if let Some(t) = &st.installed_tag {
                status_pill(ui, t, pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr("Kaynak: github.com/emretascii/gta6-tr-yama sürümleri. Launcher paketi kendisi indirir, SHA-256 ile doğrular ve bu projenin mods\\ klasörüne kurar (winmm.dll + tr_yama\\)."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_SECONDARY),
            )
            .wrap(),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(st.mods_dir.display().to_string()).font(mono_font(11.0)).color(pal::TEXT_MUTED),
        );
        ui.add_space(6.0);

        if app.tr_yama.checking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr("En yeni sürüm sorgulanıyor…")).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            });
        } else if let Some(r) = &latest {
            let sha = match &r.sha256 {
                Some(h) => tf!("SHA-256 sürümde var ({0}…)", &h[..12]),
                None => tr("Sürüm SHA-256 yayınlamadı").to_string(),
            };
            ui.label(
                RichText::new(tf!("En yeni sürüm: {0} · {1}", r.tag, sha)).font(body_font(11.5)).color(pal::TEXT_SECONDARY),
            );
        } else if let Some(e) = &app.tr_yama.latest_error {
            ui.label(RichText::new(tf!("Sürüm bilgisi alınamadı: {0}", e)).font(body_font(11.5)).color(pal::DANGER));
        }

        if st.other_patch() && st.game_installed {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tr("Bu projede başka bir Türkçe yama var. Yeni yamayı kurarsanız öncekiler önce mods\\patch-backup\\ içine yedeklenir; onay istenir."))
                        .font(body_font(11.5))
                        .color(pal::GOLD),
                )
                .wrap(),
            );
        }
        if !st.game_installed {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tr("Bu projede bin klasörü yok: önce oyunu kurun. Türkçe yama ondan sonra kurulabilir."))
                        .font(body_font(12.0))
                        .color(pal::DANGER),
                )
                .wrap(),
            );
        }

        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::TrYama);
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy,
            checking: app.tr_yama.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false) || (st.other_patch() && st.game_installed),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: if st.game_installed { None } else { Some(tr("Bu projede bin klasörü yok: önce oyunu kurun.").to_string()) },
            has_release_check: true,
        });
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => act = Some(Act::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if (up_to_date == Some(false) || st.other_patch()) && pres == crate::mod_manage::Presence::Active && latest.is_some() {
                    act = Some(Act::Install);
                } else {
                    act = Some(Act::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => {
                act = Some(if pres == crate::mod_manage::Presence::Disabled { Act::Enable } else { Act::Disable })
            }
            Some(super::mod_action_row::RowHit::Remove) => act = Some(Act::Remove),
            Some(super::mod_action_row::RowHit::View) => act = Some(Act::View),
            None => {}
        }
        if busy {
            ui.spinner();
        }
        if blocked {
            ui.label(
                RichText::new(tr("Oyun veya derleme çalışırken yama kurulamaz."))
                    .font(body_font(11.0))
                    .color(pal::TEXT_MUTED),
            );
        }
        for (is_err, line) in &app.tr_yama.log {
            ui.add(
                egui::Label::new(RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap(),
            );
        }
    });

    match act {
        Some(Act::Install) => {
            if let Some(r) = &latest {
                let replace = st.other_patch();
                let label = app.config.edition.label();
                let req = crate::confirm::request_for_tr_yama(&r.tag, replace, label);
                crate::confirm::ask(app, ui.ctx(), req);
            }
        }
        Some(Act::Check) => app.tr_yama.check(app.config.github_token.clone()),
        Some(Act::GoTrack) => app.active_tab = NavTab::Build,
        Some(Act::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::TrYama), None, crate::confirm::ManageOp::Disable)),
        Some(Act::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::TrYama), None, crate::confirm::ManageOp::Enable)),
        Some(Act::Remove) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::TrYama), None, crate::confirm::ManageOp::Remove)),
        Some(Act::View) => crate::ui::mods_view::view_mod(app, crate::mod_manage::ReadyMod::TrYama),
        None => {}
    }
}
