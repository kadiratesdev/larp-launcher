use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::app::{LarpLauncherApp, NavTab, SettingsSubTab};
use crate::config::ConsoleMode;
use crate::theme::{
    self, VectorIcon, body_font, bold_font, mono_font, primary_button,
    secondary_button, paint_status_header, status_pill, pal, card,
};
use egui::{Color32, CornerRadius, ScrollArea, Stroke, Ui, Vec2};

pub fn show_dashboard(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let time = ui.input(|i| i.time);
    let active_sha = app.active_short_sha();
    let active_exe = app.config.paths.active_exe_name.clone();
    let is_ayran = app.config.edition.is_ayran();
    let branch_label = if is_ayran {
        if app.config.ayran.installed_tag.is_empty() {
            tr("Kurulu değil").to_string()
        } else {
            app.config.ayran.installed_tag.clone()
        }
    } else if !app.config.build.pr_number.trim().is_empty() {
        format!("PR #{}", app.config.build.pr_number.trim())
    } else {
        app.config.build.branch.clone()
    };
    let commits_ahead = if is_ayran { None } else { app.commits_ahead() };
    let is_running = app.is_game_running();
    let is_building = app.is_building();

    let panel_h = ui.available_height();

    ScrollArea::vertical()
        .id_salt("dashboard_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 1. GTA 6 / Vice City Retro Hero Banner
            paint_status_header(
                ui,
                &active_sha,
                &active_exe,
                &branch_label,
                commits_ahead,
                is_running,
                is_building,
                time,
            );

            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(tf!("Bu oturum {0}. Diğer projenin klasörü ve ayarları kapalı.", app.config.edition.label()))
                    .font(body_font(12.0))
                    .color(pal::TEXT_MUTED),
            );
            ui.add_space(8.0);

            crate::ui::onboarding::quick_card(app, ui);
            crate::ui::larp_versions_view::dashboard_line(app, ui);
            crate::ui::extras_ui::dashboard_banners(app, ui);
            crate::ui::conflicts_ui::conflict_card(app, ui);

            // 2. Primary Action Strip (fills full available width cleanly)
            let strip_w = ui.available_width();
            let gap = 10.0;
            let (primary_w, build_w, secondary_w) = if strip_w >= 760.0 {
                let total = strip_w - gap * 3.0;
                let p = (total * 0.30).floor();
                let b = (total * 0.28).floor();
                (p, b, ((total - p - b) * 0.5).floor())
            } else {
                // Narrow: two buttons per row
                let w = ((strip_w - gap) * 0.5).floor();
                (w, w, w)
            };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                if is_running {
                    let elapsed = app.game_elapsed_display();
                    let sub = if app.game_input_ready {
                        tf!("Girdi Hazır • {0}", elapsed)
                    } else {
                        tf!("Pipeline Yükleniyor • {0}", elapsed)
                    };
                    let stop = primary_button(
                        ui,
                        tr("Oyunu durdur"),
                        Some(&sub),
                        Vec2::new(primary_w, 56.0),
                        pal::DANGER,
                        Color32::WHITE,
                        VectorIcon::Stop,
                        true,
                    );
                    crate::ui::tour::mark(ui, "play", stop.rect);
                    if stop.clicked() {
                        app.stop_game();
                    }
                } else {
                    let installed_ok = !is_ayran || app.config.paths.active_exe_path().is_file();
                    let can_play = !is_building && !app.deps.running && installed_ok;
                    let sub = if !installed_ok {
                        tr("Önce Larp-Ayran sürümünü kurun").to_string()
                    } else {
                        tf!("{0} • {1} FPS • {2}", app.config.launch.console_mode.short_label(), app.config.launch.frame_rate, if app.config.launch.mfg_unlocker {
                            "MFG"
                        } else {
                            "Standart"
                        })
                    };
                    let play = primary_button(
                        ui,
                        tr("Oyunu başlat"),
                        Some(&sub),
                        Vec2::new(primary_w, 56.0),
                        pal::ACCENT,
                        Color32::WHITE,
                        VectorIcon::Play,
                        can_play,
                    );
                    crate::ui::tour::mark(ui, "play", play.rect);
                    if play.clicked() {
                        app.launch_game(false);
                    }
                }

                if is_ayran {
                    crate::ui::ayran_view::dashboard_action_button(app, ui, build_w);
                } else if is_building {
                    if secondary_button(
                        ui,
                        tr("Derlemeyi iptal et"),
                        Vec2::new(build_w, 56.0),
                        pal::DANGER,
                        VectorIcon::Stop,
                        true,
                    )
                    .clicked()
                    {
                        crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_cancel_build());
                    }
                } else {
                    let (btn_title, btn_sub, c1, c2) = match commits_ahead {
                        Some(n) if n > 0 => (
                            tf!("Güncelle ve derle (+{0})", n),
                            tr("Yeni commitleri çek ve kur").to_string(),
                            pal::BG_RAISED,
                            pal::WARNING,
                        ),
                        _ => (
                            tr("Son sürümü derle").to_string(),
                            tf!("{0} dalından üret", branch_label),
                            pal::BG_RAISED,
                            pal::ACCENT,
                        ),
                    };
                    if primary_button(
                        ui,
                        &btn_title,
                        Some(&btn_sub),
                        Vec2::new(build_w, 56.0),
                        c1,
                        c2,
                        VectorIcon::Hammer,
                        !is_running,
                    )
                    .clicked()
                    {
                        crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_build(crate::confirm::ConfirmAction::Build { open_build_tab: true }));
                    }
                }

                if secondary_button(
                    ui,
                    tr("Pipeline Preload"),
                    Vec2::new(secondary_w, 56.0),
                    pal::TEXT_SECONDARY,
                    VectorIcon::Bolt,
                    !is_running && !is_building && !app.deps.running,
                )
                .on_hover_text(
                    tr("LARP_PRELOAD=1 ile shader/pipeline önbelleğini önceden derleyip çıkar."),
                )
                .clicked()
                {
                    crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_preload());
                }

                if is_ayran {
                    crate::ui::ayran_view::dashboard_check_button(app, ui, secondary_w);
                } else if secondary_button(
                    ui,
                    if app.checking_github {
                        tr("Kontrol…")
                    } else {
                        tr("GitHub kontrol")
                    },
                    Vec2::new(secondary_w, 56.0),
                    pal::VIOLET,
                    VectorIcon::Refresh,
                    !app.checking_github,
                )
                .clicked()
                {
                    app.check_github_updates();
                }
            });

            // Active Build Progress Banner on Dashboard
            if is_building {
                ui.add_space(10.0);
                card(ui, Some(pal::CYAN), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(app.build_phase.label())
                                .font(bold_font(13.0))
                                .color(pal::CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(tr("Derleme çıktısı →")).clicked() {
                                app.active_tab = NavTab::Build;
                            }
                            ui.label(
                                egui::RichText::new(&app.build_progress_detail)
                                    .font(mono_font(11.0))
                                    .color(pal::TEXT_SECONDARY),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    let bar = egui::ProgressBar::new(app.build_progress)
                        .desired_height(8.0)
                        .fill(pal::PINK)
                        .animate(true);
                    ui.add(bar);
                });
            }

            if app.deps.running {
                ui.add_space(10.0);
                crate::ui::deps_ui::show_deps_progress_banner(app, ui);
            }

            ui.add_space(12.0);

            // 3. Two-column main content with crisp 12px gutter and full-width cards
            let avail_w = ui.available_width();
            let header_used = if is_building || app.deps.running {
                276.0
            } else {
                204.0
            };
            let col_h = (panel_h - header_used).max(420.0);
            let col_gap = 12.0;
            if avail_w >= 720.0 {
                let left_w = ((avail_w - col_gap) * 0.52).floor();
                let right_w = (avail_w - col_gap - left_w).floor();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, col_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            show_quick_controls_and_log(app, ui, col_h);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, col_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            if is_ayran {
                                crate::ui::ayran_view::dashboard_card(app, ui, col_h);
                            } else {
                                show_upstream_commits_card(app, ui, col_h);
                            }
                        },
                    );
                });
            } else {
                show_quick_controls_and_log(app, ui, 420.0);
                ui.add_space(10.0);
                if is_ayran {
                    crate::ui::ayran_view::dashboard_card(app, ui, 420.0);
                } else {
                    show_upstream_commits_card(app, ui, 420.0);
                }
            }
        });
}

