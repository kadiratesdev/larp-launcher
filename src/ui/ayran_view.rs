//! Larp-Ayran: release tracking page ("Sürüm takibi") and the dashboard card.
//!
//! Larp-Ayran is built by its author and published as a release; the launcher never compiles it. This page
//! checks the latest release (Forgejo or GitHub, see `crate::release_track`), shows installed vs latest and
//! installs the package (see `crate::ayran_install` for exactly what is and is not touched).

use crate::app::{LarpLauncherApp, NavTab};
use crate::archive::format_bytes;
use crate::ayran_install::{self as ai, InstallReport};
use crate::config::LauncherConfig;
use crate::github::{self, GhRelease};
use crate::i18n::tr;
use crate::release_track::{self as rt, FetchError, Provider, Relation};
use crate::tf;
use crate::theme::{VectorIcon, body_font, bold_font, card, display_font, mono_font, pal, primary_button, secondary_button, status_pill};
use egui::{Color32, RichText, ScrollArea, Ui, Vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

/// Background re-check while the project is open.
const AUTO_CHECK: Duration = Duration::from_secs(30 * 60);

enum Msg {
    Latest(Result<GhRelease, FetchError>),
    Done(Result<InstallReport, String>),
}

#[derive(Default)]
pub struct AyranUi {
    pub latest: Option<GhRelease>,
    pub error: Option<String>,
    /// The repository has no published release yet.
    pub no_release: bool,
    pub checking: bool,
    checked_at: Option<Instant>,
    /// Running install job label.
    pub job: Option<String>,
    progress: Arc<(AtomicU64, AtomicU64)>,
    pub log: Vec<String>,
    pub show_advanced: bool,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl AyranUi {
    fn chan(&mut self) -> Sender<Msg> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        self.tx.clone().unwrap()
    }

    /// Forget the last answer (project switch, source settings changed).
    pub fn reset(&mut self) {
        self.latest = None;
        self.error = None;
        self.no_release = false;
        self.checking = false;
        self.checked_at = None;
    }

    pub fn check(&mut self, tc: rt::TrackConfig, token: String) {
        if self.checking || self.job.is_some() {
            return;
        }
        self.checking = true;
        self.checked_at = Some(Instant::now());
        self.error = None;
        let tx = self.chan();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Latest(rt::fetch_latest(&tc, &token)));
        });
    }

    /// Time for the next automatic check (first one right after the project opens).
    pub fn due(&self) -> bool {
        !self.checking && self.job.is_none() && self.checked_at.is_none_or(|t| t.elapsed() > AUTO_CHECK)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Bytes done / total of the running download.
    pub fn progress_bytes(&self) -> Option<(u64, u64)> {
        self.job.as_ref()?;
        Some((self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed)))
    }

    fn run(&mut self, label: String, job: impl FnOnce(&(AtomicU64, AtomicU64)) -> Result<InstallReport, String> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        self.job = Some(label);
        self.log.clear();
        self.progress.0.store(0, Ordering::Relaxed);
        self.progress.1.store(0, Ordering::Relaxed);
        let prog = self.progress.clone();
        let tx = self.chan();
        std::thread::spawn(move || {
            let r = job(&prog);
            let _ = tx.send(Msg::Done(r));
        });
    }

    /// Returns a toast (text, is_error) when something finished.
    pub fn poll(&mut self, cfg: &mut LauncherConfig) -> Option<(String, bool)> {
        let mut msgs = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        let mut toast = None;
        for m in msgs {
            match m {
                Msg::Latest(res) => {
                    self.checking = false;
                    match res {
                        Ok(rel) => {
                            cfg.ayran.record_check(&rel.tag_name);
                            self.latest = Some(rel);
                            self.no_release = false;
                            self.error = None;
                        }
                        Err(FetchError::NoRelease) => {
                            self.latest = None;
                            self.no_release = true;
                            self.error = None;
                        }
                        Err(e) => {
                            self.error = Some(e.message());
                        }
                    }
                }
                Msg::Done(res) => {
                    self.job = None;
                    match res {
                        Ok(rep) => {
                            let t = &mut cfg.ayran;
                            t.installed_tag = rep.tag.clone();
                            t.installed_name = rep.name.clone();
                            t.installed_asset = rep.asset.clone();
                            t.installed_asset_sha256 = rep.asset_sha256.clone();
                            t.installed_sha_source = rep.sha_source.clone();
                            t.installed_exe_sha256 = rep.exe_sha256.clone();
                            t.installed_at = chrono::Local::now().format("%d.%m.%Y %H:%M").to_string();
                            cfg.ayran_ws.paths.active_exe_name = rep.exe_name.clone();
                            if cfg.edition.is_ayran() {
                                cfg.paths.active_exe_name = rep.exe_name.clone();
                            }
                            let _ = cfg.save();
                            let mut lines = rep.lines.clone();
                            let short = rep.asset_sha256.get(..16).unwrap_or("").to_string();
                            lines.push(if rep.sha_source.is_empty() {
                                tf!("Sürüm SHA-256 yayınlamadı; paketin hesaplanan SHA-256'sı kaydedildi: {0}…", short)
                            } else {
                                tf!("Paket SHA-256 doğrulandı ({0}): {1}…", rep.sha_source, short)
                            });
                            self.log = lines;
                            toast = Some((tf!("Larp-Ayran {0} kuruldu.", rep.tag), false));
                        }
                        Err(e) => {
                            self.log = vec![e.clone()];
                            toast = Some((e, true));
                        }
                    }
                }
            }
        }
        toast
    }
}

