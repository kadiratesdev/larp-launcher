//! "Sürümler / Versions" tab: installed version, latest release, release list with notes and
//! per-release install / rollback, plus the auto-update switch.

use crate::app::{LarpLauncherApp, NavTab};
use crate::github::{self, GhError, GhRelease, RELEASES_PER_PAGE};
use crate::i18n::tr;
use crate::tf;
use crate::theme::{body_font, bold_font, card, display_font, mono_font, pal, status_pill};
use crate::updater::{self, CURRENT_VERSION, UpdatePhase};
use egui::{CornerRadius, Margin, RichText, ScrollArea, Stroke, Ui};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

type PageMsg = (u32, Result<Vec<GhRelease>, GhError>);

#[derive(Default)]
pub struct VersionsState {
    pub releases: Vec<GhRelease>,
    pub next_page: u32,
    pub has_more: bool,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    rx: Option<Receiver<PageMsg>>,
    /// Tag awaiting a rollback confirmation.
    pub confirm: Option<String>,
}

impl VersionsState {
    fn request(&mut self, token: String, page: u32, max_age: i64) {
        if self.loading {
            return;
        }
        self.loading = true;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let r = fixture().unwrap_or_else(|| {
                github::fetch_releases_page(updater::SELF_REPO, &token, page, max_age)
            });
            let _ = tx.send((page, r));
        });
    }

    pub fn reload(&mut self, token: String) {
        self.releases.clear();
        self.next_page = 1;
        self.has_more = false;
        self.loaded = false;
        self.error = None;
        self.request(token, 1, 0);
    }

    fn poll(&mut self) {
        let Some(ref rx) = self.rx else { return };
        if let Ok((page, res)) = rx.try_recv() {
            self.rx = None;
            self.loading = false;
            self.loaded = true;
            match res {
                Ok(list) => {
                    self.error = None;
                    self.has_more = list.len() >= RELEASES_PER_PAGE;
                    self.next_page = page + 1;
                    for r in list.into_iter().filter(|r| !r.draft) {
                        if !self.releases.iter().any(|x| x.tag_name == r.tag_name) {
                            self.releases.push(r);
                        }
                    }
                }
                Err(e) => self.error = Some(e.message()),
            }
        }
    }

    /// Newest non-prerelease on the loaded pages.
    pub fn latest(&self) -> Option<&GhRelease> {
        self.releases.iter().find(|r| !r.prerelease)
    }

    pub fn update_available(&self) -> bool {
        self.latest().map(|r| updater::is_newer(&r.tag_name, CURRENT_VERSION)).unwrap_or(false)
    }
}

/// Capture-only: `LARP_VERSIONS_FIXTURE=<file.json>` supplies the releases list offline.
fn fixture() -> Option<Result<Vec<GhRelease>, GhError>> {
    let p = std::env::var_os("LARP_VERSIONS_FIXTURE")?;
    let txt = std::fs::read_to_string(p).ok()?;
    Some(serde_json::from_str(&txt).map_err(|e| GhError::Other(e.to_string())))
}

fn same_version(tag: &str, cur: &str) -> bool {
    !updater::is_newer(tag, cur) && !updater::is_newer(cur, tag)
}

pub fn show_versions_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    app.versions.poll();
    if !app.versions.loaded && !app.versions.loading && app.versions.error.is_none() {
        let token = app.config.github_token.clone();
        app.versions.next_page = 1;
        app.versions.request(token, 1, 300);
    }
    if app.versions.loading {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }

    ui.scope(|ui| {
        let gutter = ui.spacing().scroll.allocated_width();
        ui.set_max_width(ui.available_width() - gutter);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Sürümler")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = app.versions.loading;
                if ui.add_enabled(!busy, egui::Button::new(tr("Yenile")).small()).clicked() {
                    let token = app.config.github_token.clone();
                    app.versions.reload(token);
                }
            });
        });
        crate::theme::divider(ui);
    });
    ui.add_space(12.0);

    ScrollArea::vertical()
        .id_salt("versions_scroll")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            let changed = show_status_card(app, ui);
            ui.add_space(12.0);
            show_release_list(app, ui);
            if changed {
                app.save_config();
            }
        });
}

