use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::archive::format_bytes;
use crate::app::{LarpLauncherApp, NavTab};
use crate::theme::{self, VectorIcon, body_font, bold_font, mono_font, paint_icon, pal};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2};

pub fn show_sidebar(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    egui::SidePanel::left("vice_sidebar")
        .resizable(false)
        .exact_width(284.0)
        .min_width(284.0)
        .max_width(284.0)
        .frame(egui::Frame::NONE.fill(pal::BG_SIDEBAR))
        .show(ctx, |ui| {
            ui.set_max_width(284.0);
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [panel_rect.right_top(), panel_rect.right_bottom()],
                Stroke::new(1.0, pal::BORDER_SUBTLE),
            );

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(
                    egui::RichText::new(app.config.edition.label())
                        .font(bold_font(12.0))
                        .color(pal::ACCENT),
                );
            });
            ui.add_space(8.0);

            // 2. Navigation
            let updates_ahead = app.commits_ahead();
            let nav_items: [(NavTab, &str, VectorIcon, Option<String>); 7] = [
                (NavTab::Dashboard, tr("Ana ekran"), VectorIcon::Play, None),
                (
                    NavTab::Build,
                    tr("Derleme"),
                    VectorIcon::Hammer,
                    updates_ahead
                        .filter(|&n| n > 0)
                        .map(|n| format!("+{n}")),
                ),
                (NavTab::Settings, tr("Parametreler"), VectorIcon::Sliders, None),
                (
                    NavTab::Mods,
                    tr("Modlar"),
                    VectorIcon::Folder,
                    app.mods
                        .report
                        .as_ref()
                        .map(|r| r.active_count())
                        .filter(|&n| n > 0)
                        .map(|n| n.to_string()),
                ),
                (
                    NavTab::LarpVersions,
                    tr("Oyun sürümleri"),
                    VectorIcon::Archive,
                    match &app.larp_versions.active {
                        Some(crate::larp_versions::Active::Release(t)) => Some(t.clone()),
                        _ => None,
                    },
                ),
                (NavTab::Tools, tr("Loglar ve araçlar"), VectorIcon::Terminal, None),
                (
                    NavTab::Versions,
                    tr("Sürümler"),
                    VectorIcon::Download,
                    (app.versions.update_available()
                        || matches!(app.update.phase, crate::updater::UpdatePhase::Ready(_)))
                    .then(|| "!".to_string()),
                ),
            ];

            ui.spacing_mut().item_spacing.y = 2.0;
            let ayran = app.config.edition.is_ayran();
            for (tab, label, icon, badge) in nav_items {
                if app.config.edition.is_neo() && tab == NavTab::Mods {
                    continue;
                }
                // Larp-Ayran is release-only: no build page and no larpcity/larp version manager.
                if ayran && tab == NavTab::LarpVersions {
                    continue;
                }
                let (label, icon, badge) = if ayran && tab == NavTab::Build {
                    (tr("Sürüm takibi"), VectorIcon::Download, crate::ui::ayran_view::nav_badge(app))
                } else {
                    (label, icon, badge)
                };
                let label = if app.config.edition.is_neo() && tab == NavTab::LarpVersions {
                    tr("Neo klasörü")
                } else {
                    label
                };
                let selected = app.active_tab == tab;
                let nav = sidebar_nav_button(ui, label, icon, selected, badge.as_deref());
                let tour_key = match tab {
                    NavTab::Mods => Some("nav:mods"),
                    NavTab::Settings => Some("nav:settings"),
                    NavTab::Build => Some("nav:build"),
                    _ => None,
                };
                if let Some(k) = tour_key {
                    crate::ui::tour::mark(ui, k, nav.rect);
                }
                if nav.clicked() {
                    app.active_tab = tab;
                }
            }
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.allocate_ui(Vec2::new(248.0, 1.0), |ui| {
                    theme::divider(ui);
                });
            });
            ui.add_space(14.0);

            // 3. Version archive
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                theme::overline(ui, tr("SÜRÜM ARŞİVİ"));
                ui.label(
                    egui::RichText::new(format!("{}", app.archive_manifest.entries.len()))
                        .font(bold_font(10.5))
                        .color(pal::TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(16.0);
                    if small_icon_btn(ui, VectorIcon::Refresh, pal::TEXT_SECONDARY, tr("Arşivi yenile"))
                        .clicked()
                    {
                        app.refresh_archive_state();
                    }
                });
            });

            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(
                    egui::RichText::new(tf!("Sabit ad: {0} · pipeline korunur", app.config.paths.active_exe_name))
                    .font(body_font(11.0))
                    .color(pal::TEXT_MUTED),
                );
            });

            if app.archive_manifest.entries.len() > 3 {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.archive_filter)
                            .desired_width(248.0)
                            .hint_text(tr("Commit, dal veya etiket ara…")),
                    );
                });
            }

            ui.add_space(6.0);

            // Scrollable Archive List filling remainder of sidebar
            let active_id = app.active_binary.matched_archive_id.clone();
            let active_exists = app.active_binary.exists;
            let can_switch = !app.is_game_running() && !app.is_building();
            let archive_entries = app.archive_manifest.entries.clone();
            let filter_lc = app.archive_filter.trim().to_ascii_lowercase();

            // Actions collected to mutate safely after UI loop
            let mut restore_id: Option<String> = None;
            let mut delete_id: Option<String> = None;
            let mut toggle_pin_id: Option<String> = None;
            let mut start_edit_label: Option<(String, String)> = None;
            let mut save_label: Option<(String, String)> = None;
            let mut cancel_label = false;
            let mut snapshot_active_now = false;
            let mut open_tools_import = false;

            ScrollArea::vertical()
                .id_salt("sidebar_archive_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(276.0);

                    // If current active binary is untracked in archive, offer instant snapshot card
                    if active_exists && active_id.is_none() {
                        egui::Frame::NONE
                            .outer_margin(egui::Margin::symmetric(14, 0))
                            .fill(pal::with_alpha(pal::WARNING, 14))
                            .stroke(Stroke::new(1.0, pal::with_alpha(pal::WARNING, 70)))
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(236.0);
                                ui.label(
                                    egui::RichText::new(tr("Mevcut aktif exe henüz arşivde değil"))
                                        .font(bold_font(11.0))
                                        .color(pal::GOLD),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} ({})",
                                        app.config.paths.active_exe_name,
                                        format_bytes(app.active_binary.size_bytes)
                                    ))
                                    .font(mono_font(10.0))
                                    .color(pal::TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                                if ui.small_button(tr("Şimdi arşive kaydet")).clicked() {
                                    snapshot_active_now = true;
                                }
                            });
                        ui.add_space(6.0);
                    }

                    if archive_entries.is_empty() {
                        egui::Frame::NONE
                            .outer_margin(egui::Margin::symmetric(14, 0))
                            .fill(pal::BG_CARD)
                            .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(232.0);
                                ui.label(
                                    egui::RichText::new(tr("Henüz arşivlenmiş sürüm yok"))
                                        .font(bold_font(12.0))
                                        .color(pal::TEXT_PRIMARY),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(
                                        tr("Yeni derleme yaptığınızda önceki sürümler otomatik burada arşivlenir. Tek tıkla geri dönebilirsiniz."),
                                    )
                                    .font(body_font(11.0))
                                    .color(pal::TEXT_MUTED),
                                );
                                if !app.legacy_backups.is_empty() {
                                    ui.add_space(8.0);
                                    if ui
                                        .button(tf!("{0} eski yedek bulundu · aktar", app.legacy_backups.len()))
                                        .clicked()
                                    {
                                        open_tools_import = true;
                                    }
                                }
                            });
                    } else {
                        for entry in &archive_entries {
                            if !filter_lc.is_empty() {
                                let hay = format!(
                                    "{} {} {} {}",
                                    entry.short_sha,
                                    entry.branch,
                                    entry.commit_message,
                                    entry.label
                                )
                                .to_ascii_lowercase();
                                if !hay.contains(&filter_lc) {
                                    continue;
                                }
                            }

                            let is_active = active_id.as_deref() == Some(entry.id.as_str());
                            let is_editing =
                                app.editing_archive_id.as_deref() == Some(entry.id.as_str());

                            let card_fill = if is_active {
                                pal::BG_RAISED
                            } else {
                                pal::BG_CARD
                            };
                            let card_stroke = if is_active {
                                Stroke::new(1.0, pal::with_alpha(pal::ACCENT, 150))
                            } else if entry.pinned {
                                Stroke::new(1.0, pal::with_alpha(pal::WARNING, 80))
                            } else {
                                Stroke::new(1.0, pal::BORDER_SUBTLE)
                            };

                            egui::Frame::NONE
                                .outer_margin(egui::Margin::symmetric(14, 0))
                                .fill(card_fill)
                                .stroke(card_stroke)
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(236.0);
                                    // Top row: SHA + branch + Active pill
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(&entry.short_sha)
                                                .font(mono_font(12.0))
                                                .color(pal::TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            egui::RichText::new(&entry.branch)
                                                .font(bold_font(10.0))
                                                .color(pal::TEXT_MUTED),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if is_active {
                                                    theme::status_pill(ui, tr("Aktif"), pal::ACCENT);
                                                } else if entry.pinned {
                                                    theme::status_pill(ui, tr("Sabit"), pal::WARNING);
                                                }
                                            },
                                        );
                                    });

                                    // Label or commit message
                                    if is_editing {
                                        ui.add_space(3.0);
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut app.editing_archive_label,
                                            )
                                            .desired_width(226.0)
                                            .hint_text(tr("Özel etiket yazın...")),
                                        );
                                        ui.horizontal(|ui| {
                                            if ui.small_button(tr("Kaydet")).clicked() {
                                                save_label = Some((
                                                    entry.id.clone(),
                                                    app.editing_archive_label.clone(),
                                                ));
                                            }
                                            if ui.small_button(tr("İptal")).clicked() {
                                                cancel_label = true;
                                            }
                                        });
                                    } else {
                                        if !entry.label.trim().is_empty() {
                                            ui.label(
                                                egui::RichText::new(&entry.label)
                                                    .font(bold_font(11.0))
                                                    .color(pal::TEXT_PRIMARY),
                                            );
                                        }
                                        let msg = truncate_str(&entry.commit_message, 46);
                                        ui.label(
                                            egui::RichText::new(msg)
                                                .font(body_font(10.5))
                                                .color(pal::TEXT_SECONDARY),
                                        );
                                    }

                                    // Meta row: date & size
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} • {} • {}",
                                            entry.built_at,
                                            format_bytes(entry.size_bytes),
                                            entry.profile
                                        ))
                                        .font(body_font(10.5))
                                        .color(pal::TEXT_MUTED),
                                    );

                                    // Action buttons row
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if !is_active {
                                            let btn = ui.add_enabled(
                                                can_switch,
                                                egui::Button::new(
                                                    egui::RichText::new(tr("Aktif yap"))
                                                        .font(bold_font(11.0))
                                                        .color(pal::TEXT_PRIMARY),
                                                )
                                                .fill(pal::BG_CARD_HOVER)
                                                .stroke(Stroke::new(1.0, pal::BORDER_ACTIVE))
                                                .corner_radius(CornerRadius::same(6)),
                                            );
                                            if btn
                                                .on_hover_text(
                                                    tr("Bu sürümü aynı exe adıyla aktif eder (pipeline cache korunur)"),
                                                )
                                                .clicked()
                                            {
                                                restore_id = Some(entry.id.clone());
                                            }
                                        } else {
                                            ui.label(
                                                egui::RichText::new(tr("Şu an kurulu"))
                                                    .font(bold_font(11.0))
                                                    .color(pal::SUCCESS),
                                            );
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !is_active && !entry.pinned {
                                                    if small_icon_btn(
                                                        ui,
                                                        VectorIcon::Trash,
                                                        pal::DANGER,
                                                        tr("Arşivden sil"),
                                                    )
                                                    .clicked()
                                                    {
                                                        delete_id = Some(entry.id.clone());
                                                    }
                                                }
                                                if small_icon_btn(
                                                    ui,
                                                    VectorIcon::Pin,
                                                    if entry.pinned {
                                                        pal::GOLD
                                                    } else {
                                                        pal::TEXT_MUTED
                                                    },
                                                    if entry.pinned {
                                                        tr("Sabitlemeyi kaldır")
                                                    } else {
                                                        tr("Sabitle (silinmeye karşı koru)")
                                                    },
                                                )
                                                .clicked()
                                                {
                                                    toggle_pin_id = Some(entry.id.clone());
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(tr("Not"))
                                                                .font(body_font(10.0))
                                                                .color(pal::TEXT_SECONDARY),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .on_hover_text(tr("Etiket / not düzenle"))
                                                    .clicked()
                                                {
                                                    start_edit_label = Some((
                                                        entry.id.clone(),
                                                        entry.label.clone(),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    }
                    ui.add_space(10.0);
                });

            // Apply deferred archive actions
            if snapshot_active_now {
                app.snapshot_current_active();
            }
            if open_tools_import {
                app.active_tab = NavTab::Tools;
            }
            if let Some(id) = restore_id {
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_restore_archive(id));
            }
            if let Some(id) = delete_id {
                crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_delete_archive(id));
            }
            if let Some(id) = toggle_pin_id {
                app.toggle_archive_pin(&id);
            }
            if let Some((id, current_label)) = start_edit_label {
                app.editing_archive_id = Some(id);
                app.editing_archive_label = current_label;
            }
            if let Some((id, new_label)) = save_label {
                app.update_archive_label(&id, new_label);
                app.editing_archive_id = None;
            }
            if cancel_label {
                app.editing_archive_id = None;
            }
        });
}