// ---------------------------------------------------------------------------------------------
// State helpers
// ---------------------------------------------------------------------------------------------

/// Larp-Ayran must not share its runtime folder with LarpCity or Neo.
pub fn dir_conflict(app: &LarpLauncherApp) -> Option<String> {
    let d = app.config.paths.larp_dir.as_str();
    if d.trim().is_empty() {
        return Some(tr("Kurulum klasörü boş.").to_string());
    }
    let same = |other: &str| crate::edition::same_dir(d, other);
    if same(&app.config.larp_ws.paths.larp_dir) || same(&app.config.neo_ws.paths.larp_dir) {
        return Some(tr("Larp-Ayran klasörü LarpCity / Neo klasörüyle aynı olamaz.").to_string());
    }
    None
}

fn latest_asset(app: &LarpLauncherApp) -> Option<github::GhAsset> {
    let rel = app.ayran.latest.as_ref()?;
    rt::pick_asset(&rel.assets, &app.config.ayran.repo()).cloned()
}

fn relation_of(app: &LarpLauncherApp) -> Option<Relation> {
    app.ayran.latest.as_ref().map(|r| rt::relation(&app.config.ayran.installed_tag, &r.tag_name))
}

/// A release newer than the installed one (or nothing installed yet) with a package to install.
pub fn update_available(app: &LarpLauncherApp) -> bool {
    matches!(relation_of(app), Some(Relation::NotInstalled | Relation::Newer)) && latest_asset(app).is_some()
}

pub fn nav_badge(app: &LarpLauncherApp) -> Option<String> {
    update_available(app).then(|| "!".to_string())
}

/// Why an install cannot start right now. Checks the process list, so only call it from a click.
fn blocked_reason(app: &LarpLauncherApp) -> Option<String> {
    if app.ayran.busy() {
        return Some(tr("Başka bir sürüm işlemi sürüyor.").to_string());
    }
    if let Some(r) = dir_conflict(app) {
        return Some(r);
    }
    let exe = ai::exe_name_for_install(&app.config.paths);
    if app.is_game_running() || crate::patch::process_running_cached(&exe) || crate::patch::process_running_cached(&app.config.paths.active_exe_name) {
        return Some(tr("Oyun açıkken sürüm kurulamaz. Önce oyunu kapatın.").to_string());
    }
    None
}

pub fn start_check(app: &mut LarpLauncherApp) {
    if app.offline || !app.config.edition.is_ayran() {
        return;
    }
    let tc = app.config.ayran.clone();
    let token = app.config.github_token.clone();
    app.ayran.check(tc, token);
}

/// Download, verify and install `rel`. Called after "Emin misin?".
pub fn start_install(app: &mut LarpLauncherApp, rel: GhRelease) {
    if !app.config.edition.is_ayran() {
        return;
    }
    if let Some(r) = blocked_reason(app) {
        app.push_toast(r, true);
        return;
    }
    let p = app.config.paths.clone();
    let tc = app.config.ayran.clone();
    let tag = rel.tag_name.clone();
    app.ayran.run(tf!("{0} kuruluyor…", tag), move |prog| {
        let rep = ai::download_and_install(&p, &tc, &rel, &|done, total| {
            prog.0.store(done, Ordering::Relaxed);
            prog.1.store(total, Ordering::Relaxed);
        })?;
        ai::write_installed_json(&p, &rep);
        Ok(rep)
    });
}

