//! "Modlar" page: the `<larp>\mods\` folder that larp loads by itself, plus the ready-made mods
//! the launcher installs there (Turkish patch, MFG Unlocker).

use crate::app::LarpLauncherApp;
use crate::archive::format_bytes;
use crate::i18n::tr;
use crate::mods;
use crate::tf;
use crate::theme::{VectorIcon, body_font, bold_font, card, display_font, mono_font, pal, secondary_button, status_pill};
use egui::{ScrollArea, Ui, Vec2};
use std::path::PathBuf;
use std::time::Duration;

fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.add(
        egui::Label::new(egui::RichText::new(text.into()).font(body_font(11.5)).color(pal::TEXT_SECONDARY)).wrap(),
    );
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
}

enum Action {
    Toggle(String, bool),
    Pick,
    OpenFolder,
    Refresh,
    ToggleNoMods(bool),
    InstallMfg,
    Manage(crate::mod_manage::ReadyMod, crate::confirm::ManageOp),
    ViewReady(crate::mod_manage::ReadyMod),
    FileRemove(String, bool),
    FileView(String, bool),
}

pub fn show_mods_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if app.config.edition.is_neo() {
        ui.label(egui::RichText::new(tr("Modlar")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(tr("LarpCity Neo henüz mod yükleyici, trainer ve Türkçe yama taşımıyor. Bu ekran yalnızca LarpCity projesindedir."))
                .font(body_font(13.0))
                .color(pal::TEXT_SECONDARY),
        );
        return;
    }
    // Files can change outside the launcher (Explorer, other tools): rescan every few seconds.
    let stale = app.mods.dirty
        || app.mods.report.is_none()
        || app.mods.last_scan.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
    if stale && !app.mods.busy {
        app.mods.refresh(&app.config.paths, app.config.launch.no_mods);
    }
    ui.ctx().request_repaint_after(Duration::from_secs(3));

    let report = app.mods.report.clone().unwrap_or_default();
    let blocked = app.is_game_running() || app.is_building();
    let can_write = !blocked && !app.mods.busy;
    let mut actions: Vec<Action> = Vec::new();

    ui.scope(|ui| {
        let gutter = ui.spacing().scroll.allocated_width();
        ui.set_max_width(ui.available_width() - gutter);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Modlar")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Yenile")).clicked() {
                    actions.push(Action::Refresh);
                }
                if ui.small_button(tr("mods klasörünü aç")).clicked() {
                    actions.push(Action::OpenFolder);
                }
            });
        });
        ui.add_space(8.0);
        crate::theme::divider(ui);
    });
    ui.add_space(14.0);

    ScrollArea::vertical()
        .id_salt("mods_scroll")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            // 1. The folder and its switch
            card(ui, Some(pal::PINK), |ui| {
                ui.horizontal_wrapped(|ui| {
                    title(ui, tr("mods klasörü"));
                    let active = report.active_count();
                    let off = report.mods.len() - active;
                    status_pill(ui, &tf!("{0} aktif", active), if active > 0 { pal::MINT } else { pal::TEXT_SECONDARY });
                    if off > 0 {
                        status_pill(ui, &tf!("{0} devre dışı", off), pal::TEXT_SECONDARY);
                    }
                    if app.config.launch.no_mods {
                        status_pill(ui, tr("LARP_NO_MODS açık"), pal::GOLD);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(report.dir.display().to_string()).font(mono_font(11.5)).color(pal::TEXT_BODY),
                    );
                    if !report.exists {
                        ui.label(egui::RichText::new(tr("(henüz yok; ilk modla oluşturulur)")).font(body_font(11.0)).color(pal::TEXT_MUTED));
                    }
                });
                ui.add_space(4.0);
                muted(
                    ui,
                    tr("Oyun (larp) açılışta mods\\ içindeki her .dll ve .asi dosyasını kendisi yükler; launcher yalnızca dosyaları yönetir. Alt klasörler yüklenmez: devre dışı modlar mods\\disabled\\ içinde, MFG Unlocker mods\\mfg\\ içinde durur. Hiçbir dosya silinmez."),
                );
                ui.add_space(8.0);
                let mut load = !app.config.launch.no_mods;
                if ui
                    .add_enabled(!blocked, egui::Checkbox::new(&mut load, tr("Modları oyunda yükle (LARP_NO_MODS kapalı)")))
                    .changed()
                {
                    actions.push(Action::ToggleNoMods(!load));
                }
                if !report.warnings.is_empty() {
                    ui.add_space(8.0);
                    for w in &report.warnings {
                        ui.add(egui::Label::new(egui::RichText::new(format!("⚠ {w}")).font(body_font(12.0)).color(pal::GOLD)).wrap());
                    }
                }
            });

            ui.add_space(10.0);

            crate::ui::extras_ui::mod_profiles_card(app, ui);


            // 2. Installed mods
            card(ui, None, |ui| {
                ui.horizontal(|ui| {
                    title(ui, tr("Kurulu modlar"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, tr("Mod ekle"), Vec2::new(130.0, 32.0), pal::ACCENT, VectorIcon::Download, can_write)
                            .on_hover_text(tr(".dll, .asi ya da bir mod zipi seçin; mods\\ içine kopyalanır."))
                            .clicked()
                        {
                            actions.push(Action::Pick);
                        }
                    });
                });
                ui.add_space(6.0);
                if report.mods.is_empty() {
                    muted(ui, tr("mods\\ içinde mod yok. Oyun her zamanki gibi açılır."));
                }
                for m in &report.mods {
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        // Line 1: name, kind, size, badge. Line 2: the action row at full width.
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(&m.file_name).font(mono_font(12.5)).color(if m.enabled { pal::TEXT_PRIMARY } else { pal::TEXT_MUTED }));
                            ui.label(egui::RichText::new(m.kind.label()).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
                            ui.label(egui::RichText::new(format_bytes(m.size)).font(body_font(11.0)).color(pal::TEXT_MUTED));
                            if m.enabled {
                                status_pill(ui, tr("Aktif"), pal::MINT);
                            } else {
                                status_pill(ui, tr("Devre dışı"), pal::TEXT_SECONDARY);
                            }
                        });
                        let row = super::mod_action_row::file_row(m.enabled, can_write);
                        match super::mod_action_row::action_row(ui, &row) {
                            Some(super::mod_action_row::RowHit::Toggle) => actions.push(Action::Toggle(m.file_name.clone(), !m.enabled)),
                            Some(super::mod_action_row::RowHit::Remove) => actions.push(Action::FileRemove(m.file_name.clone(), m.enabled)),
                            Some(super::mod_action_row::RowHit::View) => actions.push(Action::FileView(m.file_name.clone(), m.enabled)),
                            _ => {}
                        }
                    });
                }
                if !report.data_files.is_empty() {
                    ui.add_space(6.0);
                    ui.collapsing(tf!("Ek dosyalar ({0})", report.data_files.len()), |ui| {
                        for (n, sz) in &report.data_files {
                            ui.label(egui::RichText::new(format!("{n}  ·  {}", format_bytes(*sz))).font(mono_font(11.5)).color(pal::TEXT_SECONDARY));
                        }
                    });
                }
                if blocked {
                    ui.add_space(6.0);
                    muted(ui, tr("Oyun veya derleme çalışırken mod eklenemez ve açılıp kapatılamaz."));
                }
            });

            ui.add_space(10.0);

            // 3. Ready-made mods the launcher installs into mods\ (one card each, same style)
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr("Hazır modlar")).font(display_font(17.0)).color(pal::TEXT_PRIMARY));
            ui.add_space(8.0);

            crate::ui::tr_yama_card::card_ui(app, ui);

            ui.add_space(10.0);
            mfg_card(&report, app, ui, can_write, &mut actions);

            ui.add_space(10.0);
            trainer_card(app, ui);

            ui.add_space(10.0);
            kerosene_card(app, ui);

            ui.add_space(10.0);
            optiscaler_card(app, ui);

            ui.add_space(10.0);
            xemfg_card(app, ui);

            ui.add_space(10.0);
            truekeys_card(app, ui);

            if !report.other_dirs.is_empty() {
                ui.add_space(10.0);
                card(ui, None, |ui| {
                    title(ui, tr("Diğer mod klasörleri"));
                    muted(ui, tr("larp bu klasörlerdeki .dll/.asi dosyalarını da yükler. Launcher bunlara dokunmaz."));
                    for (d, names) in &report.other_dirs {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(d.display().to_string()).font(mono_font(11.5)).color(pal::TEXT_BODY));
                        for n in names {
                            ui.label(egui::RichText::new(format!("  {n}")).font(mono_font(11.5)).color(pal::TEXT_SECONDARY));
                        }
                    }
                });
            }

            if app.mods.busy || !app.mods.log.is_empty() {
                ui.add_space(10.0);
                card(ui, None, |ui| {
                    title(ui, tr("Son işlem"));
                    if app.mods.busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            muted(ui, tr("Çalışıyor…"));
                        });
                    }
                    for (is_err, line) in &app.mods.log {
                        ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
                    }
                });
            }
            ui.add_space(20.0);
        });

    for a in actions {
        match a {
            Action::Refresh => app.mods.dirty = true,
            Action::OpenFolder => {
                let d = mods::mods_dir(&app.config.paths);
                if std::fs::create_dir_all(&d).is_ok() {
                    let _ = open::that(d);
                }
            }
            Action::ToggleNoMods(v) => {
                app.config.launch.no_mods = v;
                app.save_config();
                app.mods.dirty = true;
            }
            Action::Toggle(name, enable) => {
                let req = crate::confirm::request_for_toggle_mod(name, enable);
                crate::confirm::ask(app, ui.ctx(), req);
            }
            Action::Pick => pick_and_install(app),
            Action::InstallMfg => app.start_deps_install(vec![crate::deps::RuntimeDep::MfgUnlocker], None),
            Action::Manage(m, op) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(m), None, op)),
            Action::ViewReady(m) => view_mod(app, m),
            Action::FileRemove(name, enabled) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(None, Some((name, enabled)), crate::confirm::ManageOp::Remove)),
            Action::FileView(name, enabled) => {
                let dir = if enabled { mods::mods_dir(&app.config.paths) } else { mods::disabled_dir(&app.config.paths) };
                let (msg, err) = super::open_view_target(&super::ViewTarget::Select(dir.join(name)));
                app.push_toast(msg, err);
            }
        }
    }
}

