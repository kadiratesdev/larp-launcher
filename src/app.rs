use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::archive::{
    ActiveBinaryInfo, ArchiveManifest, LegacyBackupCandidate, delete_archived_build,
    ensure_active_is_archived, import_legacy_exe, inspect_active_binary, load_manifest,
    restore_archived_build, save_manifest, scan_legacy_backups,
};
use crate::builder::{
    BuildEvent, BuildPhase, ToolchainReport, detect_toolchain, spawn_build_pipeline,
};
use crate::config::{LauncherConfig, ToolchainMode};
use crate::github::{GhError, RepoRemoteStatus, count_commits_ahead, fetch_branches, fetch_repo_status};
use crate::updater::{self, UpdateState};
use crate::runner::{
    DiskStats, GameEvent, apply_nv_profile_elevated, compute_disk_stats, run_larp_utility,
    spawn_game,
};
use crate::theme::{self, body_font, pal};
use crate::ui::{build_view, dashboard, settings_view, sidebar, titlebar, tools_view};
use egui::{Align2, Color32, CornerRadius, Margin, Pos2, Stroke};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Dashboard,
    Build,
    Settings,
    Mods,
    Tools,
    Versions,
    LarpVersions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    Directories,
    ConsolePerf,
    DisplayMfg,
    AudioMemory,
    Controls,
    ProfilesCustom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsSubTab {
    Utilities,
    TurkishPatch,
    LegacyImport,
    LogViewer,
    ControlsIni,
    SaveBackups,
}

pub struct ToastMessage {
    pub text: String,
    pub is_error: bool,
    pub created_at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    Picker,
    Game,
    SaveEditor,
}

pub struct LarpLauncherApp {
    pub config: LauncherConfig,
    /// The game edition is held separately in the project configuration.
    pub mode: AppMode,
    pub save_editor: crate::ui::save_editor_view::SaveEditor,
    /// v1.14.0: guided tour + release-first onboarding.
    pub tour: crate::ui::tour::TourState,
    pub onboarding: crate::ui::onboarding::OnboardingState,
    /// v1.14.0: open "Emin misin?" confirmation.
    pub confirm: crate::confirm::ConfirmState,
    /// v1.14.0: "?" help for the dashboard quick settings card.
    pub quick_help: crate::ui::quick_help::QuickHelpState,
    pub active_tab: NavTab,
    pub settings_subtab: SettingsSubTab,
    pub tools_subtab: ToolsSubTab,

    // Archive state
    pub archive_manifest: ArchiveManifest,
    pub active_binary: ActiveBinaryInfo,
    pub legacy_backups: Vec<LegacyBackupCandidate>,
    pub archive_filter: String,
    pub editing_archive_id: Option<String>,
    pub editing_archive_label: String,

    // GitHub state
    pub remote_status: Option<RepoRemoteStatus>,
    pub remote_error: Option<String>,
    pub remote_rate_limited: bool,
    pub checking_github: bool,
    github_rx: Option<Receiver<Result<RepoRemoteStatus, GhError>>>,
    last_github_check: Instant,
    pub branches: Vec<String>,
    branches_rx: Option<Receiver<Result<Vec<String>, GhError>>>,
    branches_requested: bool,

    // Self-update
    pub update: UpdateState,
    pub versions: crate::ui::versions_view::VersionsState,
    pub offline: bool,
    window_saved_at: Instant,

    // Toolchain state
    pub toolchain: ToolchainReport,
    toolchain_rx: Option<Receiver<ToolchainReport>>,
    pub toolchain_checked: bool,
    pub tools: crate::installer::InstallerState,
    pub patch: crate::patch::PatchUi,
    pub deps: crate::deps::DepsUi,
    pub mods: crate::mods::ModsUi,
    pub trainer: crate::trainer::TrainerUi,
    pub tr_yama: crate::tr_yama::TrYamaUi,
    pub import_ui: crate::project_import::ImportUi,
    pub kerosene: crate::kerosene::KeroseneUi,
    pub optiscaler: crate::optiscaler::OptiUi,
    pub xemfg: crate::xemfg::XeUi,
    pub truekeys: crate::truekeys::TrueKeysUi,
    pub larp_versions: crate::ui::larp_versions_view::LarpVersionsUi,
    /// v1.15.0: Larp-Ayran release tracking (release-only project).
    pub ayran: crate::ui::ayran_view::AyranUi,
    pub extras: crate::ui::extras_ui::ExtrasState,
    pub commit_compare: crate::commit_compare::CompareState,
    /// Conflict check (clashing options), refreshed every few seconds.
    pub conflict_facts: crate::conflicts::Facts,
    pub conflict_hits: Vec<crate::conflicts::Hit>,
    conflict_at: Option<std::time::Instant>,
    /// Launch held back by a blocking conflict: Some(preload_only).
    pub conflict_prompt: Option<bool>,

    // Build state
    pub build_phase: BuildPhase,
    pub build_progress: f32,
    pub build_progress_detail: String,
    pub build_logs: Vec<String>,
    build_rx: Option<Receiver<BuildEvent>>,
    build_cancel: Option<Arc<AtomicBool>>,

    // Game runtime state
    pub game_running_pid: Option<u32>,
    /// The game was started with its output going straight to the log file (the launcher may close).
    pub detach_launch: bool,
    /// (pid, log) of a detached launch: start the watcher and close the window.
    pub handoff: Option<(u32, std::path::PathBuf)>,
    pub game_started_at: Option<Instant>,
    pub game_input_ready: bool,
    pub last_game_exit_code: Option<i32>,
    pub game_logs: Vec<String>,
    game_rx: Option<Receiver<GameEvent>>,
    game_stop: Option<Arc<AtomicBool>>,

    // Tools & UI buffers
    pub utility_output: String,
    pub disk_stats: DiskStats,
    pub computing_disk_stats: bool,
    disk_stats_rx: Option<Receiver<DiskStats>>,
    pub log_search_filter: String,
    pub disk_log_buffer: String,
    pub controls_ini_buffer: String,
    pub new_profile_name: String,
    pub new_env_key: String,
    pub new_env_val: String,

    // Toast notification
    toast: Option<ToastMessage>,

    // Optional headless visual capture via LARP_CAPTURE_BMP env var
    capture_bmp_path: Option<String>,
    capture_frames: u32,
    capture_requested: bool,
    window_fitted: bool,
    chrome_applied: bool,
}

