use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::app::LarpLauncherApp;
use crate::config::{BuildProfile, ToolchainMode};
use crate::theme::{
    VectorIcon, body_font, bold_font, display_font, mono_font, primary_button,
    secondary_button, status_pill, pal, card,
};
use egui::{Color32, CornerRadius, ScrollArea, Stroke, Ui, Vec2};

pub fn show_build_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let is_building = app.is_building();
    let is_running = app.is_game_running();

    ScrollArea::vertical()
        .id_salt("build_view_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Header
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(tr("Derleme ve güncelleme"))
                        .font(display_font(22.0))
                        .color(pal::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr("Araç zincirini yenile")).clicked() {
                        app.refresh_toolchain();
                    }
                    if ui.small_button(tr("GitHub kontrol")).clicked() {
                        app.check_github_updates();
                    }
                });
            });
            let intro = if app.config.edition.is_neo() {
                tr("LarpCity Neo kaynağını CMake ile derler. Klasik Larp klasörüne dokunulmaz.")
            } else {
                tr("Release beklemeden larpcity/larp reposunun en son commitini derleyin. Sabit exe adı korunur, eski sürüm sol menüde arşivlenir.")
            };
            ui.label(
                egui::RichText::new(intro)
                    .font(body_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            ui.add_space(10.0);

            // 0. Turkish patch vs. build order warning (only when the patch is installed)
            crate::ui::patch_card::show_build_warning(app, ui);

            // 1. Build tools (detection + one-click install)
            show_tools_card(app, ui);

            ui.add_space(10.0);

            // 2. Build Config & Repo Controls
            let mut changed = false;
            card(ui, Some(pal::PINK), |ui| {
                ui.label(
                    egui::RichText::new(tr("Kaynak ve derleme ayarları"))
                        .font(bold_font(14.5))
                        .color(pal::TEXT_PRIMARY),
                );
                ui.add_space(8.0);

                egui::Grid::new("build_settings_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("GitHub Repo URL:"));
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.repo_url)
                                        .desired_width(340.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label(tr("API Slug:"));
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.repo_slug)
                                        .desired_width(180.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label(tr("Dal (Branch) & PR #:"));
                        ui.horizontal(|ui| {
                            let branches: Vec<String> = if !app.branches.is_empty() {
                                app.branches.clone()
                            } else {
                                app.remote_status
                                    .as_ref()
                                    .map(|s| s.branches.clone())
                                    .unwrap_or_else(|| {
                                        vec!["main".to_string(), "amd-test".to_string()]
                                    })
                            };
                            let combo = egui::ComboBox::from_id_salt("build_branch_combo")
                                .selected_text(&app.config.build.branch)
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    for b in &branches {
                                        if ui
                                            .selectable_value(
                                                &mut app.config.build.branch,
                                                b.clone(),
                                                b,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            // Branch list is fetched lazily: only once the picker is opened.
                            if combo.inner.is_some() {
                                app.request_branches();
                            }

                            ui.label(tr("PR # (opsiyonel):"));
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.pr_number)
                                        .desired_width(90.0)
                                        .hint_text(tr("Örn: 1492")),
                                )
                                .on_hover_text(
                                    tr("Bir Pull Request numarası girerseniz dal yerine o PR kodu çekilip derlenir. Boş bırakılırsa seçili dal derlenir."),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label(tr("Derleme Profili:"));
                        ui.horizontal(|ui| {
                            let profile_text = if app.config.edition.is_neo() {
                                match app.config.build.profile {
                                    BuildProfile::Release => tr("Release (CMake msvc-release)"),
                                    BuildProfile::Diag => tr("Debug (CMake msvc-debug)"),
                                    BuildProfile::Tracy => tr("Release — Neo'da Tracy yok, msvc-release kullanılır"),
                                }
                            } else {
                                app.config.build.profile.label()
                            };
                            egui::ComboBox::from_id_salt("build_profile_combo")
                                .selected_text(profile_text)
                                .width(280.0)
                                .show_ui(ui, |ui| {
                                    for p in [
                                        BuildProfile::Release,
                                        BuildProfile::Diag,
                                        BuildProfile::Tracy,
                                    ] {
                                        if ui
                                            .selectable_value(
                                                &mut app.config.build.profile,
                                                p,
                                                p.label(),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            if !app.config.edition.is_neo() {
                                if ui
                                    .checkbox(
                                        &mut app.config.build.feature_diagnostics,
                                        "diagnostics",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                if ui
                                    .checkbox(&mut app.config.build.feature_aftermath, "aftermath")
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(tr("Rust Toolchain:"));
                        ui.horizontal(|ui| {
                            let tc_label = app.config.build.toolchain.label();
                            egui::ComboBox::from_id_salt("build_tc_combo")
                                .selected_text(tc_label)
                                .width(280.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            matches!(
                                                app.config.build.toolchain,
                                                ToolchainMode::Auto
                                            ),
                                            tr("Otomatik (Repo rust-toolchain.toml)"),
                                        )
                                        .clicked()
                                    {
                                        app.config.build.toolchain = ToolchainMode::Auto;
                                        changed = true;
                                    }
                                    if ui
                                        .selectable_label(
                                            matches!(
                                                app.config.build.toolchain,
                                                ToolchainMode::Stable
                                            ),
                                            tr("stable (RUSTUP_TOOLCHAIN=stable)"),
                                        )
                                        .clicked()
                                    {
                                        app.config.build.toolchain = ToolchainMode::Stable;
                                        changed = true;
                                    }
                                    if ui
                                        .selectable_label(
                                            matches!(
                                                app.config.build.toolchain,
                                                ToolchainMode::Custom(_)
                                            ),
                                            tr("Özel toolchain..."),
                                        )
                                        .clicked()
                                    {
                                        app.config.build.toolchain = ToolchainMode::Custom(
                                            app.config.build.custom_toolchain_input.clone(),
                                        );
                                        changed = true;
                                    }
                                });
                            if let ToolchainMode::Custom(ref mut custom) =
                                app.config.build.toolchain
                            {
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(custom)
                                            .desired_width(150.0)
                                            .hint_text("1.98.1"),
                                    )
                                    .changed()
                                {
                                    app.config.build.custom_toolchain_input = custom.clone();
                                    changed = true;
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(tr("DXC & Paralel İş:"));
                        ui.horizontal(|ui| {
                            ui.label("LARP_DXC_JOBS:");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.dxc_jobs)
                                        .desired_width(60.0)
                                        .hint_text("auto"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label(tr("Özel DXC yolu:"));
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.dxc_path)
                                        .desired_width(240.0)
                                        .hint_text(tr("Otomatik (Windows SDK)")),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label(tr("Yerel Kaynak Klasörü:"));
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.paths.source_dir)
                                        .desired_width(360.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui.button(tr("Seç...")).clicked() {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    app.config.paths.source_dir =
                                        dir.to_string_lossy().to_string();
                                    changed = true;
                                }
                            }
                            if ui.button(tr("Aç")).clicked() {
                                let p = app.config.paths.source_path();
                                if p.exists() {
                                    let _ = open::that(p);
                                }
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut app.config.build.sync_shader_replace,
                            tr("Derlenen replacement shader'ları bin\\shader-replace klasörüne senkronize et"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut app.config.build.run_tests_before_build,
                            if app.config.edition.is_neo() {
                                tr("Derlemeden sonra ctest çalıştır")
                            } else {
                                tr("Derlemeden önce cargo test --workspace çalıştır")
                            },
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut app.config.build.auto_check_updates,
                            tr("Otomatik GitHub güncelleme kontrolü"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });

                ui.add_space(8.0);
                // Pipeline preservation guarantee info box
                egui::Frame::NONE
                    .fill(pal::BG_RAISED)
                    .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(tf!("Pipeline koruması: yeni build her zaman '{0}' adıyla kurulur, önceki sürüm SHA-256 doğrulaması ile '{1}' klasörüne arşivlenir. Cargo target\\ klasörü korunduğu için sonraki güncellemeler saniyeler içinde derlenir.", app.config.paths.active_exe_name, app.config.paths.resolved_archive_dir().display()))
                            .font(body_font(11.5))
                            .color(pal::TEXT_SECONDARY),
                        );
                    });

                ui.add_space(10.0);

                // Action buttons + progress
                ui.horizontal(|ui| {
                    if is_building {
                        if secondary_button(
                            ui,
                            tr("Derlemeyi iptal et"),
                            Vec2::new(220.0, 52.0),
                            pal::DANGER,
                            VectorIcon::Stop,
                            true,
                        )
                        .clicked()
                        {
                            crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_cancel_build());
                        }
                    } else {
                        if primary_button(
                            ui,
                            tr("Çek, derle ve kur"),
                            Some(tr("Arşivle, sabit adla kur")),
                            Vec2::new(280.0, 52.0),
                            pal::ACCENT,
                            Color32::WHITE,
                            VectorIcon::Hammer,
                            !is_running,
                        )
                        .clicked()
                        {
                            crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_build(crate::confirm::ConfirmAction::Build { open_build_tab: false }));
                        }
                    }

                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(app.build_phase.label())
                                .font(bold_font(13.0))
                                .color(if is_building {
                                    pal::CYAN
                                } else {
                                    pal::TEXT_PRIMARY
                                }),
                        );
                        if !app.build_progress_detail.is_empty() {
                            ui.label(
                                egui::RichText::new(&app.build_progress_detail)
                                    .font(mono_font(11.0))
                                    .color(pal::TEXT_SECONDARY),
                            );
                        }
                    });
                });

                if is_building || app.build_progress > 0.0 {
                    ui.add_space(8.0);
                    ui.add(
                        egui::ProgressBar::new(app.build_progress)
                            .desired_height(10.0)
                            .fill(pal::PINK)
                            .show_percentage()
                            .animate(is_building),
                    );
                }
            });

            if changed {
                app.save_config();
            }

            ui.add_space(10.0);

            // 3. Live Build Terminal Output
            card(ui, Some(pal::VIOLET), |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr("Derleme çıktısı"))
                            .font(bold_font(14.5))
                            .color(pal::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(tr("Temizle")).clicked() {
                            app.build_logs.clear();
                        }
                        if ui.small_button(tr("Kopyala")).clicked() {
                            ui.ctx().copy_text(app.build_logs.join("\n"));
                            app.push_toast(tr("Derleme logu panoya kopyalandı."), false);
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
                            .id_salt("build_terminal_scroll")
                            .max_height(310.0)
                            .min_scrolled_height(240.0)
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if app.build_logs.is_empty() {
                                    ui.label(
                                        egui::RichText::new(
                                            tr("Henüz derleme çıktısı yok. 'Çek, derle ve kur' butonuna bastığınızda git ve cargo çıktıları burada canlı akacaktır."),
                                        )
                                        .font(mono_font(11.0))
                                        .color(pal::TEXT_MUTED),
                                    );
                                } else {
                                    for line in &app.build_logs {
                                        let col = build_line_color(line);
                                        ui.label(
                                            egui::RichText::new(line)
                                                .font(mono_font(11.0))
                                                .color(col),
                                        );
                                    }
                                }
                            });
                    });
            });
        });
}

fn build_line_color(line: &str) -> Color32 {
    let t = line.trim();
    const ERR: [&str; 9] = [
        "[HATA]", "[ERROR]", "[错误]", "[ОШИБКА]", "[ERREUR]", "[BŁĄD]", "[ERRO]", "[FEHLER]", "[ERROR ",
    ];
    const CANCEL: [&str; 8] = [
        "[İPTAL]", "[CANCELLED]", "[已取消]", "[CANCELADO]", "[ОТМЕНА]", "[ANNULÉ]", "[ANULOWANO]", "[ABGEBROCHEN]",
    ];
    if t.starts_with("error")
        || ERR.iter().any(|p| t.starts_with(p))
        || t.contains("error[E")
    {
        pal::DANGER
    } else if t.starts_with("warning") || CANCEL.iter().any(|p| t.starts_with(p)) {
        pal::GOLD
    } else if t.starts_with("Finished")
        || t.starts_with("[DEPLOY]")
        || t.starts_with("[SHADERS]")
        || t.starts_with("[GIT]")
    {
        pal::MINT
    } else if t.starts_with("Compiling") || t.starts_with('>') {
        pal::CYAN
    } else {
        pal::TEXT_SECONDARY
    }
}


fn show_tools_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    use crate::installer::{StepState, ToolId, tool_status};

    let checked = app.toolchain_checked && app.tools.extra.is_some();
    let extra = app.tools.extra.clone().unwrap_or_default();
    let running = app.tools.running;
    let rows: Vec<(ToolId, bool, String)> = ToolId::for_edition(app.config.edition)
        .iter()
        .map(|&id| {
            let (ok, detail) = tool_status(id, &app.toolchain, &extra);
            (id, ok, detail)
        })
        .collect();
    let missing: Vec<ToolId> = rows.iter().filter(|r| !r.1).map(|r| r.0).collect();

    let mut start: Option<(Vec<ToolId>, bool)> = None;
    let mut cancel = false;

    card(ui, Some(pal::CYAN), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Derleme araçları"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            if !checked {
                status_pill(ui, tr("Denetleniyor…"), pal::INFO);
            } else if missing.is_empty() {
                status_pill(ui, tr("Hepsi hazır"), pal::SUCCESS);
            } else {
                status_pill(ui, &tf!("{0} eksik", missing.len()), pal::WARNING);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let note = if !checked {
                    String::new()
                } else if let Some(v) = &extra.winget {
                    tf!("winget {0}", v)
                } else {
                    tr("winget yok, doğrudan indirme").to_string()
                };
                ui.label(egui::RichText::new(note).font(mono_font(10.5)).color(pal::TEXT_MUTED));
            });
        });
        ui.label(
            egui::RichText::new(
                tr("larp'ı Windows'ta derlemek için gerekenler. Eksikleri tek tuşla kurabilir, kurulu araçları da yeniden kurup onarabilirsiniz. Hiçbir şey kaldırılmaz."),
            )
            .font(body_font(12.0))
            .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        for (i, (id, ok, detail)) in rows.iter().enumerate() {
            if i > 0 {
                ui.add_space(2.0);
            }
            let step = app.tools.states.get(id).cloned();
            ui.horizontal(|ui| {
                ui.set_min_height(38.0);
                let (text, tone) = match &step {
                    Some(StepState::Waiting) => (tr("Bekliyor"), pal::TEXT_SECONDARY),
                    Some(StepState::Running) => (tr("Kuruluyor…"), pal::INFO),
                    Some(StepState::Done) => (tr("Tamam"), pal::SUCCESS),
                    Some(StepState::Failed(_)) => (tr("Hata"), pal::DANGER),
                    None if !checked => (tr("Denetleniyor"), pal::TEXT_SECONDARY),
                    None if *ok => (tr("Hazır"), pal::SUCCESS),
                    None => (tr("Eksik"), pal::WARNING),
                };
                ui.allocate_ui_with_layout(
                    Vec2::new(92.0, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        status_pill(ui, text, tone);
                    },
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        egui::RichText::new(id.label())
                            .font(bold_font(13.0))
                            .color(pal::TEXT_PRIMARY),
                    );
                    let sub = match &step {
                        Some(StepState::Failed(e)) => e.clone(),
                        _ if checked && *ok => detail.clone(),
                        _ => id.why().to_string(),
                    };
                    let col = match &step {
                        Some(StepState::Failed(_)) => pal::DANGER,
                        _ => pal::TEXT_MUTED,
                    };
                    ui.add(
                        egui::Label::new(egui::RichText::new(sub).font(mono_font(10.5)).color(col))
                            .truncate(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if matches!(step, Some(StepState::Running)) {
                        ui.spinner();
                    } else {
                        let label = if checked && *ok { tr("Yeniden kur / onar") } else { tr("Kur") };
                        let w = if checked && *ok { 138.0 } else { 70.0 };
                        let resp = ui.add_enabled(
                            !running && checked,
                            egui::Button::new(egui::RichText::new(label).font(bold_font(12.0)))
                                .min_size(Vec2::new(w, 28.0)),
                        );
                        if resp.clicked() {
                            start = Some((vec![*id], *ok));
                        }
                    }
                });
            });
            if i + 1 < rows.len() {
                crate::theme::divider(ui);
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let force_all = app.tools.force_all;
            let title = if force_all { tr("Hepsini yeniden kur / onar") } else { tr("Eksikleri tek tuşla kur") };
            let sub = if force_all {
                tr("Kurulu olanlar dahil tüm araçlar").to_string()
            } else if missing.is_empty() {
                tr("Eksik araç yok").to_string()
            } else {
                missing.iter().map(|m| m.label()).collect::<Vec<_>>().join(", ")
            };
            let enabled = checked && !running && (force_all || !missing.is_empty());
            if primary_button(
                ui,
                title,
                Some(&sub),
                Vec2::new(330.0, 46.0),
                pal::ACCENT,
                Color32::WHITE,
                VectorIcon::Download,
                enabled,
            )
            .clicked()
            {
                start = Some(if force_all {
                    (ToolId::for_edition(app.config.edition).to_vec(), true)
                } else {
                    (missing.clone(), false)
                });
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_enabled_ui(!running, |ui| {
                    ui.checkbox(
                        &mut app.tools.force_all,
                        tr("Kurulu olsa da yeniden kur / onar"),
                    );
                });
                if running {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::ProgressBar::new(
                                app.tools.done as f32 / app.tools.total.max(1) as f32,
                            )
                            .desired_width(150.0)
                            .text(format!("{}/{}", app.tools.done, app.tools.total)),
                        );
                        if ui.small_button(tr("İptal")).clicked() {
                            cancel = true;
                        }
                    });
                }
            });
        });

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                tr("Not: Visual Studio Build Tools birkaç GB iner ve yönetici izni (UAC) ister; kurulum birkaç dakika sürebilir. İşlem bitene kadar uygulamayı kapatmayın."),
            )
            .font(body_font(11.5))
            .color(pal::TEXT_MUTED),
        );

        if running || !app.tools.log.is_empty() {
            ui.add_space(8.0);
            egui::Frame::NONE
                .fill(pal::BG_CONSOLE)
                .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical()
                        .id_salt("tools_install_log")
                        .max_height(170.0)
                        .auto_shrink([false, true])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &app.tools.log {
                                let col = if line.starts_with('✖') || line.contains("hata") {
                                    pal::DANGER
                                } else if line.starts_with('✔') {
                                    pal::SUCCESS
                                } else if line.starts_with('>') || line.starts_with('━') {
                                    pal::TEXT_BODY
                                } else {
                                    pal::TEXT_SECONDARY
                                };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line).font(mono_font(10.5)).color(col),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                });
        }
    });

    if cancel {
        app.tools.cancel();
    }
    if let Some((ids, force)) = start {
        app.start_tool_install(&ids, force);
    }
}