fn sha_note(app: &LarpLauncherApp, asset: &github::GhAsset) -> (String, Color32) {
    if rt::digest_hex(asset).is_some() {
        return (tr("SHA-256: sürüm bilgisinde var, kurulumda doğrulanır.").to_string(), pal::MINT);
    }
    let side = app
        .ayran
        .latest
        .as_ref()
        .and_then(|r| r.assets.iter().find(|a| rt::is_checksum_asset(&a.name, &asset.name)));
    match side {
        Some(s) => (tf!("SHA-256: {0} dosyasından doğrulanır.", s.name), pal::MINT),
        None => (
            tr("Bu sürüm SHA-256 yayınlamamış; doğrulanamaz. Kurulumda hesaplanıp kaydedilir.").to_string(),
            pal::GOLD,
        ),
    }
}

fn progress_widget(app: &LarpLauncherApp, ui: &mut Ui) {
    let Some(job) = &app.ayran.job else { return };
    ui.add_space(6.0);
    ui.label(RichText::new(job).font(body_font(12.0)).color(pal::TEXT_PRIMARY));
    match app.ayran.progress_bytes() {
        Some((done, total)) if total > 0 => {
            ui.add(
                egui::ProgressBar::new((done as f32 / total as f32).clamp(0.0, 1.0))
                    .desired_height(8.0)
                    .fill(pal::VIOLET)
                    .text(format!("{} / {}", format_bytes(done), format_bytes(total))),
            );
        }
        _ => {
            ui.spinner();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

enum Act {
    Check,
    Install(GhRelease, bool),
    OpenPage(String),
}

pub fn show_ayran_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if app.ayran.due() {
        start_check(app);
    }
    if app.ayran.checking || app.ayran.busy() {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Larp-Ayran sürüm takibi")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
    });
    crate::theme::divider(ui);
    ui.add_space(10.0);

    ScrollArea::vertical().id_salt("ayran_scroll").auto_shrink([false, false]).show(ui, |ui| {
        status_card(app, ui);
        ui.add_space(12.0);
        source_card(app, ui);
        ui.add_space(12.0);
        import_card(app, ui);
        ui.add_space(12.0);
        crate::ui::extras_ui::shader_cache_card(app, ui);
        ui.add_space(12.0);
        safety_card(ui);
        notes_card(app, ui);
    });
}

fn status_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let installed = app.config.ayran.installed_tag.clone();
    let exe_name = app.config.paths.active_exe_name.clone();
    let exe_ok = app.config.paths.active_exe_path().is_file();
    let latest = app.ayran.latest.clone();
    let asset = latest_asset(app);
    let relation = relation_of(app);
    let busy = app.ayran.busy();
    let blocked_dir = dir_conflict(app);
    let page = app.config.ayran.releases_page_url();
    let mut act: Option<Act> = None;

    card(ui, Some(pal::VIOLET), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Kurulu sürüm:")).font(body_font(12.5)).color(pal::TEXT_MUTED));
            if installed.is_empty() {
                status_pill(ui, tr("Kurulu değil"), pal::NEUTRAL);
            } else {
                status_pill(ui, &installed, if exe_ok { pal::MINT } else { pal::WARNING });
            }
            ui.label(RichText::new(format!("bin\\{exe_name}")).font(mono_font(12.0)).color(pal::TEXT_SECONDARY));
            if !exe_ok && !installed.is_empty() {
                status_pill(ui, tr("exe bulunamadı"), pal::WARNING);
            }
        });
        if !app.config.ayran.installed_at.is_empty() {
            ui.label(
                RichText::new(tf!("Kurulum: {0} · exe SHA-256 {1}…", app.config.ayran.installed_at, app.config.ayran.installed_exe_sha256.get(..12).unwrap_or("")))
                    .font(body_font(11.0))
                    .color(pal::TEXT_MUTED),
            );
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Son sürüm:")).font(body_font(12.5)).color(pal::TEXT_MUTED));
            if app.ayran.checking {
                ui.spinner();
                ui.label(RichText::new(tr("Kontrol ediliyor…")).font(body_font(12.0)).color(pal::TEXT_SECONDARY));
            } else if let Some(rel) = &latest {
                status_pill(ui, &rel.tag_name, pal::VIOLET);
                if let Some(d) = &rel.published_at {
                    ui.label(RichText::new(github::format_iso_to_local(d)).font(body_font(11.5)).color(pal::TEXT_MUTED));
                }
                match relation {
                    Some(Relation::UpToDate) => status_pill(ui, tr("Güncel"), pal::MINT),
                    Some(Relation::Newer) => status_pill(ui, tr("Yeni sürüm var"), pal::GOLD),
                    Some(Relation::NotInstalled) => status_pill(ui, tr("Kurulmadı"), pal::GOLD),
                    Some(Relation::Different) => status_pill(ui, tr("Farklı sürüm"), pal::WARNING),
                    None => {}
                }
                if rel.prerelease {
                    status_pill(ui, tr("Ön sürüm"), pal::GOLD);
                }
            } else if app.ayran.no_release {
                status_pill(ui, tr("Henüz yayınlanmış sürüm yok"), pal::NEUTRAL);
            } else if let Some(e) = &app.ayran.error {
                ui.label(RichText::new(tf!("Kontrol hatası: {0}", e)).font(body_font(12.0)).color(pal::DANGER));
            } else if app.offline {
                ui.label(RichText::new(tr("Çevrimdışı mod")).font(body_font(12.0)).color(pal::TEXT_MUTED));
            } else {
                ui.label(RichText::new("—").font(body_font(12.0)).color(pal::TEXT_MUTED));
            }
        });
        if !app.config.ayran.last_checked_at.is_empty() {
            ui.label(
                RichText::new(tf!("Son kontrol: {0} ({1})", app.config.ayran.last_checked_at, app.config.ayran.last_checked_tag))
                    .font(body_font(10.5))
                    .color(pal::TEXT_MUTED),
            );
        }

        if let Some(a) = &asset {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tf!("Paket: {0} · {1}", a.name, if a.size > 0 { format_bytes(a.size) } else { "?".to_string() }))
                    .font(mono_font(11.5))
                    .color(pal::TEXT_SECONDARY),
            );
            let (note, col) = sha_note(app, a);
            ui.label(RichText::new(note).font(body_font(11.5)).color(col));
        } else if let Some(rel) = &latest {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tf!("{0} sürümünde indirilebilir Windows paketi (.zip) yok. Sürüm sayfasına paketi ekleyince burada görünür.", rel.tag_name))
                        .font(body_font(12.0))
                        .color(pal::WARNING),
                )
                .wrap(),
            );
        }
        if let Some(msg) = &blocked_dir {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).font(body_font(12.0)).color(pal::DANGER));
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!app.ayran.checking && !busy && !app.offline, egui::Button::new(tr("Kontrol et")))
                .clicked()
            {
                act = Some(Act::Check);
            }
            if let (Some(rel), Some(_)) = (&latest, &asset) {
                let reinstall = matches!(relation, Some(Relation::UpToDate));
                let label = match relation {
                    Some(Relation::UpToDate) => tr("Yeniden kur"),
                    Some(Relation::Newer) => tr("Güncelle"),
                    _ => tr("İndir ve kur"),
                };
                let can = !busy && !app.ayran.checking && !app.is_game_running() && blocked_dir.is_none();
                if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                    act = Some(Act::Install(rel.clone(), reinstall));
                }
            }
            if ui.button(tr("Sürüm sayfası")).clicked() {
                act = Some(Act::OpenPage(page.clone()));
            }
        });
        progress_widget(app, ui);
        if !app.ayran.busy() && !app.ayran.log.is_empty() {
            ui.add_space(6.0);
            for l in &app.ayran.log {
                ui.label(RichText::new(l).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            }
        }
    });

    match act {
        Some(Act::Check) => start_check(app),
        Some(Act::Install(rel, reinstall)) => {
            let size = rt::pick_asset(&rel.assets, &app.config.ayran.repo()).map(|a| a.size);
            let req = crate::confirm::request_for_ayran_install(rel, reinstall, size);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(Act::OpenPage(url)) => {
            let _ = open::that(url);
        }
        None => {}
    }
}