fn pick_and_install(app: &mut LarpLauncherApp) {
    let mut d = rfd::FileDialog::new()
        .add_filter(tr("Mod dosyaları"), &["dll", "asi", "zip", "bin", "ini", "json"])
        .add_filter(tr("Tüm dosyalar"), &["*"]);
    if let Some(dl) = dirs::download_dir() {
        d = d.set_directory(dl);
    }
    let Some(picked) = d.pick_files() else { return };
    if crate::patch::process_running(&app.config.paths.active_exe_name) {
        app.push_toast(tr("Oyun çalışıyor; önce kapatın."), true);
        return;
    }
    let mods_dir = mods::mods_dir(&app.config.paths);
    let picked: Vec<PathBuf> = picked;
    app.mods.start_install(mods_dir, picked);
}

/// MFG Unlocker entry in "Hazır modlar": same card style as the other ready mods.
fn mfg_card(
    report: &mods::ModsReport,
    app: &mut LarpLauncherApp,
    ui: &mut Ui,
    can_write: bool,
    actions: &mut Vec<Action>,
) {
    let pres_badge = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::Mfg);
    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "MFG Unlocker");
            if report.mfg_native.is_some() {
                status_pill(ui, tr("bin\\mfg içinde (larp kendisi bulur)"), pal::MINT);
            } else if report.mfg.is_some() {
                status_pill(ui, tr("mods\\mfg içinde"), pal::MINT);
            } else if pres_badge == crate::mod_manage::Presence::Disabled {
                status_pill(ui, tr("Devre dışı"), pal::GOLD);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        muted(ui, tr("Yeni kurulumlar mods\\mfg\\winmm.dll olur; launcher MFG Unlocker açıkken bu yolu LARP_MFG_UNLOCKER_DLL ile oyuna verir, böylece larp onu D3D12'den önce yükler. bin\\mfg içinde varsa o güncellenir, ikinci kopya kurulmaz."));
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::Mfg);
        let mut row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked: !can_write,
            busy: app.deps.running,
            checking: false,
            latest_known: true,
            update_available: false,
            latest_tag: None,
            install_block: None,
            has_release_check: false,
        });
        if pres == crate::mod_manage::Presence::Active {
            row.install = super::mod_action_row::Slot::off(tr("Yeniden kur"), tr("MFG Unlocker zaten kurulu."));
        }
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => actions.push(Action::InstallMfg),
            Some(super::mod_action_row::RowHit::Toggle) => actions.push(Action::Manage(crate::mod_manage::ReadyMod::Mfg, if pres == crate::mod_manage::Presence::Disabled { crate::confirm::ManageOp::Enable } else { crate::confirm::ManageOp::Disable })),
            Some(super::mod_action_row::RowHit::Remove) => actions.push(Action::Manage(crate::mod_manage::ReadyMod::Mfg, crate::confirm::ManageOp::Remove)),
            Some(super::mod_action_row::RowHit::View) => actions.push(Action::ViewReady(crate::mod_manage::ReadyMod::Mfg)),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) | None => {}
        }
        if report.mfg.is_some() && report.mfg_native.is_none() && !app.config.launch.mfg_unlocker {
            muted(ui, tr("MFG Unlocker kapalı (Parametreler > Görüntü ve MFG); açılmadıkça yüklenmez."));
        }
    });
}

