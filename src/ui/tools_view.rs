use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::app::{LarpLauncherApp, ToolsSubTab};
use crate::archive::format_bytes;
use crate::theme::{body_font, bold_font, display_font, mono_font, status_pill, pal, card};
use egui::{CornerRadius, ScrollArea, Stroke, Ui};

pub fn show_tools_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    ui.scope(|ui| {
        // Keep the header flush with the cards, which lose this gutter to the scroll bar.
        let gutter = ui.spacing().scroll.allocated_width();
        ui.set_max_width(ui.available_width() - gutter);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Loglar ve araçlar"))
                    .font(display_font(22.0))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Disk İstatistiklerini Yenile")).clicked() {
                    app.refresh_disk_stats();
                }
                if ui.small_button(tr("Larp Klasörünü Aç")).clicked() {
                    let p = app.config.paths.larp_path();
                    if p.exists() {
                        let _ = open::that(p);
                    }
                }
            });
        });

        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let neo = app.config.edition.is_neo();
            let tabs = [
                (ToolsSubTab::Utilities, tr("Araçlar ve disk")),
                (ToolsSubTab::TurkishPatch, tr("Türkçe yama")),
                (ToolsSubTab::SaveBackups, tr("Kayıt yedekleri")),
                (ToolsSubTab::LegacyImport, tr("Eski yedekler")),
                (ToolsSubTab::LogViewer, tr("Log görüntüleyici")),
                (ToolsSubTab::ControlsIni, "controls.ini"),
            ];
            for (tab, label) in tabs {
                if neo && tab == ToolsSubTab::TurkishPatch {
                    continue;
                }
                let sel = app.tools_subtab == tab;
                let btn = crate::theme::tab_button(ui, label, sel);
                match tab {
                    ToolsSubTab::SaveBackups => crate::ui::tour::mark(ui, "tools:saves", btn.rect),
                    ToolsSubTab::LogViewer => crate::ui::tour::mark(ui, "tools:logs", btn.rect),
                    _ => {}
                }
                if btn.clicked() {
                    app.tools_subtab = tab;
                    if tab == ToolsSubTab::ControlsIni && app.controls_ini_buffer.is_empty() {
                        app.load_controls_ini_file();
                    } else if tab == ToolsSubTab::LogViewer && app.disk_log_buffer.is_empty() {
                        app.reload_disk_log();
                    }
                }
            }
        });
        crate::theme::divider(ui);

    });

    ui.add_space(14.0);

    ScrollArea::vertical()
        .id_salt("tools_scroll")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| match app.tools_subtab {
            ToolsSubTab::Utilities => show_utilities_tab(app, ui),
            ToolsSubTab::TurkishPatch => {
                if app.config.edition.is_neo() {
                    ui.label(
                        egui::RichText::new(tr("LarpCity Neo henüz mod yükleyici, trainer ve Türkçe yama taşımıyor. Bu ekran yalnızca LarpCity projesindedir."))
                            .font(body_font(13.0))
                            .color(pal::TEXT_SECONDARY),
                    );
                } else {
                    crate::ui::patch_card::show_patch_card(app, ui);
                }
            }
            ToolsSubTab::LegacyImport => show_legacy_import_tab(app, ui),
            ToolsSubTab::LogViewer => show_log_viewer_tab(app, ui),
            ToolsSubTab::ControlsIni => show_controls_ini_tab(app, ui),
            ToolsSubTab::SaveBackups => crate::ui::extras_ui::saves_tab(app, ui),
        });
}