fn source_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let mut changed = false;
    let mut source_changed = false;
    let busy = app.ayran.busy();
    card(ui, None, |ui| {
        ui.label(RichText::new(tr("Kaynak ve kurulum klasörü")).font(bold_font(14.0)).color(pal::TEXT_PRIMARY));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            status_pill(ui, app.config.ayran.provider.label(), pal::INFO);
            ui.label(RichText::new(app.config.ayran.web_url()).font(mono_font(12.0)).color(pal::TEXT_SECONDARY));
            status_pill(ui, tr("Derleme yok · yalnızca sürüm takibi"), pal::NEUTRAL);
        });
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Kurulum klasörü (LarpCity klasöründen ayrı):")).font(body_font(12.0)).color(pal::TEXT_MUTED));
        ui.horizontal(|ui| {
            let r = ui.add_enabled(
                !busy,
                egui::TextEdit::singleline(&mut app.config.paths.larp_dir).desired_width(420.0),
            );
            if r.lost_focus() && r.changed() {
                changed = true;
            }
            if ui.add_enabled(!busy, egui::Button::new(tr("Seç..."))).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.config.paths.larp_dir = dir.to_string_lossy().to_string();
                    changed = true;
                }
            }
            if ui.button(tr("Klasörü aç")).clicked() {
                let _ = std::fs::create_dir_all(app.config.paths.larp_path());
                let _ = open::that(app.config.paths.larp_path());
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(tr("Ayrı klasör: kayıtlar, shader önbelleği, mods ve Türkçe yama LarpCity ile karışmaz. Oyun klasörü (game_scarlett_master.exe) ve ayarlar LarpCity'den kopyalanır; sonra bağımsızdır."))
                    .font(body_font(11.5))
                    .color(pal::TEXT_MUTED),
            )
            .wrap(),
        );
        ui.add_space(8.0);
        let open = app.ayran.show_advanced;
        if ui.small_button(if open { tr("Kaynak ayarlarını gizle") } else { tr("Kaynak ayarları (gelişmiş)") }).clicked() {
            app.ayran.show_advanced = !open;
        }
        if app.ayran.show_advanced {
            ui.add_space(6.0);
            egui::Grid::new("ayran_source_grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                ui.label(tr("Sağlayıcı:"));
                let cur = app.config.ayran.provider;
                egui::ComboBox::from_id_salt("ayran_provider")
                    .selected_text(cur.label())
                    .show_ui(ui, |ui| {
                        for p in [Provider::Forgejo, Provider::GitHub] {
                            if ui.selectable_label(cur == p, p.label()).clicked() && cur != p {
                                app.config.ayran.provider = p;
                                if p == Provider::GitHub {
                                    app.config.ayran.base_url = "https://github.com".to_string();
                                }
                                source_changed = true;
                            }
                        }
                    });
                ui.end_row();
                ui.label(tr("Sunucu:"));
                let r = ui.add(egui::TextEdit::singleline(&mut app.config.ayran.base_url).desired_width(320.0));
                source_changed |= r.lost_focus() && r.changed();
                ui.end_row();
                ui.label(tr("Depo (sahip/depo):"));
                let r = ui.add(egui::TextEdit::singleline(&mut app.config.ayran.repo).desired_width(320.0));
                source_changed |= r.lost_focus() && r.changed();
                ui.end_row();
                ui.label(tr("Ön sürümler:"));
                source_changed |= ui.checkbox(&mut app.config.ayran.include_prerelease, tr("Ön sürümleri de takip et")).changed();
                ui.end_row();
            });
            if ui.small_button(tr("Varsayılana dön (larp-ayran)")).clicked() {
                let keep = app.config.ayran.clone();
                app.config.ayran = rt::TrackConfig {
                    installed_tag: keep.installed_tag,
                    installed_name: keep.installed_name,
                    installed_asset: keep.installed_asset,
                    installed_asset_sha256: keep.installed_asset_sha256,
                    installed_sha_source: keep.installed_sha_source,
                    installed_exe_sha256: keep.installed_exe_sha256,
                    installed_at: keep.installed_at,
                    ..rt::TrackConfig::default()
                };
                source_changed = true;
            }
            if let Err(e) = app.config.ayran.validate() {
                ui.label(RichText::new(e).font(body_font(11.5)).color(pal::DANGER));
            }
        }
    });
    if changed || source_changed {
        app.save_config();
    }
    if source_changed {
        app.ayran.reset();
    }
    if changed {
        app.refresh_archive_state();
        app.mods.dirty = true;
    }
}