/// World Smith Trainer VI card: one-click install from the official GitHub release into mods\.
fn trainer_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::trainer;
    app.trainer.ensure_checked(app.config.github_token.clone());
    let st = app.trainer.status.clone();
    let latest = app.trainer.latest.clone();
    let up_to_date = trainer::is_latest(&st, latest.as_ref());
    let blocked = app.is_game_running() || app.is_building();
    let can = !blocked && !app.trainer.busy;
    let present = st.active || !st.disabled.is_empty();

    enum T {
        Install,
        Disable,
        Enable,
        Check,
        Remove,
        View,
    }
    let mut act: Option<T> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, tr("Trainer: World Smith Trainer VI"));
            if st.active {
                match up_to_date {
                    Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                    Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                    None => status_pill(ui, tr("Kurulu"), pal::MINT),
                }
            } else if !st.disabled.is_empty() {
                status_pill(ui, tr("Devre dışı (mods\\disabled)"), pal::TEXT_SECONDARY);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            if let Some(t) = &st.installed_tag {
                status_pill(ui, t, pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("Oyun içi trainer menüsü: F8 ile açılır (kol: RB + D-pad sol). Araç spawn, teleport, god mode, silah, korumalar, ESP, polis/aranma ve daha fazlası. GTAHub (git.gtahub.st) WorldSmith sürümünden indirilir, SHA-256 ile doğrulanır ve mods\\worldsmith.dll olarak konur; larp açılışta kendisi yükler."),
        );
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::Trainer);
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy: app.trainer.busy,
            checking: app.trainer.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: None,
            has_release_check: true,
        });
        let hit = super::mod_action_row::action_row(ui, &row);
        match hit {
            Some(super::mod_action_row::RowHit::Install) => act = Some(T::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if up_to_date == Some(false) && pres == crate::mod_manage::Presence::Active {
                    act = Some(T::Install);
                } else {
                    act = Some(T::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => act = Some(if pres == crate::mod_manage::Presence::Disabled { T::Enable } else { T::Disable }),
            Some(super::mod_action_row::RowHit::Remove) => act = Some(T::Remove),
            Some(super::mod_action_row::RowHit::View) => act = Some(T::View),
            None => {}
        }
        ui.add_space(4.0);
        if app.trainer.checking {
            muted(ui, tr("En yeni sürüm sorgulanıyor…"));
        } else if let Some(r) = &latest {
            muted(ui, tf!("En yeni sürüm: {0}", r.tag));
        } else if let Some(e) = &app.trainer.latest_error {
            muted(ui, tf!("Sürüm bilgisi alınamadı: {0}", e));
        }
        if present {
            if let Some(sha) = &st.sha {
                muted(ui, format!("SHA-256: {}…", &sha[..sha.len().min(16)]));
            }
        }
        if blocked {
            muted(ui, tr("Oyun veya derleme çalışırken trainer kurulamaz ve kaldırılamaz."));
        }
        if app.trainer.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("Çalışıyor…"));
            });
        }
        for (is_err, line) in &app.trainer.log {
            ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });

    match act {
        Some(T::Install) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Trainer, crate::confirm::ModOp::Install, None)),
        Some(T::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Trainer, crate::confirm::ModOp::Disable, None)),
        Some(T::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Trainer, crate::confirm::ModOp::Enable, None)),
        Some(T::Check) => app.trainer.check(app.config.github_token.clone()),
        Some(T::Remove) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::Trainer), None, crate::confirm::ManageOp::Remove)),
        Some(T::View) => view_mod(app, crate::mod_manage::ReadyMod::Trainer),
        None => {}
    }
}