fn sidebar_nav_button(
    ui: &mut Ui,
    label: &str,
    icon: VectorIcon,
    selected: bool,
    badge: Option<&str>,
) -> egui::Response {
    let desired = Vec2::new(256.0, 36.0);
    let mut response_opt = None;
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
        let painter = ui.painter();

        let bg = if selected {
            pal::BG_RAISED
        } else if response.hovered() {
            pal::BG_CARD
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::same(8), bg);
        if selected {
            let bar = Rect::from_min_max(
                Pos2::new(rect.left(), rect.top() + 9.0),
                Pos2::new(rect.left() + 3.0, rect.bottom() - 9.0),
            );
            painter.rect_filled(bar, CornerRadius::same(2), pal::ACCENT);
        }

        let icon_col = if selected {
            pal::ACCENT
        } else if response.hovered() {
            pal::TEXT_SECONDARY
        } else {
            pal::TEXT_MUTED
        };
        let text_col = if selected {
            pal::TEXT_PRIMARY
        } else if response.hovered() {
            pal::TEXT_BODY
        } else {
            pal::TEXT_SECONDARY
        };

        paint_icon(
            painter,
            Pos2::new(rect.left() + 22.0, rect.center().y),
            15.0,
            icon,
            icon_col,
        );
        painter.text(
            Pos2::new(rect.left() + 42.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            if selected { bold_font(13.5) } else { body_font(13.5) },
            text_col,
        );

        if let Some(b) = badge {
            let g = painter.layout_no_wrap(b.to_string(), bold_font(10.5), Color32::WHITE);
            let bw = g.size().x + 12.0;
            let brect = Rect::from_min_size(
                Pos2::new(rect.right() - bw - 10.0, rect.center().y - 9.0),
                Vec2::new(bw, 18.0),
            );
            painter.rect_filled(brect, CornerRadius::same(9), pal::ACCENT);
            painter.galley(
                Pos2::new(brect.left() + 6.0, brect.center().y - g.size().y * 0.5),
                g,
                Color32::WHITE,
            );
        }

        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        response_opt = Some(response);
    });
    response_opt.unwrap()
}

fn small_icon_btn(ui: &mut Ui, icon: VectorIcon, color: Color32, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(5),
            pal::with_alpha(color, 35),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_icon(ui.painter(), rect.center(), 13.0, icon, color);
    resp.on_hover_text(tooltip)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