fn safety_card(ui: &mut Ui) {
    card(ui, None, |ui| {
        ui.label(RichText::new(tr("Kurulumda neye dokunulur?")).font(bold_font(14.0)).color(pal::TEXT_PRIMARY));
        ui.add_space(4.0);
        let lines = [
            tr("Değişir: bin\\ içindeki exe (mevcut adıyla; yoksa larp.exe), çalışma DLL'leri, D3D12 / dlss / streamline / shader-replace klasörleri, başlatma betikleri."),
            tr("Hiç değişmez: data\\ (ayarlar ve kayıtlar), cache\\ (shader önbelleği), mods\\, winmm.dll ve Türkçe yama dosyaları, versions\\, logs\\."),
            tr("Yalnızca yoksa yazılır: options.ini, user.env, settings.ini, controls.ini, game_dir.txt."),
            tr("Eski exe önce arşive alınır; sürüm yan yana saklanır ve arşivden geri yüklenebilir. Hiçbir dosya silinmez."),
            tr("Paket SHA-256 ile doğrulanır (sürüm bunu yayınlıyorsa). İndirme adresi yalnızca bu deponun kendi sürüm dosyaları olabilir."),
        ];
        for l in lines {
            ui.add(egui::Label::new(RichText::new(format!("•  {l}")).font(body_font(11.5)).color(pal::TEXT_SECONDARY)).wrap());
        }
    });
}

