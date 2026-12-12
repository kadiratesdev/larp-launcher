use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::app::{LarpLauncherApp, SettingsSubTab};
use crate::config::{ConsoleMode, CustomEnvVar, import_from_ps1_script};
use crate::theme::{
    body_font, bold_font, display_font, mono_font, status_pill, pal, card,
};
use egui::{CornerRadius, ScrollArea, Stroke, Ui};

pub fn show_settings_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    ui.scope(|ui| {
        // Keep the header flush with the cards, which lose this gutter to the scroll bar.
        let gutter = ui.spacing().scroll.allocated_width();
        ui.set_max_width(ui.available_width() - gutter);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Parametreler"))
                    .font(display_font(22.0))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("CMD / PS1 Dosyasından İçe Aktar"))
                    .on_hover_text(
                        tr("Mevcut launch-mfg.ps1 veya GTA6 - CNF-Larp MFG.cmd dosyasındaki tüm LARP_* parametrelerini otomatik çeker."),
                    )
                    .clicked()
                {
                    if let Some(file) = rfd::FileDialog::new()
                        .add_filter(tr("Script"), &["ps1", "cmd", "bat"])
                        .pick_file()
                    {
                        match import_from_ps1_script(
                            &file,
                            &mut app.config.launch,
                            &mut app.config.paths,
                        ) {
                            Ok(n) => {
                                app.save_config();
                                app.refresh_archive_state();
                                app.push_toast(
                                    tf!("{0} parametre içe aktarıldı: {1}", n, file.display()),
                                    false,
                                );
                            }
                            Err(e) => app.push_toast(e, true),
                        }
                    }
                }
                if ui
                    .button(tr("game-dir.txt & options.ini Senkronize Et"))
                    .on_hover_text(tr("Larp klasöründeki game-dir.txt ve options.ini dosyalarını güncel tutar"))
                    .clicked()
                {
                    match app.config.sync_compat_files() {
                        Ok(()) => app.push_toast(tr("game-dir.txt ve options.ini güncellendi."), false),
                        Err(e) => app.push_toast(e, true),
                    }
                }
            });
        });

        ui.label(
            egui::RichText::new(
                tr("GTA6 - CNF-Larp MFG.cmd ve launch-mfg.ps1 dosyalarına ihtiyaç duymadan tüm dizin, konsol, MFG, ses ve kontrol ayarlarını buradan yönetin."),
            )
            .font(body_font(11.5))
            .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        // Sub-tab pill bar
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = [
                (SettingsSubTab::Directories, tr("Dizinler")),
                (SettingsSubTab::ConsolePerf, tr("Konsol ve performans")),
                (SettingsSubTab::DisplayMfg, tr("Görüntü ve MFG")),
                (SettingsSubTab::AudioMemory, tr("Ses ve bellek")),
                (SettingsSubTab::Controls, tr("Kontroller")),
                (SettingsSubTab::ProfilesCustom, tr("Profiller ve özel LARP_*")),
            ];
            for (tab, label) in tabs {
                let selected = app.settings_subtab == tab;
                let btn = crate::theme::tab_button(ui, label, selected);
                if btn.clicked() {
                    app.settings_subtab = tab;
                }
            }
        });
        crate::theme::divider(ui);

    });

    ui.add_space(14.0);

    let mut changed = false;
    ScrollArea::vertical()
        .id_salt("settings_content_scroll")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| match app.settings_subtab {
            SettingsSubTab::Directories => {
                changed |= show_directories_tab(app, ui);
                ui.add_space(10.0);
                crate::ui::extras_ui::settings_card(app, ui);
            }
            SettingsSubTab::ConsolePerf => {
                changed |= show_console_perf_tab(app, ui);
            }
            SettingsSubTab::DisplayMfg => {
                changed |= show_display_mfg_tab(app, ui);
            }
            SettingsSubTab::AudioMemory => {
                changed |= show_audio_memory_tab(app, ui);
            }
            SettingsSubTab::Controls => {
                changed |= show_controls_tab(app, ui);
            }
            SettingsSubTab::ProfilesCustom => {
                changed |= show_profiles_custom_tab(app, ui);
            }
        });

    if changed {
        app.save_config();
    }
}

fn dir_picker_row(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    valid: Option<bool>,
    view: super::ViewTarget,
    views: &mut Vec<super::ViewTarget>,
) -> bool {
    let mut changed = false;
    ui.label(label);
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::TextEdit::singleline(value)
                    .desired_width(370.0)
                    .hint_text(hint),
            )
            .changed()
        {
            changed = true;
        }
        if ui.button(tr("Seç...")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                *value = dir.to_string_lossy().to_string();
                changed = true;
            }
        }
        if super::view_button(ui) {
            views.push(view);
        }
        if let Some(ok) = valid {
            status_pill(
                ui,
                if ok { "OK" } else { tr("Eksik") },
                if ok { pal::MINT } else { pal::DANGER },
            );
        }
    });
    ui.end_row();
    changed
}

