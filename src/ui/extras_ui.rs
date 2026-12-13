//! v1.11.0 UI: update alerts, crash helper, save backups, shader cache info, mod profiles,
//! Discord Rich Presence. Logic lives in `crate::{update_alerts, crash, saves, shader_cache,
//! mod_profiles, discord}`.

use crate::app::{LarpLauncherApp, NavTab};
use crate::crash::{self, CrashInfo};
use crate::i18n::tr;
use crate::larp_versions::Active;
use crate::saves::{self, BackupInfo, BackupOutcome};
use crate::tf;
use crate::theme::{body_font, bold_font, card, mono_font, pal, status_pill};
use egui::{RichText, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

#[derive(Default)]
pub struct ExtrasState {
    pub stop_requested: bool,
    pub launched_at: Option<SystemTime>,
    pub last_crash: Option<CrashInfo>,
    report_rx: Option<Receiver<Result<PathBuf, String>>>,
    pub last_report: Option<PathBuf>,
    pub discord: Option<crate::discord::Presence>,
    pub discord_status: String,
    backups: Vec<BackupInfo>,
    backups_at: Option<Instant>,
    job_rx: Option<Receiver<Result<String, String>>>,
    pub job: Option<String>,
    confirm_restore: Option<String>,
    profile_name: String,
    /// Result of the last "Shader pipeline cache'i temizle", shown on the shader cache card.
    pub cache_clear_result: Option<(String, bool)>,
}

impl ExtrasState {
    /// Drain background jobs; returns a toast.
    pub fn poll(&mut self) -> Option<(String, bool)> {
        let mut toast = None;
        if let Some(rx) = &self.report_rx {
            if let Ok(r) = rx.try_recv() {
                self.report_rx = None;
                match r {
                    Ok(p) => {
                        toast = Some((tf!("Rapor paketi hazır: {0}", p.display()), false));
                        self.last_report = Some(p);
                    }
                    Err(e) => toast = Some((tf!("Rapor paketi oluşturulamadı: {0}", e), true)),
                }
            }
        }
        if let Some(rx) = &self.job_rx {
            if let Ok(r) = rx.try_recv() {
                self.job_rx = None;
                self.job = None;
                self.backups_at = None;
                toast = Some(match r {
                    Ok(m) => (m, false),
                    Err(e) => (e, true),
                });
            }
        }
        if let Some(d) = &self.discord {
            if let Ok(s) = d.status.lock() {
                self.discord_status = s.clone();
            }
        }
        toast
    }

    pub fn busy(&self) -> bool {
        self.report_rx.is_some() || self.job_rx.is_some()
    }

    fn run(&mut self, label: String, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(label);
        self.job_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
}

pub fn backup_outcome_text(o: &BackupOutcome) -> String {
    match o {
        BackupOutcome::Created { name, files, bytes, pruned } => {
            let mut s = tf!("Kayıtlar yedeklendi: {0} ({1} dosya, {2}).", name, files, saves::human_bytes(*bytes));
            if *pruned > 0 {
                s.push(' ');
                s.push_str(&tf!("{0} eski launcher yedeği temizlendi.", pruned));
            }
            s
        }
        BackupOutcome::Unchanged { latest } => tf!("Kayıtlar değişmemiş; son yedek yeterli ({0}).", latest),
        BackupOutcome::NoSaves => tr("Yedeklenecek kayıt yok (data\\*\\saves bulunamadı).").to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Game lifecycle hooks (called from app.rs)
// ---------------------------------------------------------------------------------------------

pub fn on_launch(app: &mut LarpLauncherApp) {
    app.extras.stop_requested = false;
    app.extras.launched_at = Some(SystemTime::now());
    app.extras.last_crash = None;
    let label = crate::ui::larp_versions_view::active_label(app);
    crate::shader_cache::record_launch(&app.config.paths, &label);
}

pub fn on_started(app: &mut LarpLauncherApp, preload_only: bool) {
    if preload_only || !app.config.extras.discord_rpc {
        return;
    }
    let id = app.config.extras.discord_client_id.trim().to_string();
    if !crate::discord::valid_client_id(&id) {
        app.extras.discord_status = tr("Discord client ID girilmemiş veya geçersiz.").to_string();
        return;
    }
    let label = crate::ui::larp_versions_view::active_label(app);
    let state = if label.is_empty() { String::new() } else { tf!("Sürüm: {0}", label) };
    app.extras.discord = Some(crate::discord::start(id, tr("CNF-Larp oynuyor").to_string(), state, std::process::id()));
}

pub fn on_finished(app: &mut LarpLauncherApp, exit: Option<(Option<i32>, f64, bool)>) {
    if let Some(d) = app.extras.discord.take() {
        d.stop();
    }
    let Some((code, elapsed, preload_only)) = exit else { return };
    if preload_only {
        return;
    }
    let started = app.extras.launched_at.unwrap_or(SystemTime::UNIX_EPOCH);
    let crash_log = crash::crash_log_since(&app.config.paths, started).is_some();
    if crash::is_abnormal(code, app.extras.stop_requested, crash_log) {
        let info = crash::collect(&app.config.paths, code, elapsed, started, &app.game_logs);
        app.push_toast(tf!("Oyun beklenmedik şekilde kapandı: {0}", info.code_text), true);
        app.extras.last_crash = Some(info);
        app.active_tab = NavTab::Dashboard;
    }
}

pub fn start_report(app: &mut LarpLauncherApp) {
    if app.extras.report_rx.is_some() {
        return;
    }
    let mods_list: Vec<String> = crate::mods::scan(&app.config.paths, false)
        .mods
        .iter()
        .map(|m| format!("{} | {} | {}", m.file_name, if m.enabled { "açık" } else { "kapalı" }, m.kind.label()))
        .collect();
    let input_cfg = app.config.clone();
    let active = crate::ui::larp_versions_view::active_label(app);
    let crash = app.extras.last_crash.clone();
    let lines = app.game_logs.clone();
    let (tx, rx) = mpsc::channel();
    app.extras.report_rx = Some(rx);
    std::thread::spawn(move || {
        let exe_sha = crate::archive::sha256_file(&input_cfg.paths.active_exe_path()).map(|(s, _)| s).unwrap_or_default();
        let input = crash::ReportInput {
            config: input_cfg,
            launcher_version: env!("CARGO_PKG_VERSION").to_string(),
            active_version: active,
            exe_sha256: exe_sha,
            crash,
            launcher_lines: lines,
            mods_list,
            gpu: crash::gpu_info(),
        };
        let _ = tx.send(crash::write_report(&input));
    });
}

// ---------------------------------------------------------------------------------------------
// Dashboard: update banners + crash card
// ---------------------------------------------------------------------------------------------

enum BannerAction {
    InstallRelease(crate::github::GhRelease),
    DismissRelease(String),
    Build,
    DismissCommit(String),
    OpenVersions,
}

/// Relation of the active source build's commit to the newest stable release's commit.
/// `None` while unknown (commit not recorded, offline without a cached answer, still checking).
pub fn source_relation(app: &mut LarpLauncherApp) -> Option<crate::commit_compare::Relation> {
    let newest = crate::update_alerts::newest_stable_windows(&app.larp_versions.releases)?;
    let tag = newest.tag_name.clone();
    let release = crate::commit_compare::release_commit(&tag, &app.larp_versions.installed, &app.larp_versions.releases)?;
    let active_sha = app.active_binary.sha256.as_deref();
    let source = crate::larp_versions::deployed_source_commit(&app.config.paths, active_sha)
        .or_else(|| crate::commit_compare::source_build_commit(active_sha, &app.archive_manifest))?;
    let p = app.config.paths.clone();
    let repo = p.source_path();
    let token = app.config.github_token.clone();
    app.commit_compare.get(&p, &repo, &release, &source, &token)
}

pub fn dashboard_banners(app: &mut LarpLauncherApp, ui: &mut Ui) {
    crash_card(app, ui);
    if !app.config.extras.update_alerts {
        return;
    }
    let neo = !app.config.edition.uses_larpcity_releases();
    // Offline / rate-limited: load_list falls back to the cached list.
    // Neo and Larp-Ayran must not pull larpcity/larp release zips into their own folders.
    if !neo {
        let token = app.config.github_token.clone();
        app.larp_versions.ensure_list(&app.config.paths, token);
    }
    if app.commit_compare.pending() {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    let active = app.larp_versions.active.clone().unwrap_or(Active::None);
    let installed: Vec<String> = app.larp_versions.installed.iter().map(|i| i.meta.tag.clone()).collect();
    // v1.11.1: for a source build, compare its commit with the newest release's commit.
    let relation = if matches!(active, Active::Source) {
        source_relation(app)
    } else {
        None
    };
    // v1.14.0: with no game exe the dashboard "Hızlı başlangıç" card offers the release instead.
    let rel_alert = if neo || matches!(active, Active::None) {
        None
    } else {
        crate::update_alerts::release_alert(&app.larp_versions.releases, &installed, &active, &app.config.extras.dismissed_release, relation)
    };
    let commit_alert = app.remote_status.as_ref().and_then(|st| {
        crate::update_alerts::commit_alert(&st.latest_commits, app.commits_ahead(), &active, &app.config.extras.dismissed_commit)
    });
    let busy = app.larp_versions.job.is_some() || app.is_building() || app.is_game_running();
    let mut action = None;
    if let Some(a) = &rel_alert {
        card(ui, Some(pal::GOLD), |ui| {
            ui.horizontal_wrapped(|ui| {
                status_pill(ui, tr("Yeni larp sürümü"), pal::GOLD);
                ui.label(RichText::new(&a.tag).font(mono_font(14.0)).color(pal::TEXT_PRIMARY));
                if !a.published.is_empty() {
                    ui.label(RichText::new(&a.published).font(body_font(11.5)).color(pal::TEXT_MUTED));
                }
            });
            for l in &a.changelog {
                ui.label(RichText::new(l).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let label = if a.installed { tr("Etkinleştir") } else { tr("İndir ve etkinleştir") };
                if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                    if let Some(r) = app.larp_versions.releases.iter().find(|r| r.tag_name == a.tag) {
                        action = Some(BannerAction::InstallRelease(r.clone()));
                    }
                }
                if ui.button(tr("Sürümler sayfası")).clicked() {
                    action = Some(BannerAction::OpenVersions);
                }
                if ui.button(tr("Bu sürüm için gösterme")).clicked() {
                    action = Some(BannerAction::DismissRelease(a.tag.clone()));
                }
            });
            ui.label(RichText::new(tr("Ayarlarınız, kayıtlarınız, modlarınız ve shader önbelleği korunur; yeni sürümün ilk açılışında shader'lar yeniden derlenir.")).font(body_font(11.0)).color(pal::TEXT_MUTED));
        });
        ui.add_space(10.0);
    }
    if let Some(c) = &commit_alert {
        card(ui, Some(pal::INFO), |ui| {
            ui.horizontal_wrapped(|ui| {
                status_pill(ui, tr("main'de yeni commit"), pal::INFO);
                let n = if c.more { format!("{}+", c.count) } else { c.count.to_string() };
                ui.label(RichText::new(tf!("Kaynak derlemenizden {0} commit ileride.", n)).font(body_font(12.5)).color(pal::TEXT_PRIMARY));
            });
            for l in &c.lines {
                ui.label(RichText::new(l).font(mono_font(11.5)).color(pal::TEXT_SECONDARY));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy, egui::Button::new(tr("Derle ve kur"))).clicked() {
                    action = Some(BannerAction::Build);
                }
                if ui.button(tr("Bu commit için gösterme")).clicked() {
                    action = Some(BannerAction::DismissCommit(c.head_sha.clone()));
                }
            });
        });
        ui.add_space(10.0);
    }
    match action {
        Some(BannerAction::InstallRelease(r)) => {
            let installed = app.larp_versions.installed.iter().any(|i| i.meta.tag.eq_ignore_ascii_case(&r.tag_name));
            let req = crate::confirm::request_for_install_activate(r, false, installed);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(BannerAction::DismissRelease(t)) => {
            app.config.extras.dismissed_release = t;
            app.save_config();
        }
        Some(BannerAction::Build) => {
            crate::confirm::ask(app, ui.ctx(), crate::confirm::request_for_build(crate::confirm::ConfirmAction::BannerBuild));
        }
        Some(BannerAction::DismissCommit(s)) => {
            app.config.extras.dismissed_commit = s;
            app.save_config();
        }
        Some(BannerAction::OpenVersions) => app.active_tab = NavTab::LarpVersions,
        None => {}
    }
}

fn crash_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let Some(c) = app.extras.last_crash.clone() else { return };
    let mut report = false;
    let mut close = false;
    card(ui, Some(pal::DANGER), |ui| {
        ui.horizontal_wrapped(|ui| {
            status_pill(ui, tr("Oyun çöktü"), pal::DANGER);
            ui.label(RichText::new(tf!("Çıkış: {0} · {1} sn", c.code_text, format!("{:.0}", c.elapsed_secs))).font(body_font(12.5)).color(pal::TEXT_PRIMARY));
        });
        if !c.errors.is_empty() {
            ui.label(RichText::new(tr("Hata satırları")).font(bold_font(12.0)).color(pal::TEXT_PRIMARY));
            for l in &c.errors {
                ui.label(RichText::new(l).font(mono_font(11.0)).color(pal::DANGER));
            }
        }
        if let Some(cl) = &c.crash_log {
            ui.label(RichText::new(tf!("larp çökme kaydı: {0}", cl.display())).font(body_font(11.0)).color(pal::TEXT_MUTED));
        }
        egui::CollapsingHeader::new(tf!("Son log satırları ({0})", c.log_path.display()))
            .id_salt("crash_tail")
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for l in c.crash_tail.iter().chain(c.log_tail.iter()) {
                        ui.label(RichText::new(l).font(mono_font(10.5)).color(pal::TEXT_SECONDARY));
                    }
                });
            });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let busy = app.extras.report_rx.is_some();
            if ui.add_enabled(!busy, egui::Button::new(tr("Rapor paketi oluştur"))).clicked() {
                report = true;
            }
            if busy {
                ui.spinner();
            }
            if let Some(p) = &app.extras.last_report {
                if ui.button(tr("Rapor klasörünü aç")).clicked() {
                    if let Some(d) = p.parent() {
                        let _ = open::that(d);
                    }
                }
            }
            if ui.button(tr("Kapat")).clicked() {
                close = true;
            }
        });
        ui.label(RichText::new(tr("Rapor: loglar, crashes.log, sürüm/BUILD bilgisi, gizli bilgileri maskelenmiş launcher ayarları, mod listesi ve GPU/sürücü. Kayıt dosyaları (saves) eklenmez; Windows kullanıcı adı gizlenir.")).font(body_font(11.0)).color(pal::TEXT_MUTED));
    });
    ui.add_space(10.0);
    if report {
        start_report(app);
    }
    if close {
        app.extras.last_crash = None;
    }
}