fn notes_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let Some(rel) = app.ayran.latest.clone() else { return };
    let Some(body) = rel.body.as_deref().filter(|b| !b.trim().is_empty()) else { return };
    ui.add_space(12.0);
    card(ui, None, |ui| {
        egui::CollapsingHeader::new(RichText::new(tf!("Sürüm notları · {0}", rel.tag_name)).font(bold_font(13.0)).color(pal::TEXT_PRIMARY))
            .id_salt("ayran_notes")
            .default_open(false)
            .show(ui, |ui| {
                let text: String = body.chars().take(6000).collect();
                ui.add(egui::Label::new(RichText::new(text).font(body_font(11.5)).color(pal::TEXT_SECONDARY)).wrap());
            });
    });
}

// ---------------------------------------------------------------------------------------------
// Dashboard
// ---------------------------------------------------------------------------------------------

/// Right-hand dashboard card (replaces the upstream commit list).
pub fn dashboard_card(app: &mut LarpLauncherApp, ui: &mut Ui, target_col_h: f32) {
    let mut open_page = false;
    card(ui, Some(pal::VIOLET), |ui| {
        ui.set_min_height((target_col_h - 32.0).max(220.0));
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Larp-Ayran sürümü")).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Sürüm takibi →")).clicked() {
                    open_page = true;
                }
            });
        });
        ui.add_space(6.0);
        let installed = app.config.ayran.installed_tag.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Kurulu:")).font(body_font(12.0)).color(pal::TEXT_MUTED));
            if installed.is_empty() {
                status_pill(ui, tr("Kurulu değil"), pal::NEUTRAL);
            } else {
                status_pill(ui, &installed, pal::MINT);
            }
            if let Some(rel) = &app.ayran.latest {
                ui.label(RichText::new(tr("Son:")).font(body_font(12.0)).color(pal::TEXT_MUTED));
                status_pill(ui, &rel.tag_name, pal::VIOLET);
            }
            match relation_of(app) {
                Some(Relation::UpToDate) => status_pill(ui, tr("En güncel sürüm kurulu"), pal::MINT),
                Some(Relation::Newer) | Some(Relation::NotInstalled) => status_pill(ui, tr("Yeni sürüm var"), pal::GOLD),
                _ => {}
            }
        });
        if app.ayran.checking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr("Kontrol ediliyor…")).font(body_font(12.0)).color(pal::TEXT_SECONDARY));
            });
        } else if app.ayran.no_release {
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Bu depoda henüz yayınlanmış bir sürüm yok.")).font(body_font(12.0)).color(pal::TEXT_SECONDARY));
        } else if let Some(e) = &app.ayran.error {
            ui.add_space(4.0);
            ui.label(RichText::new(tf!("Kontrol hatası: {0}", e)).font(body_font(12.0)).color(pal::DANGER));
        }
        if let Some(rel) = &app.ayran.latest {
            if latest_asset(app).is_none() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tf!("{0} için indirilebilir paket (.zip) yok.", rel.tag_name))
                            .font(body_font(12.0))
                            .color(pal::WARNING),
                    )
                    .wrap(),
                );
            }
            if let Some(body) = rel.body.as_deref().filter(|b| !b.trim().is_empty()) {
                ui.add_space(8.0);
                crate::theme::divider(ui);
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("ayran_dash_notes")
                    .max_height((target_col_h - 150.0).max(120.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let text: String = body.chars().take(3000).collect();
                        ui.add(egui::Label::new(RichText::new(text).font(body_font(11.5)).color(pal::TEXT_SECONDARY)).wrap());
                    });
            }
        }
        progress_widget(app, ui);
    });
    if open_page {
        app.active_tab = NavTab::Build;
    }
}

