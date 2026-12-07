//! Runtime dependency management UI:
//! * Pre-launch missing-component modal (`Otomatik kur ve başlat` / `Yine de başlat` / `İptal`)
//! * Live download & install progress banner
//! * Tools > Utilities card listing Streamline, MFG Unlocker, D3D12 Agility, DLSS, and FSR

use crate::app::LarpLauncherApp;
use crate::deps::{self, RuntimeDep};
use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::theme::{
    VectorIcon, body_font, bold_font, card, mono_font, pal, primary_button, secondary_button,
    status_pill,
};
use egui::{Align2, Color32, CornerRadius, Margin, ScrollArea, Stroke, Ui, Vec2};

fn primary_btn_w(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_string(), bold_font(15.0), Color32::WHITE)
        .size()
        .x
        + 66.0
}

fn secondary_btn_w(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_string(), bold_font(13.0), pal::TEXT_PRIMARY)
        .size()
        .x
        + 58.0
}

/// Live progress banner shown on Dashboard and Tools while runtime components are installing.
pub fn show_deps_progress_banner(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if !app.deps.running {
        return;
    }
    card(ui, Some(pal::CYAN), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Çalışma zamanı bileşenleri kuruluyor…"))
                    .font(bold_font(13.5))
                    .color(pal::CYAN),
            );
            if app.deps.auto_launch_after.is_some() {
                status_pill(ui, tr("Kurulum bitince oyun başlayacak"), pal::MINT);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("İptal")).clicked() {
                    app.deps.cancel();
                }
                ui.label(
                    egui::RichText::new(&app.deps.detail)
                        .font(mono_font(11.0))
                        .color(pal::TEXT_SECONDARY),
                );
            });
        });
        ui.add_space(6.0);
        ui.add(
            egui::ProgressBar::new(app.deps.progress)
                .desired_height(8.0)
                .fill(pal::ACCENT)
                .animate(true),
        );
    });
}