// ---------------------------------------------------------------------------------------------
// Shader cache (read-only, no delete)
// ---------------------------------------------------------------------------------------------

pub fn shader_cache_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let p = &app.config.paths;
    let owner = crate::shader_cache::load_owner(p);
    let mismatch = crate::shader_cache::mismatch(owner.as_ref(), &p.active_exe_name, crate::shader_cache::exe_fingerprint(p));
    let exe = p.active_exe_name.clone();
    let cache_dir = p.resolved_cache_dir();
    let d = app.disk_stats.clone();
    card(ui, None, |ui| {
        ui.label(RichText::new(tr("Shader önbelleği")).font(body_font(14.0)).color(pal::TEXT_PRIMARY));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("larp önbelleği:")).font(body_font(12.5)).color(pal::TEXT_MUTED));
            ui.label(RichText::new(crate::archive::format_bytes(d.cache_bytes)).font(mono_font(12.5)).color(pal::TEXT_PRIMARY));
            ui.label(RichText::new(crate::ui::short_path(&cache_dir.to_string_lossy(), 48)).font(mono_font(11.0)).color(pal::TEXT_SECONDARY));
        });
        if d.nv_dxcache_bytes > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("NVIDIA sürücü önbelleği (DXCache, tüm oyunlar):")).font(body_font(12.5)).color(pal::TEXT_MUTED));
                ui.label(RichText::new(crate::archive::format_bytes(d.nv_dxcache_bytes)).font(mono_font(12.5)).color(pal::TEXT_PRIMARY));
            });
        }
        match &owner {
            Some(o) => {
                ui.label(
                    RichText::new(tf!("Son kullanan: bin\\{0} · {1} · {2}", o.exe_name, if o.version_label.is_empty() { "?" } else { &o.version_label }, o.at))
                        .font(body_font(12.0))
                        .color(pal::TEXT_SECONDARY),
                );
            }
            None => {
                ui.label(RichText::new(tr("Hangi exe'nin kullandığı henüz kaydedilmedi (bir sonraki oyun açılışında kaydedilir).")).font(body_font(11.5)).color(pal::TEXT_MUTED));
            }
        }
        match mismatch {
            Some(crate::shader_cache::Mismatch::ExeName { was }) => {
                ui.label(RichText::new(tf!("Exe adı değişmiş ({0} → {1}). NVIDIA önbelleği exe adına göre tutulur: ilk açılışta shader'lar sıfırdan derlenir.", was, exe)).font(body_font(11.5)).color(pal::WARNING));
            }
            Some(crate::shader_cache::Mismatch::ExeChanged { was_label }) => {
                ui.label(RichText::new(tf!("Aktif exe, önbelleği son kullanan exe'den ({0}) farklı: ilk açılışta shader'lar yeniden derlenir (bir kez, yavaş açılış normaldir).", was_label)).font(body_font(11.5)).color(pal::WARNING));
            }
            None => {}
        }
        ui.label(RichText::new(tr("Sürüm değiştirmek shader'ların yeniden derlenmesine yol açar. Önbellek launcher tarafından asla kendiliğinden silinmez; yalnızca aşağıdaki düğmeyle ve iki onaydan sonra silinir. Exe adı korunduğu sürece NVIDIA önbelleği de korunur.")).font(body_font(11.0)).color(pal::TEXT_MUTED));
        ui.add_space(6.0);
        clear_cache_controls(app, ui);
    });
}

