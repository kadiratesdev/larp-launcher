//! Build-tab Turkish patch banner: shows whether the local source has the patch-compatible call
//! order (PR #1751) and whether the Turkish patch (emretascii/gta6-tr-yama) is installed in the
//! active project. Installing is done on the "Türkçe yama" tab (Tools) or the Modlar page.

use crate::app::{LarpLauncherApp, NavTab, ToolsSubTab};
use crate::i18n::tr;
use crate::patch;
use crate::theme::{body_font, card, pal, status_pill};
use egui::Ui;

fn muted(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(body_font(11.5)).color(pal::TEXT_SECONDARY)).wrap(),
    );
}

/// Build-tab Turkish patch banner.
pub fn show_build_warning(app: &mut LarpLauncherApp, ui: &mut Ui) {
    app.patch.ensure_source_fix(app.config.paths.source_path());
    let ts = crate::tr_yama::status(&app.config.paths);
    let installed = ts.new_patch() || ts.other_patch();

    let mut go_tools_patch = false;

    let accent = match app.patch.source_fix {
        patch::SourceFix::Present => Some(pal::MINT),
        patch::SourceFix::Missing if installed => Some(pal::GOLD),
        _ => Some(pal::PINK),
    };

    card(ui, accent, |ui| {
        ui.horizontal_wrapped(|ui| {
            match app.patch.source_fix {
                patch::SourceFix::Present => {
                    status_pill(ui, tr("Yama uyumlu kaynak"), pal::MINT);
                }
                patch::SourceFix::Missing if installed => {
                    status_pill(ui, tr("Türkçe yama ve derleme sırası"), pal::GOLD);
                }
                _ => {
                    status_pill(ui, tr("Türkçe yama"), pal::PINK);
                }
            }

            if installed {
                status_pill(ui, tr("Türkçe yama kurulu"), pal::MINT);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Yama sekmesi ->")).clicked() {
                    go_tools_patch = true;
                }
            });
        });

        ui.add_space(5.0);
        match app.patch.source_fix {
            patch::SourceFix::Present => {
                muted(
                    ui,
                    tr("host_name::apply, NVIDIA sorgusundan önce çalışıyor (PR #1751). Türkçe yama Modlar sayfasından veya Yama sekmesinden kurulur."),
                );
            }
            patch::SourceFix::Missing if installed => {
                muted(
                    ui,
                    tr("winmm.dll, adı DllMain'de bir kez okur ve yalnızca victory.exe görürse açılır. Larp'ta host_name::apply, NVIDIA sorgusundan (menu_choices) önce çalışmalıdır. Bu düzeltme 7 Aralık 2026'dan itibaren main'dedir (larpcity/larp#1751). Yerel kaynağınızda henüz yok; Derle ile main'i çekip kurun, aksi halde yama sessiz kalabilir (tr_yama.log güncellenmez)."),
                );
                ui.add_space(2.0);
                if ui.link(tr("PR #1751'i aç")).clicked() {
                    let _ = open::that(patch::PR_URL);
                }
            }
            patch::SourceFix::Missing | patch::SourceFix::Unknown => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr("Kaynakta yama uyumu doğrulanamadı. Düzeltme 7 Aralık 2026'dan itibaren main'dedir (PR #1751)."))
                            .font(body_font(11.5))
                            .color(pal::TEXT_SECONDARY),
                    );
                    if ui.link(tr("PR #1751'i aç")).clicked() {
                        let _ = open::that(patch::PR_URL);
                    }
                });
            }
        }
    });
    ui.add_space(10.0);

    if go_tools_patch {
        app.active_tab = NavTab::Tools;
        app.tools_subtab = ToolsSubTab::TurkishPatch;
    }
}