/// Kerosene card: one-click install of the official larp zip (ViceHook + asi + data + xinput loader).
fn kerosene_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::kerosene;
    app.kerosene.ensure_checked(app.config.github_token.clone());
    let st = app.kerosene.status.clone();
    let latest = app.kerosene.latest.clone();
    let up_to_date = kerosene::is_latest(&st, latest.as_ref());
    let blocked = app.is_game_running() || app.is_building();
    let can = !blocked && !app.kerosene.busy;

    enum T {
        Install,
        Disable,
        Enable,
        Check,
        Remove,
        View,
    }
    let mut act: Option<T> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, tr("Trainer: Kerosene"));
            if st.active() {
                match up_to_date {
                    Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                    Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                    None => status_pill(ui, tr("Kurulu"), pal::MINT),
                }
            } else if st.partial() {
                status_pill(ui, tr("Eksik kurulum"), pal::GOLD);
            } else if st.disabled {
                status_pill(ui, tr("Devre dışı (mods\\disabled)"), pal::TEXT_SECONDARY);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            if let Some(t) = &st.installed_tag {
                status_pill(ui, t, pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("Kerosene hikaye modu menüsü: larp altında F5 ile açılır (kol: RB + D-pad sol). Araç ve karakter spawn, dolap, ışınlanma, god mode ve silah. Resmî GitHub larp paketi SHA-256 ile doğrulanır; mods\\ViceHook.dll, mods\\Kerosene.asi, mods\\Kerosene\\ ve yükleyici bin\\xinput1_4.dll konur. Ayarlar güncellemede durur, Kaldır dosyaları silmez."),
        );
        muted(
            ui,
            tr("Yükleyici, larp açılırken ViceHook'u başlatır; böylece menü Türkçe yamanın victory.exe adından önce larp'ı tanır. LARP_NO_MODS=1 bu yükleyiciyi durdurmaz. Fazladan Kerosene veya ViceHook kopyası mods\\disabled\\ içine taşınır. World Smith ile birlikte durabilir: onun menüsü F8."),
        );
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::Kerosene);
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy: app.kerosene.busy,
            checking: app.kerosene.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: None,
            has_release_check: true,
        });
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => act = Some(T::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if up_to_date == Some(false) && pres == crate::mod_manage::Presence::Active {
                    act = Some(T::Install);
                } else {
                    act = Some(T::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => act = Some(if pres == crate::mod_manage::Presence::Disabled { T::Enable } else { T::Disable }),
            Some(super::mod_action_row::RowHit::Remove) => act = Some(T::Remove),
            Some(super::mod_action_row::RowHit::View) => act = Some(T::View),
            None => {}
        }
        ui.add_space(4.0);
        if app.kerosene.checking {
            muted(ui, tr("En yeni sürüm sorgulanıyor…"));
        } else if let Some(r) = &latest {
            muted(ui, tf!("En yeni sürüm: {0}", r.tag));
        } else if let Some(e) = &app.kerosene.latest_error {
            muted(ui, tf!("Sürüm bilgisi alınamadı: {0}", e));
        }
        if st.active() && !st.data {
            muted(ui, tr("mods\\Kerosene\\ veri klasörü yok. Kur ile yeniden yerleştirin."));
        }
        if app.config.launch.no_mods && (st.xinput || st.active()) {
            muted(ui, tr("LARP_NO_MODS=1 açık: larp mods klasörünü yüklemez, ama Kerosene'in bin\\xinput1_4.dll yükleyicisi ViceHook'u yine başlatır."));
        }
        for extra in &st.extras {
            ui.add(egui::Label::new(egui::RichText::new(tf!("Başka bir kopya var: {0}. İki kopya aynı işi iki kez yapar.", extra.display())).font(body_font(12.0)).color(pal::GOLD)).wrap());
        }
        if blocked {
            muted(ui, tr("Oyun veya derleme çalışırken Kerosene kurulamaz ve kaldırılamaz."));
        }
        if app.kerosene.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("Çalışıyor…"));
            });
        }
        for (is_err, line) in &app.kerosene.log {
            ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });

    match act {
        Some(T::Install) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Kerosene, crate::confirm::ModOp::Install, None)),
        Some(T::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Kerosene, crate::confirm::ModOp::Disable, None)),
        Some(T::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::Kerosene, crate::confirm::ModOp::Enable, None)),
        Some(T::Check) => app.kerosene.check(app.config.github_token.clone()),
        Some(T::Remove) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::Kerosene), None, crate::confirm::ManageOp::Remove)),
        Some(T::View) => view_mod(app, crate::mod_manage::ReadyMod::Kerosene),
        None => {}
    }
}