fn show_utilities_tab(app: &mut LarpLauncherApp, ui: &mut Ui) {
    // 0. Runtime dependencies (Streamline, MFG Unlocker, D3D12 Agility, DLSS, FSR)
    crate::ui::deps_ui::show_deps_card(app, ui);

    ui.add_space(10.0);

    // 1. Built-in larp CLI utilities
    card(ui, Some(pal::PINK), |ui| {
        ui.label(
            egui::RichText::new(tr("Larp araçları"))
                .font(bold_font(14.5))
                .color(pal::TEXT_PRIMARY),
        );
        ui.label(
            egui::RichText::new(
                tr("NVIDIA sürücüsünün 512 MiB shader heap limitini (0x887A0005 çökmesi) tek tıkla kontrol edin veya uygulayın."),
            )
            .font(body_font(11.5))
            .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        let neo = app.config.edition.is_neo();
        if neo {
            ui.label(
                egui::RichText::new(tr("Neo, nv-profile / zip-logs / config komutlarını henüz içermiyor."))
                    .font(body_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            ui.add_space(6.0);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!neo, egui::Button::new(tr("nv-profile Durumunu Kontrol Et"))).clicked() {
                app.run_utility_command(&["nv-profile"]);
            }
            if ui
                .add_enabled(!neo, egui::Button::new(tr("nv-profile 2048 MB Uygula (12GB+ VRAM, Admin)")))
                .clicked()
            {
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_nv_profile(2048));
            }
            if ui
                .add_enabled(!neo, egui::Button::new(tr("nv-profile 1024 MB Uygula (8-10GB VRAM, Admin)")))
                .clicked()
            {
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_nv_profile(1024));
            }
            if ui.add_enabled(!neo, egui::Button::new(tr("zip-logs Paketle"))).clicked() {
                app.run_utility_command(&["zip-logs"]);
            }
            if ui.add_enabled(!neo, egui::Button::new(tr("larp config Göster"))).clicked() {
                app.run_utility_command(&["config"]);
            }
        });

        if !app.utility_output.is_empty() {
            ui.add_space(8.0);
            egui::Frame::NONE
                .fill(pal::BG_CONSOLE)
                .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&app.utility_output)
                            .font(mono_font(11.0))
                            .color(pal::TEXT_BODY),
                    );
                });
        }
    });

    ui.add_space(10.0);

    // 2. Disk & Folder Explorer
    card(ui, Some(pal::CYAN), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Disk kullanımı ve klasörler"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if app.computing_disk_stats {
                    status_pill(ui, tr("Hesaplanıyor..."), pal::GOLD);
                } else if ui.small_button(tr("Hesapla")).clicked() {
                    app.refresh_disk_stats();
                }
            });
        });

        ui.add_space(8.0);
        let d = &app.disk_stats;
        let rows = [
            (
                tr("Pipeline Önbelleği (Korunan)"),
                d.pipelines_bytes,
                if app.config.paths.pipeline_cache_dir.trim().is_empty() {
                    app.config.paths.resolved_cache_dir().join("pipelines")
                } else {
                    std::path::PathBuf::from(app.config.paths.pipeline_cache_dir.trim())
                },
                pal::MINT,
            ),
            (
                tr("Toplam Cache Klasörü"),
                d.cache_bytes,
                app.config.paths.resolved_cache_dir(),
                pal::CYAN,
            ),
            (
                tr("Oyun Kayıtları & Ayarlar (data\\)"),
                d.data_bytes,
                app.config.paths.resolved_data_dir(),
                pal::GOLD,
            ),
            (
                tr("Sürüm Arşivi (larp-archive\\)"),
                d.archive_bytes,
                app.config.paths.resolved_archive_dir(),
                pal::PINK,
            ),
            (
                tr("Cargo Derleme Önbelleği (repo\\target\\)"),
                d.repo_target_bytes,
                app.config.paths.source_path().join("target"),
                pal::VIOLET,
            ),
        ];

        egui::Grid::new("disk_stats_grid")
            .num_columns(3)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                for (name, bytes, path, col) in rows {
                    ui.label(egui::RichText::new(name).font(bold_font(12.0)));
                    status_pill(ui, &format_bytes(bytes), col);
                    ui.horizontal(|ui| {
                        if ui.small_button(tr("Klasörü Aç")).clicked() && path.exists() {
                            let _ = open::that(&path);
                        }
                        let full = path.to_string_lossy().to_string();
                        ui.label(
                            egui::RichText::new(super::short_path(&full, 40))
                                .font(mono_font(10.0))
                                .color(pal::TEXT_MUTED),
                        )
                        .on_hover_text(full);
                    });
                    ui.end_row();
                }
            });
    });
}