/// The dashboard's "install / update" button (replaces "Son sürümü derle"). Returns true when clicked.
pub fn dashboard_action_button(app: &mut LarpLauncherApp, ui: &mut Ui, width: f32) {
    let relation = relation_of(app);
    let asset = latest_asset(app);
    let busy = app.ayran.busy();
    let (title, sub, accent) = match (&relation, &app.ayran.latest) {
        (Some(Relation::NotInstalled), Some(r)) => (tr("Son sürümü kur").to_string(), r.tag_name.clone(), pal::VIOLET),
        (Some(Relation::Newer), Some(r)) => (tf!("Güncelle ({0})", r.tag_name), tr("İndir, doğrula ve kur").to_string(), pal::WARNING),
        (Some(Relation::UpToDate), Some(r)) => (tr("Güncel").to_string(), r.tag_name.clone(), pal::MINT),
        (Some(Relation::Different), Some(r)) => (tr("Farklı sürüm").to_string(), r.tag_name.clone(), pal::TEXT_SECONDARY),
        _ => (tr("Sürüm takibi").to_string(), tr("Kurulu ve son sürüm").to_string(), pal::VIOLET),
    };
    let installable = update_available(app) && !busy && !app.is_game_running() && dir_conflict(app).is_none();
    let resp = primary_button(ui, &title, Some(&sub), Vec2::new(width, 56.0), pal::BG_RAISED, accent, VectorIcon::Download, true);
    if resp.clicked() {
        if installable {
            if let Some(rel) = app.ayran.latest.clone() {
                let size = asset.as_ref().map(|a| a.size);
                let req = crate::confirm::request_for_ayran_install(rel, false, size);
                crate::confirm::ask(app, ui.ctx(), req);
                return;
            }
        }
        app.active_tab = NavTab::Build;
    }
}

/// Secondary dashboard button: re-check the release.
pub fn dashboard_check_button(app: &mut LarpLauncherApp, ui: &mut Ui, width: f32) {
    let enabled = !app.ayran.checking && !app.ayran.busy() && !app.offline;
    let label = if app.ayran.checking { tr("Kontrol…") } else { tr("Sürüm kontrol") };
    if secondary_button(ui, label, Vec2::new(width, 56.0), pal::VIOLET, VectorIcon::Refresh, enabled).clicked() {
        start_check(app);
    }
}

/// One source in the picker / status line.
fn source_line(s: &crate::project_import::CacheSource) -> String {
    tf!("{0} — {1} dosya, {2}", s.label, s.stat.files, crate::saves::human_bytes(s.stat.bytes))
}

fn compat_text(s: &crate::project_import::CacheSource) -> String {
    use crate::project_import::Compat;
    let mut t = match s.compat {
        Compat::Compatible { hits, total } => {
            tf!("Aynı sürüm: Larp-Ayran'ın {1} shader girdisinden {0}'ü bu önbellekte var.", hits, total)
        }
        Compat::Incompatible { hits, total } => tf!(
            "Uyumsuz: Larp-Ayran'ın {1} shader girdisinden yalnızca {0}'ü bu önbellekte var. Shader çevirisi derlemeye göre anahtarlandığı için bu önbellek Larp-Ayran'da isabet etmez.",
            hits,
            total
        ),
        Compat::Unknown => tr("Uyumluluk doğrulanamadı: Larp-Ayran'ın önbelleği henüz karşılaştırmak için çok küçük.").to_string(),
    };
    if s.blob_folder_match == Some(false) {
        t.push(' ');
        t.push_str(tr("Pipeline klasörü başka bir ekran kartı / sürücü için; yalnızca shader'lar işe yarar."));
    }
    t
}