/// OptiScaler card: one-click install from the official GitHub release into mods\optiscaler.dll.
fn optiscaler_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::optiscaler;
    app.optiscaler.ensure_checked(app.config.github_token.clone());
    let st = app.optiscaler.status.clone();
    let latest = app.optiscaler.latest.clone();
    let up_to_date = optiscaler::is_latest(&st, latest.as_ref());
    let blocked = app.is_game_running() || app.is_building();
    let conflict = !st.others.is_empty();
    let can = !blocked && !app.optiscaler.busy && !conflict;

    enum T {
        Install,
        Disable,
        Enable,
        Check,
        Remove,
        View,
    }
    let mut act: Option<T> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "OptiScaler");
            if st.active {
                match up_to_date {
                    Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                    Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                    None => status_pill(ui, tr("Kurulu"), pal::MINT),
                }
            } else if !st.disabled.is_empty() {
                status_pill(ui, tr("Devre dışı (mods\\disabled)"), pal::TEXT_SECONDARY);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            if let Some(t) = &st.installed_tag {
                status_pill(ui, t, pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("Oyunun upscaler çağrılarını yakalayıp başka bir upscaler'a (XeSS, FSR 3/4, DLSS) yönlendiren ara katman; deneysel kare üretimi (OptiFG) de sunar. Menüsü oyunda Insert ile açılır. Resmî GitHub sürümünden (.7z) indirilir, SHA-256 ile doğrulanır ve mods\\optiscaler.dll olarak konur; larp açılışta kendisi yükler."),
        );
        muted(
            ui,
            tr("Kütüphaneleri mods\\optiscaler\\ alt klasörüne gider (oyun alt klasörleri yüklemez), ayarı mods\\OptiScaler.ini. Türkçe yama ve MFG Unlocker'ın winmm.dll'i ile çakışmaz. RTX 30'da beklenen kazanç sınırlıdır: DLSS zaten yerel çalışır; asıl kullanım XeSS/FSR denemek ve kare üretimi. larp ile oyun içinde denenmedi."),
        );
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::OptiScaler);
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy: app.optiscaler.busy,
            checking: app.optiscaler.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: None,
            has_release_check: true,
        });
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => act = Some(T::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if up_to_date == Some(false) && pres == crate::mod_manage::Presence::Active {
                    act = Some(T::Install);
                } else {
                    act = Some(T::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => act = Some(if pres == crate::mod_manage::Presence::Disabled { T::Enable } else { T::Disable }),
            Some(super::mod_action_row::RowHit::Remove) => act = Some(T::Remove),
            Some(super::mod_action_row::RowHit::View) => act = Some(T::View),
            None => {}
        }
        ui.add_space(4.0);
        if app.optiscaler.checking {
            muted(ui, tr("En yeni sürüm sorgulanıyor…"));
        } else if let Some(r) = &latest {
            muted(ui, tf!("En yeni sürüm: {0}", r.tag));
        } else if let Some(e) = &app.optiscaler.latest_error {
            muted(ui, tf!("Sürüm bilgisi alınamadı: {0}", e));
        }
        for o in &st.others {
            ui.add(egui::Label::new(egui::RichText::new(tf!("Başka bir OptiScaler kopyası var: {0}. İki kopya çakışır; kurulum kapalı.", o.display())).font(body_font(12.0)).color(pal::GOLD)).wrap());
        }
        if st.active && st.no_mods {
            muted(ui, tr("LARP_NO_MODS=1 açık: oyun mods klasöründeki OptiScaler'ı yüklemez."));
        }
        if st.active && !st.libs_present {
            muted(ui, tr("mods\\optiscaler\\ kütüphaneleri eksik; Kur/Güncelle ile yeniden yerleştirin."));
        }
        if blocked {
            muted(ui, tr("Oyun veya derleme çalışırken OptiScaler kurulamaz ve kaldırılamaz."));
        }
        if app.optiscaler.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("Çalışıyor…"));
            });
        }
        for (is_err, line) in &app.optiscaler.log {
            ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });

    match act {
        Some(T::Install) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::OptiScaler, crate::confirm::ModOp::Install, None)),
        Some(T::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::OptiScaler, crate::confirm::ModOp::Disable, None)),
        Some(T::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::OptiScaler, crate::confirm::ModOp::Enable, None)),
        Some(T::Check) => app.optiscaler.check(app.config.github_token.clone()),
        Some(T::Remove) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::OptiScaler), None, crate::confirm::ManageOp::Remove)),
        Some(T::View) => view_mod(app, crate::mod_manage::ReadyMod::OptiScaler),
        None => {}
    }
}

