//! Turkish patch (Sirius Çeviri) installer card & Build-tab quick bar.
//! Shown in Tools > Turkish patch, Settings > Display & MFG, and compactly on Build.

use crate::app::{LarpLauncherApp, NavTab, ToolsSubTab};
use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::patch::{self, Kind, Level, Op, Source};
use crate::theme::{
    VectorIcon, body_font, bold_font, card, mono_font, pal, primary_button, secondary_button,
    status_pill,
};
use egui::{Color32, Ui, Vec2};

fn level_color(l: Level) -> Color32 {
    match l {
        Level::Info => pal::TEXT_SECONDARY,
        Level::Ok => pal::MINT,
        Level::Warn => pal::GOLD,
        Level::Err => pal::DANGER,
    }
}

fn muted(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(body_font(11.5))
                .color(pal::TEXT_SECONDARY),
        )
        .wrap(),
    );
}

fn file_row(ui: &mut Ui, dir_label: &str, name: &str, st: &patch::FileStatus, is_dll: bool, mfg: bool) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{dir_label}\\{name}"))
                .font(mono_font(12.0))
                .color(pal::TEXT_BODY),
        );
        if st.present {
            ui.label(
                egui::RichText::new(format!("{:.1} MB", st.size as f64 / 1_048_576.0))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
            if let Some(sha) = &st.sha {
                ui.label(
                    egui::RichText::new(format!("{}…", sha.chars().take(12).collect::<String>()))
                        .font(mono_font(11.0))
                        .color(pal::TEXT_MUTED),
                )
                .on_hover_text(sha);
            }
            if mfg && is_dll {
                status_pill(ui, tr("MFG Unlocker (yama değil)"), pal::GOLD);
            } else if st.known(name) {
                status_pill(ui, tr("Resmî"), pal::MINT);
            } else {
                status_pill(ui, tr("Bilinmeyen"), pal::GOLD);
            }
        } else {
            status_pill(ui, tr("Yok"), pal::TEXT_SECONDARY);
        }
    });
}

fn downloads_dir() -> Option<std::path::PathBuf> {
    dirs::download_dir().filter(|p| p.is_dir())
}

fn file_dialog() -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new();
    if let Some(dir) = downloads_dir() {
        d = d.set_directory(dir);
    }
    d
}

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

fn pick_zip_source() -> Option<Result<Source, String>> {
    file_dialog()
        .add_filter(tr("Yama zipi"), &["zip"])
        .add_filter(tr("Tüm dosyalar"), &["*"])
        .pick_file()
        .map(|f| Source::from_picked(&[f]))
}