fn show_status_card(app: &mut LarpLauncherApp, ui: &mut Ui) -> bool {
    let mut changed = false;
    let latest_tag = app.versions.latest().map(|r| r.tag_name.clone());
    let update_avail = app.versions.update_available();
    card(ui, Some(pal::PINK), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr("Yüklü sürüm")).font(body_font(12.0)).color(pal::TEXT_MUTED),
            );
        });
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("v{CURRENT_VERSION}"))
                    .font(display_font(24.0))
                    .color(pal::TEXT_PRIMARY),
            );
            ui.add_space(6.0);
            if update_avail {
                status_pill(
                    ui,
                    &tf!("Güncelleme var: {0}", latest_tag.clone().unwrap_or_default()),
                    pal::WARNING,
                );
            } else if latest_tag.is_some() {
                status_pill(ui, tr("Güncel"), pal::SUCCESS);
            } else if app.versions.loading {
                status_pill(ui, tr("Denetleniyor…"), pal::NEUTRAL);
            }
            if let Some(t) = &latest_tag {
                ui.label(
                    RichText::new(format!("{}: {t}", tr("Son sürüm")))
                        .font(body_font(12.0))
                        .color(pal::TEXT_SECONDARY),
                );
            }
        });
        ui.add_space(8.0);
        if ui
            .checkbox(&mut app.config.auto_update, tr("Otomatik güncelle"))
            .on_hover_text(tr("Açılışta GitHub'daki son sürüme bakar, yeni sürümü indirip doğrular ve kendini yeniler."))
            .changed()
        {
            changed = true;
        }
        if !app.config.auto_update {
            ui.label(
                RichText::new(tr("Otomatik güncelleme kapalı. Yeni sürümler için buradan elle denetleyin."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let busy = app.update.busy() || app.offline;
            if ui
                .add_enabled(!busy, egui::Button::new(tr("Güncellemeleri denetle")))
                .clicked()
            {
                app.start_update_check(true);
                let token = app.config.github_token.clone();
                app.versions.reload(token);
            }
            if ui.link(tr("Güncelleme günlüğünü aç")).clicked() {
                let p = updater::log_path();
                if !p.exists() {
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(&p, "");
                }
                let _ = open::that(p);
            }
            let (txt, col) = match &app.update.phase {
                UpdatePhase::Idle => (String::new(), pal::TEXT_MUTED),
                UpdatePhase::Checking => (tr("Denetleniyor…").to_string(), pal::TEXT_MUTED),
                UpdatePhase::UpToDate => (tf!("Güncelsiniz (v{0})", CURRENT_VERSION), pal::SUCCESS),
                UpdatePhase::Downloading(p) => (tf!("Güncelleme indiriliyor %{0}", p), pal::CYAN),
                UpdatePhase::Ready(_) | UpdatePhase::Applying(..) => {
                    (tr("Güncelleme hazır, yeniden başlat").to_string(), pal::PINK)
                }
                UpdatePhase::Failed(e) => (tf!("Güncelleme başarısız: {0}", e), pal::DANGER),
            };
            if !txt.is_empty() {
                ui.label(RichText::new(txt).font(body_font(12.0)).color(col));
            }
        });
    });
    changed
}