/// XeMFG card: the eziogg bundle (OptiScaler XeFG profile + XeSS libraries + MFG Unlocker),
/// one-click install, update, repair and uninstall for the active project.
fn xemfg_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::xemfg;
    app.xemfg.ensure_checked(app.config.github_token.clone());
    let st = app.xemfg.status.clone();
    let latest = app.xemfg.latest.clone();
    let up_to_date = xemfg::is_latest(&st, latest.as_ref());
    let blocked = app.is_game_running() || app.is_building();
    let can = !blocked && !app.xemfg.busy && st.blockers.is_empty();

    enum T {
        Install,
        Uninstall,
        Check,
        Disable,
        Enable,
        View,
    }
    let mut act: Option<T> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "XeMFG + OptiScaler (eziogg)");
            if crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::XeMfg) == crate::mod_manage::Presence::Disabled {
                status_pill(ui, tr("Devre dışı"), pal::GOLD);
            } else if st.installed {
                if !st.healthy() {
                    status_pill(ui, tr("Kurulu · eksik veya değişmiş"), pal::GOLD);
                } else {
                    match up_to_date {
                        Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                        Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                        None => status_pill(ui, tr("Kurulu"), pal::MINT),
                    }
                }
                if let Some(t) = &st.tag {
                    status_pill(ui, t, pal::TEXT_SECONDARY);
                }
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            status_pill(ui, "XeMFG", pal::TEXT_SECONDARY);
            status_pill(ui, tr("Upscaler"), pal::TEXT_SECONDARY);
            status_pill(ui, tr("Kare üretimi"), pal::TEXT_SECONDARY);
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("Hazır ayarlı OptiScaler + XeSS çoklu kare üretimi (2x-6x) paketi: OptiScaler'ın XeFG profili ve MFG Unlocker birlikte gelir. Yazarın GitHub sürümünden (eziogg/XeMFG-on-larp) indirilir, SHA-256 ile doğrulanır."),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr("Oyunda: Insert = OptiScaler menüsü  ·  F8 = MFG Unlocker menüsü"))
                .font(bold_font(12.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(2.0);
        muted(
            ui,
            tr("Yazarın klasörünü bin\\ içine kopyalamak yerine güvenli yerleşim kullanılır: OptiScaler mods\\optiscaler.dll (kütüphaneler mods\\optiscaler\\), MFG Unlocker mods\\mfg\\winmm.dll (var olan bin\\mfg güncellenir), ayarlar bin\\ içinde. Türkçe yamanın winmm.dll'i ve bin\\ içindeki DLSS/Streamline dosyaları değişmez. OptiScaler.ini yalnızca XeMFG ayarlarıyla güncellenir, eski değerler kaydedilir. Oyun içinde denenmedi."),
        );
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::XeMfg);
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy: app.xemfg.busy,
            checking: app.xemfg.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false) || (st.installed && !st.healthy()),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: st.blockers.first().cloned(),
            has_release_check: true,
        });
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => act = Some(T::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if (up_to_date == Some(false) || !st.healthy()) && pres == crate::mod_manage::Presence::Active && latest.is_some() {
                    act = Some(T::Install);
                } else {
                    act = Some(T::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => act = Some(if pres == crate::mod_manage::Presence::Disabled { T::Enable } else { T::Disable }),
            Some(super::mod_action_row::RowHit::Remove) => act = Some(T::Uninstall),
            Some(super::mod_action_row::RowHit::View) => act = Some(T::View),
            None => {}
        }
        ui.add_space(4.0);
        if app.xemfg.checking {
            muted(ui, tr("En yeni sürüm sorgulanıyor…"));
        } else if let Some(r) = &latest {
            let size = if r.size > 0 { format!(" · {}", format_bytes(r.size)) } else { String::new() };
            muted(ui, tf!("En yeni sürüm: {0}{1}", r.tag, size));
            if !r.reviewed() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr("Bu sürüm launcher'ın incelediği listede değil; kurulum ayrıca onay ister."))
                            .font(body_font(12.0))
                            .color(pal::GOLD),
                    )
                    .wrap(),
                );
            }
        } else if let Some(e) = &app.xemfg.latest_error {
            muted(ui, tf!("Sürüm bilgisi alınamadı: {0}", e));
        }
        for b in &st.blockers {
            ui.add(egui::Label::new(egui::RichText::new(b).font(body_font(12.0)).color(pal::GOLD)).wrap());
        }
        if st.installed {
            for f in &st.missing {
                muted(ui, tf!("Eksik: {0}", f));
            }
            for f in &st.modified {
                muted(ui, tf!("Değişmiş: {0} (Onar eski sürümü yedekleyip yeniden yazar)", f));
            }
            if st.no_mods {
                muted(ui, tr("LARP_NO_MODS=1 açık: oyun mods klasöründeki OptiScaler'ı yüklemez."));
            }
            if !st.mfg_option_on {
                muted(ui, tr("MFG Unlocker seçeneği kapalı (Parametreler > Görüntü ve MFG): açılana kadar larp MFG Unlocker'ı yüklemez, yalnızca OptiScaler çalışır. Launcher bu seçeneği kendiliğinden açmaz."));
            }
            if !st.streamline_present {
                muted(ui, tr("bin\\streamline bulunamadı: MFG Unlocker'ın ihtiyaç duyduğu Streamline çalışma zamanı eksik olabilir."));
            }
            muted(
                ui,
                tr("Yazarın önerisi: oyun içi kare üretimi KAPALI, Reflex Boost AÇIK, options.ini içinde stream_budget=2500. Yazarın ortam değişkenleri (LARP_MFG_UNLOCKER=1, LARP_SUBRENDER_WORKERS=6) launcher tarafından eklenmez; isterseniz Parametreler'den kendiniz girin."),
            );
        }
        if blocked {
            muted(ui, tr("Oyun veya derleme çalışırken XeMFG kurulamaz ve kaldırılamaz."));
        }
        if app.xemfg.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("Çalışıyor…"));
            });
        }
        for (is_err, line) in &app.xemfg.log {
            ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });

    match act {
        Some(T::Install) => {
            let req = crate::confirm::request_for_xemfg(crate::confirm::XeOp::Install, latest.as_ref(), st.installed);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(T::Uninstall) => {
            crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_xemfg(crate::confirm::XeOp::Uninstall, None, true))
        }
        Some(T::Check) => app.xemfg.check(app.config.github_token.clone()),
        Some(T::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::XeMfg), None, crate::confirm::ManageOp::Disable)),
        Some(T::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::XeMfg), None, crate::confirm::ManageOp::Enable)),
        Some(T::View) => view_mod(app, crate::mod_manage::ReadyMod::XeMfg),
        None => {}
    }
}