/// Larp-Ayran: copy saves from LarpCity and a shader / pipeline cache from LarpCity, a local build or any folder.
/// The cache is only offered when its shader entries match Ayran's build (see crate::project_import).
fn import_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    app.import_ui.refresh(&app.config);
    if app.import_ui.scanning() {
        ui.ctx().request_repaint_after(Duration::from_millis(400));
    }
    let o = app.import_ui.offer.clone();
    let incompatible: Vec<crate::project_import::CacheSource> = o.incompatible().into_iter().cloned().collect();
    if !o.offer_saves() && !o.offer_cache() && incompatible.is_empty() && app.import_ui.log.is_empty() && !app.import_ui.busy {
        return;
    }
    let blocked = app.is_game_running() || app.import_ui.busy;
    let choices = o.choices();
    let sel = app.import_ui.selected.filter(|i| choices.contains(i)).or_else(|| o.best());
    let replace = !o.cache_target.is_empty();
    let mut saves = false;
    let mut cache = false;
    let mut pick = false;
    let mut rescan = false;
    let mut new_sel: Option<usize> = None;
    card(ui, Some(pal::VIOLET), |ui| {
        ui.label(RichText::new(tr("Kayıt ve önbellek aktar")).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
        ui.add_space(6.0);
        if o.offer_saves() {
            ui.label(RichText::new(tf!("Kaynak: {0}", o.source_dir.display())).font(mono_font(11.0)).color(pal::TEXT_MUTED));
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!blocked, egui::Button::new(tr("LarpCity'den kayıtları içe aktar"))).clicked() {
                    saves = true;
                }
                ui.label(
                    RichText::new(tf!(
                        "LarpCity: {0} dosya, {1} · Larp-Ayran: boş",
                        o.saves_source.files,
                        crate::saves::human_bytes(o.saves_source.bytes)
                    ))
                    .font(body_font(11.5))
                    .color(pal::TEXT_SECONDARY),
                );
            });
            ui.add_space(6.0);
        }
        if let Some(s) = sel.and_then(|i| o.sources.get(i)) {
            ui.label(RichText::new(tf!("Önbellek kaynağı: {0}", s.cache_dir.display())).font(mono_font(11.0)).color(pal::TEXT_MUTED));
            if choices.len() > 1 {
                egui::ComboBox::from_id_salt("ayran_cache_source").width(460.0).selected_text(source_line(s)).show_ui(ui, |ui| {
                    for &i in &choices {
                        if ui.selectable_label(sel == Some(i), source_line(&o.sources[i])).clicked() {
                            new_sel = Some(i);
                        }
                    }
                });
            }
            let label = if replace {
                tf!("{0} önbelleğini kullan (Larp-Ayran'ınkini yedekle)", s.label)
            } else {
                tf!("{0} shader/pipeline önbelleğini bağla", s.label)
            };
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!blocked, egui::Button::new(label))
                    .on_hover_text(tr("Kopyalanır, bağlantı (junction) kurulmaz. Larp-Ayran'ın önceki önbelleği silinmez, cache-backup klasörüne taşınır."))
                    .clicked()
                {
                    cache = true;
                }
                ui.label(RichText::new(source_line(s)).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            });
            let col = if matches!(s.compat, crate::project_import::Compat::Compatible { .. }) { pal::TEXT_BODY } else { pal::WARNING };
            ui.add(egui::Label::new(RichText::new(compat_text(s)).font(body_font(11.5)).color(col)).wrap());
            ui.add_space(4.0);
        }
        for s in &incompatible {
            ui.add(
                egui::Label::new(
                    RichText::new(tf!(
                        "{0} ({1}): {2} Kopyalamak işe yaramayacağı için düğme gösterilmiyor. Uyumlu olması için aynı kaynak sürümünden (larp-full) derlenmiş bir önbellek gerekir; ya da aşağıdan başka bir klasör seçin.",
                        s.label,
                        crate::saves::human_bytes(s.stat.bytes),
                        compat_text(s)
                    ))
                    .font(body_font(11.5))
                    .color(pal::WARNING),
                )
                .wrap(),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!blocked, egui::Button::new(tr("Başka klasör seç…"))).clicked() {
                pick = true;
            }
            if ui.add_enabled(!blocked && !app.import_ui.scanning(), egui::Button::new(tr("Yeniden tara"))).clicked() {
                rescan = true;
            }
            if app.import_ui.scanning() {
                ui.spinner();
                ui.label(RichText::new(tr("Önbellekler taranıyor…")).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(tr("Kaynakta yalnızca okunur. Larp-Ayran'ın önbelleği doluysa silinmez: cache-backup\\<tarih> klasörüne taşınır. Oyun kapalıyken çalışır."))
                    .font(body_font(11.0))
                    .color(pal::TEXT_MUTED),
            )
            .wrap(),
        );
        if app.import_ui.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr("Kopyalanıyor…")).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            });
        }
        for (is_err, line) in &app.import_ui.log {
            ui.add(egui::Label::new(RichText::new(line).font(body_font(12.0)).color(if *is_err { pal::DANGER } else { pal::TEXT_BODY })).wrap());
        }
    });
    if let Some(i) = new_sel {
        app.import_ui.selected = Some(i);
    }
    if rescan {
        app.import_ui.rescan();
    }
    if pick {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            app.import_ui.add_source(dir);
        }
    }
    if saves {
        let req = crate::confirm::request_for_import_saves(o.saves_source.files, o.saves_source.bytes);
        crate::confirm::ask(app, ui.ctx(), req);
    }
    if cache {
        if let Some(s) = sel.and_then(|i| o.sources.get(i)) {
            let req = crate::confirm::request_for_import_cache(&s.label, s.stat.files, s.stat.bytes, replace, s.cache_dir.clone());
            crate::confirm::ask(app, ui.ctx(), req);
        }
    }
}