fn show_release_list(app: &mut LarpLauncherApp, ui: &mut Ui) {
    ui.label(RichText::new(tr("Tüm sürümler")).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
    ui.add_space(8.0);

    if let Some(err) = app.versions.error.clone() {
        ui.label(
            RichText::new(tf!("Sürümler yüklenemedi: {0}", err))
                .font(body_font(12.5))
                .color(pal::DANGER),
        );
        ui.add_space(8.0);
    }

    let releases = app.versions.releases.clone();
    let latest_tag = app.versions.latest().map(|r| r.tag_name.clone());
    let busy = app.update.busy();
    let mut install: Option<GhRelease> = None;
    let mut ask_confirm: Option<String> = None;
    let mut cancel_confirm = false;
    let lang = crate::i18n::lang();

    for (idx, rel) in releases.iter().enumerate() {
        let is_current = same_version(&rel.tag_name, CURRENT_VERSION);
        let is_latest = latest_tag.as_deref() == Some(rel.tag_name.as_str());
        let older = updater::is_newer(CURRENT_VERSION, &rel.tag_name);
        card(ui, None, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&rel.tag_name).font(bold_font(15.0)).color(pal::TEXT_PRIMARY),
                );
                if is_current {
                    status_pill(ui, tr("Yüklü"), pal::SUCCESS);
                }
                if is_latest {
                    status_pill(ui, tr("Son sürüm"), pal::ACCENT);
                }
                if rel.prerelease {
                    status_pill(ui, tr("Ön sürüm"), pal::WARNING);
                }
                if let Some(d) = rel.published_at.as_deref() {
                    ui.label(
                        RichText::new(github::format_iso_to_local(d))
                            .font(body_font(12.0))
                            .color(pal::TEXT_MUTED),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reason = updater::not_installable_reason(rel);
                    let enabled = !is_current && reason.is_none() && !busy;
                    let resp = ui.add_enabled(
                        enabled,
                        egui::Button::new(
                            RichText::new(if is_current { tr("Yüklü") } else { tr("Bu sürüme geç") })
                                .font(bold_font(12.5)),
                        )
                        .min_size(egui::vec2(130.0, 28.0)),
                    );
                    let resp = if is_current {
                        resp
                    } else if let Some(r) = reason {
                        resp.on_disabled_hover_text(if r == "no-exe" {
                            tr("Bu sürümde Larp-Launcher.exe dosyası yok.")
                        } else {
                            tr("Bu sürümde doğrulanabilir bir SHA-256 yok, güvenli kurulum yapılamaz.")
                        })
                    } else if busy {
                        resp.on_disabled_hover_text(tr("Başka bir güncelleme işlemi sürüyor."))
                    } else {
                        resp
                    };
                    if resp.clicked() {
                        if older {
                            ask_confirm = Some(rel.tag_name.clone());
                        } else {
                            install = Some(rel.clone());
                        }
                    }
                    if let Some(u) = rel.html_url.as_deref() {
                        if ui.link(tr("GitHub'da aç")).clicked() {
                            let _ = open::that(u);
                        }
                    }
                });
            });

            if app.versions.confirm.as_deref() == Some(rel.tag_name.as_str()) {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(pal::with_alpha(pal::WARNING, 14))
                    .stroke(Stroke::new(1.0, pal::with_alpha(pal::WARNING, 70)))
                    .corner_radius(CornerRadius::same(crate::theme::radius::CONTROL))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(tr("Eski sürüme dönülecek. Otomatik güncelleme kapatılacak, yoksa launcher açılışta yine son sürüme geçer."))
                                .font(body_font(12.0))
                                .color(pal::TEXT_BODY),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(tr("Onayla ve geç")).clicked() {
                                install = Some(rel.clone());
                            }
                            if ui.button(tr("İptal")).clicked() {
                                cancel_confirm = true;
                            }
                        });
                    });
            }

            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                RichText::new(tr("Sürüm notları")).font(body_font(12.5)).color(pal::TEXT_SECONDARY),
            )
            .id_salt(("rel_notes", &rel.tag_name))
            .default_open(idx == 0)
            .show(ui, |ui| {
                render_notes(ui, rel.body.as_deref().unwrap_or(""), lang);
            });
        });
        ui.add_space(8.0);
    }

    if app.versions.loading {
        ui.label(RichText::new(tr("Yükleniyor…")).font(body_font(12.0)).color(pal::TEXT_MUTED));
    } else if app.versions.has_more && ui.button(tr("Daha fazla yükle")).clicked() {
        let token = app.config.github_token.clone();
        let page = app.versions.next_page.max(2);
        app.versions.request(token, page, 300);
    }

    if cancel_confirm {
        app.versions.confirm = None;
    }
    if let Some(tag) = ask_confirm {
        app.versions.confirm = Some(tag);
    }
    if let Some(rel) = install {
        app.versions.confirm = None;
        app.update.start_install(rel);
        app.active_tab = NavTab::Versions;
    }
}