impl LarpLauncherApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut config = LauncherConfig::load_or_create();
        if let Some(pr) = crate::watcher::startup().project {
            if config.edition != pr {
                config.activate(pr);
            }
        }
        // Game exe name: keep the name the user already has in bin\ (larp.exe when none).
        {
            let detected = crate::config::detect_game_exe_name(
                &config.paths.bin_dir(),
                &config.paths.active_exe_name,
            );
            if detected != config.paths.active_exe_name.trim() {
                config.paths.active_exe_name = detected;
                let _ = config.save();
            }
        }
        // Language: LARP_LANG override > saved choice > Windows UI language > English.
        let lang = std::env::var("LARP_LANG")
            .ok()
            .and_then(|v| crate::i18n::Lang::from_code(&v))
            .or(config.language)
            .unwrap_or_else(crate::i18n::detect_system);
        if config.language.is_none() && std::env::var("LARP_LANG").is_err() {
            config.language = Some(lang);
            let _ = config.save();
        }
        crate::i18n::set_lang(lang);
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_theme(&cc.egui_ctx);
        let archive_dir = config.paths.resolved_archive_dir();
        let archive_manifest = load_manifest(&archive_dir);
        let active_binary =
            inspect_active_binary(&config.paths.active_exe_path(), &archive_manifest);
        let legacy_backups =
            scan_legacy_backups(&config.paths.bin_dir(), &config.paths.active_exe_name);

        let mut app = Self {
            config,
            mode: AppMode::Picker,
            save_editor: Default::default(),
            confirm: Default::default(),
            quick_help: Default::default(),
            tour: Default::default(),
            onboarding: Default::default(),
            // Optional start tab for headless captures (LARP_START_TAB=build|settings|tools)
            active_tab: match std::env::var("LARP_START_TAB").unwrap_or_default().as_str() {
                "build" => NavTab::Build,
                "settings" => NavTab::Settings,
                "tools" => NavTab::Tools,
                "mods" => NavTab::Mods,
                "versions" => NavTab::Versions,
                "larp-versions" => NavTab::LarpVersions,
                _ => NavTab::Dashboard,
            },
            settings_subtab: match std::env::var("LARP_START_SUBTAB").unwrap_or_default().as_str() {
                "console" => SettingsSubTab::ConsolePerf,
                "display" => SettingsSubTab::DisplayMfg,
                "audio" => SettingsSubTab::AudioMemory,
                "controls" => SettingsSubTab::Controls,
                "profiles" => SettingsSubTab::ProfilesCustom,
                _ => SettingsSubTab::Directories,
            },
            tools_subtab: match std::env::var("LARP_START_SUBTAB").unwrap_or_default().as_str() {
                "patch" => ToolsSubTab::TurkishPatch,
                "legacy" => ToolsSubTab::LegacyImport,
                "logs" => ToolsSubTab::LogViewer,
                "controlsini" => ToolsSubTab::ControlsIni,
                "saves" => ToolsSubTab::SaveBackups,
                _ => ToolsSubTab::Utilities,
            },

            archive_manifest,
            active_binary,
            legacy_backups,
            archive_filter: String::new(),
            editing_archive_id: None,
            editing_archive_label: String::new(),

            remote_status: None,
            remote_error: None,
            remote_rate_limited: false,
            checking_github: false,
            github_rx: None,
            last_github_check: Instant::now(),
            branches: Vec::new(),
            branches_rx: None,
            branches_requested: false,
            update: UpdateState::default(),
            versions: Default::default(),
            offline: false,
            window_saved_at: Instant::now(),

            toolchain: ToolchainReport::default(),
            toolchain_rx: None,
            toolchain_checked: false,
            tools: crate::installer::InstallerState::new(),
            patch: crate::patch::PatchUi::new(),
            deps: crate::deps::DepsUi::new(),
            mods: crate::mods::ModsUi::default(),
            trainer: crate::trainer::TrainerUi::default(),
            tr_yama: crate::tr_yama::TrYamaUi::default(),
            import_ui: crate::project_import::ImportUi::default(),
            kerosene: crate::kerosene::KeroseneUi::default(),
            optiscaler: crate::optiscaler::OptiUi::default(),
            xemfg: crate::xemfg::XeUi::default(),
            truekeys: crate::truekeys::TrueKeysUi::default(),
            larp_versions: crate::ui::larp_versions_view::LarpVersionsUi::default(),
            ayran: Default::default(),
            extras: Default::default(),
            commit_compare: Default::default(),
            conflict_facts: crate::conflicts::Facts::default(),
            conflict_hits: Vec::new(),
            conflict_at: None,
            conflict_prompt: None,

            build_phase: BuildPhase::Idle,
            build_progress: 0.0,
            build_progress_detail: String::new(),
            build_logs: Vec::new(),
            build_rx: None,
            build_cancel: None,

            game_running_pid: None,
            detach_launch: false,
            handoff: None,
            game_started_at: None,
            game_input_ready: false,
            last_game_exit_code: None,
            game_logs: Vec::new(),
            game_rx: None,
            game_stop: None,

            utility_output: String::new(),
            disk_stats: DiskStats::default(),
            computing_disk_stats: false,
            disk_stats_rx: None,
            log_search_filter: String::new(),
            disk_log_buffer: String::new(),
            controls_ini_buffer: String::new(),
            new_profile_name: String::new(),
            new_env_key: String::new(),
            new_env_val: String::new(),

            toast: None,
            capture_bmp_path: std::env::var("LARP_CAPTURE_BMP").ok().filter(|s| !s.is_empty()),
            capture_frames: 0,
            capture_requested: false,
            window_fitted: false,
            chrome_applied: false,
        };

        // Capture/test launches never touch the network and never self-update.
        app.offline = app.capture_bmp_path.is_some()
            || std::env::vars().any(|(k, _)| k.starts_with("LARP_CAPTURE_"));
        crate::github::set_offline(app.offline);
        crate::mod_manage::prewarm(&app.config.paths);
        // Reopened by the watcher after the game ended: show what a normal exit would have shown.
        if let Some(x) = crate::watcher::startup().exited {
            let started = crate::watcher::startup().launched_unix;
            if started > 0 {
                app.extras.launched_at = Some(std::time::UNIX_EPOCH + Duration::from_secs(started));
            }
            app.last_game_exit_code = x.code;
            app.push_toast(
                tf!("Oyun kapandı (çıkış kodu: {0}, süre: {1} sn).", format!("{:?}", x.code), format!("{:.1}", x.elapsed_secs)),
                x.code.is_some_and(|c| c != 0),
            );
            crate::ui::extras_ui::on_finished(&mut app, Some((x.code, x.elapsed_secs, false)));
        }
        if app.capture_bmp_path.is_some()
            && std::env::var("LARP_CAPTURE_DEPS_MODAL").ok().as_deref() == Some("1")
        {
            let missing = crate::deps::required_missing(&app.config);
            if !missing.is_empty() {
                app.deps.launch_prompt = Some(crate::deps::PendingLaunchPrompt {
                    preload_only: false,
                    missing,
                });
            }
        }
        updater::cleanup_old();
        if app.config.auto_update && !app.offline {
            app.start_update_check(false);
        }
        if let Some(ed) = crate::edition::startup_edition() {
            app.enter_mode(ed, false);
        }
        app
    }

    /// Open one project. `reset_ui` returns to the home screen (a manual switch).
    pub fn enter_mode(&mut self, edition: crate::edition::GameEdition, reset_ui: bool) {
        if self.mode == AppMode::Game
            && (self.is_building() || self.is_game_running() || self.deps.running || self.tools.running || self.ayran.busy())
        {
            self.push_toast(tr("Oyun, derleme veya kurulum sürerken proje değiştirilemez."), true);
            return;
        }
        self.config.activate(edition);
        {
            let detected = crate::config::detect_game_exe_name(
                &self.config.paths.bin_dir(),
                &self.config.paths.active_exe_name,
            );
            if detected != self.config.paths.active_exe_name.trim() {
                self.config.paths.active_exe_name = detected;
            }
        }
        let _ = self.config.save();
        self.mode = AppMode::Game;
        if reset_ui {
            self.active_tab = NavTab::Dashboard;
            self.build_logs.clear();
            self.game_logs.clear();
            self.utility_output.clear();
        }
        self.branches.clear();
        self.branches_requested = false;
        self.branches_rx = None;
        self.remote_status = None;
        self.remote_error = None;
        self.github_rx = None;
        self.checking_github = false;
        self.mods.report = None;
        self.mods.dirty = true;
        self.larp_versions.reset_remote();
        self.ayran.reset();
        self.conflict_at = None;
        self.refresh_archive_state();
        if !edition.is_release_only() {
            self.refresh_toolchain();
        }
        self.refresh_disk_stats();
        if edition.is_larp() {
            let src = self.config.paths.source_path();
            thread::spawn(move || {
                if let Some((old, new)) = crate::builder::migrate_origin_remote(&src) {
                    eprintln!("origin remote: {old} -> {new}");
                }
            });
        }
        if self.config.build.auto_check_updates && !edition.is_release_only() {
            let max_age = self.config.build.auto_check_interval_mins.max(5) as i64 * 60;
            self.spawn_github_check(max_age);
        }
        if edition.is_ayran() {
            crate::ui::ayran_view::start_check(self);
        }
        if reset_ui {
            self.push_toast(tf!("Aktif proje: {0}", edition.label()), false);
        }
    }

    pub fn leave_mode(&mut self) {
        if self.mode == AppMode::SaveEditor {
            self.mode = AppMode::Picker;
            return;
        }
        if self.mode == AppMode::Picker {
            return;
        }
        if self.is_building() || self.is_game_running() || self.deps.running || self.tools.running || self.ayran.busy() {
            self.push_toast(tr("Oyun, derleme veya kurulum sürerken proje değiştirilemez."), true);
            return;
        }
        self.tour.active = false;
        self.onboarding.welcome_open = false;
        let _ = self.config.save();
        self.mode = AppMode::Picker;
    }

    pub fn push_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastMessage {
            text: msg.into(),
            is_error,
            created_at: Instant::now(),
        });
    }

    pub fn save_config(&mut self) {
        if let Err(e) = self.config.save() {
            self.push_toast(e, true);
        }
    }

    pub fn apply_profile(&mut self, index: usize) {
        if let Some(prof) = self.config.profiles.get(index).cloned() {
            self.config.launch = prof.launch;
            self.config.active_profile_name = prof.name.clone();
            self.save_config();
            self.push_toast(tf!("Profil yüklendi: {0}", prof.name), false);
        }
    }

    pub fn set_language(&mut self, lang: crate::i18n::Lang, ctx: &egui::Context) {
        crate::i18n::set_lang(lang);
        self.config.language = Some(lang);
        self.save_config();
        ctx.request_repaint();
    }

    pub fn is_building(&self) -> bool {
        self.build_rx.is_some()
    }

    /// Anything that writes files or downloads in the background: the launcher must not close then.
    pub fn background_busy(&self) -> bool {
        use crate::updater::UpdatePhase;
        self.is_building()
            || self.deps.running
            || self.tools.running
            || self.mods.busy
            || self.trainer.busy
            || self.kerosene.busy
            || self.optiscaler.busy
            || self.xemfg.busy
            || self.truekeys.busy
            || self.tr_yama.busy
            || self.import_ui.busy
            || matches!(self.update.phase, UpdatePhase::Downloading(_) | UpdatePhase::Applying(..))
    }

    /// After a detached game start: hand over to the watcher console and close this window.
    fn maybe_handoff(&mut self, ctx: &egui::Context) {
        let Some((pid, log)) = self.handoff.take() else { return };
        self.detach_launch = false;
        if self.background_busy() || crate::watcher::watcher_running() {
            self.push_toast(tr("Bir işlem sürdüğü için launcher açık kalıyor."), false);
            return;
        }
        self.save_config();
        match crate::watcher::spawn_watcher(pid, self.config.edition, crate::watcher::now_unix(), Some(&log)) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.push_toast(tf!("Bekçi başlatılamadı, launcher açık kalıyor: {0}", e), true),
        }
    }

    pub fn is_game_running(&self) -> bool {
        self.game_running_pid.is_some()
    }

    pub fn game_elapsed_display(&self) -> String {
        if let Some(started) = self.game_started_at {
            let secs = started.elapsed().as_secs();
            let mins = secs / 60;
            let rem = secs % 60;
            format!("{mins:02}:{rem:02}")
        } else {
            "00:00".to_string()
        }
    }

    pub fn active_commit_sha(&self) -> String {
        if let Some(ref id) = self.active_binary.matched_archive_id {
            if let Some(entry) = self.archive_manifest.entries.iter().find(|e| &e.id == id) {
                return entry.commit_sha.clone();
            }
        }
        String::new()
    }

    pub fn active_short_sha(&self) -> String {
        if let Some(ref id) = self.active_binary.matched_archive_id {
            if let Some(entry) = self.archive_manifest.entries.iter().find(|e| &e.id == id) {
                return entry.short_sha.clone();
            }
        }
        if self.active_binary.exists {
            if let Some(ref sha) = self.active_binary.sha256 {
                return format!("~{}", &sha[..7.min(sha.len())]);
            }
            tr("mevcut").to_string()
        } else {
            tr("yok").to_string()
        }
    }

    pub fn commits_ahead(&self) -> Option<usize> {
        let st = self.remote_status.as_ref()?;
        let active_sha = self.active_commit_sha();
        count_commits_ahead(&st.latest_commits, &active_sha)
    }

    pub fn refresh_archive_state(&mut self) {
        let archive_dir = self.config.paths.resolved_archive_dir();
        self.archive_manifest = load_manifest(&archive_dir);
        self.active_binary =
            inspect_active_binary(&self.config.paths.active_exe_path(), &self.archive_manifest);
        self.legacy_backups = scan_legacy_backups(
            &self.config.paths.bin_dir(),
            &self.config.paths.active_exe_name,
        );
    }

    pub fn snapshot_current_active(&mut self) {
        let archive_dir = self.config.paths.resolved_archive_dir();
        let active_exe = self.config.paths.active_exe_path();
        match ensure_active_is_archived(&archive_dir, &active_exe, &mut self.archive_manifest) {
            Ok(Some(entry)) => {
                self.refresh_archive_state();
                self.push_toast(
                    tf!("Aktif sürüm arşive kaydedildi ({0}).", entry.short_sha),
                    false,
                );
            }
            Ok(None) => self.push_toast(tr("Mevcut sürüm zaten arşivde kayıtlı."), false),
            Err(e) => self.push_toast(e, true),
        }
    }

    pub fn restore_archive_entry(&mut self, entry_id: &str) {
        if self.is_game_running() {
            self.push_toast(tr("Oyun çalışırken sürüm değiştirilemez!"), true);
            return;
        }
        if let Some(tag) = crate::larp_versions::current(&self.config.paths).active_release() {
            self.push_toast(
                tf!("Aktif oyun sürümü {0}. Arşivden bir derlemeye dönmek için önce Oyun sürümleri sayfasında \"Kaynak derlemesine geç\"e basın.", tag),
                true,
            );
            return;
        }
        let archive_dir = self.config.paths.resolved_archive_dir();
        let active_exe = self.config.paths.active_exe_path();
        match restore_archived_build(
            &archive_dir,
            &active_exe,
            entry_id,
            &mut self.archive_manifest,
        ) {
            Ok(entry) => {
                self.refresh_archive_state();
                self.push_toast(
                    tf!("{0} sürümü {1} olarak aktif edildi (pipeline cache korundu).", entry.short_sha, self.config.paths.active_exe_name),
                    false,
                );
            }
            Err(e) => self.push_toast(e, true),
        }
    }

    pub fn delete_archive_entry(&mut self, entry_id: &str) {
        let archive_dir = self.config.paths.resolved_archive_dir();
        match delete_archived_build(&archive_dir, entry_id, &mut self.archive_manifest) {
            Ok(()) => {
                self.refresh_archive_state();
                self.push_toast(tr("Arşiv sürümü silindi."), false);
            }
            Err(e) => self.push_toast(e, true),
        }
    }

    pub fn toggle_archive_pin(&mut self, entry_id: &str) {
        if let Some(entry) = self
            .archive_manifest
            .entries
            .iter_mut()
            .find(|e| e.id == entry_id)
        {
            entry.pinned = !entry.pinned;
            let archive_dir = self.config.paths.resolved_archive_dir();
            let _ = save_manifest(&archive_dir, &self.archive_manifest);
        }
    }

    pub fn update_archive_label(&mut self, entry_id: &str, new_label: String) {
        if let Some(entry) = self
            .archive_manifest
            .entries
            .iter_mut()
            .find(|e| e.id == entry_id)
        {
            entry.label = new_label.trim().to_string();
            let archive_dir = self.config.paths.resolved_archive_dir();
            if let Err(e) = save_manifest(&archive_dir, &self.archive_manifest) {
                self.push_toast(e, true);
            } else {
                self.push_toast(tr("Arşiv etiketi güncellendi."), false);
            }
        }
    }

    pub fn import_single_legacy_backup(&mut self, path: &Path, move_file: bool) {
        let archive_dir = self.config.paths.resolved_archive_dir();
        match import_legacy_exe(path, &archive_dir, &mut self.archive_manifest, move_file) {
            Ok(true) => {
                self.refresh_archive_state();
                self.push_toast(tr("Eski yedek sol arşiv menüsüne aktarıldı."), false);
            }
            Ok(false) => self.push_toast(tr("Bu dosya (aynı SHA-256) zaten arşivde mevcut."), false),
            Err(e) => self.push_toast(e, true),
        }
    }

    pub fn import_all_legacy_backups(&mut self, move_files: bool) {
        let archive_dir = self.config.paths.resolved_archive_dir();
        let candidates = self.legacy_backups.clone();
        let mut added = 0usize;
        let mut skipped = 0usize;
        for c in candidates {
            match import_legacy_exe(&c.path, &archive_dir, &mut self.archive_manifest, move_files) {
                Ok(true) => added += 1,
                Ok(false) => skipped += 1,
                Err(e) => {
                    self.push_toast(e, true);
                    break;
                }
            }
        }
        self.refresh_archive_state();
        self.push_toast(
            tf!("{0} eski yedek arşive aktarıldı ({1} zaten mevcuttu).", added, skipped),
            false,
        );
    }

    /// Manual / periodic check: conditional request (ETag), never counted when unchanged.
    pub fn check_github_updates(&mut self) {
        self.spawn_github_check(0);
    }

    fn spawn_github_check(&mut self, max_age_secs: i64) {
        if self.checking_github {
            return;
        }
        if self.config.edition.is_release_only() {
            // Release-only project: the release check replaces the commit / branch check.
            crate::ui::ayran_view::start_check(self);
            return;
        }
        self.checking_github = true;
        self.remote_error = None;
        self.last_github_check = Instant::now();

        let slug = self.config.build.repo_slug.clone();
        let branch = self.config.build.branch.clone();
        let token = self.config.github_token.clone();
        let (tx, rx) = mpsc::channel();
        self.github_rx = Some(rx);

        thread::spawn(move || {
            let res = fetch_repo_status(&slug, &branch, &token, max_age_secs);
            let _ = tx.send(res);
        });
    }

    /// Called when the branch picker is opened; served from a 24 h cache.
    pub fn request_branches(&mut self) {
        if self.branches_requested || self.branches_rx.is_some() {
            return;
        }
        self.branches_requested = true;
        let slug = self.config.build.repo_slug.clone();
        let token = self.config.github_token.clone();
        let (tx, rx) = mpsc::channel();
        self.branches_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(fetch_branches(&slug, &token, false));
        });
    }

    pub fn start_update_check(&mut self, manual: bool) {
        if self.offline || self.update.busy() {
            return;
        }
        let token = self.config.github_token.clone();
        self.update.start(token, manual);
    }

    /// True when nothing that must not be interrupted is running.
    pub fn is_idle(&self) -> bool {
        !self.is_game_running()
            && !self.is_building()
            && !self.tools.running
            && !self.deps.running
            && !self.ayran.busy()
    }

    pub fn refresh_toolchain(&mut self) {
        let dxc_override = self.config.build.dxc_path.clone();
        let (tx, rx) = mpsc::channel();
        self.toolchain_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(detect_toolchain(&dxc_override));
        });
        let custom = match &self.config.build.toolchain {
            ToolchainMode::Custom(c) => Some(c.clone()),
            _ => None,
        };
        self.tools.start_detect(
            self.config.paths.source_path(),
            self.config.build.repo_slug.clone(),
            self.config.build.branch.clone(),
            custom,
        );
    }

    /// Start the one-click prerequisite installer for the given tools.
    pub fn start_tool_install(&mut self, ids: &[crate::installer::ToolId], force: bool) {
        let items = ids
            .iter()
            .map(|&id| crate::installer::InstallItem { id, force })
            .collect();
        self.tools.log.clear();
        self.tools.start_install(items);
    }

    pub fn refresh_disk_stats(&mut self) {
        if self.computing_disk_stats {
            return;
        }
        self.computing_disk_stats = true;
        let cfg = self.config.clone();
        let (tx, rx) = mpsc::channel();
        self.disk_stats_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(compute_disk_stats(&cfg));
        });
    }

    pub fn start_build(&mut self) {
        if self.is_building() {
            return;
        }
        if self.config.edition.is_release_only() {
            // Larp-Ayran is never built from source; it only installs releases.
            self.push_toast(tr("Larp-Ayran derlenmez; yalnızca yayınlanan sürüm kurulur."), true);
            return;
        }
        if self.is_game_running() {
            self.push_toast(tr("Oyun açıkken derleme kurulumu yapılamaz; önce oyunu kapatın."), true);
            return;
        }

        self.build_logs.clear();
        self.build_phase = BuildPhase::Fetching;
        self.build_progress = 0.03;
        self.build_progress_detail = tr("Başlatılıyor...").to_string();

        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.build_rx = Some(rx);
        self.build_cancel = Some(Arc::clone(&cancel));

        spawn_build_pipeline(
            self.config.paths.clone(),
            self.config.build.clone(),
            self.config.edition,
            tx,
            cancel,
        );
    }

    pub fn cancel_build(&mut self) {
        if let Some(ref flag) = self.build_cancel {
            flag.store(true, Ordering::Relaxed);
            self.push_toast(tr("Derleme iptal ediliyor..."), false);
        }
    }

    /// Start installing missing runtime components (Streamline, MFG Unlocker, D3D12, DLSS, FSR).
    pub fn start_deps_install(
        &mut self,
        deps: Vec<crate::deps::RuntimeDep>,
        auto_launch_after: Option<bool>,
    ) {
        if self.is_game_running() || self.is_building() || self.deps.running {
            return;
        }
        self.deps
            .start_install(deps, self.config.clone(), auto_launch_after);
    }

    /// Check required runtime dependencies (Streamline, MFG Unlocker, D3D12, etc.) before launch.
    /// If anything required by active launch switches is missing, prompt to auto-install & launch.
    /// Re-read files/config for the conflict check (at most every 3 s unless forced).
    pub fn refresh_conflicts(&mut self, force: bool) {
        if force || self.conflict_at.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(3)) {
            self.conflict_facts = crate::conflicts::gather(&self.config);
            self.conflict_hits = crate::conflicts::evaluate(&self.conflict_facts);
            self.conflict_at = Some(std::time::Instant::now());
        }
    }

    pub fn launch_game(&mut self, preload_only: bool) {
        if self.is_game_running() || self.is_building() || self.deps.running {
            return;
        }
        if !preload_only {
            self.refresh_conflicts(true);
            if crate::conflicts::blocks(&self.conflict_hits) {
                self.conflict_prompt = Some(preload_only);
                return;
            }
        }
        // Only prompt for runtime DLLs when the core exe & game exist; otherwise let spawn_game
        // report the clear missing-exe/game-dir error directly.
        if self.config.paths.active_exe_path().is_file()
            && self.config.paths.game_exe_path().is_file()
        {
            let missing = crate::deps::required_missing(&self.config);
            if !missing.is_empty() {
                self.deps.launch_prompt = Some(crate::deps::PendingLaunchPrompt {
                    preload_only,
                    missing,
                });
                return;
            }
        }
        self.launch_game_now(preload_only);
    }

    /// Spawn the game process immediately without prompting for missing runtime dependencies.
    pub fn launch_game_now(&mut self, preload_only: bool) {
        if self.is_game_running() || self.is_building() || self.deps.running {
            return;
        }
        // Conflict guard: a blocking clash (e.g. OptiFG + larp's own frame generation) stops the
        // launch here, whichever path asked for it (Play, deps prompt, auto-launch after install).
        if !preload_only {
            self.refresh_conflicts(true);
            if crate::conflicts::blocks(&self.conflict_hits) {
                self.conflict_prompt = Some(preload_only);
                return;
            }
        }
        self.game_logs.clear();
        self.game_input_ready = false;
        self.last_game_exit_code = None;

        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.game_rx = Some(rx);
        self.game_stop = Some(Arc::clone(&stop));

        // Mod check: a ticked TrueKeys that is not really installed/active is reported before the
        // game starts (the tick shows as off and the game starts without it).
        if !preload_only && self.config.launch.truekeys {
            let pres = crate::mod_manage::presence_uncached(&self.config.paths, crate::mod_manage::ReadyMod::TrueKeys);
            if let Some(why) = crate::mod_manage::truekeys_tick_blocker(pres) {
                self.push_toast(
                    format!("{} {}", tr(why), tr("Oyun TrueKeys'siz açılıyor.")),
                    true,
                );
            }
        }

        crate::patch::record_launch(&crate::patch::state_dir());
        crate::ui::extras_ui::on_launch(self);
        let discord_in_process = self.config.extras.discord_rpc && crate::discord::valid_client_id(self.config.extras.discord_client_id.trim());
        let detach = crate::watcher::detach_allowed(
            self.config.extras.close_gui_on_launch,
            preload_only,
            self.background_busy(),
            discord_in_process,
            crate::watcher::watcher_running(),
        );
        self.detach_launch = detach;
        spawn_game(self.config.clone(), preload_only, tx, stop, detach);
    }

    pub fn stop_game(&mut self) {
        if let Some(ref flag) = self.game_stop {
            flag.store(true, Ordering::Relaxed);
            self.extras.stop_requested = true;
            self.push_toast(tr("Oyun süreci sonlandırılıyor..."), false);
        }
    }

    pub fn run_utility_command(&mut self, args: &[&str]) {
        if self.config.edition.is_neo() {
            self.push_toast(tr("Neo, nv-profile / zip-logs / config komutlarını henüz içermiyor."), true);
            return;
        }
        let exe = self.config.paths.active_exe_path();
        let dir = self.config.paths.larp_path();
        let env = self.config.build_env_map(false);
        match run_larp_utility(&exe, &dir, &env, args) {
            Ok(out) => {
                self.utility_output = if out.is_empty() {
                    tr("(Komut başarıyla tamamlandı)").to_string()
                } else {
                    out
                };
                self.push_toast(tf!("Komut tamamlandı: larp {0}", args.join(" ")), false);
            }
            Err(e) => {
                self.utility_output = e.clone();
                self.push_toast(tr("Komut hata döndürdü."), true);
            }
        }
    }

    pub fn run_nv_profile_admin(&mut self, mb: u32) {
        if self.config.edition.is_neo() {
            self.push_toast(tr("Neo, nv-profile / zip-logs / config komutlarını henüz içermiyor."), true);
            return;
        }
        let exe = self.config.paths.active_exe_path();
        match apply_nv_profile_elevated(&exe, mb) {
            Ok(()) => {
                self.push_toast(
                    tf!("NVIDIA shader heap profili {0} MB olarak uygulandı!", mb),
                    false,
                );
                self.run_utility_command(&["nv-profile"]);
            }
            Err(e) => self.push_toast(e, true),
        }
    }

    pub fn reload_disk_log(&mut self) {
        let path = self.config.paths.resolved_log_file();
        match fs::read_to_string(&path) {
            Ok(content) => {
                // Keep tail if huge
                let max_bytes = 250_000;
                if content.len() > max_bytes {
                    let start = content.len() - max_bytes;
                    let slice = &content[content.ceil_char_boundary(start)..];
                    self.disk_log_buffer = slice.to_string();
                } else {
                    self.disk_log_buffer = content;
                }
            }
            Err(e) => {
                self.disk_log_buffer = tf!("Log okunamadı ({0}): {1}", path.display(), e);
            }
        }
    }

    pub fn load_controls_ini_file(&mut self) {
        let path = self.config.paths.resolved_controls_ini();
        match fs::read_to_string(&path) {
            Ok(s) => self.controls_ini_buffer = s,
            Err(e) => {
                self.controls_ini_buffer = tf!("; {0} okunamadı: {1}\n; Kaydet dediğinizde yeni dosya oluşturulur.\n", path.display(), e);
            }
        }
    }

    pub fn save_controls_ini_file(&mut self) {
        let path = self.config.paths.resolved_controls_ini();
        match fs::write(&path, &self.controls_ini_buffer) {
            Ok(()) => self.push_toast(tf!("Kaydedildi: {0}", path.display()), false),
            Err(e) => self.push_toast(tf!("controls.ini kaydedilemedi: {0}", e), true),
        }
    }

    fn poll_update(&mut self, ctx: &egui::Context) {
        use crate::updater::UpdatePhase;
        self.update.poll();
        match self.update.phase.clone() {
            UpdatePhase::Ready(r) if self.is_idle() => {
                let from = format!("v{}", updater::CURRENT_VERSION);
                if r.rollback {
                    // Otherwise the next startup would update straight back to the latest release.
                    self.config.auto_update = false;
                    self.save_config();
                    self.push_toast(
                        tf!("Eski sürüme dönülüyor {0} → {1} · otomatik güncelleme kapatıldı", from, r.tag.clone()),
                        false,
                    );
                } else {
                    self.push_toast(tf!("Güncelleniyor {0} → {1}", from, r.tag.clone()), false);
                }
                self.update.phase = UpdatePhase::Applying(r, Instant::now());
            }
            UpdatePhase::Applying(r, since) if since.elapsed() > Duration::from_millis(900) => {
                if let Err(e) = updater::apply_and_relaunch(&r) {
                    self.update.phase = UpdatePhase::Failed(e.clone());
                    self.push_toast(tf!("Güncelleme başarısız: {0}", e), true);
                }
            }
            UpdatePhase::Checking | UpdatePhase::Downloading(_) | UpdatePhase::Applying(..) | UpdatePhase::Ready(_) => {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            _ => {}
        }
    }

    fn poll_background_workers(&mut self, ctx: &egui::Context) {
        // 1. GitHub status receiver
        if let Some(ref rx) = self.github_rx {
            if let Ok(result) = rx.try_recv() {
                self.checking_github = false;
                self.github_rx = None;
                match result {
                    Ok(st) => {
                        self.remote_status = Some(st);
                        self.remote_error = None;
                        self.remote_rate_limited = false;
                    }
                    Err(e) => {
                        self.remote_rate_limited = matches!(e, GhError::RateLimited(_));
                        self.remote_error = if matches!(e, GhError::Offline) {
                            None
                        } else {
                            Some(e.message())
                        };
                    }
                }
            }
        }
        if let Some(ref rx) = self.branches_rx {
            if let Ok(res) = rx.try_recv() {
                self.branches_rx = None;
                if let Ok(list) = res {
                    self.branches = list;
                }
            }
        }

        // Periodic GitHub update poll (never while rate-limited or in capture mode)
        if self.config.build.auto_check_updates && !self.checking_github && !self.offline {
            let mins = self.config.build.auto_check_interval_mins.max(5) as u64;
            if self.last_github_check.elapsed() >= Duration::from_secs(mins * 60)
                && crate::github::blocked_until() <= crate::github::now_ts()
            {
                self.check_github_updates();
                if self.config.extras.update_alerts {
                    let token = self.config.github_token.clone();
                    self.larp_versions.load_list(&self.config.paths, token, false);
                }
            }
        }

        // Larp-Ayran: finished checks / installs, and the slow automatic re-check.
        if let Some((msg, is_err)) = self.ayran.poll(&mut self.config) {
            self.push_toast(msg, is_err);
            self.refresh_archive_state();
            self.mods.dirty = true;
        }
        if self.mode == AppMode::Game && self.config.edition.is_ayran() && !self.offline && self.ayran.due() {
            crate::ui::ayran_view::start_check(self);
        }
        if self.ayran.checking || self.ayran.busy() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }

        self.poll_update(ctx);
        if let Some((msg, is_err)) = self.extras.poll() {
            self.push_toast(msg, is_err);
        }
        if self.extras.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }


        // 1c2. Mods folder jobs (install / move the patch into mods\)
        if let Some((msg, is_err)) = self.mods.poll() {
            self.push_toast(msg, is_err);
        }
        if let Some((msg, is_err)) = self.tr_yama.poll(&self.config.paths) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
        }
        if let Some((msg, is_err)) = self.import_ui.poll() {
            self.push_toast(msg, is_err);
        }
        if let Some((msg, is_err)) = self.trainer.poll(&self.config.paths) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
        }
        if let Some((msg, is_err)) = self.kerosene.poll(&self.config.paths) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
        }
        if let Some((msg, is_err)) = self.truekeys.poll(&self.config.paths) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
        }
        if let Some((msg, is_err)) = self.larp_versions.poll(&self.config.paths) {
            self.push_toast(msg, is_err);
            self.refresh_archive_state();
            self.refresh_conflicts(true);
            crate::ui::onboarding::after_version_job(self, is_err);
        }
        if let Some((msg, is_err)) = self.optiscaler.poll(&self.config.paths, self.config.launch.no_mods) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
        }
        if let Some((msg, is_err)) = self.xemfg.poll(&self.config.paths, self.config.launch.no_mods, self.config.launch.mfg_unlocker) {
            self.push_toast(msg, is_err);
            self.mods.dirty = true;
            self.refresh_conflicts(true);
        }

        if self.mods.report.is_none() || (self.mods.dirty && !self.mods.busy) {
            crate::mod_manage::invalidate();
            self.mods.refresh(&self.config.paths, self.config.launch.no_mods);
        }

        // 1d. Runtime dependencies (Streamline / MFG Unlocker / D3D12 / DLSS / FSR) installer
        let deps_res = self.deps.poll();
        if let Some((msg, is_err)) = deps_res.toast {
            self.push_toast(msg, is_err);
        }
        if deps_res.finished {
            self.refresh_disk_stats();
        }
        if let Some(preload_only) = deps_res.auto_launch {
            self.launch_game_now(preload_only);
        }

        // 2. Toolchain receiver
        if let Some(ref rx) = self.toolchain_rx {
            if let Ok(report) = rx.try_recv() {
                self.toolchain = report;
                self.toolchain_checked = true;
                self.toolchain_rx = None;
            }
        }

        // 2b. Prerequisite installer events
        let tools_out = self.tools.poll();
        if let Some(path) = tools_out.path {
            // SAFETY: only the UI thread mutates the environment, and only after an install step.
            unsafe { std::env::set_var("PATH", path) };
        }
        if tools_out.finished {
            self.push_toast(tr("Araç kurulumu bitti, durum yeniden denetleniyor"), false);
            self.refresh_toolchain();
        }

        // 3. Disk stats receiver
        if let Some(ref rx) = self.disk_stats_rx {
            if let Ok(stats) = rx.try_recv() {
                self.disk_stats = stats;
                self.computing_disk_stats = false;
                self.disk_stats_rx = None;
            }
        }

        // 4. Build pipeline events
        let mut build_finished = false;
        let mut build_events = Vec::new();
        if let Some(ref rx) = self.build_rx {
            while let Ok(ev) = rx.try_recv() {
                build_events.push(ev);
            }
        }
        for ev in build_events {
            match ev {
                BuildEvent::Phase(p) => self.build_phase = p,
                BuildEvent::Log(line) => {
                    self.build_logs.push(line);
                    if self.build_logs.len() > 4000 {
                        let excess = self.build_logs.len() - 4000;
                        self.build_logs.drain(0..excess);
                    }
                }
                BuildEvent::Progress { fraction, detail } => {
                    self.build_progress = fraction.clamp(0.0, 1.0);
                    self.build_progress_detail = detail;
                }
                BuildEvent::Finished(result) => {
                    build_finished = true;
                    match result {
                        Ok(outcome) if outcome.kept_for_release.is_some() => {
                            self.refresh_archive_state();
                            self.refresh_disk_stats();
                            self.larp_versions.dirty = true;
                            self.push_toast(
                                tf!("Derlendi: {0}. Aktif sürüm {1} olduğu için oyuna kurulmadı; Oyun sürümleri sayfasında \"Kaynak derlemesi\"ne geçince kullanılır.", outcome.archived_entry.short_sha, outcome.kept_for_release.clone().unwrap_or_default()),
                                false,
                            );
                        }
                        Ok(outcome) => {
                            self.refresh_archive_state();
                            self.refresh_disk_stats();
                            self.push_toast(
                                tf!("Güncellendi! {0} ({1} sn) • Shader: {2} yeni / {3} güncel • Pipeline cache korundu!", outcome.archived_entry.short_sha, format!("{:.1}", outcome.elapsed_secs), outcome.shaders_copied, outcome.shaders_skipped),
                                false,
                            );
                        }
                        Err(e) => {
                            self.push_toast(e, true);
                        }
                    }
                }
            }
        }
        if build_finished {
            self.build_rx = None;
            self.build_cancel = None;
        }

        // 5. Game process events
        let mut game_finished = false;
        let mut game_events = Vec::new();
        if let Some(ref rx) = self.game_rx {
            while let Ok(ev) = rx.try_recv() {
                game_events.push(ev);
            }
        }
        for ev in game_events {
            match ev {
                GameEvent::Started {
                    pid,
                    log_path,
                    preload_only,
                } => {
                    self.game_running_pid = Some(pid);
                    self.game_started_at = Some(Instant::now());
                    if self.detach_launch && !preload_only {
                        self.handoff = Some((pid, log_path));
                    }
                    crate::ui::extras_ui::on_started(self, preload_only);
                    self.push_toast(
                        if preload_only {
                            tf!("Pipeline Preload başladı (PID {0})...", pid)
                        } else {
                            tf!("Oyun başlatıldı (PID {0})!", pid)
                        },
                        false,
                    );
                }
                GameEvent::LogLine(line) => {
                    self.game_logs.push(line);
                    if self.game_logs.len() > 4000 {
                        let excess = self.game_logs.len() - 4000;
                        self.game_logs.drain(0..excess);
                    }
                }
                GameEvent::InputReady => {
                    self.game_input_ready = true;
                    self.push_toast(tr("Tüm pipeline'lar hazır — oyun girdisi açıldı!"), false);
                }
                GameEvent::Exited {
                    exit_code,
                    elapsed_secs,
                    preload_only,
                } => {
                    game_finished = true;
                    self.last_game_exit_code = exit_code;
                    let msg = if preload_only {
                        tf!("Pipeline Preload tamamlandı (kod: {0}, {1} sn).", format!("{:?}", exit_code), format!("{:.1}", elapsed_secs))
                    } else {
                        tf!("Oyun kapandı (çıkış kodu: {0}, süre: {1} sn).", format!("{:?}", exit_code), format!("{:.1}", elapsed_secs))
                    };
                    self.push_toast(msg, exit_code.is_some_and(|c| c != 0));
                    crate::ui::extras_ui::on_finished(self, Some((exit_code, elapsed_secs as f64, preload_only)));
                }
                GameEvent::Error(e) => {
                    game_finished = true;
                    self.push_toast(e, true);
                    crate::ui::extras_ui::on_finished(self, None);
                }
            }
        }
        if game_finished {
            self.game_running_pid = None;
            self.game_started_at = None;
            self.game_input_ready = false;
            self.game_rx = None;
            self.game_stop = None;
        }

        // Expire toast after 5 seconds
        if let Some(ref t) = self.toast {
            if t.created_at.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
        }

        // Request periodic repaint while background tasks or animations are running
        if self.is_building()
            || self.is_game_running()
            || self.checking_github
            || self.tools.running
            || self.deps.running
            || self.computing_disk_stats
            || self.toast.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            ctx.request_repaint_after(Duration::from_millis(600));
        }
    }

    /// Restore the maximized state once, and persist size/position changes (debounced).
    fn fit_window_once(&mut self, ctx: &egui::Context) {
        if !self.window_fitted {
            self.window_fitted = true;
            if self.config.window.maximized && self.capture_bmp_path.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
        if self.capture_bmp_path.is_some() || self.window_saved_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        let (inner, outer, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.outer_rect, v.maximized.unwrap_or(false))
        });
        let mut st = self.config.window.clone();
        st.maximized = maximized;
        if !maximized {
            if let Some(r) = inner {
                st.width = r.width().round();
                st.height = r.height().round();
            }
            if let Some(r) = outer {
                st.x = Some(r.min.x.round());
                st.y = Some(r.min.y.round());
            }
        }
        let changed = st.maximized != self.config.window.maximized
            || (st.width - self.config.window.width).abs() > 1.0
            || (st.height - self.config.window.height).abs() > 1.0
            || st.x != self.config.window.x
            || st.y != self.config.window.y;
        self.window_saved_at = Instant::now();
        if changed {
            self.config.window = st;
            let _ = self.config.save();
        }
    }

    /// Edge/corner resize handles for the frameless window.
    fn handle_resize_edges(&self, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as D;
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let r = ctx.screen_rect();
        let m = 5.0;
        let (l, rt, t, b) = (
            pos.x - r.left() < m,
            r.right() - pos.x < m,
            pos.y - r.top() < m,
            r.bottom() - pos.y < m,
        );
        let (dir, icon) = match (l, rt, t, b) {
            (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNwSe),
            (_, true, true, _) => (D::NorthEast, egui::CursorIcon::ResizeNeSw),
            (true, _, _, true) => (D::SouthWest, egui::CursorIcon::ResizeNeSw),
            (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeNwSe),
            (true, ..) => (D::West, egui::CursorIcon::ResizeHorizontal),
            (_, true, ..) => (D::East, egui::CursorIcon::ResizeHorizontal),
            (_, _, true, _) => (D::North, egui::CursorIcon::ResizeVertical),
            (_, _, _, true) => (D::South, egui::CursorIcon::ResizeVertical),
            _ => return,
        };
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }

    fn show_toast_overlay(&self, ctx: &egui::Context) {
        let Some(ref toast) = self.toast else {
            return;
        };
        let accent = if toast.is_error {
            pal::DANGER
        } else {
            pal::SUCCESS
        };
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("vice_toast_area"))
            .fixed_pos(Pos2::new(screen.right() - 20.0, screen.bottom() - 20.0))
            .pivot(Align2::RIGHT_BOTTOM)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal::BG_RAISED)
                    .stroke(Stroke::new(1.0, pal::BORDER_ACTIVE))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 11))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(120),
                    })
                    .show(ui, |ui| {
                        ui.set_max_width(480.0);
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(egui::Vec2::new(8.0, 16.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, accent);
                            ui.label(
                                egui::RichText::new(&toast.text)
                                    .font(body_font(13.0))
                                    .color(pal::TEXT_PRIMARY),
                            );
                        });
                    });
            });
    }

    fn paint_window_border(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window_border")))
            .rect_stroke(
                ctx.screen_rect(),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal::BORDER_ACTIVE),
                egui::StrokeKind::Inside,
            );
    }
}

