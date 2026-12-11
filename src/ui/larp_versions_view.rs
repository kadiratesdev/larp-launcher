//! "Oyun sürümleri" page: official larpcity/larp releases next to the live source build.
//! Download, activate (one click), switch back to the source build. See `crate::larp_versions`.

use crate::app::{LarpLauncherApp, NavTab};
use crate::github::{self, GhRelease};
use crate::i18n::tr;
use crate::larp_versions::{self as lv, Active, Installed, SourceMeta, Target};
use crate::tf;
use crate::theme::{body_font, card, display_font, mono_font, pal, status_pill};
use egui::{RichText, ScrollArea, Ui};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

enum Msg {
    List(Result<Vec<GhRelease>, String>),
    Done(Result<Vec<String>, String>),
}

#[derive(Default)]
pub struct LarpVersionsUi {
    pub releases: Vec<GhRelease>,
    pub list_error: Option<String>,
    pub list_from_cache: bool,
    pub loading: bool,
    loaded: bool,
    pub show_prerelease: bool,
    pub installed: Vec<Installed>,
    pub active: Option<Active>,
    pub source: Option<SourceMeta>,
    pub changed_by_hand: bool,
    refreshed_at: Option<Instant>,
    pub dirty: bool,
    /// Running job label (download / switch / remove).
    pub job: Option<String>,
    progress: Arc<(AtomicU64, AtomicU64)>,
    pub log: Vec<String>,
    pub confirm_remove: Option<String>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

fn list_cache_path(p: &crate::config::PathConfig) -> std::path::PathBuf {
    lv::store_dir(p).join("releases-cache.json")
}

impl LarpVersionsUi {
    fn chan(&mut self) -> Sender<Msg> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        self.tx.clone().unwrap()
    }

    pub fn refresh_local(&mut self, p: &crate::config::PathConfig) {
        self.installed = lv::installed_releases(p);
        self.active = Some(lv::current(p));
        self.source = lv::source_meta(p);
        self.changed_by_hand = lv::deployed_changed(p);
        self.refreshed_at = Some(Instant::now());
        self.dirty = false;
    }

    /// Re-read the store when asked, or every 15 s while the page / dashboard is shown.
    pub fn ensure_local(&mut self, p: &crate::config::PathConfig) {
        if self.job.is_none()
            && (self.dirty || self.refreshed_at.is_none_or(|t| t.elapsed() > Duration::from_secs(15)))
        {
            self.refresh_local(p);
        }
    }