/// Minimal markdown: headings, bullets, fenced code. When the notes carry both a Türkçe and an
/// English section, only the one matching the UI language is shown.
fn render_notes(ui: &mut Ui, body: &str, lang: crate::i18n::Lang) {
    let body = body.replace("\r\n", "\n");
    if body.trim().is_empty() {
        ui.label(RichText::new(tr("Bu sürüm için not yok.")).font(body_font(12.0)).color(pal::TEXT_MUTED));
        return;
    }
    // Split into sections on "## " headings.
    let mut sections: Vec<(String, Vec<&str>)> = vec![(String::new(), Vec::new())];
    let mut in_code = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        if !in_code && line.starts_with("## ") {
            sections.push((line[3..].trim().to_string(), Vec::new()));
        } else {
            sections.last_mut().unwrap().1.push(line);
        }
    }
    let low = |s: &str| s.to_lowercase();
    let has_tr = sections.iter().any(|(h, _)| low(h).starts_with("türkçe"));
    let has_en = sections.iter().any(|(h, _)| low(h).starts_with("english"));
    let want = if lang == crate::i18n::Lang::Tr { "türkçe" } else { "english" };
    let drop = if lang == crate::i18n::Lang::Tr { "english" } else { "türkçe" };
    let filter = has_tr && has_en;

    for (head, lines) in &sections {
        if filter {
            if low(head).starts_with(drop) {
                continue;
            }
        }
        let _ = want;
        if !head.is_empty() && !(filter && low(head).starts_with(want)) {
            ui.add_space(4.0);
            ui.label(RichText::new(head).font(bold_font(12.5)).color(pal::TEXT_PRIMARY));
        }
        let mut code = false;
        let mut code_buf: Vec<&str> = Vec::new();
        for l in lines {
            let t = l.trim_end();
            if t.trim_start().starts_with("```") {
                if code {
                    code_block(ui, &code_buf.join("\n"));
                    code_buf.clear();
                }
                code = !code;
                continue;
            }
            if code {
                code_buf.push(t);
                continue;
            }
            if t.trim().is_empty() {
                ui.add_space(3.0);
            } else if let Some(h) = t.strip_prefix("### ").or_else(|| t.strip_prefix("# ")) {
                ui.label(RichText::new(inline(h)).font(bold_font(12.5)).color(pal::TEXT_PRIMARY));
            } else if let Some(b) = t.trim_start().strip_prefix("- ").or_else(|| t.trim_start().strip_prefix("* ")) {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").font(body_font(12.5)).color(pal::TEXT_MUTED));
                    ui.add(
                        egui::Label::new(RichText::new(inline(b)).font(body_font(12.5)).color(pal::TEXT_BODY))
                            .wrap(),
                    );
                });
            } else {
                ui.add(
                    egui::Label::new(RichText::new(inline(t)).font(body_font(12.5)).color(pal::TEXT_BODY))
                        .wrap(),
                );
            }
        }
        if code && !code_buf.is_empty() {
            code_block(ui, &code_buf.join("\n"));
        }
    }
}

fn code_block(ui: &mut Ui, text: &str) {
    egui::Frame::NONE
        .fill(pal::BG_INPUT)
        .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(crate::theme::radius::CONTROL))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).font(mono_font(11.5)).color(pal::TEXT_SECONDARY))
                    .wrap(),
            );
        });
}

/// Strip the inline markdown we do not render (bold, code ticks, link targets).
fn inline(s: &str) -> String {
    let mut out = s.replace("**", "").replace('`', "");
    while let (Some(a), Some(b)) = (out.find("]("), out.find('[')) {
        if b >= a {
            break;
        }
        let Some(close) = out[a..].find(')') else { break };
        let text = out[b + 1..a].to_string();
        out.replace_range(b..a + close + 1, &text);
    }
    out
}