/// Pre-launch modal shown when clicking Play / Preload while Streamline, MFG Unlocker,
/// or other enabled runtime DLLs are missing from `<larp_dir>\bin\`.
pub fn show_missing_deps_modal(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    let Some(prompt) = app.deps.launch_prompt.clone() else {
        return;
    };

    // Escape closes the modal
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.deps.launch_prompt = None;
        return;
    }

    // Dimmed modal backdrop
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("deps_modal_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(175));
        });

    let mut do_install_and_launch = false;
    let mut do_launch_anyway = false;
    let mut do_cancel = false;

    egui::Area::new(egui::Id::new("deps_missing_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(pal::BG_CARD)
                .stroke(Stroke::new(1.2, pal::BORDER_ACTIVE))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(20))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(165),
                })
                .show(ui, |ui| {
                    ui.set_width(580.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(tr("Eksik çalışma zamanı bileşenleri"))
                                .font(bold_font(17.0))
                                .color(pal::TEXT_PRIMARY),
                        );
                        status_pill(ui, tr("Başlatma öncesi kontrol"), pal::GOLD);
                    });

                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr(
                                "Seçili başlatma ayarlarınız için aşağıdaki bileşenler çalışma klasöründe bulunamadı. Launcher bunları resmî GitHub release paketlerinden otomatik kurup hemen oyunu başlatabilir.",
                            ))
                            .font(body_font(12.0))
                            .color(pal::TEXT_SECONDARY),
                        )
                        .wrap(),
                    );

                    ui.add_space(12.0);

                    for item in &prompt.missing {
                        egui::Frame::NONE
                            .fill(pal::BG_INPUT)
                            .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(558.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(item.dep.label())
                                            .font(bold_font(12.5))
                                            .color(pal::TEXT_PRIMARY),
                                    );
                                    status_pill(ui, item.dep.approx_size(), pal::CYAN);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(item.dep.source_repo())
                                                    .font(mono_font(10.5))
                                                    .color(pal::TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(tf!(
                                        "Eksik: {0}",
                                        item.missing_files.join(", ")
                                    ))
                                    .font(mono_font(10.8))
                                    .color(pal::GOLD),
                                );
                                ui.label(
                                    egui::RichText::new(tf!(
                                        "Hedef: {0}",
                                        item.target_dir.display()
                                    ))
                                    .font(mono_font(10.2))
                                    .color(pal::TEXT_MUTED),
                                );
                            });
                        ui.add_space(6.0);
                    }

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let install_lbl = tr("Otomatik kur ve başlat");
                        if primary_button(
                            ui,
                            install_lbl,
                            None,
                            Vec2::new(primary_btn_w(ui, install_lbl).max(210.0), 38.0),
                            pal::ACCENT,
                            Color32::WHITE,
                            VectorIcon::Download,
                            true,
                        )
                        .clicked()
                        {
                            do_install_and_launch = true;
                        }

                        let anyway_lbl = tr("Yine de başlat");
                        if secondary_button(
                            ui,
                            anyway_lbl,
                            Vec2::new(secondary_btn_w(ui, anyway_lbl).max(140.0), 38.0),
                            pal::GOLD,
                            VectorIcon::Play,
                            true,
                        )
                        .clicked()
                        {
                            do_launch_anyway = true;
                        }

                        let cancel_lbl = tr("İptal");
                        if secondary_button(
                            ui,
                            cancel_lbl,
                            Vec2::new(secondary_btn_w(ui, cancel_lbl).max(96.0), 38.0),
                            pal::TEXT_SECONDARY,
                            VectorIcon::Stop,
                            true,
                        )
                        .clicked()
                        {
                            do_cancel = true;
                        }
                    });
                });
        });

    if do_install_and_launch {
        let ids: Vec<RuntimeDep> = prompt.missing.iter().map(|c| c.dep).collect();
        app.start_deps_install(ids, Some(prompt.preload_only));
    } else if do_launch_anyway {
        app.deps.launch_prompt = None;
        app.launch_game_now(prompt.preload_only);
    } else if do_cancel {
        app.deps.launch_prompt = None;
    }
}