fn show_legacy_import_tab(app: &mut LarpLauncherApp, ui: &mut Ui) {
    card(ui, Some(pal::GOLD), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Eski yedekleri arşive aktar"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Yeniden Tara")).clicked() {
                    app.refresh_archive_state();
                }
            });
        });

        ui.label(
            egui::RichText::new(
                tr("bin\\ klasöründe daha önce elle yedeklediğiniz larp-tr-prev*.exe gibi dosyalar bulunduysa, bunları güvenle sol menüdeki Sürüm Arşivi'ne aktarabilirsiniz."),
            )
            .font(body_font(11.5))
            .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        if app.legacy_backups.is_empty() {
            ui.label(
                egui::RichText::new(tr("bin\\ klasöründe aktarılacak ek yedek .exe dosyası bulunamadı."))
                    .font(body_font(12.0))
                    .color(pal::TEXT_MUTED),
            );
            return;
        }

        ui.horizontal(|ui| {
            if ui
                .button(tf!("Tümünü Arşive Kopyala (Güvenli — {0} dosya)", app.legacy_backups.len()))
                .clicked()
            {
                app.import_all_legacy_backups(false);
            }
            if ui
                .button(tr("Tümünü Arşive Taşı (bin\\ klasörünü temizle)"))
                .on_hover_text(tr("Dosyaları silmez, sadece larp-archive klasörüne taşır."))
                .clicked()
            {
                let n = app.legacy_backups.len();
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_legacy_move(n));
            }
        });

        ui.add_space(8.0);
        let mut copy_one: Option<std::path::PathBuf> = None;
        let mut move_one: Option<std::path::PathBuf> = None;

        for item in &app.legacy_backups {
            egui::Frame::NONE
                .fill(pal::BG_INPUT)
                .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&item.file_name)
                                .font(mono_font(12.0))
                                .color(pal::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} • {}",
                                item.modified,
                                format_bytes(item.size_bytes)
                            ))
                            .font(body_font(11.0))
                            .color(pal::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(tr("Taşı")).clicked() {
                                move_one = Some(item.path.clone());
                            }
                            if ui.small_button(tr("Kopyala")).clicked() {
                                copy_one = Some(item.path.clone());
                            }
                        });
                    });
                });
            ui.add_space(4.0);
        }

        if let Some(p) = copy_one {
            app.import_single_legacy_backup(&p, false);
        }
        if let Some(p) = move_one {
            app.import_single_legacy_backup(&p, true);
        }
    });
}

fn show_log_viewer_tab(app: &mut LarpLauncherApp, ui: &mut Ui) {
    card(ui, Some(pal::CYAN), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Oyun log görüntüleyici"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.log_search_filter)
                    .desired_width(220.0)
                    .hint_text(tr("Logda ara…")),
            );
            if ui.small_button(tr("Diskten Yenile")).clicked() {
                app.reload_disk_log();
            }
            if ui.small_button(tr("Dosyayı Aç")).clicked() {
                let f = app.config.paths.resolved_log_file();
                if f.exists() {
                    let _ = open::that(f);
                }
            }
        });
        ui.add_space(6.0);

        let filter = app.log_search_filter.trim().to_ascii_lowercase();
        let source_lines: Vec<String> = if !app.game_logs.is_empty() {
            app.game_logs.clone()
        } else {
            app.disk_log_buffer.lines().map(ToString::to_string).collect()
        };

        egui::Frame::NONE
            .fill(pal::BG_CONSOLE)
            .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("full_log_scroll")
                    .max_height(460.0)
                    .min_scrolled_height(340.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if source_lines.is_empty() {
                            ui.label(
                                egui::RichText::new(tr("Log içeriği boş. 'Diskten Yenile' tuşuna basın veya oyunu başlatın."))
                                    .font(mono_font(11.0))
                                    .color(pal::TEXT_MUTED),
                            );
                        } else {
                            let mut shown = 0usize;
                            for line in source_lines.iter().rev().take(1200).collect::<Vec<_>>().into_iter().rev() {
                                if !filter.is_empty()
                                    && !line.to_ascii_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                shown += 1;
                                ui.label(
                                    egui::RichText::new(line)
                                        .font(mono_font(10.8))
                                        .color(pal::TEXT_SECONDARY),
                                );
                            }
                            if shown == 0 {
                                ui.label(
                                    egui::RichText::new(tr("Filtreyle eşleşen satır yok."))
                                        .font(mono_font(11.0))
                                        .color(pal::GOLD),
                                );
                            }
                        }
                    });
            });
    });
}

fn show_controls_ini_tab(app: &mut LarpLauncherApp, ui: &mut Ui) {
    card(ui, Some(pal::PINK), |ui| {
        let ini_path = app.config.paths.resolved_controls_ini();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Kaydet")).clicked() {
                    app.save_controls_ini_file();
                }
                if ui.small_button(tr("Yeniden Yükle")).clicked() {
                    app.load_controls_ini_file();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tf!("controls.ini — {0}", ini_path.display()))
                                .font(bold_font(13.0))
                                .color(pal::TEXT_SECONDARY),
                        )
                        .truncate(),
                    );
                });
            });
        });
        ui.add_space(6.0);
        ScrollArea::vertical()
            .id_salt("controls_ini_editor_scroll")
            .max_height(460.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut app.controls_ini_buffer)
                        .font(mono_font(11.5))
                        .desired_width(f32::INFINITY)
                        .hint_text(tr("controls.ini boş ya da bulunamadı. Buraya yazıp Kaydet'e basarak oluşturabilirsiniz."))
                        .desired_rows(20),
                );
            });
    });
}