/// Why the cache cannot be cleared right now.
fn clear_cache_blocked(app: &LarpLauncherApp) -> Option<String> {
    let exe = app.config.paths.active_exe_name.clone();
    if app.is_game_running() || (!exe.trim().is_empty() && crate::patch::process_running_cached(&exe)) {
        return Some(tr("Oyun açıkken önbellek temizlenemez. Önce oyunu kapatın.").to_string());
    }
    if app.background_busy()
        || app.larp_versions.job.is_some()
        || app.ayran.busy()
        || app.extras.job.is_some()
    {
        return Some(tr("Bir derleme / kurulum işlemi sürerken önbellek temizlenemez.").to_string());
    }
    None
}

fn clear_cache_controls(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let blocked = clear_cache_blocked(app);
    let mut clicked = false;
    ui.horizontal_wrapped(|ui| {
        let button = ui.add_enabled(
            blocked.is_none(),
            egui::Button::new(RichText::new(tr("Shader pipeline cache'i temizle")).color(pal::DANGER)),
        );
        if button.clicked() {
            clicked = true;
        }
        if let Some(reason) = &blocked {
            ui.label(RichText::new(reason).font(body_font(11.5)).color(pal::TEXT_MUTED));
        }
    });
    if let Some((msg, err)) = &app.extras.cache_clear_result {
        ui.label(RichText::new(msg).font(body_font(12.0)).color(if *err { pal::DANGER } else { pal::SUCCESS }));
    }
    if clicked {
        let p = app.config.paths.clone();
        let targets = crate::shader_cache::clear_targets(&p);
        let (files, bytes) = crate::shader_cache::clearable_stat(&p);
        let folders: Vec<String> = targets.dirs.iter().map(|d| d.display().to_string()).collect();
        let req = crate::confirm::request_for_clear_shader_cache(
            app.config.edition.label(),
            &folders,
            files,
            &crate::archive::format_bytes(bytes),
        );
        let ctx = ui.ctx().clone();
        crate::confirm::ask(app, &ctx, req);
    }
}