impl eframe::App for LarpLauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_workers(ctx);
        self.maybe_handoff(ctx);
        // Status refreshes run on worker threads; look again shortly so the result shows up.
        if crate::bgstatus::any_pending() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        self.save_editor.poll();

        if !self.chrome_applied {
            self.chrome_applied = true;
            crate::winchrome::apply();
        }
        self.fit_window_once(ctx);
        self.handle_resize_edges(ctx);

        // Custom title bar spans the full window width
        titlebar::show_titlebar(self, ctx);

        self.save_editor.handle_close(ctx);
        if self.mode != AppMode::Game {
            if self.mode == AppMode::SaveEditor {
                crate::ui::save_editor_view::show(self, ctx);
            } else {
                crate::ui::picker::show_picker(self, ctx);
            }
            self.save_editor.show_confirmation(ctx);
            crate::ui::confirm_ui::show(self, ctx);
            crate::ui::quick_help::show(self, ctx);
            self.show_toast_overlay(ctx);
            self.paint_window_border(ctx);
            return;
        }

        // Left Sidebar (Navigation + Sürüm Arşivi)
        sidebar::show_sidebar(self, ctx);

        // Main Central Panel
        // Cap the content width on very large windows and centre it.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal::BG_DEEP)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let w = full.width().min(1400.0);
                let x = full.left() + (full.width() - w) * 0.5;
                let rect = egui::Rect::from_min_max(
                    Pos2::new(x, full.top()),
                    Pos2::new(x + w, full.bottom()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    match self.active_tab {
                        NavTab::Dashboard => dashboard::show_dashboard(self, ui),
                        NavTab::Build | NavTab::LarpVersions if self.config.edition.is_ayran() => {
                            crate::ui::ayran_view::show_ayran_view(self, ui)
                        }
                        NavTab::Build => build_view::show_build_view(self, ui),
                        NavTab::Settings => settings_view::show_settings_view(self, ui),
                        NavTab::Mods => crate::ui::mods_view::show_mods_view(self, ui),
                        NavTab::Tools => tools_view::show_tools_view(self, ui),
                        NavTab::Versions => crate::ui::versions_view::show_versions_view(self, ui),
                        NavTab::LarpVersions => crate::ui::larp_versions_view::show_larp_versions_view(self, ui),
                    }
                });
            });

        // Pre-launch missing runtime components modal (Streamline / MFG / D3D12)
        crate::ui::deps_ui::show_missing_deps_modal(self, ctx);
        crate::ui::conflicts_ui::show_conflict_modal(self, ctx);
        self.save_editor.show_confirmation(ctx);

        // v1.14.0: first-run welcome (release or source) and the guided tour overlay
        crate::ui::onboarding::welcome_modal(self, ctx);
        crate::ui::onboarding::auto_start(self);
        crate::ui::tour::show(self, ctx);

        // v1.14.0: "Emin misin?" for critical actions (above everything else)
        crate::ui::confirm_ui::show(self, ctx);

        // v1.14.0: "?" help for the quick settings card
            crate::ui::quick_help::show(self, ctx);

        // Floating toast notifications
        self.show_toast_overlay(ctx);

        self.paint_window_border(ctx);

        // Optional automated OpenGL framebuffer capture when LARP_CAPTURE_BMP is set
        if let Some(ref out_path) = self.capture_bmp_path.clone() {
            self.capture_frames += 1;
            let mut captured_img: Option<Arc<egui::ColorImage>> = None;
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        captured_img = Some(Arc::clone(image));
                    }
                }
            });
            if let Some(img) = captured_img {
                let _ = write_color_image_bmp(Path::new(out_path), &img);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if !self.capture_requested && self.capture_frames >= std::env::var("LARP_CAPTURE_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(20) {
                self.capture_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::UserData::default(),
                ));
            }
            ctx.request_repaint();
        }
    }
}

fn write_color_image_bmp(path: &Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let w = img.width() as u32;
    let h = img.height() as u32;
    let row_bytes = (w * 3).div_ceil(4) * 4;
    let pixel_data_size = row_bytes * h;
    let file_size = 54 + pixel_data_size;
    let mut buf = Vec::with_capacity(file_size as usize);
    // BMP header (14 bytes)
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&file_size.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&54u32.to_le_bytes());
    // DIB header (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    buf.extend_from_slice(&(-(h as i32)).to_le_bytes()); // top-down
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&24u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&pixel_data_size.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    for y in 0..h as usize {
        for x in 0..w as usize {
            let p = img.pixels[y * w as usize + x];
            buf.push(p.b());
            buf.push(p.g());
            buf.push(p.r());
        }
        let pad = (row_bytes - w * 3) as usize;
        buf.extend(std::iter::repeat_n(0u8, pad));
    }
    fs::write(path, buf)
}

/// Window / taskbar icon from the bundled flamingo PNG.
pub fn load_app_icon() -> egui::IconData {
    crate::theme::load_png_icon(include_bytes!("../assets/icon/icon-256.png"))
}