/// Language, self-update and GitHub access settings.
fn show_launcher_card(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    use crate::updater::CURRENT_VERSION;
    let mut changed = false;
    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Dil / Language"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        let cur = crate::i18n::lang();
        let mut picked = None;
        egui::ComboBox::from_id_salt("launcher_lang_combo")
            .selected_text(cur.native_name())
            .width(200.0)
            .show_ui(ui, |ui| {
                for l in crate::i18n::Lang::ALL {
                    if ui.selectable_label(l == cur, l.native_name()).clicked() {
                        picked = Some(l);
                    }
                }
            });
        if let Some(l) = picked {
            let ctx = ui.ctx().clone();
            app.set_language(l, &ctx);
        }

        ui.add_space(12.0);
        ui.label(
            egui::RichText::new(tr("Güncellemeler"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tf!("Mevcut sürüm: v{0}", CURRENT_VERSION))
                .font(body_font(12.5))
                .color(pal::TEXT_SECONDARY),
        );
        ui.label(
            egui::RichText::new(tr("Güncelleme ayarları (otomatik güncelleme, denetleme, günlük) Sürümler ekranına taşındı."))
                .font(body_font(11.5))
                .color(pal::TEXT_MUTED),
        );
        if ui.link(tr("Sürümler ekranını aç")).clicked() {
            app.active_tab = crate::app::NavTab::Versions;
        }

        ui.add_space(12.0);
        ui.label(
            egui::RichText::new(tr("GitHub erişimi"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(tr("GitHub token (isteğe bağlı):"));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut app.config.github_token)
                        .password(true)
                        .desired_width(260.0)
                        .hint_text("ghp_…"),
                )
                .changed()
            {
                changed = true;
            }
        });
        ui.label(
            egui::RichText::new(tr("GITHUB_TOKEN / GH_TOKEN ortam değişkeni veya `gh auth token` de kullanılır. Token ile API limiti saatte 60'tan 5000'e çıkar."))
                .font(body_font(11.5))
                .color(pal::TEXT_MUTED),
        );
    });
    ui.add_space(12.0);
    changed
}