/// After the first confirmation: re-check, then ask the final confirmation.
pub fn ask_clear_shader_cache_final(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    if let Some(reason) = clear_cache_blocked(app) {
        app.extras.cache_clear_result = Some((reason, true));
        return;
    }
    let req = crate::confirm::request_for_clear_shader_cache_final(app.config.edition.label());
    app.confirm.open(req);
    ctx.request_repaint();
}

/// After the second confirmation: clear this project's shader / pipeline cache.
pub fn clear_shader_cache_now(app: &mut LarpLauncherApp) {
    if let Some(reason) = clear_cache_blocked(app) {
        app.extras.cache_clear_result = Some((reason, true));
        return;
    }
    let report = crate::shader_cache::clear_project_cache(&app.config.paths);
    let mut msg = tf!(
        "Shader pipeline cache temizlendi: {0} dosya, {1} boşaltıldı.",
        report.files,
        crate::archive::format_bytes(report.bytes)
    );
    for why in report.refused.iter().chain(report.errors.iter()) {
        msg.push(' ');
        msg.push_str(why);
    }
    let err = !report.errors.is_empty() || !report.refused.is_empty();
    app.push_toast(msg.clone(), err);
    app.extras.cache_clear_result = Some((msg, err));
}

// ---------------------------------------------------------------------------------------------
// Mod profiles (Mods page)
// ---------------------------------------------------------------------------------------------