    /// Bytes done / total of the running download (v1.14.0 quick start card).
    pub fn progress_bytes(&self) -> Option<(u64, u64)> {
        self.job.as_ref()?;
        Some((self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed)))
    }

    /// Drop the cached larpcity/larp release list so a project switch cannot install it here.
    pub fn reset_remote(&mut self) {
        self.releases.clear();
        self.loaded = false;
        self.list_error = None;
        self.loading = false;
        self.dirty = true;
    }

    /// Load the release list once (update alerts, dashboard); later loads are explicit.
    pub fn ensure_list(&mut self, p: &crate::config::PathConfig, token: String) {
        if !self.loaded {
            self.load_list(p, token, false);
        }
    }

    pub fn load_list(&mut self, p: &crate::config::PathConfig, token: String, force: bool) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.loaded = true;
        let tx = self.chan();
        let cache = list_cache_path(p);
        std::thread::spawn(move || {
            let max_age = if force { 0 } else { 600 };
            let mut all: Vec<GhRelease> = Vec::new();
            let mut err = None;
            for page in 1..=3u32 {
                match github::fetch_releases_page(lv::REPO, &token, page, max_age) {
                    Ok(list) => {
                        let n = list.len();
                        all.extend(list.into_iter().filter(|r| !r.draft));
                        if n < github::RELEASES_PER_PAGE {
                            break;
                        }
                    }
                    Err(e) => {
                        err = Some(e.message());
                        break;
                    }
                }
            }
            let res = if all.is_empty() {
                // offline / rate limited: last good list
                match std::fs::read_to_string(&cache).ok().and_then(|s| serde_json::from_str::<Vec<CachedRel>>(&s).ok()) {
                    Some(c) if !c.is_empty() => Err(format!("{}\u{1}{}", err.unwrap_or_default(), serde_json::to_string(&c).unwrap_or_default())),
                    _ => Err(err.unwrap_or_else(|| tr("Sürüm listesi boş.").to_string())),
                }
            } else {
                let c: Vec<CachedRel> = all.iter().map(CachedRel::from).collect();
                if let Some(parent) = cache.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&cache, serde_json::to_string(&c).unwrap_or_default());
                Ok(all)
            };
            let _ = tx.send(Msg::List(res));
        });
    }

    fn run(&mut self, label: String, job: impl FnOnce(&(AtomicU64, AtomicU64)) -> Result<Vec<String>, String> + Send + 'static) {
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

    /// Returns a toast when something finished.
    pub fn poll(&mut self, p: &crate::config::PathConfig) -> Option<(String, bool)> {
        let mut toast = None;
        let mut msgs = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                Msg::List(Ok(list)) => {
                    self.loading = false;
                    self.releases = list;
                    self.list_error = None;
                    self.list_from_cache = false;
                }
                Msg::List(Err(e)) => {
                    self.loading = false;
                    if let Some((msg, cached)) = e.split_once('\u{1}') {
                        if let Ok(c) = serde_json::from_str::<Vec<CachedRel>>(cached) {
                            self.releases = c.into_iter().map(GhRelease::from).collect();
                            self.list_from_cache = true;
                        }
                        self.list_error = Some(msg.to_string());
                    } else {
                        self.list_error = Some(e);
                    }
                }
                Msg::Done(r) => {
                    self.job = None;
                    self.refresh_local(p);
                    match r {
                        Ok(lines) => {
                            toast = Some((lines.last().cloned().unwrap_or_default(), false));
                            self.log = lines;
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

/// Minimal release info kept on disk for offline use.
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedRel {
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    html_url: Option<String>,
    prerelease: bool,
    assets: Vec<CachedAsset>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    target_commitish: Option<String>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedAsset {
    name: String,
    url: String,
    size: u64,
    digest: Option<String>,
}
impl From<&GhRelease> for CachedRel {
    fn from(r: &GhRelease) -> Self {
        Self {
            tag_name: r.tag_name.clone(),
            name: r.name.clone(),
            published_at: r.published_at.clone(),
            html_url: r.html_url.clone(),
            prerelease: r.prerelease,
            body: r.body.clone(),
            target_commitish: r.target_commitish.clone(),
            assets: r
                .assets
                .iter()
                .map(|a| CachedAsset { name: a.name.clone(), url: a.browser_download_url.clone(), size: a.size, digest: a.digest.clone() })
                .collect(),
        }
    }
}
impl From<CachedRel> for GhRelease {
    fn from(c: CachedRel) -> Self {
        GhRelease {
            tag_name: c.tag_name,
            name: c.name,
            published_at: c.published_at,
            html_url: c.html_url,
            body: c.body,
            assets: c
                .assets
                .into_iter()
                .map(|a| github::GhAsset { name: a.name, browser_download_url: a.url, size: a.size, digest: a.digest })
                .collect(),
            draft: false,
            prerelease: c.prerelease,
            target_commitish: c.target_commitish,
        }
    }
}

/// Why a switch / download is not allowed right now (game running, build running, job running).
fn blocked_reason(app: &LarpLauncherApp) -> Option<String> {
    if !app.config.edition.uses_larpcity_releases() {
        return Some(tr("larpcity/larp sürüm paketleri bu projeye kurulmaz.").to_string());
    }
    if app.is_game_running() || crate::patch::process_running_cached(&app.config.paths.active_exe_name) {
        return Some(tr("Oyun açıkken sürüm değiştirilemez. Önce oyunu kapatın.").to_string());
    }
    if app.is_building() {
        return Some(tr("Derleme sürerken sürüm değiştirilemez.").to_string());
    }
    if app.larp_versions.job.is_some() {
        return Some(tr("Başka bir sürüm işlemi sürüyor.").to_string());
    }
    None
}

pub fn start_activate(app: &mut LarpLauncherApp, target: Target) {
    if let Some(r) = blocked_reason(app) {
        app.push_toast(r, true);
        return;
    }
    let p = app.config.paths.clone();
    let label = match &target {
        Target::Source => tr("Kaynak derlemesine geçiliyor…").to_string(),
        Target::Release(t) => tf!("{0} etkinleştiriliyor…", t),
    };
    app.larp_versions.run(label, move |_| lv::activate(&p, &target));
}

pub fn start_download(app: &mut LarpLauncherApp, rel: GhRelease) {
    if !app.config.edition.uses_larpcity_releases() {
        app.push_toast(tr("larpcity/larp sürüm paketleri bu projeye kurulmaz."), true);
        return;
    }
    if app.larp_versions.job.is_some() {
        return;
    }
    let p = app.config.paths.clone();
    let tag = rel.tag_name.clone();
    app.larp_versions.run(tf!("{0} indiriliyor…", tag), move |prog| {
        let m = lv::download_and_install(&p, &rel, &|done, total| {
            prog.0.store(done, Ordering::Relaxed);
            prog.1.store(total, Ordering::Relaxed);
        })?;
        Ok(vec![tf!("{0} indirildi ve doğrulandı (larp.exe + {1} shader). Etkinleştirmek için \"Etkinleştir\"e basın.", m.tag, m.shader_files)])
    });
}

/// One click from the update banner: download (if needed), verify, activate.
pub fn start_install_and_activate(app: &mut LarpLauncherApp, rel: GhRelease) {
    if app.config.edition.is_neo() {
        app.push_toast(tr("Neo klasörüne klasik larp sürüm paketi kurulmaz."), true);
        return;
    }
    if let Some(r) = blocked_reason(app) {
        app.push_toast(r, true);
        return;
    }
    let p = app.config.paths.clone();
    let tag = rel.tag_name.clone();
    let installed = app.larp_versions.installed.iter().any(|i| i.meta.tag.eq_ignore_ascii_case(&tag));
    app.larp_versions.run(tf!("{0} kuruluyor…", tag), move |prog| {
        let mut lines = Vec::new();
        if !installed {
            let m = lv::download_and_install(&p, &rel, &|done, total| {
                prog.0.store(done, Ordering::Relaxed);
                prog.1.store(total, Ordering::Relaxed);
            })?;
            lines.push(tf!("{0} indirildi ve doğrulandı (larp.exe + {1} shader).", m.tag, m.shader_files));
        }
        lines.extend(lv::activate(&p, &Target::Release(tag))?);
        Ok(lines)
    });
}

pub fn start_remove(app: &mut LarpLauncherApp, tag: String) {
    if let Some(r) = blocked_reason(app) {
        app.push_toast(r, true);
        return;
    }
    let p = app.config.paths.clone();
    app.larp_versions.run(tf!("{0} siliniyor…", tag), move |_| {
        lv::remove_release(&p, &tag)?;
        Ok(vec![tf!("{0} silindi (yeniden indirilebilir).", tag)])
    });
}

/// Short text for the active version, for the dashboard.
pub fn active_label(app: &LarpLauncherApp) -> String {
    match &app.larp_versions.active {
        Some(Active::Release(t)) => tf!("larp {0} (resmî sürüm)", t),
        Some(Active::Source) => tf!("Kaynak derlemesi ({0})", app.active_short_sha()),
        Some(Active::None) => tr("bin\\ içinde oyun exe'si yok").to_string(),
        None => String::new(),
    }
}

/// Dashboard line: active game version + a button to the page.
pub fn dashboard_line(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if app.config.edition.is_neo() || app.config.edition.is_ayran() {
        ui.horizontal_wrapped(|ui| {
            status_pill(
                ui,
                app.config.edition.label(),
                if app.config.edition.is_ayran() { pal::VIOLET } else { pal::INFO },
            );
            ui.label(
                RichText::new(app.config.paths.larp_dir.clone())
                    .font(mono_font(11.5))
                    .color(pal::TEXT_MUTED),
            );
        });
        ui.add_space(10.0);
        return;
    }
    app.larp_versions.ensure_local(&app.config.paths);
    let label = active_label(app);
    if label.is_empty() {
        return;
    }
    let is_release = matches!(app.larp_versions.active, Some(Active::Release(_)));
    let line = ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr("Oyun sürümü:")).font(body_font(12.5)).color(pal::TEXT_MUTED));
        status_pill(ui, &label, if is_release { pal::GOLD } else { pal::MINT });
        if app.larp_versions.changed_by_hand {
            status_pill(ui, tr("exe elle değişmiş"), pal::WARNING);
        }
        if ui.small_button(tr("Sürüm değiştir")).clicked() {
            app.active_tab = NavTab::LarpVersions;
        }
    });
    crate::ui::tour::mark(ui, "version_line", line.response.rect);
    ui.add_space(10.0);
}

pub fn show_larp_versions_view(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if app.config.edition.is_neo() {
        ui.label(RichText::new(tr("Neo klasörü")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
        ui.add_space(8.0);
        ui.label(
            RichText::new(tr("Bu ekran LarpCity Neo'ya aittir. larpcity/larp sürüm paketleri buraya kurulmaz; onlar diğer projede kalır."))
                .font(body_font(13.0))
                .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr("Neo'yu derlemek için Derleme sekmesini kullanın. Çıktı yalnızca bu projenin klasörüne yazılır."))
                .font(body_font(13.0))
                .color(pal::TEXT_SECONDARY),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(app.config.paths.larp_path().display().to_string())
                .font(mono_font(12.0))
                .color(pal::TEXT_PRIMARY),
        );
        ui.add_space(12.0);
        if ui.button(tr("Derlemeye git")).clicked() {
            app.active_tab = NavTab::Build;
        }
        return;
    }
    app.larp_versions.ensure_local(&app.config.paths);
    if !app.larp_versions.loaded {
        let token = app.config.github_token.clone();
        app.larp_versions.load_list(&app.config.paths, token, false);
    }
    if app.larp_versions.loading || app.larp_versions.job.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Oyun sürümleri")).font(display_font(22.0)).color(pal::TEXT_PRIMARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(!app.larp_versions.loading && !app.offline, egui::Button::new(tr("Yenile")).small()).clicked() {
                let token = app.config.github_token.clone();
                app.larp_versions.load_list(&app.config.paths, token, true);
                app.larp_versions.dirty = true;
            }
        });
    });
    crate::theme::divider(ui);
    ui.add_space(10.0);

    ScrollArea::vertical()
        .id_salt("larp_versions_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let top = ui.cursor().top();
            active_card(app, ui);
            let r = egui::Rect::from_min_max(egui::pos2(ui.min_rect().left(), top), egui::pos2(ui.min_rect().right(), ui.min_rect().bottom()));
            crate::ui::tour::mark(ui, "releases", r);
            ui.add_space(12.0);
            crate::ui::extras_ui::shader_cache_card(app, ui);
            ui.add_space(12.0);
            releases_card(app, ui);
        });
}