/// Full management card inside `Loglar ve araçlar > Araçlar ve disk` for checking & installing
/// Streamline, MFG Unlocker, D3D12 Agility SDK, DLSS, and FSR.
pub fn show_deps_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let checks = deps::detect_all(&app.config);
    let missing_required: Vec<RuntimeDep> = checks
        .iter()
        .filter(|c| c.required_by_config && !c.installed)
        .map(|c| c.dep)
        .collect();
    let missing_any: Vec<RuntimeDep> = checks
        .iter()
        .filter(|c| !c.installed)
        .map(|c| c.dep)
        .collect();

    let blocked = app.is_game_running() || app.is_building() || app.deps.running;
    let mut to_install: Option<Vec<RuntimeDep>> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Çalışma zamanı bileşenleri"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            if missing_required.is_empty() && missing_any.is_empty() {
                status_pill(ui, tr("Hepsi hazır"), pal::MINT);
            } else if !missing_required.is_empty() {
                status_pill(
                    ui,
                    &tf!("{0} zorunlu eksik", missing_required.len()),
                    pal::GOLD,
                );
            } else {
                status_pill(
                    ui,
                    &tf!("{0} opsiyonel eksik", missing_any.len()),
                    pal::TEXT_SECONDARY,
                );
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(
                    "Streamline FG, MFG Unlocker, D3D12 Agility, DLSS ve FSR dosyalarını çalışma klasöründe denetler; eksikleri resmî GitHub release paketlerinden otomatik indirip kurar. bin\\winmm.dll (Türkçe yama) dosyasına dokunulmaz.",
                ))
                .font(body_font(11.5))
                .color(pal::TEXT_SECONDARY),
            )
            .wrap(),
        );

        ui.add_space(10.0);

        for (i, item) in checks.iter().enumerate() {
            if i > 0 {
                ui.add_space(4.0);
                crate::theme::divider(ui);
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if item.installed {
                    status_pill(ui, tr("Hazır"), pal::MINT);
                } else if item.required_by_config {
                    status_pill(ui, tr("Gerekli"), pal::GOLD);
                } else {
                    status_pill(ui, tr("Eksik"), pal::TEXT_SECONDARY);
                }

                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(item.dep.label())
                                .font(bold_font(12.5))
                                .color(pal::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} • {}",
                                item.dep.approx_size(),
                                item.dep.source_repo()
                            ))
                            .font(mono_font(10.5))
                            .color(pal::TEXT_MUTED),
                        );
                    });
                    if item.installed {
                        let full = item.target_dir.to_string_lossy().to_string();
                        ui.label(
                            egui::RichText::new(super::short_path(&full, 62))
                                .font(mono_font(10.5))
                                .color(pal::TEXT_MUTED),
                        )
                        .on_hover_text(full);
                    } else {
                        ui.label(
                            egui::RichText::new(item.dep.why())
                                .font(body_font(11.0))
                                .color(pal::TEXT_SECONDARY),
                        );
                        ui.label(
                            egui::RichText::new(tf!(
                                "Eksik: {0}",
                                item.missing_files.join(", ")
                            ))
                            .font(mono_font(10.5))
                            .color(if item.required_by_config {
                                pal::GOLD
                            } else {
                                pal::TEXT_MUTED
                            }),
                        );
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if item.installed {
                        tr("Yeniden kur")
                    } else {
                        tr("Kur")
                    };
                    if ui
                        .add_enabled(!blocked, egui::Button::new(lbl))
                        .clicked()
                    {
                        to_install = Some(vec![item.dep]);
                    }
                });
            });
        }

        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            let batch_deps = if !missing_required.is_empty() {
                missing_required.clone()
            } else {
                missing_any.clone()
            };
            let batch_label = if !missing_required.is_empty() {
                tr("Gerekli eksikleri kur")
            } else if !missing_any.is_empty() {
                tr("Tüm eksikleri kur")
            } else {
                tr("Tüm bileşenler kurulu")
            };
            if primary_button(
                ui,
                batch_label,
                None,
                Vec2::new(primary_btn_w(ui, batch_label).max(200.0), 36.0),
                pal::ACCENT,
                Color32::WHITE,
                VectorIcon::Download,
                !blocked && !batch_deps.is_empty(),
            )
            .clicked()
            {
                to_install = Some(batch_deps);
            }

            if app.deps.running {
                if secondary_button(
                    ui,
                    tr("İptal"),
                    Vec2::new(100.0, 36.0),
                    pal::DANGER,
                    VectorIcon::Stop,
                    true,
                )
                .clicked()
                {
                    app.deps.cancel();
                }
                ui.spinner();
            }
        });

        if app.deps.running {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(&app.deps.detail)
                    .font(mono_font(11.0))
                    .color(pal::CYAN),
            );
            ui.add(
                egui::ProgressBar::new(app.deps.progress)
                    .desired_height(8.0)
                    .fill(pal::ACCENT)
                    .animate(true),
            );
        }

        if !app.deps.log.is_empty() {
            ui.add_space(8.0);
            egui::Frame::NONE
                .fill(pal::BG_CONSOLE)
                .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("deps_install_log")
                        .max_height(130.0)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for line in &app.deps.log {
                                let col = if line.starts_with("[HATA]") {
                                    pal::DANGER
                                } else if line.starts_with("Kuruldu:") || line.contains("doğrulandı") {
                                    pal::MINT
                                } else {
                                    pal::TEXT_SECONDARY
                                };
                                ui.label(
                                    egui::RichText::new(line)
                                        .font(mono_font(10.5))
                                        .color(col),
                                );
                            }
                        });
                });
        }
    });

    if let Some(list) = to_install {
        app.start_deps_install(list, None);
    }
}