fn show_directories_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    let mut views: Vec<super::ViewTarget> = Vec::new();
    let v_larp = super::ViewTarget::Folder(app.config.paths.larp_path());
    let v_game = if app.config.paths.game_dir.trim().is_empty() {
        super::ViewTarget::Unset
    } else {
        super::ViewTarget::Folder(std::path::PathBuf::from(app.config.paths.game_dir.trim()))
    };
    let v_archive = super::ViewTarget::Folder(app.config.paths.resolved_archive_dir());
    let v_source = if app.config.paths.source_dir.trim().is_empty() {
        super::ViewTarget::Unset
    } else {
        super::ViewTarget::Folder(app.config.paths.source_path())
    };
    let v_cache = super::ViewTarget::Folder(app.config.paths.resolved_cache_dir());
    let v_pipeline = if app.config.paths.pipeline_cache_dir.trim().is_empty() {
        super::ViewTarget::Unset
    } else {
        super::ViewTarget::Folder(std::path::PathBuf::from(app.config.paths.pipeline_cache_dir.trim()))
    };
    let v_data = super::ViewTarget::Folder(app.config.paths.resolved_data_dir());
    let v_streamline = super::ViewTarget::Folder(app.config.paths.resolved_streamline_dir());
    let v_dlss = super::ViewTarget::Folder(app.config.paths.resolved_dlss_dir());
    let v_fsr = super::ViewTarget::Folder(app.config.paths.resolved_fsr_dir());
    let v_shader = super::ViewTarget::Folder(app.config.paths.resolved_shader_replace_dir());
    let v_log = super::ViewTarget::Select(app.config.paths.resolved_log_file());
    changed |= show_launcher_card(app, ui);

    card(ui, Some(pal::PINK), |ui| {
        ui.label(
            egui::RichText::new(tr("Dizinler ve sabit exe adı"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        if app.config.edition.is_neo() {
            ui.label(
                egui::RichText::new(tr("Bu dizinler yalnızca LarpCity Neo'ya aittir. LarpCity klasörü bu projeden değiştirilmez."))
                    .font(body_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
        } else if app.config.edition.is_ayran() {
            ui.label(
                egui::RichText::new(tr("Bu dizinler yalnızca Larp-Ayran'a aittir. Kaynak klasörü yok: Larp-Ayran derlenmez, sürümü Sürüm takibi sayfasından kurulur."))
                    .font(body_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
        }
        ui.add_space(8.0);

        let larp_ok = app.config.paths.larp_path().is_dir();
        let game_ok = app.config.paths.game_exe_path().is_file();
        let exe_ok = app.config.paths.active_exe_path().is_file();

        egui::Grid::new("dirs_core_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                changed |= dir_picker_row(
                    ui,
                    tr("Larp Runtime Klasörü:"),
                    &mut app.config.paths.larp_dir,
                    &tf!("Örn: {0}", r"%LOCALAPPDATA%\CNF-Larp"),
                    Some(larp_ok),
                    v_larp.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    tr("Oyun Klasörü (game_scarlett_master.exe):"),
                    &mut app.config.paths.game_dir,
                    &tf!("Örn: {0}", r"F:\PROJE\GTA6.Xbox.v1.0.2.1"),
                    Some(game_ok),
                    v_game.clone(),
                    &mut views,
                );

                ui.label(tr("Sabit Aktif Exe Adı:"));
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut app.config.paths.active_exe_name)
                                .desired_width(210.0)
                                .hint_text(tr("larp-tr.exe veya larp.exe")),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    status_pill(
                        ui,
                        if exe_ok {
                            tr("Mevcut")
                        } else if app.config.edition.is_release_only() {
                            tr("Kurulumu Bekliyor")
                        } else {
                            tr("Derlenmeyi Bekliyor")
                        },
                        if exe_ok { pal::MINT } else { pal::GOLD },
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr("Aynı adla çıkar, pipeline önbelleği korunur"))
                                .font(body_font(10.5))
                                .color(pal::TEXT_MUTED),
                        )
                        .truncate(),
                    );
                });
                ui.end_row();

                changed |= dir_picker_row(
                    ui,
                    tr("Sürüm Arşivi Klasörü:"),
                    &mut app.config.paths.archive_dir,
                    tr("Boş = <Larp>\\bin\\larp-archive"),
                    None,
                    v_archive.clone(),
                    &mut views,
                );
                if !app.config.edition.is_release_only() {
                    changed |= dir_picker_row(
                        ui,
                        tr("Git Kaynak Kod Klasörü:"),
                        &mut app.config.paths.source_dir,
                        &tf!("Örn: {0}", r"%LOCALAPPDATA%\Larp-Launcher\repo"),
                        None,
                        v_source.clone(),
                        &mut views,
                    );
                }

                ui.label(tr("Log Dosyası Adı:"));
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut app.config.paths.log_file_name)
                                .desired_width(210.0)
                                .hint_text("play-mfg.log"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    let full = app.config.paths.resolved_log_file().display().to_string();
                    ui.label(
                        egui::RichText::new(tf!("Konum: {0}", super::short_path(&full, 34)))
                            .font(mono_font(10.5))
                            .color(pal::TEXT_MUTED),
                    )
                    .on_hover_text(full);
                    if super::view_button(ui) {
                        views.push(v_log.clone());
                    }
                });
                ui.end_row();
            });
    });

    ui.add_space(10.0);

    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Opsiyonel alt dizinler (boş = varsayılan)"))
                .font(bold_font(13.0))
                .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(6.0);

        egui::Grid::new("dirs_opt_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                changed |= dir_picker_row(
                    ui,
                    "LARP_CACHE_DIR:",
                    &mut app.config.paths.cache_dir,
                    tr("Varsayılan: <Larp>\\cache"),
                    None,
                    v_cache.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    "LARP_PIPELINE_CACHE_DIR:",
                    &mut app.config.paths.pipeline_cache_dir,
                    tr("İsteğe bağlı ayrı NVMe disk yolu"),
                    None,
                    v_pipeline.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    tr("LARP_DATA_DIR (Kayıtlar):"),
                    &mut app.config.paths.data_dir,
                    tr("Varsayılan: <Larp>\\data"),
                    None,
                    v_data.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    "LARP_STREAMLINE_DIR:",
                    &mut app.config.paths.streamline_dir,
                    tr("Varsayılan: <Larp>\\bin\\streamline"),
                    None,
                    v_streamline.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    "LARP_DLSS_PATH:",
                    &mut app.config.paths.dlss_dir,
                    tr("Varsayılan: <Larp>\\bin\\dlss"),
                    None,
                    v_dlss.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    "LARP_FSR_PATH:",
                    &mut app.config.paths.fsr_dir,
                    tr("Varsayılan: <Larp>\\bin\\fsr"),
                    None,
                    v_fsr.clone(),
                    &mut views,
                );
                changed |= dir_picker_row(
                    ui,
                    "LARP_SHADER_REPLACE:",
                    &mut app.config.paths.shader_replace_dir,
                    tr("Varsayılan: <Larp>\\bin\\shader-replace (0 = kapatır)"),
                    None,
                    v_shader.clone(),
                    &mut views,
                );

                ui.label("LARP_CONTROLS_INI:");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut app.config.paths.controls_ini)
                                .desired_width(370.0)
                                .hint_text(tr("Boş = <Larp>\\controls.ini otomatik aranır")),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui.button(tr("Dosya Seç...")).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .add_filter("INI", &["ini"])
                            .pick_file()
                        {
                            app.config.paths.controls_ini = f.to_string_lossy().to_string();
                            changed = true;
                        }
                    }
                });
                ui.end_row();
            });
    });

    if changed {
        app.refresh_archive_state();
    }
    for v in &views {
        let (msg, is_err) = super::open_view_target(v);
        app.push_toast(msg, is_err);
    }
    changed
}

fn combo_str(
    ui: &mut Ui,
    id: &str,
    current: &mut String,
    options: &[(&str, &str)],
) -> bool {
    let mut changed = false;
    let display = options
        .iter()
        .find(|(val, _)| *val == current.as_str())
        .map(|(_, lbl)| *lbl)
        .unwrap_or(current.as_str());
    egui::ComboBox::from_id_salt(id)
        .selected_text(display)
        .width(220.0)
        .show_ui(ui, |ui| {
            for (val, lbl) in options {
                if ui
                    .selectable_value(current, (*val).to_string(), *lbl)
                    .changed()
                {
                    changed = true;
                }
            }
        });
    changed
}