fn show_quick_controls_and_log(app: &mut LarpLauncherApp, ui: &mut Ui, target_col_h: f32) {
    // Quick Launch Parameters Card
    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Hızlı ayarlar"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if crate::ui::quick_help::all_params_button(ui).clicked() {
                    app.active_tab = NavTab::Settings;
                    app.settings_subtab = SettingsSubTab::ConsolePerf;
                }
                if crate::ui::quick_help::help_button(ui).clicked() {
                    app.quick_help.open = true;
                }
            });
        });

        ui.add_space(6.0);
        let mut changed = false;

        // Profile selector
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Profil"))
                    .font(bold_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            let current = app.config.active_profile_name.clone();
            let mut switch_to: Option<usize> = None;
            egui::ComboBox::from_id_salt("dash_profile_combo")
                .selected_text(&current)
                .width(230.0)
                .show_ui(ui, |ui| {
                    for (idx, prof) in app.config.profiles.iter().enumerate() {
                        if ui
                            .selectable_label(prof.name == current, &prof.name)
                            .clicked()
                        {
                            switch_to = Some(idx);
                        }
                    }
                })
                .response
                .on_hover_text(crate::ui::quick_help::tip("Profil"));
            if let Some(idx) = switch_to {
                app.apply_profile(idx);
            }
        });

        ui.add_space(6.0);

        // Console Mode & FPS quick buttons
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Konsol"))
                    .font(bold_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            if ui
                .selectable_label(
                    app.config.launch.console_mode == ConsoleMode::SeriesS,
                    tr("Series S"),
                )
                .on_hover_text(crate::ui::quick_help::tip("Konsol: Series S / Series X"))
                .clicked()
            {
                app.config.launch.console_mode = ConsoleMode::SeriesS;
                changed = true;
            }
            if ui
                .selectable_label(
                    app.config.launch.console_mode == ConsoleMode::SeriesX,
                    tr("Series X"),
                )
                .on_hover_text(crate::ui::quick_help::tip("Konsol: Series S / Series X"))
                .clicked()
            {
                app.config.launch.console_mode = ConsoleMode::SeriesX;
                changed = true;
            }

            if ui.max_rect().right() - ui.cursor().left() < 200.0 {
                ui.end_row();
            } else {
                ui.separator();
            }
            ui.label(
                egui::RichText::new("FPS")
                    .font(bold_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            for fps in ["30", "40", "60"] {
                if ui
                    .selectable_label(app.config.launch.frame_rate == fps, fps)
                    .on_hover_text(crate::ui::quick_help::tip("FPS: 30 / 40 / 60"))
                    .clicked()
                {
                    app.config.launch.frame_rate = fps.to_string();
                    changed = true;
                }
            }
        });

        ui.add_space(6.0);

        // Key quick switches matching GTA6 - CNF-Larp MFG.cmd
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut app.config.launch.mfg_unlocker, tr("MFG Unlocker"))
                .on_hover_text(crate::ui::quick_help::tip("MFG Unlocker"))
                .changed()
            {
                changed = true;
            }
            {
                // The tick follows the real install state: uninstalled or disabled TrueKeys shows
                // an unticked, greyed checkbox (the stored preference is kept for when it returns).
                let pres = crate::mod_manage::presence(&app.config.paths, crate::mod_manage::ReadyMod::TrueKeys);
                let blocker = crate::mod_manage::truekeys_tick_blocker(pres);
                let mut shown = crate::mod_manage::truekeys_tick_effective(app.config.launch.truekeys, pres);
                let r = ui.add_enabled(blocker.is_none(), egui::Checkbox::new(&mut shown, tr("TrueKeys")));
                if let Some(why) = blocker {
                    r.on_disabled_hover_text(tr(why));
                } else if r.changed() {
                    app.config.launch.truekeys = shown;
                    changed = true;
                }
            }
            let mut use_streamline = app
                .config
                .launch
                .fg_backend
                .eq_ignore_ascii_case("streamline");
            if ui
                .checkbox(&mut use_streamline, tr("Streamline FG"))
                .on_hover_text(crate::ui::quick_help::tip("Streamline FG"))
                .changed()
            {
                app.config.launch.fg_backend = if use_streamline {
                    "streamline".to_string()
                } else {
                    "ngx".to_string()
                };
                changed = true;
            }
            if ui
                .checkbox(&mut app.config.launch.d3d12_dred, tr("D3D12 DRED"))
                .on_hover_text(crate::ui::quick_help::tip("D3D12 DRED"))
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut app.config.launch.skip_intro_arg, tr("İntro Atla"))
                .on_hover_text(crate::ui::quick_help::tip("İntro Atla"))
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut app.config.launch.perf_overlay, tr("F9 Perf Panel"))
                .on_hover_text(crate::ui::quick_help::tip("F9 Perf Panel"))
                .changed()
            {
                changed = true;
            }
            let mut tr_host = app
                .config
                .launch
                .host_name
                .eq_ignore_ascii_case("victory.exe");
            if ui
                .checkbox(&mut tr_host, tr("TR Yama (victory.exe)"))
                .on_hover_text(crate::ui::quick_help::tip("TR Yama (victory.exe)"))
                .changed()
            {
                app.config.launch.host_name = if tr_host {
                    "victory.exe".to_string()
                } else {
                    String::new()
                };
                changed = true;
            }
        });

        if changed {
            app.save_config();
        }

        ui.add_space(8.0);

        // Directory & Runtime Readiness Strip (real DLL checks for Streamline / MFG / D3D12)
        let larp_ok = app.config.paths.larp_path().is_dir();
        let game_ok = app.config.paths.game_exe_path().is_file();
        let exe_ok = app.config.paths.active_exe_path().is_file();
        let shader_ok = app.config.paths.resolved_shader_replace_dir().is_dir();
        let sl_chk = crate::deps::check_dep(crate::deps::RuntimeDep::Streamline, &app.config);
        let mfg_chk = crate::deps::check_dep(crate::deps::RuntimeDep::MfgUnlocker, &app.config);
        let d3d_chk = crate::deps::check_dep(crate::deps::RuntimeDep::CoreRuntime, &app.config);
        let req_missing = crate::deps::required_missing(&app.config);
        let mut quick_install_missing = false;

        ui.horizontal_wrapped(|ui| {
            status_pill(
                ui,
                if larp_ok { tr("Larp dizini OK") } else { tr("Larp dizini eksik") },
                if larp_ok { pal::MINT } else { pal::DANGER },
            );
            status_pill(
                ui,
                if game_ok { tr("Oyun exe OK") } else { tr("Oyun dizini eksik") },
                if game_ok { pal::MINT } else { pal::DANGER },
            );
            status_pill(
                ui,
                if exe_ok {
                    tr("Aktif exe hazır")
                } else {
                    tr("Exe yok → derle")
                },
                if exe_ok { pal::SUCCESS } else { pal::GOLD },
            );
            status_pill(
                ui,
                if shader_ok { tr("Shader-replace OK") } else { tr("Shader-replace yok") },
                if shader_ok { pal::MINT } else { pal::GOLD },
            );
            status_pill(
                ui,
                if sl_chk.installed {
                    tr("Streamline OK")
                } else if sl_chk.required_by_config {
                    tr("Streamline eksik")
                } else {
                    tr("Streamline yok")
                },
                if sl_chk.installed {
                    pal::SUCCESS
                } else if sl_chk.required_by_config {
                    pal::GOLD
                } else {
                    pal::TEXT_MUTED
                },
            );
            if mfg_chk.required_by_config || mfg_chk.installed {
                status_pill(
                    ui,
                    if mfg_chk.installed {
                        tr("MFG OK")
                    } else {
                        tr("MFG eksik")
                    },
                    if mfg_chk.installed { pal::SUCCESS } else { pal::GOLD },
                );
            }
            if !d3d_chk.installed && d3d_chk.required_by_config {
                status_pill(ui, tr("D3D12 eksik"), pal::GOLD);
            }
            if !req_missing.is_empty() && !app.deps.running && !app.is_game_running() && !app.is_building() {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr("Eksikleri kur"))
                                .font(bold_font(11.0))
                                .color(pal::CYAN),
                        )
                        .small(),
                    )
                    .on_hover_text(tr("Eksik Streamline / MFG / D3D12 bileşenlerini otomatik indirip kurar."))
                    .clicked()
                {
                    quick_install_missing = true;
                }
            }
        });
        if quick_install_missing {
            let ids = req_missing.into_iter().map(|c| c.dep).collect();
            app.start_deps_install(ids, None);
        }
    });

    ui.add_space(10.0);

    // Live Game Log Tail Card
    card(ui, Some(pal::CYAN), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Oturum logu"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Tüm loglar →")).clicked() {
                    app.active_tab = NavTab::Tools;
                }
                if ui.small_button(tr("Temizle")).clicked() {
                    app.game_logs.clear();
                }
                if let Some(code) = app.last_game_exit_code {
                    let col = if code == 0 { pal::MINT } else { pal::GOLD };
                    status_pill(ui, &tf!("Çıkış kodu {0}", code), col);
                }
            });
        });
        ui.add_space(6.0);

        let log_h = (target_col_h - 400.0).max(165.0);
        let box_inner_w = (ui.available_width() - 18.0).max(120.0);
        egui::Frame::NONE
            .fill(pal::BG_CONSOLE)
            .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(box_inner_w);
                ScrollArea::vertical()
                    .id_salt("dash_game_log_scroll")
                    .max_height(log_h)
                    .min_scrolled_height(log_h)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width((box_inner_w - 10.0).max(100.0));
                        if app.game_logs.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    tr("Oyun başlatıldığında stdout/stderr çıktısı burada canlı akar ve logs\\play-mfg.log dosyasına kaydedilir."),
                                )
                                .font(mono_font(11.0))
                                .color(pal::TEXT_MUTED),
                            );
                        } else {
                            let start = app.game_logs.len().saturating_sub(250);
                            for line in &app.game_logs[start..] {
                                let col = log_line_color(line);
                                ui.label(
                                    egui::RichText::new(line)
                                        .font(mono_font(10.8))
                                        .color(col),
                                );
                            }
                        }
                    });
            });
    });
}