enum ProfileAction {
    Apply(usize),
    Save(String),
    Delete(usize),
}

/// Confirmed mod-profile switch (see `crate::confirm`).
pub fn apply_mod_profile(app: &mut LarpLauncherApp, i: usize) {
    let running = app.is_game_running() || crate::patch::process_running(&app.config.paths.active_exe_name);
    let Some(pr) = app.config.extras.mod_profiles.get(i).cloned() else { return };
    match crate::mod_profiles::apply(&app.config.paths, &pr, running) {
                Ok(rep) => {
                    let mut msg = tf!("{0} profiline geçildi ({1} açıldı, {2} kapatıldı).", pr.name, rep.enabled.len(), rep.disabled.len());
                    if !rep.missing.is_empty() {
                        msg.push(' ');
                        msg.push_str(&tf!("Bulunamayan: {0}", rep.missing.join(", ")));
                    }
                    app.refresh_conflicts(true);
                    if crate::conflicts::blocks(&app.conflict_hits) {
                        msg.push(' ');
                        msg.push_str(tr("Dikkat: çakışma var, oyunu başlatmadan önce çözün."));
                    }
                    app.push_toast(msg, false);
                }
                Err(e) => app.push_toast(e, true),
            }
    }

pub fn mod_profiles_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let running = app.is_game_running() || crate::patch::process_running_cached(&app.config.paths.active_exe_name);
    let current = crate::mod_profiles::matching_profile(&app.config.paths, &app.config.extras.mod_profiles).map(|p| p.name.clone());
    let mut action = None;
    card(ui, None, |ui| {
        ui.label(RichText::new(tr("Mod profilleri")).font(body_font(14.0)).color(pal::TEXT_PRIMARY));
        ui.label(RichText::new(tr("Açık modların adlandırılmış listesi. Geçişte modlar yalnızca mods\\ ile mods\\disabled\\ arasında taşınır; hiçbir şey silinmez, bin\\ (winmm.dll dahil) değişmez.")).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
        if running {
            ui.label(RichText::new(tr("Oyun açıkken mod profili değiştirilemez; önce oyunu kapatın.")).font(body_font(11.5)).color(pal::WARNING));
        }
        ui.add_space(4.0);
        for (i, pr) in app.config.extras.mod_profiles.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&pr.name).font(bold_font(13.0)).color(pal::TEXT_PRIMARY));
                if current.as_deref() == Some(pr.name.as_str()) {
                    status_pill(ui, tr("Aktif"), pal::MINT);
                }
                let list = if pr.enabled.is_empty() { tr("(tüm modlar kapalı)").to_string() } else { pr.enabled.join(", ") };
                ui.label(RichText::new(list).font(mono_font(11.0)).color(pal::TEXT_SECONDARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr("Sil")).on_hover_text(tr("Yalnızca profil kaydını siler; mod dosyalarına dokunmaz.")).clicked() {
                        action = Some(ProfileAction::Delete(i));
                    }
                    if ui.add_enabled(!running && current.as_deref() != Some(pr.name.as_str()), egui::Button::new(tr("Geç"))).clicked() {
                        action = Some(ProfileAction::Apply(i));
                    }
                });
            });
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.extras.profile_name).hint_text(tr("Profil adı")).desired_width(180.0));
            if ui.button(tr("Şu anki modları kaydet")).clicked() {
                action = Some(ProfileAction::Save(app.extras.profile_name.clone()));
            }
        });
    });
    match action {
        Some(ProfileAction::Apply(i)) => {
            let name = app.config.extras.mod_profiles.get(i).map(|p| p.name.clone()).unwrap_or_default();
            let req = crate::confirm::request_for_apply_profile(i, &name);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(ProfileAction::Delete(i)) => {
            let name = app.config.extras.mod_profiles.get(i).map(|p| p.name.clone()).unwrap_or_default();
            let req = crate::confirm::request_for_delete_profile(i, &name);
            crate::confirm::ask(app, ui.ctx(), req);
        }
        Some(ProfileAction::Save(name)) => {
            let mut list = app.config.extras.mod_profiles.clone();
            match crate::mod_profiles::save_current(&app.config.paths, &mut list, &name) {
                Ok(()) => {
                    app.config.extras.mod_profiles = list;
                    app.extras.profile_name.clear();
                    app.save_config();
                    app.push_toast(tf!("{0} profili kaydedildi.", name.trim()), false);
                }
                Err(e) => app.push_toast(e, true),
            }
        }
        None => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Save backups (Tools > Kayıt yedekleri)
// ---------------------------------------------------------------------------------------------

pub fn saves_tab(app: &mut LarpLauncherApp, ui: &mut Ui) {
    if app.extras.job.is_none() && app.extras.backups_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
        app.extras.backups = saves::list_backups(&app.config.paths);
        app.extras.backups_at = Some(Instant::now());
    }
    if app.extras.busy() {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
    let running = app.is_game_running() || crate::patch::process_running_cached(&app.config.paths.active_exe_name);
    let root = saves::backups_root(&app.config.paths);
    let mut backup_now = false;
    let mut ask_restore = None;
    let mut changed = false;
    card(ui, Some(pal::PINK), |ui| {
        ui.label(RichText::new(tr("Kayıt yedekleri")).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
        ui.label(RichText::new(tr("data\\*\\saves klasörleri, oyun her başlatılmadan önce <Larp>\\save-backups\\ içine tarihli bir klasöre kopyalanır. Orijinal kayıtlar yalnızca okunur. Kayıtlar değişmemişse yeni yedek alınmaz.")).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
        ui.add_space(6.0);
        changed |= ui.checkbox(&mut app.config.extras.save_backup_on_launch, tr("Oyunu başlatmadan önce kayıtları yedekle")).changed();
        ui.horizontal(|ui| {
            ui.label(tr("Saklanacak yedek sayısı:"));
            changed |= ui.add(egui::DragValue::new(&mut app.config.extras.save_backup_keep).range(1..=100)).changed();
            ui.label(RichText::new(tr("(fazlası silinir; yalnızca launcher'ın kendi yedek klasörleri)")).font(body_font(11.0)).color(pal::TEXT_MUTED));
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(app.extras.job.is_none(), egui::Button::new(tr("Şimdi yedekle"))).clicked() {
                backup_now = true;
            }
            if ui.button(tr("Yedek klasörünü aç")).clicked() {
                let _ = std::fs::create_dir_all(&root);
                let _ = open::that(&root);
            }
            if let Some(j) = &app.extras.job {
                ui.spinner();
                ui.label(j);
            }
        });
    });
    ui.add_space(10.0);
    card(ui, None, |ui| {
        ui.label(RichText::new(tf!("Yedekler ({0})", app.extras.backups.len())).font(body_font(14.0)).color(pal::TEXT_PRIMARY));
        if running {
            ui.label(RichText::new(tr("Oyun açıkken kayıt geri yüklenemez; önce oyunu kapatın.")).font(body_font(11.5)).color(pal::WARNING));
        }
        if app.extras.backups.is_empty() {
            ui.label(RichText::new(tr("Henüz yedek yok.")).color(pal::TEXT_MUTED));
        }
        for b in &app.extras.backups {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&b.name).font(mono_font(12.5)).color(pal::TEXT_PRIMARY));
                ui.label(RichText::new(tf!("{0} dosya · {1}", b.marker.files, saves::human_bytes(b.marker.bytes))).font(body_font(11.5)).color(pal::TEXT_MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!running && app.extras.job.is_none(), egui::Button::new(tr("Geri yükle"))).clicked() {
                        ask_restore = Some(b.name.clone());
                    }
                });
            });
        }
    });
    if changed {
        app.save_config();
    }
    if backup_now {
        let p = app.config.paths.clone();
        let keep = app.config.extras.save_backup_keep;
        app.extras.run(tr("Yedekleniyor…").to_string(), move || saves::backup_now(&p, "elle", keep).map(|o| backup_outcome_text(&o)));
    }
    if let Some(name) = ask_restore {
        let req = crate::confirm::request_for_restore_saves(name);
        crate::confirm::ask(app, ui.ctx(), req);
    }
}