fn show_console_perf_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    let neo = app.config.edition.is_neo();
    let l = &mut app.config.launch;

    card(ui, Some(pal::PINK), |ui| {
        ui.label(
            egui::RichText::new(tr("Konsol modu ve başlatma argümanları"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        egui::Grid::new("console_perf_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("Xbox Konsol Profili:"));
                egui::ComboBox::from_id_salt("set_console_mode")
                    .selected_text(l.console_mode.label())
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut l.console_mode,
                                ConsoleMode::SeriesS,
                                ConsoleMode::SeriesS.label(),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut l.console_mode,
                                ConsoleMode::SeriesX,
                                ConsoleMode::SeriesX.label(),
                            )
                            .changed();
                    });
                ui.end_row();

                ui.label(tr("Kare Hızı Limiti (LARP_FRAME_RATE):"));
                ui.horizontal(|ui| {
                    for preset in ["30", "40", "60", "auto"] {
                        if ui.selectable_label(l.frame_rate == preset, preset).clicked() {
                            l.frame_rate = preset.to_string();
                            changed = true;
                        }
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut l.frame_rate).desired_width(80.0))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.end_row();

                ui.label(tr("Stream Budget (--stream-budget MB):"));
                ui.horizontal(|ui| {
                    for preset in ["default", "1500", "2000", "2500", "3000"] {
                        if ui
                            .selectable_label(l.stream_budget == preset, preset)
                            .clicked()
                        {
                            l.stream_budget = preset.to_string();
                            changed = true;
                        }
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut l.stream_budget).desired_width(90.0))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.end_row();

                ui.label(tr("Arayüz Dili (LARP_LANGUAGE / --lang):"));
                if neo {
                    ui.label(
                        egui::RichText::new(tr("LarpCity Neo --lang kabul etmez. Dil ayarı yalnızca LarpCity projesindedir."))
                            .font(body_font(12.0))
                            .color(pal::TEXT_SECONDARY),
                    );
                } else {
                    changed |= combo_str(
                        ui,
                        "set_lang",
                        &mut l.language,
                        &[
                            ("auto", tr("Otomatik (Sistem)")),
                            ("tr", tr("Türkçe (tr)")),
                            ("en", tr("English (en)")),
                            ("de", tr("Deutsch (de)")),
                            ("fr", tr("Français (fr)")),
                            ("es", tr("Español (es)")),
                            ("pl", tr("Polski (pl)")),
                            ("pt-BR", tr("Português (pt-BR)")),
                            ("zh-CN", tr("简体中文 (zh-CN)")),
                        ],
                    );
                }
                ui.end_row();

                ui.label(tr("İntro Atlama (-skipToIIS):"));
                changed |= ui
                    .checkbox(
                        &mut l.skip_intro_arg,
                        tr("Oyun açılış introsunu atla (launch-mfg.ps1 varsayılanı)"),
                    )
                    .changed();
                ui.end_row();

                ui.label(tr("Ekstra Oyun Argümanları (-- sonrası):"));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut l.extra_game_args)
                            .desired_width(320.0)
                            .hint_text(tr("Opsiyonel ekstra argümanlar")),
                    )
                    .changed();
                ui.end_row();
            });
    });

    ui.add_space(10.0);

    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Pipeline, DirectStorage ve performans"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        egui::Grid::new("perf_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label("LARP_PRELOAD_THREADS:");
                changed |= combo_str(
                    ui,
                    "set_preload_threads",
                    &mut l.preload_threads,
                    &[
                        ("auto", tr("Otomatik (CPU & RAM'e göre)")),
                        ("low", tr("low (1/4 çekirdek)")),
                        ("medium", tr("medium (1/2 çekirdek)")),
                        ("high", tr("high (3/4 çekirdek)")),
                        ("max", tr("max (tüm çekirdekler)")),
                    ],
                );
                ui.end_row();

                ui.label("LARP_PIPELINE_WAIT_MS:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut l.pipeline_wait_ms)
                            .desired_width(120.0)
                            .hint_text(tr("0 (kapalı) veya 8")),
                    )
                    .on_hover_text(tr("Sürüş sırasındaki shader takılmalarını azaltmak için kare başına ms bekleme bütçesi"))
                    .changed();
                ui.end_row();

                ui.label(tr("Sıcak Pipeline RAM'de Tut:"));
                ui.vertical(|ui| {
                    changed |= ui
                        .checkbox(
                            &mut l.keep_drawn_pipelines,
                            tr("LARP_KEEP_DRAWN_PIPELINES (Önerilen)"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut l.keep_graphics_pipelines,
                            tr("LARP_KEEP_GRAPHICS_PIPELINES (Sadece 64GB+ RAM!)"),
                        )
                        .changed();
                });
                ui.end_row();

                ui.label(tr("DirectStorage (NVMe):"));
                ui.horizontal(|ui| {
                    ui.label(tr("Workers:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.dstorage_workers)
                                .desired_width(70.0)
                                .hint_text("auto"),
                        )
                        .changed();
                    ui.label(tr("Staging (MiB):"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.dstorage_staging_mb)
                                .desired_width(70.0)
                                .hint_text("32"),
                        )
                        .changed();
                });
                ui.end_row();

                ui.label(tr("Bellek Limitleri (MiB):"));
                ui.horizontal(|ui| {
                    ui.label(tr("Kept Mips:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.kept_mips_mb)
                                .desired_width(80.0)
                                .hint_text("auto"),
                        )
                        .changed();
                    ui.label(tr("Host RAM Floor:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.host_ram_floor_mb)
                                .desired_width(80.0)
                                .hint_text("768"),
                        )
                        .changed();
                });
                ui.end_row();
            });
    });

    changed
}