pub fn show_patch_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    // New installs go to <larp>\mods\ (larp loads it there); an existing bin\ install stays put.
    let bin_dir = crate::mods::patch_dir(&app.config.paths);
    let dir_label = bin_dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let blocked = app.is_game_running() || app.is_building();
    let busy = app.patch.busy;
    let status = app.patch.status.clone();
    let kind = status.as_ref().map(|s| s.kind());
    let any_present = status.as_ref().is_some_and(|s| s.dll.present || s.bin.present);
    let payload_ok = matches!(&app.patch.payload, Some(Ok(_)));
    let bin_ok = status.as_ref().is_some_and(|s| s.bin_dir_ok);
    let can_write = !blocked && !busy;

    let mut pick_auto: Option<Source> = None;
    let mut action: Option<Op> = None;
    let mut rescan = false;
    let mut toast: Option<String> = None;

    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Türkçe yama (Sirius Çeviri)"))
                    .font(bold_font(14.5))
                    .color(pal::TEXT_PRIMARY),
            );
            match kind {
                None => status_pill(ui, tr("Denetleniyor…"), pal::TEXT_SECONDARY),
                Some(Kind::NoBinDir) => status_pill(ui, tr("bin klasörü yok"), pal::DANGER),
                Some(Kind::NotInstalled) => status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY),
                Some(Kind::Official) => status_pill(ui, tr("Kurulu · resmî paket"), pal::MINT),
                Some(Kind::Custom) => status_pill(ui, tr("Kurulu · bilinmeyen paket"), pal::GOLD),
                Some(Kind::Partial) => status_pill(ui, tr("Eksik kurulum"), pal::GOLD),
                Some(Kind::MfgInPlace) => {
                    status_pill(ui, tr("winmm.dll MFG, yama kurulu değil"), pal::GOLD)
                }
            }
        });
        ui.add_space(4.0);
        muted(
            ui,
            tr("1) Google Drive linkinden Türkçe yama zipini indirin. 2) 'Zip seç ve otomatik kur' ile seçin; launcher winmm.dll ve siriusceviri.com.bin dosyalarını mods klasörüne kurar ve LARP_HOST_NAME=victory.exe ayarını açar."),
        );
        ui.add_space(10.0);

        // Step 1 (Download) + Step 2 (Pick zip & auto-install)
        ui.horizontal_wrapped(|ui| {
            let dl_label = tr("Türkçe yamayı indir");
            if primary_button(
                ui,
                dl_label,
                None,
                Vec2::new(primary_btn_w(ui, dl_label).max(195.0), 36.0),
                pal::ACCENT,
                Color32::WHITE,
                VectorIcon::Download,
                true,
            )
            .on_hover_text(patch::DRIVE_DOWNLOAD_URL)
            .clicked()
            {
                let _ = open::that(patch::DRIVE_DOWNLOAD_URL);
            }

            let pick_label = tr("Zip seç ve otomatik kur");
            if secondary_button(
                ui,
                pick_label,
                Vec2::new(secondary_btn_w(ui, pick_label).max(190.0), 36.0),
                pal::CYAN,
                VectorIcon::Folder,
                !busy,
            )
            .on_hover_text(tr("İndirdiğiniz yama zipini seçtiğiniz anda mods klasörüne otomatik kurulur."))
            .clicked()
            {
                if let Some(res) = pick_zip_source() {
                    match res {
                        Ok(s) => pick_auto = Some(s),
                        Err(e) => toast = Some(e),
                    }
                }
            }

            let folder_label = tr("Klasör seç…");
            if secondary_button(
                ui,
                folder_label,
                Vec2::new(secondary_btn_w(ui, folder_label).max(130.0), 36.0),
                pal::TEXT_SECONDARY,
                VectorIcon::Folder,
                !busy,
            )
            .clicked()
            {
                if let Some(d) = file_dialog().pick_folder() {
                    match Source::from_picked(&[d]) {
                        Ok(s) => pick_auto = Some(s),
                        Err(e) => toast = Some(e),
                    }
                }
            }

            let files_label = tr("İki dosyayı seç…");
            if secondary_button(
                ui,
                files_label,
                Vec2::new(secondary_btn_w(ui, files_label).max(150.0), 36.0),
                pal::TEXT_SECONDARY,
                VectorIcon::Folder,
                !busy,
            )
            .clicked()
            {
                if let Some(fs_) = file_dialog().pick_files() {
                    match Source::from_picked(&fs_) {
                        Ok(s) => pick_auto = Some(s),
                        Err(e) => toast = Some(e),
                    }
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.link(tr("Sirius Çeviri resmî konusunu aç")).clicked() {
                let _ = open::that(patch::THREAD_URL);
            }
            ui.label(egui::RichText::new("•").font(body_font(11.0)).color(pal::TEXT_MUTED));
            if ui
                .link(tr("Google Drive indirme bağlantısını kopyala"))
                .clicked()
            {
                ui.ctx().copy_text(patch::DRIVE_DOWNLOAD_URL.to_string());
                toast = Some(tr("İndirme bağlantısı panoya kopyalandı.").to_string());
            }
        });

        ui.add_space(10.0);

        // Installed files
        if let Some(st) = &status {
            if st.bin_dir_ok {
                file_row(ui, &dir_label, patch::PATCH_DLL, &st.dll, true, st.dll_is_mfg());
                ui.add_space(2.0);
                file_row(ui, &dir_label, patch::PATCH_BIN, &st.bin, false, false);
                if st.backups > 0 {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(tf!("Yedekler: {1}\\patch-backup ({0})", st.backups, dir_label))
                            .font(body_font(11.0))
                            .color(pal::TEXT_MUTED),
                    );
                }
                ui.add_space(8.0);
            }
        }

        // Selected source info
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr("Kaynak:"))
                    .font(body_font(12.0))
                    .color(pal::TEXT_SECONDARY),
            );
            match (&app.patch.source, &app.patch.payload) {
                (None, _) => {
                    ui.label(
                        egui::RichText::new(tr("seçilmedi"))
                            .font(body_font(12.0))
                            .color(pal::TEXT_MUTED),
                    );
                }
                (Some(src), payload) => {
                    ui.label(
                        egui::RichText::new(format!("{} ({})", src.label(), src.kind_label()))
                            .font(mono_font(11.5))
                            .color(pal::TEXT_BODY),
                    );
                    match payload {
                        None => status_pill(ui, tr("Okunuyor…"), pal::TEXT_SECONDARY),
                        Some(Ok(p)) if p.official() => {
                            status_pill(ui, tr("Resmî paket doğrulandı"), pal::MINT);
                        }
                        Some(Ok(_)) => {
                            status_pill(ui, tr("Bilinmeyen paket (uyarı)"), pal::GOLD);
                        }
                        Some(Err(e)) => {
                            ui.label(
                                egui::RichText::new(e.as_str())
                                    .font(body_font(11.5))
                                    .color(pal::DANGER),
                            );
                        }
                    }
                }
            }
        });

        if let Some(Ok(p)) = &app.patch.payload {
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(format!(
                    "winmm.dll {}…   siriusceviri.com.bin {}…",
                    p.dll_sha.chars().take(12).collect::<String>(),
                    p.bin_sha.chars().take(12).collect::<String>()
                ))
                .font(mono_font(10.5))
                .color(pal::TEXT_MUTED),
            )
            .on_hover_text(format!(
                "SHA-256\nwinmm.dll: {}\nsiriusceviri.com.bin: {}",
                p.dll_sha, p.bin_sha
            ));
            if !p.official() {
                ui.add_space(2.0);
                muted(
                    ui,
                    tr("Bu paket bilinen resmî pakete uymuyor. Kurulabilir, ama yalnızca siriusceviri.com'dan indirdiğiniz dosyaları kullanın."),
                );
            }
        }

        ui.add_space(10.0);

        // Maintenance Actions (Reinstall / Remove / Verify / Refresh)
        ui.horizontal_wrapped(|ui| {
            let install_label = tr("Kur");
            if secondary_button(
                ui,
                install_label,
                Vec2::new(secondary_btn_w(ui, install_label).max(115.0), 34.0),
                pal::PINK,
                VectorIcon::Download,
                can_write && payload_ok && bin_ok,
            )
            .clicked()
            {
                action = Some(Op::Install);
            }
            let remove_label = if app.patch.confirm_remove {
                tr("Emin misiniz? Tekrar tıklayın")
            } else {
                tr("Kaldır")
            };
            if secondary_button(
                ui,
                remove_label,
                Vec2::new(secondary_btn_w(ui, remove_label).max(120.0), 34.0),
                pal::DANGER,
                VectorIcon::Trash,
                can_write && any_present && !matches!(kind, Some(Kind::MfgInPlace)),
            )
            .clicked()
            {
                if app.patch.confirm_remove {
                    action = Some(Op::Remove);
                } else {
                    app.patch.confirm_remove = true;
                }
            }
            let verify_label = tr("Doğrula");
            if secondary_button(
                ui,
                verify_label,
                Vec2::new(secondary_btn_w(ui, verify_label).max(120.0), 34.0),
                pal::MINT,
                VectorIcon::Check,
                !busy && bin_ok,
            )
            .clicked()
            {
                action = Some(Op::Verify);
            }
            let refresh_label = tr("Durumu yenile");
            if secondary_button(
                ui,
                refresh_label,
                Vec2::new(secondary_btn_w(ui, refresh_label).max(145.0), 34.0),
                pal::CYAN,
                VectorIcon::Refresh,
                !busy,
            )
            .clicked()
            {
                rescan = true;
            }
            if app.patch.working() {
                ui.spinner();
            }
        });

        if blocked {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(tr("Oyun veya derleme çalışırken kurma ve kaldırma kapalıdır."))
                    .font(body_font(11.5))
                    .color(pal::GOLD),
            );
        }

        if !app.patch.log.is_empty() {
            ui.add_space(8.0);
            for l in &app.patch.log {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("• {}", l.text))
                            .font(body_font(11.5))
                            .color(level_color(l.level)),
                    )
                    .wrap(),
                );
            }
        }
        ui.add_space(6.0);
        muted(
            ui,
            tr("Kaldırma yalnızca bilinen resmî dosyaları ya da bu launcher'ın kurduklarını siler ve varsa yedeği geri koyar. bin\\mfg\\winmm.dll'e hiçbir zaman dokunulmaz."),
        );
    });

    if let Some(m) = toast {
        let is_err = m != tr("İndirme bağlantısı panoya kopyalandı.");
        app.push_toast(m, is_err);
    }
    if let Some(s) = pick_auto {
        if can_write && bin_ok {
            app.patch
                .pick_and_install(s, bin_dir.clone(), app.config.paths.active_exe_name.clone());
        } else {
            app.patch.set_source(s);
            if blocked {
                app.push_toast(
                    tr("Oyun veya derleme çalışırken kurma ve kaldırma kapalıdır."),
                    true,
                );
            }
        }
    }
    if rescan {
        app.patch.rescan(bin_dir.clone());
    }
    if let Some(op) = action {
        app.patch.start(
            op,
            bin_dir,
            app.config.paths.active_exe_name.clone(),
            app.config.launch.host_name.clone(),
        );
    }
}