/// Confirmed restore of a save backup (see `crate::confirm`).
pub fn start_restore_saves(app: &mut LarpLauncherApp, name: String) {
    app.extras.confirm_restore = None;
    let running = app.is_game_running() || crate::patch::process_running(&app.config.paths.active_exe_name);
    let p = app.config.paths.clone();
    let keep = app.config.extras.save_backup_keep;
    app.extras.run(tr("Geri yükleniyor…").to_string(), move || {
        let r = saves::restore(&p, &name, keep, running)?;
        Ok(tf!("{0} geri yüklendi ({1} dosya). Önceki hali: {2}", name, r.restored_files, backup_outcome_text(&r.safety_backup)))
    });
}

#[allow(dead_code)]
fn restore_modal(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    let Some(name) = app.extras.confirm_restore.clone() else { return };
    let mut decision = None;
    egui::Modal::new(egui::Id::new("restore_saves_modal")).show(ctx, |ui| {
        ui.set_max_width(460.0);
        ui.label(RichText::new(tr("Kayıtları geri yükle?")).font(bold_font(15.0)).color(pal::TEXT_PRIMARY));
        ui.add_space(6.0);
        ui.label(RichText::new(tf!("{0} yedeğindeki kayıt dosyaları data\\ içindeki kayıtların üzerine yazılacak. Önce şu anki kayıtların yedeği alınır; şu anda olup yedekte olmayan dosyalar silinmez.", name)).font(body_font(12.0)).color(pal::TEXT_SECONDARY));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button(tr("Vazgeç")).clicked() {
                decision = Some(false);
            }
            if ui.button(RichText::new(tr("Evet, geri yükle")).color(pal::WARNING)).clicked() {
                decision = Some(true);
            }
        });
    });
    match decision {
        Some(true) => {
            app.extras.confirm_restore = None;
            let running = app.is_game_running() || crate::patch::process_running(&app.config.paths.active_exe_name);
            let p = app.config.paths.clone();
            let keep = app.config.extras.save_backup_keep;
            app.extras.run(tr("Geri yükleniyor…").to_string(), move || {
                let r = saves::restore(&p, &name, keep, running)?;
                Ok(tf!("{0} geri yüklendi ({1} dosya). Önceki hali: {2}", name, r.restored_files, backup_outcome_text(&r.safety_backup)))
            });
        }
        Some(false) => app.extras.confirm_restore = None,
        None => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Settings: update alerts + Discord
// ---------------------------------------------------------------------------------------------

pub fn settings_card(app: &mut LarpLauncherApp, ui: &mut Ui) {
    let mut changed = false;
    card(ui, None, |ui| {
        ui.label(RichText::new(tr("Bildirimler ve Discord")).font(bold_font(14.5)).color(pal::TEXT_PRIMARY));
        changed |= ui.checkbox(&mut app.config.extras.update_alerts, tr("Yeni larp sürümü / main commit bildirimi (ana sayfada)")).changed();
        if !app.config.extras.dismissed_release.is_empty() || !app.config.extras.dismissed_commit.is_empty() {
            if ui.small_button(tr("Gizlenen bildirimleri geri getir")).clicked() {
                app.config.extras.dismissed_release.clear();
                app.config.extras.dismissed_commit.clear();
                changed = true;
            }
        }
        ui.add_space(8.0);
        changed |= ui.checkbox(&mut app.config.extras.discord_rpc, tr("Discord'da \"CNF-Larp oynuyor\" göster (Rich Presence)")).changed();
        ui.horizontal(|ui| {
            ui.label(tr("Discord client ID:"));
            changed |= ui.add(egui::TextEdit::singleline(&mut app.config.extras.discord_client_id).desired_width(200.0).hint_text("123456789012345678")).changed();
            let id = app.config.extras.discord_client_id.trim();
            if !id.is_empty() && !crate::discord::valid_client_id(id) {
                status_pill(ui, tr("geçersiz"), pal::WARNING);
            }
        });
        ui.label(RichText::new(tr("Client ID için discord.com/developers/applications adresinde bir uygulama oluşturun (adı Discord'da oyun adı olarak görünür) ve Application ID'yi buraya yapıştırın. Launcher hazır bir ID içermez.")).font(body_font(11.0)).color(pal::TEXT_MUTED));
        if !app.extras.discord_status.is_empty() {
            ui.label(RichText::new(&app.extras.discord_status).font(body_font(11.5)).color(pal::TEXT_SECONDARY));
        }
        ui.add_space(8.0);
        changed |= ui.checkbox(&mut app.config.extras.close_gui_on_launch, tr("Oyun başlayınca launcher'ı kapat ve bekçiyle geri aç")).changed();
        ui.add(egui::Label::new(RichText::new(tr("Launcher penceresi oyun açıkken ekran kartı belleği (VRAM) tutmaz. Küçük bir bekçi konsolu oyunu izler; oyun kapanınca launcher aynı proje ile geri açılır. Discord durumu açıkken ya da bir indirme/derleme sürerken launcher açık kalır.")).font(body_font(11.0)).color(pal::TEXT_MUTED)).wrap());
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Masaüstüne Oyna kısayolu oluştur")).on_hover_text(tr("Arayüzü açmadan oyunu başlatır (Larp-Launcher.exe --play) ve bekçi olarak bekler.")).clicked() {
                match crate::watcher::create_desktop_shortcut(app.config.edition) {
                    Ok(p) => app.push_toast(tf!("Kısayol oluşturuldu: {0}", p.display()), false),
                    Err(e) => app.push_toast(tf!("Kısayol oluşturulamadı: {0}", e), true),
                }
            }
        });
        if !app.config.extras.confirm_skip.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tf!("\"Bir daha sorma\" ile kapatılan onaylar: {0}", app.config.extras.confirm_skip.len())).font(body_font(12.0)).color(pal::TEXT_SECONDARY));
                if ui.small_button(tr("Onayları yeniden aç")).clicked() {
                    app.config.extras.confirm_skip.clear();
                    changed = true;
                }
            });
        }
    });
    if changed {
        app.save_config();
    }
}