fn show_upstream_commits_card(app: &mut LarpLauncherApp, ui: &mut Ui, target_col_h: f32) {
    card(ui, Some(pal::GOLD), |ui| {
        ui.set_min_height((target_col_h - 32.0).max(320.0));
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Son commitler"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(ref st) = app.remote_status {
                    ui.label(
                        egui::RichText::new(tf!("Son kontrol: {0}", st.checked_at))
                            .font(body_font(10.5))
                            .color(pal::TEXT_MUTED),
                    );
                }
            });
        });

        ui.add_space(4.0);

        if let Some(ref err) = app.remote_error {
            let (txt, col) = if app.remote_rate_limited {
                (err.clone(), pal::GOLD)
            } else {
                (tf!("GitHub kontrol hatası: {0}", err), pal::DANGER)
            };
            ui.add(
                egui::Label::new(egui::RichText::new(txt).font(body_font(11.5)).color(col))
                    .wrap(),
            );
            ui.add_space(6.0);
        }

        if let Some(ref st) = app.remote_status {
            // Release vs Live HEAD comparison strip
            ui.horizontal_wrapped(|ui| {
                if let Some(ref rel) = st.latest_release_tag {
                    let rel_text = if let Some(ref dt) = st.latest_release_date {
                        tf!("Son release {0} · {1}", rel, dt)
                    } else {
                        tf!("Son release {0}", rel)
                    };
                    status_pill(ui, &rel_text, pal::VIOLET);
                }
                if let Some(head) = st.latest_commits.first() {
                    status_pill(
                        ui,
                        &tf!("{0} HEAD {1}", st.branch, head.short_sha),
                        pal::NEUTRAL,
                    );
                }
                if let Some(n) = app.commits_ahead() {
                    if n == 0 {
                        status_pill(ui, tr("En güncel sürüm kurulu"), pal::MINT);
                    } else {
                        status_pill(ui, &tf!("{0} yeni commit bekliyor", n), pal::GOLD);
                    }
                }
            });

            ui.add_space(8.0);

            let active_sha = app.active_commit_sha();
            let mut found_active = false;

            let list_h = (target_col_h - 130.0).max(260.0);
            let card_inner_w = (ui.available_width() - 12.0).max(120.0);

            ScrollArea::vertical()
                .id_salt("dash_commits_scroll")
                .max_height(list_h)
                .min_scrolled_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(card_inner_w);
                    for commit in &st.latest_commits {
                        let is_active_commit = !active_sha.is_empty()
                            && (commit.sha.eq_ignore_ascii_case(&active_sha)
                                || commit.short_sha.eq_ignore_ascii_case(&active_sha));
                        if is_active_commit {
                            found_active = true;
                        }
                        let is_new = !active_sha.is_empty() && !found_active;

                        let stroke_col = if is_active_commit {
                            pal::with_alpha(pal::SUCCESS, 120)
                        } else if is_new {
                            pal::with_alpha(pal::GOLD, 70)
                        } else {
                            pal::BORDER_SUBTLE
                        };

                        egui::Frame::NONE
                            .fill(if is_active_commit {
                                pal::with_alpha(pal::SUCCESS, 12)
                            } else {
                                pal::BG_INPUT
                            })
                            .stroke(Stroke::new(1.0, stroke_col))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width((card_inner_w - 20.0).max(100.0));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&commit.short_sha)
                                            .font(mono_font(11.5))
                                            .color(if is_active_commit {
                                                pal::MINT
                                            } else {
                                                pal::TEXT_SECONDARY
                                            }),
                                    );
                                    if is_active_commit {
                                        theme::status_pill(ui, tr("Kurulu"), pal::MINT);
                                    } else if is_new {
                                        theme::status_pill(ui, tr("Yeni"), pal::GOLD);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !commit.html_url.is_empty()
                                                && ui
                                                    .small_button("GitHub")
                                                    .on_hover_text(tr("Commit sayfasını tarayıcıda aç"))
                                                    .clicked()
                                            {
                                                let _ = open::that(&commit.html_url);
                                            }
                                            ui.label(
                                                egui::RichText::new(&commit.date_display)
                                                    .font(body_font(10.0))
                                                    .color(pal::TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(&commit.message)
                                        .font(body_font(11.5))
                                        .color(pal::TEXT_PRIMARY),
                                );
                                ui.label(
                                    egui::RichText::new(tf!("yazar: {0}", commit.author))
                                        .font(body_font(10.0))
                                        .color(pal::TEXT_MUTED),
                                );
                            });
                        ui.add_space(5.0);
                    }
                });
        } else if app.checking_github {
            ui.label(
                egui::RichText::new(tr("GitHub commit geçmişi yükleniyor…"))
                    .font(body_font(12.0))
                    .color(pal::CYAN),
            );
        } else {
            ui.label(
                egui::RichText::new(tr("Commit listesini görmek için 'GitHub kontrol' butonunu kullanın."))
                    .font(body_font(12.0))
                    .color(pal::TEXT_MUTED),
            );
        }
    });
}

fn log_line_color(line: &str) -> Color32 {
    let lc = line.to_ascii_lowercase();
    if lc.contains("error") || lc.contains("fatal") || lc.contains("panic") || lc.contains("0x887a0005") {
        pal::DANGER
    } else if lc.contains("warn") {
        pal::GOLD
    } else if lc.contains("every queued one is made") || lc.contains("===") {
        pal::MINT
    } else if lc.contains("pipeline") || lc.contains("shader") || lc.contains("streamline") {
        pal::CYAN
    } else {
        pal::TEXT_SECONDARY
    }
}
