//! "Modlar" page: the `<larp>\mods\` folder that larp loads by itself, plus the ready-made mods
//! the launcher installs there (Turkish patch, MFG Unlocker).

use crate::app::{LarpLauncherApp, NavTab, ToolsSubTab};
use crate::archive::format_bytes;
use crate::i18n::tr;
use crate::mods::{self, ModKind};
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
    OpenPatchCard,
    Migrate,
    ConfirmMigrate,
    InstallMfg,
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
    let can_write = !blocked && !app.mods.busy && !app.patch.busy;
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

            crate::ui::tr_yama_card::card_ui(app, ui);
            ui.add_space(10.0);
            ui.add_space(10.0);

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
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&m.file_name).font(mono_font(12.5)).color(if m.enabled { pal::TEXT_PRIMARY } else { pal::TEXT_MUTED }));
                        ui.label(egui::RichText::new(m.kind.label()).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
                        ui.label(egui::RichText::new(format_bytes(m.size)).font(body_font(11.0)).color(pal::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label = if m.enabled { tr("Devre dışı bırak") } else { tr("Etkinleştir") };
                            if ui.add_enabled(can_write, egui::Button::new(label)).clicked() {
                                actions.push(Action::Toggle(m.file_name.clone(), !m.enabled));
                            }
                            if m.enabled {
                                status_pill(ui, tr("Aktif"), pal::MINT);
                            } else {
                                status_pill(ui, tr("Devre dışı"), pal::TEXT_SECONDARY);
                            }
                        });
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

            // 3. Ready-made mods the launcher installs into mods\
            card(ui, None, |ui| {
                title(ui, tr("Hazır modlar"));
                ui.add_space(6.0);

                // Turkish patch
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(ModKind::TurkishPatch.label()).font(bold_font(13.0)).color(pal::TEXT_PRIMARY));
                    if report.patch_in_mods {
                        status_pill(ui, tr("mods\\ içinde"), pal::MINT);
                    } else if report.patch_in_bin {
                        status_pill(ui, tr("bin\\ içinde (eski konum)"), pal::GOLD);
                    } else {
                        status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
                    }
                });
                muted(ui, tr("Yeni kurulumlar mods\\ içine yapılır (winmm.dll + siriusceviri.com.bin). bin\\ içindeki mevcut kurulum olduğu yerde çalışmaya devam eder."));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Türkçe yama kartını aç")).clicked() {
                        actions.push(Action::OpenPatchCard);
                    }
                    if report.patch_in_bin && !report.patch_in_mods {
                        let label = if app.mods.confirm_migrate { tr("Eminim, taşı") } else { tr("bin\\ içindeki yamayı mods\\ içine taşı") };
                        if ui.add_enabled(can_write, egui::Button::new(label)).clicked() {
                            actions.push(if app.mods.confirm_migrate { Action::ConfirmMigrate } else { Action::Migrate });
                        }
                    }
                });
                if app.mods.confirm_migrate {
                    muted(ui, tr("Dosyalar önce mods\\ içine kopyalanıp doğrulanır, sonra bin\\ içindeki asılları bin\\patch-backup\\<tarih>-mods\\ klasörüne taşınır (silinmez)."));
                }

                ui.add_space(10.0);

                // MFG Unlocker
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("MFG Unlocker").font(bold_font(13.0)).color(pal::TEXT_PRIMARY));
                    if report.mfg_native.is_some() {
                        status_pill(ui, tr("bin\\mfg içinde (larp kendisi bulur)"), pal::MINT);
                    } else if report.mfg.is_some() {
                        status_pill(ui, tr("mods\\mfg içinde"), pal::MINT);
                    } else {
                        status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
                    }
                });
                muted(ui, tr("Yeni kurulumlar mods\\mfg\\winmm.dll olur; launcher MFG Unlocker açıkken bu yolu LARP_MFG_UNLOCKER_DLL ile oyuna verir, böylece larp onu D3D12'den önce yükler. bin\\mfg içinde varsa o güncellenir, ikinci kopya kurulmaz."));
                let can_mfg = can_write && !app.deps.running && report.mfg.is_none() && report.mfg_native.is_none();
                if ui.add_enabled(can_mfg, egui::Button::new(tr("MFG Unlocker'ı kur"))).clicked() {
                    actions.push(Action::InstallMfg);
                }
                if report.mfg.is_some() && report.mfg_native.is_none() && !app.config.launch.mfg_unlocker {
                    muted(ui, tr("MFG Unlocker kapalı (Parametreler > Görüntü ve MFG); açılmadıkça yüklenmez."));
                }
            });

            ui.add_space(10.0);
            trainer_card(app, ui);

            ui.add_space(10.0);
            kerosene_card(app, ui);

            ui.add_space(10.0);
            optiscaler_card(app, ui);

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
            Action::OpenPatchCard => {
                app.active_tab = NavTab::Tools;
                app.tools_subtab = ToolsSubTab::TurkishPatch;
            }
            Action::Migrate => {
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_migrate_patch());
            }
            Action::ConfirmMigrate => {
                if crate::patch::process_running(&app.config.paths.active_exe_name) {
                    app.mods.confirm_migrate = false;
                    app.push_toast(tr("Oyun çalışıyor; önce kapatın."), true);
                } else {
                    app.mods.start_migrate(app.config.paths.clone());
                }
            }
            Action::InstallMfg => app.start_deps_install(vec![crate::deps::RuntimeDep::MfgUnlocker], None),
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
    if mods::picked_is_turkish_patch(&picked) {
        // The patch has its own checked installer; it goes to mods\ unless bin\ already has it.
        let target = mods::patch_dir(&app.config.paths);
        if target != mods_dir {
            app.push_toast(tr("Türkçe yama zaten bin\\ içinde kurulu; iki kopya olmasın diye mods\\ içine kurulmadı. Hazır modlar > taşı'yı kullanın."), true);
            return;
        }
        match crate::patch::Source::from_picked(&picked) {
            Ok(src) => {
                app.patch.pick_and_install(src, target, app.config.paths.active_exe_name.clone());
                app.active_tab = NavTab::Tools;
                app.tools_subtab = ToolsSubTab::TurkishPatch;
            }
            Err(e) => app.push_toast(e, true),
        }
        return;
    }
    let picked: Vec<PathBuf> = picked;
    app.mods.start_install(mods_dir, picked);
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
        ui.horizontal_wrapped(|ui| {
            let ver = latest.as_ref().map(|r| r.tag.clone());
            if st.active {
                if up_to_date == Some(false) {
                    let label = ver.as_ref().map(|v| tf!("Güncelle ({0})", v)).unwrap_or_else(|| tr("Güncelle").to_string());
                    if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                        act = Some(T::Install);
                    }
                }
                if ui.add_enabled(can, egui::Button::new(tr("Kaldır (devre dışı bırak)"))).clicked() {
                    act = Some(T::Disable);
                }
            } else {
                if !st.disabled.is_empty()
                    && ui.add_enabled(can, egui::Button::new(tr("Etkinleştir"))).clicked()
                {
                    act = Some(T::Enable);
                }
                let label = ver.as_ref().map(|v| tf!("Kur ({0})", v)).unwrap_or_else(|| tr("Kur").to_string());
                if ui.add_enabled(can && latest.is_some(), egui::Button::new(label)).clicked() {
                    act = Some(T::Install);
                }
            }
            if ui.add_enabled(!app.trainer.checking, egui::Button::new(tr("Güncellemeyi denetle"))).clicked() {
                act = Some(T::Check);
            }
            if ui.button(tr("Sürüm sayfası")).clicked() {
                let _ = open::that(trainer::PAGE);
            }
        });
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
        ui.horizontal_wrapped(|ui| {
            let ver = latest.as_ref().map(|r| r.tag.clone());
            if st.active() {
                if up_to_date == Some(false) {
                    let label = ver.as_ref().map(|v| tf!("Güncelle ({0})", v)).unwrap_or_else(|| tr("Güncelle").to_string());
                    if ui.add_enabled(can && latest.is_some(), egui::Button::new(label)).clicked() {
                        act = Some(T::Install);
                    }
                }
                if ui.add_enabled(can, egui::Button::new(tr("Kaldır (devre dışı bırak)"))).clicked() {
                    act = Some(T::Disable);
                }
            } else if st.partial() {
                let label = ver.as_ref().map(|v| tf!("Kur ({0})", v)).unwrap_or_else(|| tr("Kur").to_string());
                if ui.add_enabled(can && latest.is_some(), egui::Button::new(label)).clicked() {
                    act = Some(T::Install);
                }
                if ui.add_enabled(can, egui::Button::new(tr("Kaldır (devre dışı bırak)"))).clicked() {
                    act = Some(T::Disable);
                }
            } else {
                if st.disabled && ui.add_enabled(can, egui::Button::new(tr("Etkinleştir"))).clicked() {
                    act = Some(T::Enable);
                }
                let label = ver.as_ref().map(|v| tf!("Kur ({0})", v)).unwrap_or_else(|| tr("Kur").to_string());
                if ui.add_enabled(can && latest.is_some(), egui::Button::new(label)).clicked() {
                    act = Some(T::Install);
                }
            }
            if ui.add_enabled(!app.kerosene.checking, egui::Button::new(tr("Güncellemeyi denetle"))).clicked() {
                act = Some(T::Check);
            }
            if ui.button("GitHub").clicked() {
                let _ = open::that(kerosene::PAGE);
            }
        });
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
        ui.horizontal_wrapped(|ui| {
            let ver = latest.as_ref().map(|r| r.tag.clone());
            if st.active {
                if up_to_date == Some(false) {
                    let label = ver.as_ref().map(|v| tf!("Güncelle ({0})", v)).unwrap_or_else(|| tr("Güncelle").to_string());
                    if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                        act = Some(T::Install);
                    }
                }
                if ui.add_enabled(!blocked && !app.optiscaler.busy, egui::Button::new(tr("Kaldır (devre dışı bırak)"))).clicked() {
                    act = Some(T::Disable);
                }
            } else {
                if !st.disabled.is_empty()
                    && ui.add_enabled(can, egui::Button::new(tr("Etkinleştir"))).clicked()
                {
                    act = Some(T::Enable);
                }
                let label = ver.as_ref().map(|v| tf!("Kur ({0})", v)).unwrap_or_else(|| tr("Kur").to_string());
                if ui.add_enabled(can && latest.is_some(), egui::Button::new(label)).clicked() {
                    act = Some(T::Install);
                }
            }
            if ui.add_enabled(!app.optiscaler.checking, egui::Button::new(tr("Güncellemeyi denetle"))).clicked() {
                act = Some(T::Check);
            }
            if ui.button("GitHub").clicked() {
                let _ = open::that(optiscaler::PAGE);
            }
        });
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
        None => {}
    }
}

/// Confirmed single-mod enable / disable (see `crate::confirm`).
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
    app.patch.scanned_dir.clear();
}

/// Confirmed Trainer / Kerosene / OptiScaler install, enable or disable.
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
    }
}