/// TrueKeys card: keyboard and mouse on the game's own actions, installed into the game folder
/// by the official installer from the FiveNine/truekeys GitHub release.
fn truekeys_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::truekeys;
    app.truekeys.ensure_checked(app.config.github_token.clone());
    let st = app.truekeys.status.clone();
    let latest = app.truekeys.latest.clone();
    let up_to_date = truekeys::is_latest(&st, latest.as_ref());
    let blocked = app.is_game_running() || app.is_building();

    enum T {
        Install,
        Disable,
        Enable,
        Check,
        Remove,
        View,
    }
    let mut act: Option<T> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "TrueKeys");
            if st.installed {
                match up_to_date {
                    Some(true) => status_pill(ui, tr("Kurulu · güncel"), pal::MINT),
                    Some(false) => status_pill(ui, tr("Kurulu · güncelleme var"), pal::GOLD),
                    None => status_pill(ui, tr("Kurulu"), pal::MINT),
                }
            } else if st.disabled {
                status_pill(ui, tr("Devre dışı (mods\\disabled)"), pal::TEXT_SECONDARY);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }
            if let Some(t) = &st.installed_tag {
                status_pill(ui, t, pal::TEXT_SECONDARY);
            }
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("Klavye ve mouse'u oyunun kendi kontrollerine bağlar (sahte gamepad yok); kamera 1:1 mouse, tuş simgeleri klavye tuşları olur. FiveNine/truekeys GitHub sürümünden indirilir, SHA-256 ile doğrulanır; oyun klasöründeki amd_fidelityfx_loader_xbox.dll truekeys standin'i olur, orijinali yedekte durur. Ayarlar'da 'TrueKeys' açıkken oyun her açılışta TrueKeys ile açılır (varsayılan açık); kapalıyken oyun TrueKeys'siz açılır."),
        );
        ui.add_space(6.0);
        let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::TrueKeys);
        let install_block = if st.no_game_dir {
            Some(tr("Oyun klasörü ayarlı değil ya da bulunamadı (Ayarlar > Oyun klasörü).").to_string())
        } else if st.foreign {
            Some(tf!("Oyun klasöründe {0} var ama yerindeki DLL tanınan bir TrueKeys değil.", truekeys::LOADER_ORIGINAL))
        } else if pres == crate::mod_manage::Presence::Disabled {
            Some(tr("TrueKeys devre dışı; önce Etkinleştir ile geri açın.").to_string())
        } else if !st.game_hash_ok {
            Some(tr("Oyun exe'si TrueKeys'in desteklediği sürüm değil (ya da bulunamadı).").to_string())
        } else {
            None
        };
        let row = super::mod_action_row::ready_row(&super::mod_action_row::RowInput {
            presence: pres,
            blocked,
            busy: app.truekeys.busy,
            checking: app.truekeys.checking,
            latest_known: latest.is_some(),
            update_available: up_to_date == Some(false),
            latest_tag: latest.as_ref().map(|r| r.tag.clone()),
            install_block: install_block.clone(),
            has_release_check: true,
        });
        match super::mod_action_row::action_row(ui, &row) {
            Some(super::mod_action_row::RowHit::Install) => act = Some(T::Install),
            Some(super::mod_action_row::RowHit::CheckOrUpdate) => {
                if up_to_date == Some(false) && pres == crate::mod_manage::Presence::Active && install_block.is_none() {
                    act = Some(T::Install);
                } else {
                    act = Some(T::Check);
                }
            }
            Some(super::mod_action_row::RowHit::Toggle) => act = Some(if pres == crate::mod_manage::Presence::Disabled { T::Enable } else { T::Disable }),
            Some(super::mod_action_row::RowHit::Remove) => act = Some(T::Remove),
            Some(super::mod_action_row::RowHit::View) => act = Some(T::View),
            None => {}
        }
        ui.add_space(4.0);
        if app.truekeys.checking {
            muted(ui, tr("En yeni sürüm sorgulanıyor…"));
        } else if let Some(r) = &latest {
            muted(ui, tf!("En yeni sürüm: {0}", r.tag));
        } else if let Some(e) = &app.truekeys.latest_error {
            muted(ui, tf!("Sürüm bilgisi alınamadı: {0}", e));
        }
        if let Some(why) = &install_block {
            if pres != crate::mod_manage::Presence::Disabled {
                ui.add(egui::Label::new(egui::RichText::new(why).font(body_font(12.0)).color(pal::GOLD)).wrap());
            }
        }
        if st.installed && !st.ini_exists {
            muted(ui, tf!("{0} oyun klasöründe yok.", truekeys::INI));
        }
        if blocked {
            muted(ui, tr("Oyun veya derleme çalışırken TrueKeys kurulamaz ve kaldırılamaz."));
        }
        if app.truekeys.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("Çalışıyor…"));
            });
        }
        for (is_err, line) in &app.truekeys.log {
            ui.add(egui::Label::new(egui::RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });

    let size = latest.as_ref().filter(|r| r.size > 0).map(|r| format_bytes(r.size));
    match act {
        Some(T::Install) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::TrueKeys, crate::confirm::ModOp::Install, size)),
        Some(T::Disable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::TrueKeys, crate::confirm::ModOp::Disable, None)),
        Some(T::Enable) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_mod_tool(crate::confirm::ModKind::TrueKeys, crate::confirm::ModOp::Enable, None)),
        Some(T::Check) => app.truekeys.check(app.config.github_token.clone()),
        Some(T::Remove) => crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_manage(Some(crate::mod_manage::ReadyMod::TrueKeys), None, crate::confirm::ManageOp::Remove)),
        Some(T::View) => view_mod(app, crate::mod_manage::ReadyMod::TrueKeys),
        None => {}
    }
}