fn active_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let exe = app.config.paths.active_exe_name.clone();
    let mut go_source = false;
    card(ui, Some(pal::PINK), |ui| {
        ui.label(RichText::new(tr("Aktif sürüm")).font(body_font(12.0)).color(pal::TEXT_MUTED));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(active_label(app)).font(display_font(18.0)).color(pal::TEXT_PRIMARY));
            ui.label(RichText::new(format!("bin\\{exe}")).font(mono_font(12.0)).color(pal::TEXT_SECONDARY));
        });
        if app.larp_versions.changed_by_hand {
            ui.label(
                RichText::new(tr("bin içindeki exe, son geçişten sonra elle değiştirilmiş. Bir sonraki geçişte o exe de kaynak derlemesi olarak saklanır."))
                    .font(body_font(11.5))
                    .color(pal::WARNING),
            );
        }
        ui.add_space(6.0);
        // source slot
        let on_source = matches!(app.larp_versions.active, Some(Active::Source));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Kaynak derlemesi:")).font(body_font(12.5)).color(pal::TEXT_MUTED));
            if on_source {
                status_pill(ui, tr("Aktif"), pal::MINT);
            } else if let Some(s) = &app.larp_versions.source {
                let sha = s.exe_sha256.get(..7).unwrap_or("").to_string();
                status_pill(ui, &tf!("Saklandı {0} {1}", sha, s.saved_at), pal::NEUTRAL);
                let busy = app.larp_versions.job.is_some();
                if ui.add_enabled(!busy, egui::Button::new(tr("Kaynak derlemesine geç"))).clicked() {
                    go_source = true;
                }
            } else {
                status_pill(ui, tr("Yok"), pal::NEUTRAL);
            }
        });
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(tf!("Geçişte yalnızca bin\\{0} (aynı adla) ve bin\\shader-replace değişir. data\\ (ayarlar, kayıtlar), mods\\ (Türkçe yama, OptiScaler, trainer), cache\\ (shader önbelleği), bin\\winmm.dll ve launcher ayarları hiç değişmez. Değişen exe önce arşive alınır; kaynak derlemesi versions\\source\\ içinde saklanır. Bir sürüm aktifken yapılan derleme oyuna kurulmaz, kaynak derlemesi olarak saklanır.", exe))
                    .font(body_font(11.5))
                    .color(pal::TEXT_SECONDARY),
            )
            .wrap(),
        );
        if let Some(job) = &app.larp_versions.job {
            ui.add_space(6.0);
            let done = app.larp_versions.progress.0.load(Ordering::Relaxed);
            let total = app.larp_versions.progress.1.load(Ordering::Relaxed);
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            ui.label(RichText::new(job).font(body_font(12.0)).color(pal::TEXT_PRIMARY));
            if total > 0 {
                ui.add(egui::ProgressBar::new(frac).text(format!(
                    "{} / {}",
                    crate::archive::format_bytes(done),
                    crate::archive::format_bytes(total)
                )));
            } else {
                ui.spinner();
            }
        } else if !app.larp_versions.log.is_empty() {
            ui.add_space(6.0);
            for l in &app.larp_versions.log {
                ui.label(RichText::new(l).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            }
        }
    });
    if go_source {
        let req = crate::confirm::request_for_activate(Target::Source, false);
        crate::confirm::ask(app, ui.ctx(), req);
    }
}

