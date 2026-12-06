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
                    egui::RichText::new("Derleme ve güncelleme")
                        .font(display_font(22.0))
                        .color(pal::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Araç zincirini yenile").clicked() {
                        app.refresh_toolchain();
                    }
                    if ui.small_button("GitHub kontrol").clicked() {
                        app.check_github_updates();
                    }
                });
            });
            ui.label(
                egui::RichText::new(
                    "Release beklemeden gamingwithhomie/larp reposunun en son commitini derleyin. Sabit exe adı korunur, eski sürüm sol menüde arşivlenir.",
                )
                .font(body_font(12.0))
                .color(pal::TEXT_SECONDARY),
            );
            ui.add_space(10.0);

            // 1. Toolchain Health Card
            card(ui, Some(pal::CYAN), |ui| {
                ui.label(
                    egui::RichText::new("Araç zinciri")
                        .font(bold_font(14.5))
                        .color(pal::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                let tc = &app.toolchain;
                ui.horizontal_wrapped(|ui| {
                    status_pill(
                        ui,
                        &tc.git_version
                            .as_deref()
                            .map(|v| format!("Git: {v}"))
                            .unwrap_or_else(|| "Git bulunamadı".to_string()),
                        if tc.git_version.is_some() {
                            pal::MINT
                        } else {
                            pal::DANGER
                        },
                    );
                    status_pill(
                        ui,
                        &tc.cargo_version
                            .as_deref()
                            .map(|v| format!("Cargo: {v}"))
                            .unwrap_or_else(|| "Cargo bulunamadı".to_string()),
                        if tc.cargo_version.is_some() {
                            pal::MINT
                        } else {
                            pal::DANGER
                        },
                    );
                    status_pill(
                        ui,
                        if tc.dxc_path.is_some() {
                            "DXC hazır"
                        } else {
                            "DXC yok (Windows SDK)"
                        },
                        if tc.dxc_path.is_some() {
                            pal::MINT
                        } else {
                            pal::DANGER
                        },
                    );
                    status_pill(
                        ui,
                        if tc.vs_build_tools_found {
                            "VS C++ Build Tools hazır"
                        } else {
                            "VS C++ Build Tools eksik"
                        },
                        if tc.vs_build_tools_found {
                            pal::MINT
                        } else {
                            pal::GOLD
                        },
                    );
                });
                if let Some(ref dxc) = tc.dxc_path {
                    ui.add_space(4.0);
                    let mut info = format!("DXC: {}", dxc.display());
                    if let Some(ref rc) = tc.rustc_version {
                        info.push_str(&format!("  •  {rc}"));
                    }
                    if !tc.rustup_toolchains.is_empty() {
                        info.push_str(&format!(
                            "  •  Kurulu toolchain'ler: {}",
                            tc.rustup_toolchains.len()
                        ));
                    }
                    ui.label(
                        egui::RichText::new(info)
                            .font(mono_font(10.5))
                            .color(if tc.is_ready() {
                                pal::TEXT_MUTED
                            } else {
                                pal::GOLD
                            }),
                    );
                }
            });

            ui.add_space(10.0);

            // 2. Build Config & Repo Controls
            let mut changed = false;
            card(ui, Some(pal::PINK), |ui| {
                ui.label(
                    egui::RichText::new("Kaynak ve derleme ayarları")
                        .font(bold_font(14.5))
                        .color(pal::TEXT_PRIMARY),
                );
                ui.add_space(8.0);

                egui::Grid::new("build_settings_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("GitHub Repo URL:");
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
                            ui.label("API Slug:");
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

                        ui.label("Dal (Branch) & PR #:");
                        ui.horizontal(|ui| {
                            let branches: Vec<String> = app
                                .remote_status
                                .as_ref()
                                .map(|s| s.branches.clone())
                                .unwrap_or_else(|| {
                                    vec!["main".to_string(), "amd-test".to_string()]
                                });
                            egui::ComboBox::from_id_salt("build_branch_combo")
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

                            ui.label("PR # (opsiyonel):");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.pr_number)
                                        .desired_width(90.0)
                                        .hint_text("Örn: 1492"),
                                )
                                .on_hover_text(
                                    "Bir Pull Request numarası girerseniz dal yerine o PR kodu çekilip derlenir. Boş bırakılırsa seçili dal derlenir.",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label("Derleme Profili:");
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("build_profile_combo")
                                .selected_text(app.config.build.profile.label())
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
                        });
                        ui.end_row();

                        ui.label("Rust Toolchain:");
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
                                            "Otomatik (Repo rust-toolchain.toml)",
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
                                            "stable (RUSTUP_TOOLCHAIN=stable)",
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
                                            "Özel toolchain...",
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

                        ui.label("DXC & Paralel İş:");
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
                            ui.label("Özel DXC yolu:");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.build.dxc_path)
                                        .desired_width(240.0)
                                        .hint_text("Otomatik (Windows SDK)"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label("Yerel Kaynak Klasörü:");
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
                            if ui.button("Seç...").clicked() {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    app.config.paths.source_dir =
                                        dir.to_string_lossy().to_string();
                                    changed = true;
                                }
                            }
                            if ui.button("Aç").clicked() {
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
                            "Derlenen replacement shader'ları bin\\shader-replace klasörüne senkronize et",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut app.config.build.run_tests_before_build,
                            "Derlemeden önce cargo test --workspace çalıştır",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut app.config.build.auto_check_updates,
                            "Otomatik GitHub güncelleme kontrolü",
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
                            egui::RichText::new(format!(
                                "Pipeline koruması: yeni build her zaman '{}' adıyla kurulur, önceki sürüm SHA-256 doğrulaması ile '{}' klasörüne arşivlenir. Cargo target\\ klasörü korunduğu için sonraki güncellemeler saniyeler içinde derlenir.",
                                app.config.paths.active_exe_name,
                                app.config.paths.resolved_archive_dir().display()
                            ))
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
                            "Derlemeyi iptal et",
                            Vec2::new(220.0, 52.0),
                            pal::DANGER,
                            VectorIcon::Stop,
                            true,
                        )
                        .clicked()
                        {
                            app.cancel_build();
                        }
                    } else {
                        if primary_button(
                            ui,
                            "Çek, derle ve kur",
                            Some("Arşivle, sabit adla kur"),
                            Vec2::new(280.0, 52.0),
                            pal::ACCENT,
                            Color32::WHITE,
                            VectorIcon::Hammer,
                            !is_running,
                        )
                        .clicked()
                        {
                            app.start_build();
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
                        egui::RichText::new("Derleme çıktısı")
                            .font(bold_font(14.5))
                            .color(pal::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Temizle").clicked() {
                            app.build_logs.clear();
                        }
                        if ui.small_button("Kopyala").clicked() {
                            ui.ctx().copy_text(app.build_logs.join("\n"));
                            app.push_toast("Derleme logu panoya kopyalandı.", false);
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
                                            "Henüz derleme çıktısı yok. 'Çek, derle ve kur' butonuna bastığınızda git ve cargo çıktıları burada canlı akacaktır.",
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
    if t.starts_with("error") || t.starts_with("[HATA]") || t.contains("error[E") {
        pal::DANGER
    } else if t.starts_with("warning") || t.starts_with("[İPTAL]") {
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