fn show_display_mfg_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    app.refresh_conflicts(false);
    let optifg = crate::conflicts::optifg_on(&app.conflict_facts);
    let tk_pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::TrueKeys);
    let l = &mut app.config.launch;

    card(ui, Some(pal::PINK), |ui| {
        ui.label(
            egui::RichText::new(tr("MFG Unlocker, Streamline FG ve Türkçe yama"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        egui::Grid::new("mfg_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("LARP_HOST_NAME (Mod/TR Yama):"));
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.host_name)
                                .desired_width(190.0)
                                .hint_text("victory.exe"),
                        )
                        .changed();
                    if ui.small_button("victory.exe").clicked() {
                        l.host_name = "victory.exe".to_string();
                        changed = true;
                    }
                    if ui.small_button(tr("Temizle")).clicked() {
                        l.host_name.clear();
                        changed = true;
                    }
                });
                ui.end_row();

                ui.label(tr("MFG Unlocker (LARP_MFG_UNLOCKER):"));
                {
                    let clash = !l.mfg_unlocker && optifg;
                    let r = ui.add_enabled(
                        !clash,
                        egui::Checkbox::new(&mut l.mfg_unlocker, tr("Aktif (=1) — 2x-6x MFG + harici winmm.dll")),
                    );
                    if clash {
                        r.on_disabled_hover_text(tr("OptiScaler kare üretimi (OptiFG) açık. Önce OptiScaler'da kare üretimini kapatın (Insert menüsü) ya da OptiScaler'ı devre dışı bırakın."));
                    } else {
                        changed |= r.changed();
                    }
                }
                ui.end_row();

                ui.label(tr("TrueKeys (klavye/mouse):"));
                {
                    let blocker = crate::mod_manage::truekeys_tick_blocker(tk_pres);
                    let mut shown = crate::mod_manage::truekeys_tick_effective(l.truekeys, tk_pres);
                    let r = ui.add_enabled(
                        blocker.is_none(),
                        egui::Checkbox::new(&mut shown, tr("Aktif — oyun TrueKeys ile açılır (kurulu değilse Modlar'dan kurun)")),
                    );
                    if let Some(why) = blocker {
                        r.on_disabled_hover_text(tr(why));
                    } else if r.changed() {
                        l.truekeys = shown;
                        changed = true;
                    }
                }
                ui.end_row();

                ui.label(tr("Harici MFG DLL (Opsiyonel):"));
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.mfg_unlocker_dll)
                                .desired_width(300.0)
                                .hint_text(tr("Boş = bin\\mfg\\winmm.dll otomatik bulunur")),
                        )
                        .changed();
                    if ui.button(tr("Seç...")).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .add_filter("DLL", &["dll"])
                            .pick_file()
                        {
                            l.mfg_unlocker_dll = f.to_string_lossy().to_string();
                            changed = true;
                        }
                    }
                });
                ui.end_row();

                ui.label(tr("FG Backend (LARP_FG_BACKEND):"));
                changed |= combo_str(
                    ui,
                    "set_fg_backend",
                    &mut l.fg_backend,
                    &[
                        ("streamline", tr("streamline (MFG / DLSS-G Önerilen)")),
                        ("ngx", tr("ngx (Larp yerleşik)")),
                        ("auto", tr("Otomatik")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Frame Generator & Çarpan:"));
                ui.horizontal(|ui| {
                    changed |= combo_str(
                        ui,
                        "set_fg_gen",
                        &mut l.frame_generator,
                        &[
                            ("auto", tr("Otomatik (F10 menüsü)")),
                            ("dlss", "DLSS"),
                            ("fsr", "FSR"),
                            ("mvfg", tr("MVFG (Her GPU)")),
                            ("ditto", tr("DittoSR")),
                        ],
                    );
                    ui.label(
                        egui::RichText::new(tr("Çarpan: oyunun F10 menüsünden (launcher LARP_FRAME_GENERATION göndermez)"))
                            .color(pal::TEXT_SECONDARY),
                    );
                });
                ui.end_row();

                ui.label(tr("FG Seçenekleri:"));
                ui.horizontal(|ui| {
                    changed |= ui
                        .checkbox(&mut l.fg_hudless, tr("HUDLess (UI'ı FG'den ayır)"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.fg_pace_made, tr("Frame Pacing (akıcı zamanlama)"))
                        .changed();
                });
                ui.end_row();
            });
    });

    if changed {
        app.refresh_conflicts(true);
    }

    ui.add_space(10.0);
    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Türkçe yama (gta6-tr-yama)"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            if ui.button(tr("Modlar sayfasına git")).clicked() {
                app.active_tab = crate::app::NavTab::Mods;
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr("Türkçe yama Modlar sayfasındaki Hazır modlar listesinden kurulur, güncellenir ve yönetilir."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_SECONDARY),
            )
            .wrap(),
        );
    });
    ui.add_space(10.0);
    let l = &mut app.config.launch;

    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Görüntü, upscaler, Reflex ve HDR10"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        egui::Grid::new("display_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("Çözünürlük (LARP_RESOLUTION):"));
                ui.horizontal(|ui| {
                    changed |= combo_str(
                        ui,
                        "set_res",
                        &mut l.resolution,
                        &[
                            ("auto", tr("Otomatik (Oyun varsayılanı)")),
                            ("4k", "4K (3840x2160)"),
                            ("1440p", "1440p (2560x1440)"),
                            ("1080p", "1080p (1920x1080)"),
                            ("936p", "936p (1664x936)"),
                            ("720p", "720p (1280x720)"),
                            ("3440x1440", tr("Ultrawide 3440x1440")),
                            ("5120x1440", tr("Super Ultrawide 5120x1440")),
                        ],
                    );
                    if ui
                        .add(egui::TextEdit::singleline(&mut l.resolution).desired_width(110.0))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.end_row();

                ui.label(tr("Pencere Modu (LARP_DISPLAY_MODE):"));
                changed |= combo_str(
                    ui,
                    "set_disp_mode",
                    &mut l.display_mode,
                    &[
                        ("auto", tr("Varsayılan")),
                        ("windowed", tr("Pencereli (windowed)")),
                        ("borderless", tr("Çerçevesiz Tam Ekran (borderless)")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Upscaler & Ölçek:"));
                ui.horizontal(|ui| {
                    changed |= combo_str(
                        ui,
                        "set_upscaler",
                        &mut l.upscaler,
                        &[
                            ("auto", tr("Otomatik (F10)")),
                            ("dlss", tr("NVIDIA DLSS")),
                            ("fsr", tr("AMD FSR")),
                            ("dittosr", tr("DittoSR")),
                            ("off", tr("Kapalı")),
                        ],
                    );
                    ui.label(tr("Ölçek:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.upscaler_scale)
                                .desired_width(80.0)
                                .hint_text("0.667"),
                        )
                        .on_hover_text(tr("1.0 Native, 0.667 Quality, 0.58 Balanced, 0.5 Performance"))
                        .changed();
                });
                ui.end_row();

                ui.label(tr("NVIDIA Reflex & Doku Detayı:"));
                ui.horizontal(|ui| {
                    changed |= combo_str(
                        ui,
                        "set_reflex",
                        &mut l.reflex,
                        &[
                            ("auto", tr("Reflex: Otomatik")),
                            ("on", tr("Reflex: Açık")),
                            ("boost", tr("Reflex: Boost")),
                            ("off", tr("Reflex: Kapalı")),
                        ],
                    );
                    changed |= combo_str(
                        ui,
                        "set_tex",
                        &mut l.texture_detail,
                        &[
                            ("auto", tr("Doku: Varsayılan (Full)")),
                            ("0", tr("Full (0)")),
                            ("1", tr("1 Seviye Düşük (1)")),
                            ("2", tr("2 Seviye Düşük (2)")),
                        ],
                    );
                });
                ui.end_row();

                ui.label(tr("HDR10 & Pozlama:"));
                ui.horizontal_wrapped(|ui| {
                    changed |= ui.checkbox(&mut l.hdr, tr("HDR10 (LARP_HDR=1)")).changed();
                    if l.hdr {
                        ui.label(tr("Max Nits:"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut l.hdr_max_nits)
                                    .desired_width(65.0)
                                    .hint_text("EDID"),
                            )
                            .changed();
                        ui.label(tr("UI Nits:"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut l.hdr_paper_white)
                                    .desired_width(55.0)
                                    .hint_text("150"),
                            )
                            .changed();
                    }
                    ui.label(tr("Exposure (EV):"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.exposure)
                                .desired_width(60.0)
                                .hint_text("0.0"),
                        )
                        .changed();
                });
                ui.end_row();

                ui.label(tr("Görsel & Film Seçenekleri:"));
                ui.vertical(|ui| {
                    changed |= ui
                        .checkbox(&mut l.perf_overlay, tr("Başlangıçta F9 Performans Paneli"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.skip_intro_env, "LARP_SKIP_INTRO=1")
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.keep_game_taa, tr("Oyun TAA Koru"))
                        .changed();
                    changed |= ui.checkbox(&mut l.stretch, tr("Görüntüyü Uzat")).changed();
                });
                ui.end_row();

                ui.label(tr("Bink Videoları (LARP_SKIP_BINK):"));
                changed |= combo_str(
                    ui,
                    "set_skip_bink",
                    &mut l.skip_bink,
                    &[
                        ("0", tr("Atlama (0)")),
                        ("1", tr("Açılış logolarını atla (1)")),
                        ("all", tr("Tüm Bink videolarını atla (all)")),
                    ],
                );
                ui.end_row();
            });
    });

    changed
}

fn show_audio_memory_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    let l = &mut app.config.launch;

    card(ui, Some(pal::MINT), |ui| {
        ui.label(
            egui::RichText::new(tr("Ses ve bellek kararlılığı"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);

        changed |= ui
            .checkbox(
                &mut l.d3d12_dred,
                tr("LARP_D3D12_DRED=1 — GPU çökmesinde hatalı komutu ve adresi loglar"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.opt_release_held_zero,
                tr("LARP_OPT_RELEASE_HELD=0 — Uzun oturumda ses/XMA belleğinin diske yazılmasını önler (#566)"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.sound_threads,
                tr("LARP_SOUND_THREADS=1 — Mikser ve XMA iş parçacıklarına Windows Pro Audio önceliği (#654)"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.audio_lock,
                tr("LARP_AUDIO_LOCK=1 — APU ses önbelleğini RAM'de kilitli tutar"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.audio_noalloc,
                tr("LARP_AUDIO_NOALLOC=1 — Ses thread'lerinde paket başı heap tahsisini kaldırır (#763)"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.placed_normal,
                tr("LARP_PLACED_NORMAL=1 — Placed-view bellek sızıntısı koruması (#825)"),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut l.texheap_compact,
                tr("LARP_TEXHEAP_COMPACT=1 — Doku heap sıkıştırması (VRAM azsa açın; varsayılan kapalı, hazırlık takılmalarını önler)"),
            )
            .changed();

        ui.add_space(6.0);
        egui::Grid::new("audio_mem_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label("LARP_DENORMALS:");
                changed |= combo_str(
                    ui,
                    "set_denormals",
                    &mut l.denormals,
                    &[("flush", tr("flush (FTZ/DAZ Önerilen)")), ("off", tr("Kapalı"))],
                );
                ui.end_row();

                ui.label(tr("LARP_OWNERLESS_VIEWS (#826):"));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut l.ownerless_views)
                            .desired_width(160.0)
                            .hint_text("1048576"),
                    )
                    .changed();
                ui.end_row();

                ui.label(tr("NVIDIA Gölge Shader (LARP_NVIDIA_SHADOW_REPLACE):"));
                changed |= combo_str(
                    ui,
                    "set_nv_shadow",
                    &mut l.nvidia_shadow_replace,
                    &[
                        ("auto", tr("Otomatik (616+ Blackwell için -Od seçer)")),
                        ("o3", tr("o3 (-O3 zorla)")),
                        ("od", tr("od (-Od zorla, ptxas OOM fix)")),
                        ("0", tr("0 (Değiştirmeyi kapat)")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Log Filtresi (LARP_LOG):"));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut l.log_filter)
                            .desired_width(280.0)
                            .hint_text(tr("Varsayılan (info)")),
                    )
                    .changed();
                ui.end_row();
            });
    });

    ui.add_space(10.0);

    card(ui, Some(pal::GOLD), |ui| {
        ui.label(
            egui::RichText::new(tr("Deneysel ve hata ayıklama"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .checkbox(&mut l.texture_at_cache, tr("LARP_TEXTURE_AT_CACHE=1 (#1279)"))
                .changed();
            changed |= ui
                .checkbox(&mut l.cvv, tr("LARP_CVV=1 (NVAPI CVV / ReBAR)"))
                .changed();
            changed |= ui
                .checkbox(&mut l.disable_agility, tr("LARP_AGILITY=0 (Windows D3D12)"))
                .changed();
            changed |= ui
                .checkbox(&mut l.no_advisor, "LARP_NO_ADVISOR=1")
                .changed();
            changed |= ui
                .checkbox(&mut l.stacks_at_kill, "LARP_STACKS_AT_KILL=1")
                .changed();
            changed |= ui
                .checkbox(&mut l.disable_watchdog, "LARP_TITLE_WATCHDOG=0")
                .changed();
            changed |= ui
                .checkbox(&mut l.dlss_log, "LARP_DLSS_LOG=1")
                .changed();
            changed |= ui
                .checkbox(&mut l.no_mods, tr("LARP_NO_MODS=1 (Modları Kapat)"))
                .changed();
            changed |= ui
                .checkbox(&mut l.trainer, tr("LARP_TRAINER=1 (Z-ROX)"))
                .changed();
        });
    });

    changed
}

fn show_controls_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    let l = &mut app.config.launch;

    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Klavye, fare ve DualSense"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(8.0);
        egui::Grid::new("controls_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("Girdi Modu (LARP_CONTROLS):"));
                changed |= combo_str(
                    ui,
                    "set_controls_mode",
                    &mut l.controls_mode,
                    &[
                        ("mnk", tr("mnk (Klavye + Fare Zorla)")),
                        ("auto", tr("auto (Otomatik Geçiş)")),
                        ("pad", tr("pad (Sadece Kontrolcü)")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Fare Kamerası (LARP_MOUSE_CAMERA):"));
                changed |= combo_str(
                    ui,
                    "set_mouse_cam",
                    &mut l.mouse_camera,
                    &[
                        ("direct", tr("direct (1:1 Doğrudan Kamera — Önerilen)")),
                        ("stick", tr("stick (Sağ Analog Emülasyonu)")),
                        ("auto", tr("Varsayılan")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Tuş Simgeleri (LARP_PROMPTS):"));
                changed |= combo_str(
                    ui,
                    "set_prompts",
                    &mut l.prompts,
                    &[
                        ("auto", tr("Otomatik")),
                        ("keys", tr("PC Klavye Tuşları (keys)")),
                        ("playstation", tr("PlayStation Simgeleri")),
                        ("xbox", tr("Xbox Simgeleri")),
                    ],
                );
                ui.end_row();

                ui.label(tr("Yürüme Tuşu & Hız Ölçeği:"));
                ui.horizontal(|ui| {
                    ui.label(tr("Tuş:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.walk_key)
                                .desired_width(70.0)
                                .hint_text("G"),
                        )
                        .changed();
                    ui.label(tr("Ölçek:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.walk_scale)
                                .desired_width(70.0)
                                .hint_text("0.4"),
                        )
                        .changed();
                    ui.label(tr("ADS Hassasiyeti:"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut l.ads_sens)
                                .desired_width(70.0)
                                .hint_text("0.6"),
                        )
                        .changed();
                });
                ui.end_row();

                ui.label(tr("Klavye / Fare Özellikleri:"));
                ui.vertical(|ui| {
                    changed |= ui
                        .checkbox(&mut l.keyboard_driving, tr("Klavye Sürüşü (LARP_KEYBOARD_DRIVING)"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.lmb_melee, tr("Silahsız Sol Tık Yakın Dövüş (LARP_LMB_MELEE)"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.map_mouse, tr("Haritada Fare Kullanımı"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut l.flight_mouse, tr("Uçak Fare Kontrolü (#1458)"))
                        .changed();
                });
                ui.end_row();

                ui.label(tr("DualSense Adaptive Triggers:"));
                changed |= combo_str(
                    ui,
                    "set_ds_trig",
                    &mut l.ds_triggers,
                    &[
                        ("auto", tr("Varsayılan")),
                        ("1", tr("1 — Açık (USB & Bluetooth)")),
                        ("0", tr("0 — Kapalı")),
                        ("2", tr("2 — Güçlü Geri Bildirim Testi")),
                        ("3", tr("3 — PlayStation Preset Demo")),
                    ],
                );
                ui.end_row();

                ui.label(tr("DualSense LED Rengi (LARP_DS_LIGHTBAR):"));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut l.ds_lightbar)
                            .desired_width(180.0)
                            .hint_text(tr("Örn: FF2A85 veya cyan/pink")),
                    )
                    .changed();
                ui.end_row();
            });
    });

    changed
}

fn show_profiles_custom_tab(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;

    // 1. Profile Management
    card(ui, Some(pal::PINK), |ui| {
        ui.label(
            egui::RichText::new(tr("Başlatma profilleri"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(6.0);

        let mut apply_idx: Option<usize> = None;
        let mut overwrite_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;

        for (idx, prof) in app.config.profiles.iter().enumerate() {
            let active = prof.name == app.config.active_profile_name;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&prof.name)
                        .font(bold_font(12.0))
                        .color(if active { pal::CYAN } else { pal::TEXT_PRIMARY }),
                );
                if active {
                    status_pill(ui, tr("AKTİF"), pal::MINT);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if app.config.profiles.len() > 1 && ui.small_button(tr("Sil")).clicked() {
                        delete_idx = Some(idx);
                    }
                    if ui.small_button(tr("Mevcut Ayarlarla Güncelle")).clicked() {
                        overwrite_idx = Some(idx);
                    }
                    if !active && ui.small_button(tr("Yükle")).clicked() {
                        apply_idx = Some(idx);
                    }
                });
            });
        }

        if let Some(i) = apply_idx {
            app.apply_profile(i);
        }
        if let Some(i) = overwrite_idx {
            if let Some(p) = app.config.profiles.get_mut(i) {
                p.launch = app.config.launch.clone();
                app.config.active_profile_name = p.name.clone();
                changed = true;
                app.push_toast(tr("Profil mevcut parametrelerle güncellendi."), false);
            }
        }
        if let Some(i) = delete_idx {
            app.config.profiles.remove(i);
            changed = true;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.new_profile_name)
                    .desired_width(240.0)
                    .hint_text(tr("Yeni profil adı...")),
            );
            if ui.button(tr("Yeni Profil Olarak Kaydet")).clicked() {
                let name = app.new_profile_name.trim().to_string();
                if !name.is_empty() {
                    app.config.profiles.push(crate::config::NamedProfile {
                        name: name.clone(),
                        launch: app.config.launch.clone(),
                    });
                    app.config.active_profile_name = name;
                    app.new_profile_name.clear();
                    changed = true;
                    app.push_toast(tr("Yeni profil kaydedildi."), false);
                }
            }
        });
    });

    ui.add_space(10.0);

    // 2. Arbitrary Custom LARP_* Environment Variables
    card(ui, Some(pal::CYAN), |ui| {
        ui.label(
            egui::RichText::new(tr("Özel ortam değişkenleri (yeni LARP_* anahtarları)"))
                .font(bold_font(13.0))
                .color(pal::TEXT_SECONDARY),
        );
        ui.label(
            egui::RichText::new(
                tr("Repo yeni bir LARP_* değişkeni eklediğinde launcher güncellemesi beklemeden buradan ekleyebilirsiniz."),
            )
            .font(body_font(11.0))
            .color(pal::TEXT_MUTED),
        );
        ui.add_space(6.0);

        let mut remove_idx: Option<usize> = None;
        for (idx, item) in app.config.launch.custom_env.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut item.enabled, "").changed();
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut item.key).desired_width(220.0))
                    .changed();
                ui.label("=");
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut item.value).desired_width(200.0))
                    .changed();
                if ui.small_button(tr("Sil")).clicked() {
                    remove_idx = Some(idx);
                }
            });
        }
        if let Some(i) = remove_idx {
            app.config.launch.custom_env.remove(i);
            changed = true;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.new_env_key)
                    .desired_width(220.0)
                    .hint_text("LARP_YENI_ANAHTAR"),
            );
            ui.label("=");
            ui.add(
                egui::TextEdit::singleline(&mut app.new_env_val)
                    .desired_width(180.0)
                    .hint_text("1"),
            );
            if ui.button(tr("+ Ekle")).clicked() {
                let k = app.new_env_key.trim().to_string();
                if !k.is_empty() {
                    app.config.launch.custom_env.push(CustomEnvVar {
                        key: k,
                        value: app.new_env_val.trim().to_string(),
                        enabled: true,
                    });
                    app.new_env_key.clear();
                    app.new_env_val.clear();
                    changed = true;
                }
            }
        });
    });

    ui.add_space(10.0);

    // 3. Exact Launch Command & Env Preview
    card(ui, Some(pal::VIOLET), |ui| {
        let preview = app.config.format_launch_preview(false);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Komut ve ortam değişkenleri önizlemesi"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Panoya Kopyala")).clicked() {
                    ui.ctx().copy_text(preview.clone());
                    app.push_toast(tr("Çalıştırma komutu panoya kopyalandı."), false);
                }
            });
        });
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal::BG_CONSOLE)
            .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("cmd_preview_scroll")
                    .max_height(210.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&preview)
                                .font(mono_font(10.8))
                                .color(pal::TEXT_BODY),
                        );
                    });
            });
    });

    changed
}