enum RowAction {
    Download(GhRelease),
    Activate(String),
    AskRemove(String),
    Remove(String),
    CancelRemove,
}

fn releases_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let mut action = None;
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("larpcity/larp sürümleri (Windows NVIDIA)")).font(body_font(14.0)).color(pal::TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut app.larp_versions.show_prerelease, tr("Ön sürümleri göster"));
            });
        });
        if app.larp_versions.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Sürüm listesi alınıyor…"));
            });
        }
        if let Some(e) = &app.larp_versions.list_error {
            let msg = if app.larp_versions.list_from_cache {
                tf!("GitHub'a ulaşılamadı ({0}); son kaydedilen liste gösteriliyor.", e)
            } else {
                tf!("Sürüm listesi alınamadı: {0}", e)
            };
            ui.label(RichText::new(msg).font(body_font(11.5)).color(pal::WARNING));
        }
        ui.add_space(6.0);

        let active_tag = app.larp_versions.active.as_ref().and_then(|a| a.active_release()).map(str::to_string);
        let installed: Vec<String> = app.larp_versions.installed.iter().map(|i| i.meta.tag.clone()).collect();
        let busy = app.larp_versions.job.is_some();
        let mut shown: Vec<String> = Vec::new();
        let rels: Vec<GhRelease> = app
            .larp_versions
            .releases
            .iter()
            .filter(|r| lv::pick_windows_asset(&r.assets).is_some())
            .filter(|r| app.larp_versions.show_prerelease || !r.prerelease || installed.contains(&r.tag_name))
            .cloned()
            .collect();
        for r in rels {
            shown.push(r.tag_name.clone());
            let asset = lv::pick_windows_asset(&r.assets).cloned();
            let is_inst = installed.contains(&r.tag_name);
            let is_active = active_tag.as_deref() == Some(r.tag_name.as_str());
            row(ui, &r.tag_name, r.name.as_deref(), r.published_at.as_deref(), r.prerelease, is_inst, is_active, asset.map(|a| a.size), busy, &app.larp_versions.confirm_remove, &mut action, Some(&r));
        }
        // installed but not in the list (offline / older than the fetched pages)
        for i in app.larp_versions.installed.clone() {
            if shown.contains(&i.meta.tag) {
                continue;
            }
            let is_active = active_tag.as_deref() == Some(i.meta.tag.as_str());
            row(ui, &i.meta.tag, Some(&i.meta.name), None, i.meta.prerelease, true, is_active, None, busy, &app.larp_versions.confirm_remove, &mut action, None);
        }
        if app.larp_versions.releases.is_empty() && app.larp_versions.installed.is_empty() && !app.larp_versions.loading {
            ui.label(RichText::new(tr("Henüz sürüm yok.")).color(pal::TEXT_MUTED));
        }
    });
    match action {
        Some(RowAction::Download(r)) => {
            let req = crate::confirm::request_for_download(r);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(RowAction::Activate(t)) => {
            let req = crate::confirm::request_for_activate(Target::Release(t), false);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(RowAction::AskRemove(t)) | Some(RowAction::Remove(t)) => {
            let req = crate::confirm::request_for_remove_release(t);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(RowAction::CancelRemove) => app.larp_versions.confirm_remove = None,
        None => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    tag: &str,
    name: Option<&str>,
    date: Option<&str>,
    pre: bool,
    installed: bool,
    active: bool,
    size: Option<u64>,
    busy: bool,
    confirm: &Option<String>,
    action: &mut Option<RowAction>,
    rel: Option<&GhRelease>,
) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tag).font(mono_font(13.5)).color(pal::TEXT_PRIMARY));
        if active {
            status_pill(ui, tr("Aktif"), pal::MINT);
        } else if installed {
            status_pill(ui, tr("İndirildi"), pal::NEUTRAL);
        }
        if pre {
            status_pill(ui, tr("Ön sürüm"), pal::GOLD);
        }
        if let Some(d) = date {
            ui.label(RichText::new(github::format_iso_to_local(d)).font(body_font(11.5)).color(pal::TEXT_MUTED));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if confirm.as_deref() == Some(tag) {
                if ui.button(tr("Vazgeç")).clicked() {
                    *action = Some(RowAction::CancelRemove);
                }
                if ui.button(tr("Evet, sil")).clicked() {
                    *action = Some(RowAction::Remove(tag.to_string()));
                }
                return;
            }
            if installed && !active {
                if ui.add_enabled(!busy, egui::Button::new(tr("Sil"))).clicked() {
                    *action = Some(RowAction::AskRemove(tag.to_string()));
                }
                if ui.add_enabled(!busy, egui::Button::new(tr("Etkinleştir"))).clicked() {
                    *action = Some(RowAction::Activate(tag.to_string()));
                }
            } else if !installed {
                if let Some(r) = rel {
                    let label = match size {
                        Some(s) if s > 0 => tf!("İndir ({0})", crate::archive::format_bytes(s)),
                        _ => tr("İndir").to_string(),
                    };
                    if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                        *action = Some(RowAction::Download(r.clone()));
                    }
                }
            }
            if let Some(url) = rel.and_then(|r| r.html_url.clone()) {
                if ui.small_button(tr("Notlar")).clicked() {
                    let _ = open::that(url);
                }
            }
        });
    });
    if let Some(n) = name.filter(|n| !n.is_empty() && *n != tag) {
        ui.label(RichText::new(n).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
    }
}