/// Confirmed single-mod enable / disable (see `crate::confirm`).
/// Görüntüle for a ready mod: open its folder in Explorer (never creates it).
pub fn view_mod(app: &mut LarpLauncherApp, m: crate::mod_manage::ReadyMod) {
    let dir = crate::mod_manage::view_folder(&app.config.paths, m);
    let (msg, err) = super::open_view_target(&super::ViewTarget::Folder(dir));
    app.push_toast(msg, err);
}

fn push_report(app: &mut LarpLauncherApp, rep: mods::InstallReport) {
    for (is_err, line) in rep.lines {
        app.push_toast(line, is_err);
    }
    app.mods.dirty = true;
}

/// Confirmed common mod action (disable / enable / remove) for ready mods and plain files.
pub fn run_manage(
    app: &mut LarpLauncherApp,
    ready: Option<crate::mod_manage::ReadyMod>,
    file: Option<(String, bool)>,
    op: crate::confirm::ManageOp,
) {
    use crate::confirm::ManageOp;
    use crate::mod_manage as mm;
    let p = app.config.paths.clone();
    let exe = app.config.paths.active_exe_name.clone();
    if let Some(m) = ready {
        let rep = match op {
            ManageOp::Disable => mm::disable(&p, m, &exe),
            ManageOp::Enable => mm::enable(&p, m, &exe),
            ManageOp::Remove => mm::remove(&p, m, &exe),
        };
        push_report(app, rep);
    } else if let Some((name, enabled)) = file {
        match op {
            ManageOp::Remove => match mm::remove_file(&p, &name, enabled, &exe) {
                Ok(m) => app.push_toast(m, false),
                Err(e) => app.push_toast(e, true),
            },
            ManageOp::Disable => toggle_mod(app, &name, false),
            ManageOp::Enable => toggle_mod(app, &name, true),
        }
        app.mods.dirty = true;
    }
}

pub fn toggle_mod(app: &mut LarpLauncherApp, name: &str, enable: bool) {
    if crate::patch::process_running(&app.config.paths.active_exe_name) {
        app.push_toast(tr("Oyun çalışıyor; önce kapatın."), true);
    } else {
        match mods::set_enabled(&app.config.paths, name, enable) {
            Ok(m) => app.push_toast(m, false),
            Err(e) => app.push_toast(e, true),
        }
    }
    app.mods.dirty = true;
}

/// Confirmed XeMFG install / update / uninstall for the active project (Ayran or LarpCity).
pub fn run_xemfg(app: &mut LarpLauncherApp, op: crate::confirm::XeOp, approved: Option<String>) {
    use crate::confirm::XeOp;
    let p = app.config.paths.clone();
    let exe = app.config.paths.active_exe_name.clone();
    match op {
        XeOp::Install => {
            let Some(r) = app.xemfg.latest.clone() else { return };
            if !r.reviewed() && approved.as_deref() != r.sha256.as_deref() {
                app.push_toast(tr("Sürüm bilgisi değişti; kurulum için yeniden onaylayın."), true);
                return;
            }
            let token = app.config.github_token.clone();
            app.xemfg.start_install(p, r, exe, token, approved);
        }
        XeOp::Uninstall => app.xemfg.start_uninstall(p, exe),
    }
}

/// Confirmed Trainer / Kerosene / OptiScaler / TrueKeys install, enable or disable.
pub fn run_mod_tool(app: &mut LarpLauncherApp, kind: crate::confirm::ModKind, op: crate::confirm::ModOp) {
    use crate::confirm::{ModKind, ModOp};
    let p = app.config.paths.clone();
    let exe = app.config.paths.active_exe_name.clone();
    match kind {
        ModKind::Trainer => match op {
            ModOp::Install => {
                if let Some(r) = app.trainer.latest.clone() {
                    app.trainer.start_install(p, r, exe);
                }
            }
            ModOp::Disable => app.trainer.start_disable(p, exe),
            ModOp::Enable => app.trainer.start_enable(p, exe),
        },
        ModKind::Kerosene => match op {
            ModOp::Install => {
                if let Some(r) = app.kerosene.latest.clone() {
                    app.kerosene.start_install(p, r, exe);
                }
            }
            ModOp::Disable => app.kerosene.start_disable(p, exe),
            ModOp::Enable => app.kerosene.start_enable(p, exe),
        },
        ModKind::OptiScaler => match op {
            ModOp::Install => {
                if let Some(r) = app.optiscaler.latest.clone() {
                    app.optiscaler.start_install(p, r, exe);
                }
            }
            ModOp::Disable => app.optiscaler.start_disable(p, exe),
            ModOp::Enable => app.optiscaler.start_enable(p, exe),
        },
        ModKind::TrueKeys => match op {
            ModOp::Install => {
                if let Some(r) = app.truekeys.latest.clone() {
                    app.truekeys.start_install(p, r, exe);
                }
            }
            ModOp::Disable => app.truekeys.start_disable(p, exe),
            ModOp::Enable => app.truekeys.start_enable(p, exe),
        },
    }
}