/// Build-tab Turkish patch banner: shows source compatibility (`Yama uyumlu kaynak`),
/// direct Google Drive download link, and one-click zip pick + auto-install right on the Build screen.
pub fn show_build_warning(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let bin_dir = crate::mods::patch_dir(&app.config.paths);
    let blocked = app.is_game_running() || app.is_building();
    let busy = app.patch.busy;
    let status = app.patch.status.clone();
    let bin_ok = status.as_ref().is_some_and(|s| s.bin_dir_ok);
    let installed = status.as_ref().is_some_and(|s| s.bin.present && s.dll.present && !s.dll_is_mfg());

    app.patch.ensure_source_fix(app.config.paths.source_path());

    let mut pick_auto: Option<Source> = None;
    let mut go_tools_patch = false;
    let mut toast_err: Option<String> = None;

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

            if status.is_none() {
                status_pill(ui, tr("Denetleniyor…"), pal::TEXT_SECONDARY);
            } else if installed {
                status_pill(ui, tr("Türkçe yama kurulu"), pal::MINT);
            } else {
                status_pill(ui, tr("Kurulu değil"), pal::TEXT_SECONDARY);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Yama sekmesi ->")).clicked() {
                    go_tools_patch = true;
                }
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(tr("Zip seç ve kur")).small(),
                    )
                    .on_hover_text(tr("İndirdiğiniz Türkçe yama zipini seçin, otomatik kurulsun."))
                    .clicked()
                {
                    if let Some(res) = pick_zip_source() {
                        match res {
                            Ok(s) => pick_auto = Some(s),
                            Err(e) => toast_err = Some(e),
                        }
                    }
                }
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr("Türkçe yamayı indir"))
                                .font(bold_font(11.5))
                                .color(pal::CYAN),
                        )
                        .small(),
                    )
                    .on_hover_text(patch::DRIVE_DOWNLOAD_URL)
                    .clicked()
                {
                    let _ = open::that(patch::DRIVE_DOWNLOAD_URL);
                }
                if app.patch.working() {
                    ui.add(egui::Spinner::new().size(14.0));
                }
            });
        });

        ui.add_space(5.0);
        match app.patch.source_fix {
            patch::SourceFix::Present => {
                muted(
                    ui,
                    tr("host_name::apply, NVIDIA sorgusundan önce çalışıyor (PR #1751). Linkten zipi indirip 'Zip seç ve kur' dediğinizde Türkçe yama otomatik kurulur."),
                );
            }
            patch::SourceFix::Missing if installed => {
                muted(
                    ui,
                    tr("winmm.dll, adı DllMain'de bir kez okur ve yalnızca victory.exe görürse açılır. Larp'ta host_name::apply, NVIDIA sorgusundan (menu_choices) önce çalışmalıdır. Bu düzeltme 7 Aralık 2026'dan itibaren main'dedir (gamingwithhomie/larp#1751). Yerel kaynağınızda henüz yok; Derle ile main'i çekip kurun, aksi halde yama sessiz kalabilir (tr_yama.log güncellenmez)."),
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

    if let Some(err) = toast_err {
        app.push_toast(err, true);
    }
    if let Some(s) = pick_auto {
        if !blocked && !busy && bin_ok {
            app.patch
                .pick_and_install(s, bin_dir, app.config.paths.active_exe_name.clone());
        } else {
            app.patch.set_source(s);
            if !bin_ok {
                app.push_toast(
                    tr("bin klasörü bulunamadı. Ayarlar > Dizinler bölümünden Larp klasörünü kontrol edin."),
                    true,
                );
            } else if blocked {
                app.push_toast(
                    tr("Oyun veya derleme çalışırken kurma ve kaldırma kapalıdır."),
                    true,
                );
            }
        }
    }
    if go_tools_patch {
        app.active_tab = NavTab::Tools;
        app.tools_subtab = ToolsSubTab::TurkishPatch;
    }
}
