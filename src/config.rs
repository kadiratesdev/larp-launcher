use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsoleMode {
    SeriesS,
    SeriesX,
}

impl ConsoleMode {
    pub fn label(&self) -> &'static str {
        match self {
            ConsoleMode::SeriesS => tr("Xbox Series S (Düşük VRAM / Önerilen)"),
            ConsoleMode::SeriesX => tr("Xbox Series X (Yüksek Kalite / 16GB+ VRAM)"),
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            ConsoleMode::SeriesS => tr("SERIES S"),
            ConsoleMode::SeriesX => tr("SERIES X"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildProfile {
    Release,
    Diag,
    Tracy,
}

impl BuildProfile {
    pub fn label(&self) -> &'static str {
        match self {
            BuildProfile::Release => tr("Release (Standart / En Hızlı)"),
            BuildProfile::Diag => tr("Diagnostics (Hata Ayıklama + Release Hızı)"),
            BuildProfile::Tracy => tr("Tracy Profiler"),
        }
    }

    pub fn cargo_target_subdir(&self) -> &'static str {
        match self {
            BuildProfile::Release => "release",
            BuildProfile::Diag => "diag",
            BuildProfile::Tracy => "tracy",
        }
    }

    pub fn short_name(&self) -> &'static str {
        match self {
            BuildProfile::Release => "release",
            BuildProfile::Diag => "diag",
            BuildProfile::Tracy => "tracy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolchainMode {
    Auto,
    Stable,
    Custom(String),
}

impl ToolchainMode {
    pub fn label(&self) -> String {
        match self {
            ToolchainMode::Auto => tr("Otomatik (Repo rust-toolchain.toml)").to_string(),
            ToolchainMode::Stable => tr("stable (RUSTUP_TOOLCHAIN=stable)").to_string(),
            ToolchainMode::Custom(name) => tf!("Özel: {0}", name),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomEnvVar {
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PathConfig {
    pub larp_dir: String,
    pub game_dir: String,
    pub source_dir: String,
    pub archive_dir: String,
    pub active_exe_name: String,
    pub cache_dir: String,
    pub pipeline_cache_dir: String,
    pub data_dir: String,
    pub dlss_dir: String,
    pub fsr_dir: String,
    pub streamline_dir: String,
    pub shader_replace_dir: String,
    pub controls_ini: String,
    pub log_file_name: String,
}

impl Default for PathConfig {
    fn default() -> Self {
        let local_app_data = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        let default_larp = {
            let cnf = local_app_data.join("CNF-Larp");
            let larp = local_app_data.join("Larp");
            if cnf.exists() {
                cnf
            } else if larp.exists() {
                larp
            } else {
                cnf
            }
        };

        // Keep whatever game exe name the user already has in bin\ (e.g. larp-tr.exe); larp.exe if none.
        let active_exe_name = detect_game_exe_name(&default_larp.join("bin"), "");

        let game_dir = read_game_dir_txt(&default_larp).unwrap_or_default();
        let source_dir = local_app_data.join("Larp-Launcher").join("repo");

        Self {
            larp_dir: default_larp.to_string_lossy().to_string(),
            game_dir,
            source_dir: source_dir.to_string_lossy().to_string(),
            archive_dir: String::new(),
            active_exe_name,
            cache_dir: String::new(),
            pipeline_cache_dir: String::new(),
            data_dir: String::new(),
            dlss_dir: String::new(),
            fsr_dir: String::new(),
            streamline_dir: String::new(),
            shader_replace_dir: String::new(),
            controls_ini: String::new(),
            log_file_name: "play-mfg.log".to_string(),
        }
    }
}

/// The larp repository (moved from the old owner `gamingwithhomie` to `larpcity` in Dec 2026).
pub const LARP_REPO_URL: &str = "https://github.com/larpcity/larp.git";
pub const LARP_REPO_SLUG: &str = "larpcity/larp";
const LEGACY_REPO_OWNER: &str = "gamingwithhomie";

/// `gamingwithhomie/larp` (old) -> `larpcity/larp`, for a slug or any GitHub URL form
/// (https, `.git` or not, ssh `git@github.com:`). `None` when the value is not the old repo.
pub fn migrated_repo_ref(value: &str) -> Option<String> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    let old = format!("{LEGACY_REPO_OWNER}/larp");
    if lower == old || lower == format!("{old}.git") {
        return Some(LARP_REPO_SLUG.to_string());
    }
    for prefix in ["https://github.com/", "http://github.com/", "https://www.github.com/", "git@github.com:", "ssh://git@github.com/"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim_end_matches('/');
            if rest == old || rest == format!("{old}.git") {
                let keep_git = rest.ends_with(".git");
                let base = if prefix.starts_with("http") { "https://github.com/" } else { prefix };
                return Some(format!("{base}{LARP_REPO_SLUG}{}", if keep_git { ".git" } else { "" }));
            }
        }
    }
    None
}

/// Default game exe name when nothing is found in `bin\`.
pub const DEFAULT_EXE_NAME: &str = "larp.exe";

/// A `bin\*.exe` that is the user's larp game exe (not the launcher, a helper, a backup copy or a
/// staging file).
pub fn is_game_exe_candidate(file_name: &str) -> bool {
    let l = file_name.trim().to_ascii_lowercase();
    if !l.ends_with(".exe") || !l.starts_with("larp") {
        return false;
    }
    let stem = &l[..l.len() - 4];
    const SKIP: &[&str] = &[
        "launcher", "prev", "old", "backup", "bak", "yedek", "snapshot", "copy", "kopya", "staging",
        "setup", "update", "install", "uninst", ".new", "(",
    ];
    !SKIP.iter().any(|k| stem.contains(k))
}

/// Game exe name to use: the configured name when that file exists in `bin\`; otherwise the name
/// of the larp exe the user already has there (a custom name such as `larp-tr.exe` wins over
/// `larp.exe`, then the newest); otherwise the configured name, or `larp.exe` when empty.
pub fn detect_game_exe_name(bin_dir: &Path, configured: &str) -> String {
    let configured = configured.trim();
    if !configured.is_empty() && bin_dir.join(configured).is_file() {
        return configured.to_string();
    }
    let mut found: Vec<(bool, std::time::SystemTime, String)> = fs::read_dir(bin_dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !is_game_exe_candidate(&name) {
                        return None;
                    }
                    let custom = !name.eq_ignore_ascii_case(DEFAULT_EXE_NAME);
                    let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                    Some((custom, mtime, name))
                })
                .collect()
        })
        .unwrap_or_default();
    // custom names first, then newest, then by name for a stable result
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    if let Some((_, _, name)) = found.into_iter().next() {
        return name;
    }
    if configured.is_empty() { DEFAULT_EXE_NAME.to_string() } else { configured.to_string() }
}

impl PathConfig {
    pub fn larp_path(&self) -> PathBuf {
        PathBuf::from(self.larp_dir.trim())
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.larp_path().join("bin")
    }

    pub fn active_exe_path(&self) -> PathBuf {
        let name = self.active_exe_name.trim();
        let name = if name.is_empty() { "larp.exe" } else { name };
        self.bin_dir().join(name)
    }

    pub fn game_exe_path(&self) -> PathBuf {
        PathBuf::from(self.game_dir.trim()).join("game_scarlett_master.exe")
    }

    pub fn source_path(&self) -> PathBuf {
        PathBuf::from(self.source_dir.trim())
    }

    pub fn resolved_archive_dir(&self) -> PathBuf {
        if self.archive_dir.trim().is_empty() {
            self.bin_dir().join("larp-archive")
        } else {
            PathBuf::from(self.archive_dir.trim())
        }
    }

    pub fn resolved_cache_dir(&self) -> PathBuf {
        if self.cache_dir.trim().is_empty() {
            self.larp_path().join("cache")
        } else {
            PathBuf::from(self.cache_dir.trim())
        }
    }

    pub fn resolved_data_dir(&self) -> PathBuf {
        if self.data_dir.trim().is_empty() {
            self.larp_path().join("data")
        } else {
            PathBuf::from(self.data_dir.trim())
        }
    }

    pub fn resolved_dlss_dir(&self) -> PathBuf {
        if self.dlss_dir.trim().is_empty() {
            self.bin_dir().join("dlss")
        } else {
            PathBuf::from(self.dlss_dir.trim())
        }
    }

    pub fn resolved_fsr_dir(&self) -> PathBuf {
        if self.fsr_dir.trim().is_empty() {
            self.bin_dir().join("fsr")
        } else {
            PathBuf::from(self.fsr_dir.trim())
        }
    }

    pub fn resolved_streamline_dir(&self) -> PathBuf {
        if self.streamline_dir.trim().is_empty() {
            self.bin_dir().join("streamline")
        } else {
            PathBuf::from(self.streamline_dir.trim())
        }
    }

    pub fn resolved_shader_replace_dir(&self) -> PathBuf {
        if self.shader_replace_dir.trim().is_empty() {
            self.bin_dir().join("shader-replace")
        } else {
            PathBuf::from(self.shader_replace_dir.trim())
        }
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.larp_path().join("logs")
    }

    pub fn resolved_log_file(&self) -> PathBuf {
        let name = self.log_file_name.trim();
        let name = if name.is_empty() { "play-mfg.log" } else { name };
        self.logs_dir().join(name)
    }

    pub fn resolved_controls_ini(&self) -> PathBuf {
        if self.controls_ini.trim().is_empty() {
            self.larp_path().join("controls.ini")
        } else {
            PathBuf::from(self.controls_ini.trim())
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildConfig {
    pub repo_url: String,
    pub repo_slug: String,
    pub branch: String,
    pub pr_number: String,
    pub profile: BuildProfile,
    pub feature_diagnostics: bool,
    pub feature_aftermath: bool,
    pub toolchain: ToolchainMode,
    pub custom_toolchain_input: String,
    pub dxc_path: String,
    pub dxc_jobs: String,
    pub run_tests_before_build: bool,
    pub sync_shader_replace: bool,
    pub auto_check_updates: bool,
    pub auto_check_interval_mins: u32,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            repo_url: LARP_REPO_URL.to_string(),
            repo_slug: LARP_REPO_SLUG.to_string(),
            branch: "main".to_string(),
            pr_number: String::new(),
            profile: BuildProfile::Release,
            feature_diagnostics: false,
            feature_aftermath: false,
            toolchain: ToolchainMode::Auto,
            custom_toolchain_input: "1.98.1".to_string(),
            dxc_path: String::new(),
            dxc_jobs: String::new(),
            run_tests_before_build: false,
            sync_shader_replace: true,
            auto_check_updates: true,
            auto_check_interval_mins: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchConfig {
    // Console & core CLI
    pub console_mode: ConsoleMode,
    pub skip_intro_arg: bool,
    pub frame_rate: String,
    pub stream_budget: String,
    pub language: String,
    pub extra_game_args: String,

    // Host, mods & frame generation / MFG
    pub host_name: String,
    pub mfg_unlocker: bool,
    pub mfg_unlocker_dll: String,
    pub fg_backend: String,
    pub frame_generator: String,
    pub frame_generation: String,
    pub fg_hudless: bool,
    pub fg_pace_made: bool,
    pub no_mods: bool,
    pub trainer: bool,
    pub truekeys: bool,

    // Display, upscaling & HDR
    pub resolution: String,
    pub display_mode: String,
    pub upscaler: String,
    pub upscaler_scale: String,
    pub reflex: String,
    pub texture_detail: String,
    pub hdr: bool,
    pub hdr_max_nits: String,
    pub hdr_paper_white: String,
    pub exposure: String,
    pub perf_overlay: bool,
    pub skip_intro_env: bool,
    pub skip_bink: String,
    pub dark_title: String,
    pub stretch: bool,
    pub keep_game_taa: bool,

    // Audio, memory, pipeline & stability
    pub d3d12_dred: bool,
    pub opt_release_held_zero: bool,
    pub sound_threads: bool,
    pub audio_lock: bool,
    pub audio_noalloc: bool,
    pub denormals: String,
    pub placed_normal: bool,
    pub texheap_compact: bool,
    pub ownerless_views: String,
    pub keep_drawn_pipelines: bool,
    pub keep_graphics_pipelines: bool,
    pub preload_threads: String,
    pub pipeline_wait_ms: String,
    pub nvidia_shadow_replace: String,
    pub texture_at_cache: bool,
    pub cvv: bool,
    pub disable_agility: bool,
    pub no_advisor: bool,
    pub stacks_at_kill: bool,
    pub disable_watchdog: bool,
    pub dlss_log: bool,
    pub dstorage_workers: String,
    pub dstorage_staging_mb: String,
    pub kept_mips_mb: String,
    pub host_ram_floor_mb: String,
    pub log_filter: String,

    // Controls & input
    pub controls_mode: String,
    pub mouse_camera: String,
    pub keyboard_driving: bool,
    pub walk_key: String,
    pub walk_scale: String,
    pub lmb_melee: bool,
    pub ads_sens: String,
    pub prompts: String,
    pub ds_triggers: String,
    pub ds_lightbar: String,
    pub flight_mouse: bool,
    pub map_mouse: bool,

    // Arbitrary user-defined LARP_* variables
    pub custom_env: Vec<CustomEnvVar>,
}

impl Default for LaunchConfig {
    /// Pre-populated with battle-tested CNF-Larp MFG + TR Patch defaults from launch-mfg.ps1.
    fn default() -> Self {
        Self {
            console_mode: ConsoleMode::SeriesS,
            skip_intro_arg: true,
            frame_rate: "60".to_string(),
            stream_budget: "default".to_string(),
            language: "auto".to_string(),
            extra_game_args: String::new(),

            host_name: "victory.exe".to_string(),
            mfg_unlocker: true,
            mfg_unlocker_dll: String::new(),
            fg_backend: "streamline".to_string(),
            frame_generator: "auto".to_string(),
            frame_generation: "auto".to_string(),
            fg_hudless: true,
            fg_pace_made: true,
            no_mods: false,
            trainer: false,
            truekeys: true,

            resolution: "auto".to_string(),
            display_mode: "auto".to_string(),
            upscaler: "auto".to_string(),
            upscaler_scale: String::new(),
            reflex: "auto".to_string(),
            texture_detail: "auto".to_string(),
            hdr: false,
            hdr_max_nits: String::new(),
            hdr_paper_white: String::new(),
            exposure: String::new(),
            perf_overlay: false,
            skip_intro_env: false,
            skip_bink: "0".to_string(),
            dark_title: "auto".to_string(),
            stretch: false,
            keep_game_taa: false,

            // v1.16.6: off by default. DRED forces GPU breadcrumbs + page-fault tracking and per-draw
            // markers in the game (about 17 fps vs about 25 fps measured); it only helps crash reports.
            d3d12_dred: false,
            opt_release_held_zero: true,
            sound_threads: true,
            audio_lock: true,
            audio_noalloc: true,
            denormals: "flush".to_string(),
            placed_normal: true,
            texheap_compact: false,
            ownerless_views: "1048576".to_string(),
            keep_drawn_pipelines: true,
            keep_graphics_pipelines: false,
            preload_threads: "auto".to_string(),
            pipeline_wait_ms: String::new(),
            nvidia_shadow_replace: "auto".to_string(),
            texture_at_cache: false,
            cvv: false,
            disable_agility: false,
            no_advisor: false,
            stacks_at_kill: false,
            disable_watchdog: false,
            dlss_log: false,
            dstorage_workers: String::new(),
            dstorage_staging_mb: String::new(),
            kept_mips_mb: String::new(),
            host_ram_floor_mb: String::new(),
            log_filter: String::new(),

            controls_mode: "mnk".to_string(),
            mouse_camera: "direct".to_string(),
            keyboard_driving: true,
            walk_key: "G".to_string(),
            walk_scale: "0.4".to_string(),
            lmb_melee: true,
            ads_sens: "0.6".to_string(),
            prompts: "auto".to_string(),
            ds_triggers: "auto".to_string(),
            ds_lightbar: String::new(),
            flight_mouse: false,
            map_mouse: true,

            custom_env: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedProfile {
    pub name: String,
    pub launch: LaunchConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub paths: PathConfig,
    pub build: BuildConfig,
    pub launch: LaunchConfig,
    pub active_profile_name: String,
    pub profiles: Vec<NamedProfile>,
    /// UI language; `None` until the user picks one (first run detects the system language).
    pub language: Option<crate::i18n::Lang>,
    pub window: WindowState,
    /// Optional GitHub token (raises the API limit from 60 to 5000 requests/hour).
    pub github_token: String,
    /// Check GitHub releases at startup and update the launcher itself.
    pub auto_update: bool,
    /// v1.11.0: update alerts, save backups, Discord, mod profiles.
    pub extras: ExtrasConfig,
    /// Project whose fields are currently in `paths` / `build` / `launch`.
    pub edition: crate::edition::GameEdition,
    /// Full independent copy of the LarpCity (Rust) project.
    pub larp_ws: crate::edition::Workspace,
    /// Full independent copy of LarpCity Neo. Never shares a folder with `larp_ws`.
    pub neo_ws: crate::edition::Workspace,
    /// v1.15.0: Larp-Ayran (release-only). Own folder; settings start as a copy of `larp_ws`.
    pub ayran_ws: crate::edition::Workspace,
    /// v1.15.0: where Larp-Ayran's releases come from and which one is installed.
    pub ayran: crate::release_track::TrackConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ModProfile {
    pub name: String,
    /// Module file names (`.dll` / `.asi`) that are enabled in `mods\`; every other module goes
    /// to `mods\disabled\`.
    pub enabled: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtrasConfig {
    /// Show a banner for new larp releases / new main commits.
    pub update_alerts: bool,
    /// Release tag the user dismissed ("Gösterme").
    pub dismissed_release: String,
    /// Remote main head SHA the user dismissed.
    pub dismissed_commit: String,
    /// Copy data\*\saves to <Larp>\save-backups\ before each launch.
    pub save_backup_on_launch: bool,
    /// How many launcher backups to keep (older launcher backups are pruned).
    pub save_backup_keep: u32,
    /// Discord Rich Presence (off by default).
    pub discord_rpc: bool,
    /// Discord application client ID (created by the user in the Discord developer portal).
    pub discord_client_id: String,
    pub mod_profiles: Vec<ModProfile>,
    /// v1.14.0: the guided tour was shown (or skipped) once.
    pub tour_seen: bool,
    /// v1.14.0: the first-run "release or source" welcome was answered.
    pub welcome_seen: bool,
    /// v1.14.0: "Bir daha sorma" keys of non-destructive confirmations (see `crate::confirm`).
    pub confirm_skip: Vec<String>,
    /// v1.16.1: when the game starts, close the launcher window (frees its ~110 MB VRAM) and let a small
    /// watcher console reopen it when the game ends.
    pub close_gui_on_launch: bool,
}

impl Default for ExtrasConfig {
    fn default() -> Self {
        Self {
            update_alerts: true,
            dismissed_release: String::new(),
            dismissed_commit: String::new(),
            save_backup_on_launch: true,
            save_backup_keep: 10,
            discord_rpc: false,
            discord_client_id: String::new(),
            mod_profiles: Vec::new(),
            tour_seen: false,
            welcome_seen: false,
            confirm_skip: Vec::new(),
            close_gui_on_launch: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        let mut paths = PathConfig::default();
        let mut launch = LaunchConfig::default();

        // Try reading options.ini & launch-mfg.ps1 from detected larp_dir on first start
        let larp_path = paths.larp_path();
        if let Some((fr, sb)) = read_options_ini(&larp_path) {
            if !fr.is_empty() {
                launch.frame_rate = fr;
            }
            if !sb.is_empty() {
                launch.stream_budget = sb;
            }
        }
        let ps1 = larp_path.join("bin").join("launch-mfg.ps1");
        if ps1.is_file() {
            let _ = import_from_ps1_script(&ps1, &mut launch, &mut paths);
        }

        let mut series_x = launch.clone();
        series_x.console_mode = ConsoleMode::SeriesX;

        let profiles = vec![
            NamedProfile {
                name: "CNF-Larp MFG (Series S + TR)".to_string(),
                launch: launch.clone(),
            },
            NamedProfile {
                name: "Series X Yüksek Kalite".to_string(),
                launch: series_x,
            },
        ];

        let build = BuildConfig::default();
        let extras = ExtrasConfig::default();
        let active_profile_name = "CNF-Larp MFG (Series S + TR)".to_string();
        let mut larp_ws = crate::edition::Workspace {
            paths: paths.clone(),
            build: build.clone(),
            launch: launch.clone(),
            active_profile_name: active_profile_name.clone(),
            profiles: profiles.clone(),
            extras: extras.clone(),
        };
        let mut neo_ws = crate::edition::Workspace::neo(&paths.game_dir);
        crate::edition::separate_paths(&mut larp_ws.paths, &mut neo_ws.paths);
        larp_ws.paths = paths.clone();
        let ayran_ws = crate::edition::Workspace::ayran(&larp_ws);

        Self {
            paths,
            build,
            launch,
            active_profile_name,
            profiles,
            language: None,
            window: WindowState::default(),
            github_token: String::new(),
            auto_update: true,
            extras,
            edition: crate::edition::GameEdition::Larp,
            larp_ws,
            neo_ws,
            ayran_ws,
            ayran: crate::release_track::TrackConfig::default(),
        }
    }
}

/// Env var the launcher never passes to larp: the game's own F10 / settings.ini frame generation
/// value is used instead.
pub const NEVER_PASSED_ENV: &str = "LARP_FRAME_GENERATION";

/// Load either the two-workspace file or an older single-project config.
/// The bool is true when the file should be rewritten (migration).
pub fn parse_config_str(raw: &str) -> Result<(LauncherConfig, bool), String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let has_stores = v.get("larp_ws").and_then(|x| x.as_object()).is_some()
        || v.get("neo_ws").and_then(|x| x.as_object()).is_some();
    let has_ayran = v.get("ayran_ws").and_then(|x| x.as_object()).is_some();
    let mut cfg: LauncherConfig = serde_json::from_value(v).map_err(|e| e.to_string())?;
    let mut needs_save = !has_stores;
    if !has_stores {
        cfg.edition = crate::edition::GameEdition::Larp;
        cfg.larp_ws = crate::edition::Workspace::from_live(&cfg);
        cfg.neo_ws = crate::edition::Workspace::neo(&cfg.paths.game_dir);
    }
    needs_save |= cfg.migrate();
    needs_save |= cfg.separate_stores();
    if has_stores {
        let ws = match cfg.edition {
            crate::edition::GameEdition::Larp => cfg.larp_ws.clone(),
            crate::edition::GameEdition::Neo => cfg.neo_ws.clone(),
            crate::edition::GameEdition::Ayran if has_ayran => cfg.ayran_ws.clone(),
            crate::edition::GameEdition::Ayran => cfg.larp_ws.clone(),
        };
        if !has_ayran {
            cfg.edition = crate::edition::GameEdition::Larp;
        }
        ws.write_live(&mut cfg);
        needs_save |= cfg.separate_stores();
    } else {
        cfg.larp_ws = crate::edition::Workspace::from_live(&cfg);
    }
    if !has_ayran {
        // Older config.json: Larp-Ayran gets its own workspace, copied from the user's LarpCity settings.
        cfg.ayran_ws = crate::edition::Workspace::ayran(&cfg.larp_ws);
        needs_save = true;
    }
    Ok((cfg, needs_save))
}

impl LauncherConfig {
    /// Drop values that older versions saved for options the launcher no longer controls
    /// (e.g. `frame_generation = "off"` from the 1.9.0 conflict fix button). Returns true if changed.
    pub fn migrate(&mut self) -> bool {
        let mut changed = false;
        if !self.launch.frame_generation.trim().eq_ignore_ascii_case("auto") {
            self.launch.frame_generation = "auto".to_string();
            changed = true;
        }
        let before = self.launch.custom_env.len();
        self.launch.custom_env.retain(|c| !c.key.trim().eq_ignore_ascii_case(NEVER_PASSED_ENV));
        changed |= self.launch.custom_env.len() != before;
        // The same rule for the stored Larp-Ayran workspace (its fields are not live while LarpCity is open).
        if !self.ayran_ws.launch.frame_generation.trim().eq_ignore_ascii_case("auto") {
            self.ayran_ws.launch.frame_generation = "auto".to_string();
            changed = true;
        }
        let before = self.ayran_ws.launch.custom_env.len();
        self.ayran_ws.launch.custom_env.retain(|c| !c.key.trim().eq_ignore_ascii_case(NEVER_PASSED_ENV));
        changed |= self.ayran_ws.launch.custom_env.len() != before;
        // v1.11.0: the larp repo moved to larpcity/larp.
        if let Some(new) = migrated_repo_ref(&self.build.repo_url) {
            self.build.repo_url = new;
            changed = true;
        }
        if let Some(new) = migrated_repo_ref(&self.build.repo_slug) {
            self.build.repo_slug = new;
            changed = true;
        }
        if let Some(new) = migrated_repo_ref(&self.larp_ws.build.repo_url) {
            self.larp_ws.build.repo_url = new;
            changed = true;
        }
        if let Some(new) = migrated_repo_ref(&self.larp_ws.build.repo_slug) {
            self.larp_ws.build.repo_slug = new;
            changed = true;
        }
        changed
    }

    /// Copy the live project fields into that project's stored workspace.
    pub fn commit_active(&mut self) {
        let ws = crate::edition::Workspace::from_live(self);
        match self.edition {
            crate::edition::GameEdition::Larp => self.larp_ws = ws,
            crate::edition::GameEdition::Neo => self.neo_ws = ws,
            crate::edition::GameEdition::Ayran => self.ayran_ws = ws,
        }
    }

    /// Switch the live fields to `next`, keeping the other project untouched.
    pub fn activate(&mut self, next: crate::edition::GameEdition) {
        self.commit_active();
        self.edition = next;
        let ws = match next {
            crate::edition::GameEdition::Larp => self.larp_ws.clone(),
            crate::edition::GameEdition::Neo => self.neo_ws.clone(),
            crate::edition::GameEdition::Ayran => self.ayran_ws.clone(),
        };
        ws.write_live(self);
        self.separate_stores();
    }

    /// Returns true when a stored path or repo had to be pulled apart.
    fn separate_stores(&mut self) -> bool {
        let before_larp_src = self.larp_ws.paths.source_dir.clone();
        let before_larp_dir = self.larp_ws.paths.larp_dir.clone();
        let before_neo_src = self.neo_ws.paths.source_dir.clone();
        let before_neo_dir = self.neo_ws.paths.larp_dir.clone();
        let before_slug = self.larp_ws.build.repo_slug.clone();
        let before_ayran_dir = self.ayran_ws.paths.larp_dir.clone();
        if self.larp_ws.build.repo_slug == crate::edition::NEO_REPO_SLUG
            || self.larp_ws.build.repo_url.contains("larpcity-neo")
        {
            self.larp_ws.build.repo_url = LARP_REPO_URL.to_string();
            self.larp_ws.build.repo_slug = LARP_REPO_SLUG.to_string();
        }
        crate::edition::separate_paths(&mut self.larp_ws.paths, &mut self.neo_ws.paths);
        // Larp-Ayran never shares a runtime folder with LarpCity or Neo (its exe swaps would hit theirs).
        if crate::edition::same_dir(&self.ayran_ws.paths.larp_dir, &self.larp_ws.paths.larp_dir)
            || crate::edition::same_dir(&self.ayran_ws.paths.larp_dir, &self.neo_ws.paths.larp_dir)
            || self.ayran_ws.paths.larp_dir.trim().is_empty()
        {
            self.ayran_ws.paths.larp_dir = crate::edition::default_ayran_runtime();
        }
        if self.edition == crate::edition::GameEdition::Neo {
            self.paths.larp_dir = self.neo_ws.paths.larp_dir.clone();
            self.paths.source_dir = self.neo_ws.paths.source_dir.clone();
        } else if self.edition == crate::edition::GameEdition::Ayran {
            self.paths.larp_dir = self.ayran_ws.paths.larp_dir.clone();
            self.paths.source_dir = self.ayran_ws.paths.source_dir.clone();
        } else {
            self.paths.larp_dir = self.larp_ws.paths.larp_dir.clone();
            self.paths.source_dir = self.larp_ws.paths.source_dir.clone();
        }
        before_larp_src != self.larp_ws.paths.source_dir
            || before_larp_dir != self.larp_ws.paths.larp_dir
            || before_neo_src != self.neo_ws.paths.source_dir
            || before_neo_dir != self.neo_ws.paths.larp_dir
            || before_slug != self.larp_ws.build.repo_slug
            || before_ayran_dir != self.ayran_ws.paths.larp_dir
    }

    pub fn config_file_path() -> PathBuf {
        // Test/capture hook: LARP_CONFIG_FILE points the launcher at a scratch config.
        if let Some(p) = std::env::var_os("LARP_CONFIG_FILE").filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
        let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("Larp-Launcher").join("config.json")
    }

    pub fn load_or_create() -> Self {
        let path = Self::config_file_path();
        if path.is_file() {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok((mut cfg, mut needs_save)) = parse_config_str(&raw) {
                    // The old default of 15 minutes was what exhausted the API limit.
                    if cfg.build.auto_check_interval_mins <= 15 {
                        cfg.build.auto_check_interval_mins = 30;
                        match cfg.edition {
                            crate::edition::GameEdition::Larp => cfg.larp_ws.build.auto_check_interval_mins = 30,
                            crate::edition::GameEdition::Neo => cfg.neo_ws.build.auto_check_interval_mins = 30,
                            crate::edition::GameEdition::Ayran => cfg.ayran_ws.build.auto_check_interval_mins = 30,
                        }
                        needs_save = true;
                    }
                    if needs_save {
                        let _ = cfg.save();
                    }
                    return cfg;
                }
            }
        }
        let mut cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.commit_active();
        let path = Self::config_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| tf!("Ayar klasörü oluşturulamadı: {0}", e))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| tf!("Ayarlar serileştirilemedi: {0}", e))?;
        fs::write(&path, json).map_err(|e| tf!("Ayarlar kaydedilemedi: {0}", e))
    }

    /// Build exact CLI arguments to pass to `<active_exe_name>` directly (no .cmd or .ps1 needed).
    pub fn build_cli_args(&self, preload_only: bool) -> Vec<String> {
        let mut args = vec![
            "run".to_string(),
            self.paths.game_exe_path().to_string_lossy().to_string(),
            "--execute".to_string(),
        ];

        if self.launch.console_mode == ConsoleMode::SeriesS {
            args.push("--console".to_string());
            args.push("series-s".to_string());
        }

        let budget = self.launch.stream_budget.trim();
        if !budget.is_empty() && !budget.eq_ignore_ascii_case("default") {
            args.push("--stream-budget".to_string());
            args.push(budget.to_string());
        }

        let lang = self.launch.language.trim();
        if !lang.is_empty() && !lang.eq_ignore_ascii_case("auto") {
            args.push("--lang".to_string());
            args.push(lang.to_string());
        }
        if self.edition.is_neo() {
            crate::edition::sanitize_neo_args(&mut args);
        }

        let mut trailing: Vec<String> = Vec::new();
        if self.launch.skip_intro_arg && !preload_only {
            trailing.push("-skipToIIS".to_string());
        }
        for tok in self.launch.extra_game_args.split_whitespace() {
            trailing.push(tok.to_string());
        }
        if !trailing.is_empty() {
            args.push("--".to_string());
            args.extend(trailing);
        }

        args
    }

    /// Build complete, isolated `LARP_*` environment map matching `launch-mfg.ps1` + UI parameters.
    pub fn build_env_map(&self, preload_only: bool) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        let l = &self.launch;
        let p = &self.paths;

        // Core runtime directories
        env.insert(
            "LARP_CACHE_DIR".to_string(),
            p.resolved_cache_dir().to_string_lossy().to_string(),
        );
        env.insert(
            "LARP_DATA_DIR".to_string(),
            p.resolved_data_dir().to_string_lossy().to_string(),
        );
        if !p.pipeline_cache_dir.trim().is_empty() {
            env.insert(
                "LARP_PIPELINE_CACHE_DIR".to_string(),
                p.pipeline_cache_dir.trim().to_string(),
            );
        }
        env.insert(
            "LARP_DLSS_PATH".to_string(),
            p.resolved_dlss_dir().to_string_lossy().to_string(),
        );
        env.insert(
            "LARP_FSR_PATH".to_string(),
            p.resolved_fsr_dir().to_string_lossy().to_string(),
        );
        if !p.shader_replace_dir.trim().is_empty() {
            env.insert(
                "LARP_SHADER_REPLACE".to_string(),
                p.shader_replace_dir.trim().to_string(),
            );
        } else if self.edition.is_neo() {
            let dir = p.resolved_shader_replace_dir();
            if crate::edition::shader_replace_ready(&dir) {
                env.insert(
                    "LARP_SHADER_REPLACE".to_string(),
                    dir.to_string_lossy().to_string(),
                );
            }
        }
        if !p.controls_ini.trim().is_empty() {
            env.insert(
                "LARP_CONTROLS_INI".to_string(),
                p.controls_ini.trim().to_string(),
            );
        }

        // Frame rate & language
        if !l.frame_rate.trim().is_empty() && !l.frame_rate.eq_ignore_ascii_case("auto") {
            env.insert("LARP_FRAME_RATE".to_string(), l.frame_rate.trim().to_string());
        }
        if !l.language.trim().is_empty() && !l.language.eq_ignore_ascii_case("auto") {
            env.insert("LARP_LANGUAGE".to_string(), l.language.trim().to_string());
        }

        // Host, Mods, MFG & Streamline
        if !l.host_name.trim().is_empty() {
            env.insert("LARP_HOST_NAME".to_string(), l.host_name.trim().to_string());
        }
        if l.mfg_unlocker {
            env.insert("LARP_MFG_UNLOCKER".to_string(), "1".to_string());
        }
        if l.mfg_unlocker && l.mfg_unlocker_dll.trim().is_empty() {
            // An unlocker installed into mods\mfg\ (larp does not search there by itself).
            if let Some(dll) = crate::mods::mfg_env_path(p) {
                env.insert("LARP_MFG_UNLOCKER_DLL".to_string(), dll.to_string_lossy().to_string());
            }
        }
        if !l.mfg_unlocker_dll.trim().is_empty() {
            let custom = l.mfg_unlocker_dll.trim();
            // Only forward a custom DLL path if it exists or no standard bin\mfg\winmm.dll is installed;
            // otherwise a stale custom path would stop Larp from finding the auto-installed bin\mfg\winmm.dll.
            if Path::new(custom).is_file() || !p.bin_dir().join("mfg").join("winmm.dll").is_file() {
                env.insert("LARP_MFG_UNLOCKER_DLL".to_string(), custom.to_string());
            } else if l.mfg_unlocker {
                if let Some(dll) = crate::mods::mfg_env_path(p) {
                    env.insert("LARP_MFG_UNLOCKER_DLL".to_string(), dll.to_string_lossy().to_string());
                }
            }
        }
        if !l.fg_backend.trim().is_empty() && !l.fg_backend.eq_ignore_ascii_case("auto") {
            env.insert("LARP_FG_BACKEND".to_string(), l.fg_backend.trim().to_string());
            if l.fg_backend.eq_ignore_ascii_case("streamline") {
                env.insert(
                    "LARP_STREAMLINE_DIR".to_string(),
                    p.resolved_streamline_dir().to_string_lossy().to_string(),
                );
            }
        } else if !p.streamline_dir.trim().is_empty() {
            env.insert(
                "LARP_STREAMLINE_DIR".to_string(),
                p.streamline_dir.trim().to_string(),
            );
        }
        if !l.frame_generator.trim().is_empty() && !l.frame_generator.eq_ignore_ascii_case("auto") {
            env.insert(
                "LARP_FRAME_GENERATOR".to_string(),
                l.frame_generator.trim().to_string(),
            );
        }
        // LARP_FRAME_GENERATION is never passed (v1.10.0): it pins larp's frame generation and
        // overrides the game's own F10 / settings.ini value ("Ortamda LARP_FRAME_GENERATION=off ile
        // sabitlendi"), which also stopped OptiScaler from generating frames.
        if !l.fg_hudless {
            env.insert("LARP_FG_HUDLESS".to_string(), "0".to_string());
        }
        if !l.fg_pace_made {
            env.insert("LARP_FG_PACE_MADE".to_string(), "0".to_string());
        }
        if l.no_mods {
            env.insert("LARP_NO_MODS".to_string(), "1".to_string());
        }
        if l.trainer {
            env.insert("LARP_TRAINER".to_string(), "1".to_string());
        }
        // TrueKeys has no env switch; it is the stand-in DLL in the game folder.

        // Display, Upscaler, HDR
        if !l.resolution.trim().is_empty() && !l.resolution.eq_ignore_ascii_case("auto") {
            env.insert("LARP_RESOLUTION".to_string(), l.resolution.trim().to_string());
        }
        if !l.display_mode.trim().is_empty() && !l.display_mode.eq_ignore_ascii_case("auto") {
            env.insert("LARP_DISPLAY_MODE".to_string(), l.display_mode.trim().to_string());
        }
        if !l.upscaler.trim().is_empty() && !l.upscaler.eq_ignore_ascii_case("auto") {
            env.insert("LARP_UPSCALER".to_string(), l.upscaler.trim().to_string());
        }
        if !l.upscaler_scale.trim().is_empty() {
            env.insert(
                "LARP_UPSCALER_SCALE".to_string(),
                l.upscaler_scale.trim().to_string(),
            );
        }
        if !l.reflex.trim().is_empty() && !l.reflex.eq_ignore_ascii_case("auto") {
            env.insert("LARP_REFLEX".to_string(), l.reflex.trim().to_string());
        }
        if !l.texture_detail.trim().is_empty() && !l.texture_detail.eq_ignore_ascii_case("auto") {
            env.insert(
                "LARP_TEXTURE_DETAIL".to_string(),
                l.texture_detail.trim().to_string(),
            );
        }
        if l.hdr {
            env.insert("LARP_HDR".to_string(), "1".to_string());
            if !l.hdr_max_nits.trim().is_empty() {
                env.insert("LARP_HDR_MAX_NITS".to_string(), l.hdr_max_nits.trim().to_string());
            }
            if !l.hdr_paper_white.trim().is_empty() {
                env.insert(
                    "LARP_HDR_PAPER_WHITE".to_string(),
                    l.hdr_paper_white.trim().to_string(),
                );
            }
        }
        if !l.exposure.trim().is_empty() {
            env.insert("LARP_EXPOSURE".to_string(), l.exposure.trim().to_string());
        }
        if l.perf_overlay {
            env.insert("LARP_PERF_OVERLAY".to_string(), "1".to_string());
        }
        if l.skip_intro_env {
            env.insert("LARP_SKIP_INTRO".to_string(), "1".to_string());
        }
        if l.skip_bink != "0" && !l.skip_bink.trim().is_empty() {
            env.insert("LARP_SKIP_BINK".to_string(), l.skip_bink.trim().to_string());
        }
        if !l.dark_title.trim().is_empty() && !l.dark_title.eq_ignore_ascii_case("auto") {
            env.insert("LARP_DARK_TITLE".to_string(), l.dark_title.trim().to_string());
        }
        if l.stretch {
            env.insert("LARP_STRETCH".to_string(), "1".to_string());
        }
        if l.keep_game_taa {
            env.insert("LARP_KEEP_GAME_TAA".to_string(), "1".to_string());
        }

        // Audio, memory, pipeline & stability
        if l.d3d12_dred {
            env.insert("LARP_D3D12_DRED".to_string(), "1".to_string());
        }
        if l.opt_release_held_zero {
            env.insert("LARP_OPT_RELEASE_HELD".to_string(), "0".to_string());
        }
        if l.sound_threads {
            env.insert("LARP_SOUND_THREADS".to_string(), "1".to_string());
        }
        if l.audio_lock {
            env.insert("LARP_AUDIO_LOCK".to_string(), "1".to_string());
        }
        if l.audio_noalloc {
            env.insert("LARP_AUDIO_NOALLOC".to_string(), "1".to_string());
        }
        if !l.denormals.trim().is_empty() && !l.denormals.eq_ignore_ascii_case("off") {
            env.insert("LARP_DENORMALS".to_string(), l.denormals.trim().to_string());
        }
        if l.placed_normal {
            env.insert("LARP_PLACED_NORMAL".to_string(), "1".to_string());
        }
        // The game compacts unless told "0", so OFF has to be passed explicitly.
        if !l.texheap_compact {
            env.insert("LARP_TEXHEAP_COMPACT".to_string(), "0".to_string());
        }
        if !l.ownerless_views.trim().is_empty() {
            env.insert(
                "LARP_OWNERLESS_VIEWS".to_string(),
                l.ownerless_views.trim().to_string(),
            );
        }
        if !l.keep_drawn_pipelines {
            env.insert("LARP_KEEP_DRAWN_PIPELINES".to_string(), "0".to_string());
        }
        if l.keep_graphics_pipelines {
            env.insert("LARP_KEEP_GRAPHICS_PIPELINES".to_string(), "1".to_string());
        }
        if preload_only {
            env.insert("LARP_PRELOAD".to_string(), "1".to_string());
        }
        if !l.preload_threads.trim().is_empty() && !l.preload_threads.eq_ignore_ascii_case("auto") {
            env.insert(
                "LARP_PRELOAD_THREADS".to_string(),
                l.preload_threads.trim().to_string(),
            );
        }
        if !l.pipeline_wait_ms.trim().is_empty() {
            env.insert(
                "LARP_PIPELINE_WAIT_MS".to_string(),
                l.pipeline_wait_ms.trim().to_string(),
            );
        }
        if !l.nvidia_shadow_replace.trim().is_empty()
            && !l.nvidia_shadow_replace.eq_ignore_ascii_case("auto")
        {
            env.insert(
                "LARP_NVIDIA_SHADOW_REPLACE".to_string(),
                l.nvidia_shadow_replace.trim().to_string(),
            );
        }
        if l.texture_at_cache {
            env.insert("LARP_TEXTURE_AT_CACHE".to_string(), "1".to_string());
        }
        if l.cvv {
            env.insert("LARP_CVV".to_string(), "1".to_string());
        }
        if l.disable_agility {
            env.insert("LARP_AGILITY".to_string(), "0".to_string());
        }
        if l.no_advisor {
            env.insert("LARP_NO_ADVISOR".to_string(), "1".to_string());
        }
        if l.stacks_at_kill {
            env.insert("LARP_STACKS_AT_KILL".to_string(), "1".to_string());
        }
        if l.disable_watchdog {
            env.insert("LARP_TITLE_WATCHDOG".to_string(), "0".to_string());
        }
        if l.dlss_log {
            env.insert("LARP_DLSS_LOG".to_string(), "1".to_string());
        }
        if !l.dstorage_workers.trim().is_empty() {
            env.insert(
                "LARP_DSTORAGE_WORKERS".to_string(),
                l.dstorage_workers.trim().to_string(),
            );
        }
        if !l.dstorage_staging_mb.trim().is_empty() {
            env.insert(
                "LARP_DSTORAGE_STAGING_MB".to_string(),
                l.dstorage_staging_mb.trim().to_string(),
            );
        }
        if !l.kept_mips_mb.trim().is_empty() {
            env.insert("LARP_KEPT_MIPS_MB".to_string(), l.kept_mips_mb.trim().to_string());
        }
        if !l.host_ram_floor_mb.trim().is_empty() {
            env.insert(
                "LARP_HOST_RAM_FLOOR_MB".to_string(),
                l.host_ram_floor_mb.trim().to_string(),
            );
        }
        if !l.log_filter.trim().is_empty() {
            env.insert("LARP_LOG".to_string(), l.log_filter.trim().to_string());
        }

        // Controls & Input
        if !l.controls_mode.trim().is_empty() && !l.controls_mode.eq_ignore_ascii_case("auto") {
            env.insert("LARP_CONTROLS".to_string(), l.controls_mode.trim().to_string());
        }
        if !l.mouse_camera.trim().is_empty() && !l.mouse_camera.eq_ignore_ascii_case("auto") {
            env.insert(
                "LARP_MOUSE_CAMERA".to_string(),
                l.mouse_camera.trim().to_string(),
            );
        }
        if l.keyboard_driving {
            env.insert("LARP_KEYBOARD_DRIVING".to_string(), "1".to_string());
        }
        if !l.walk_key.trim().is_empty() {
            env.insert("LARP_WALK_KEY".to_string(), l.walk_key.trim().to_string());
        }
        if !l.walk_scale.trim().is_empty() {
            env.insert("LARP_WALK_SCALE".to_string(), l.walk_scale.trim().to_string());
        }
        if l.lmb_melee {
            env.insert("LARP_LMB_MELEE".to_string(), "1".to_string());
        }
        if !l.ads_sens.trim().is_empty() {
            env.insert("LARP_ADS_SENS".to_string(), l.ads_sens.trim().to_string());
        }
        if !l.prompts.trim().is_empty() && !l.prompts.eq_ignore_ascii_case("auto") {
            env.insert("LARP_PROMPTS".to_string(), l.prompts.trim().to_string());
        }
        if !l.ds_triggers.trim().is_empty() && !l.ds_triggers.eq_ignore_ascii_case("auto") {
            env.insert("LARP_DS_TRIGGERS".to_string(), l.ds_triggers.trim().to_string());
        }
        if !l.ds_lightbar.trim().is_empty() {
            env.insert("LARP_DS_LIGHTBAR".to_string(), l.ds_lightbar.trim().to_string());
        }
        if l.flight_mouse {
            env.insert("LARP_FLIGHT_MOUSE".to_string(), "1".to_string());
        }
        if !l.map_mouse {
            env.insert("LARP_MAP_MOUSE".to_string(), "0".to_string());
        }

        // Custom overrides last so user always wins
        for item in &l.custom_env {
            let k = item.key.trim();
            if item.enabled && !k.is_empty() {
                env.insert(k.to_string(), item.value.trim().to_string());
            }
        }
        // ...except the frame generation pin, which the launcher never passes (see above).
        env.retain(|k, _| !k.eq_ignore_ascii_case(NEVER_PASSED_ENV));
        if self.edition.is_neo() {
            crate::edition::sanitize_neo_env(&mut env);
        }

        env
    }

    pub fn format_launch_preview(&self, preload_only: bool) -> String {
        let mut out = String::new();
        out.push_str(&format!("# Çalışma Dizini: {}\n", self.paths.larp_dir));
        out.push_str(&format!(
            "# Log Dosyası:    {}\n\n",
            self.paths.resolved_log_file().display()
        ));
        for (k, v) in self.build_env_map(preload_only) {
            out.push_str(&format!("$env:{k} = '{v}'\n"));
        }
        out.push('\n');
        let exe = self.paths.active_exe_path();
        let args = self.build_cli_args(preload_only);
        let formatted_args: Vec<String> = args
            .iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect();
        out.push_str(&format!(
            "& \"{}\" {}",
            exe.display(),
            formatted_args.join(" ")
        ));
        out
    }

    /// Sync game-dir.txt and options.ini inside larp_dir for compatibility with stock scripts.
    pub fn sync_compat_files(&self) -> Result<(), String> {
        let larp_dir = self.paths.larp_path();
        if !larp_dir.exists() {
            return Err(tf!("Larp klasörü bulunamadı: {0}", larp_dir.display()));
        }
        if !self.paths.game_dir.trim().is_empty() {
            fs::write(larp_dir.join("game-dir.txt"), self.paths.game_dir.trim())
                .map_err(|e| tf!("game-dir.txt yazılamadı: {0}", e))?;
        }
        let fr = match self.launch.frame_rate.trim() {
            "30" | "40" | "60" => self.launch.frame_rate.trim(),
            _ => "60",
        };
        let sb = if self.launch.stream_budget.trim().is_empty() {
            "default"
        } else {
            self.launch.stream_budget.trim()
        };
        let ini = format!(
            "; Larp-Launcher tarafından senkronize edildi\nframe_rate = {fr}\nstream_budget = {sb}\n"
        );
        fs::write(larp_dir.join("options.ini"), ini)
            .map_err(|e| tf!("options.ini yazılamadı: {0}", e))?;
        Ok(())
    }
}

pub fn read_game_dir_txt(larp_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(larp_dir.join("game-dir.txt")).ok()?;
    let line = raw.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

pub fn read_options_ini(larp_dir: &Path) -> Option<(String, String)> {
    let raw = fs::read_to_string(larp_dir.join("options.ini")).ok()?;
    let mut frame_rate = String::new();
    let mut stream_budget = String::new();
    for line in raw.lines() {
        let clean = line.split([';', '#']).next().unwrap_or("").trim();
        if clean.is_empty() {
            continue;
        }
        if let Some((k, v)) = clean.split_once('=') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().to_string();
            if k == "frame_rate" {
                frame_rate = v;
            } else if k == "stream_budget" {
                stream_budget = v;
            }
        }
    }
    Some((frame_rate, stream_budget))
}

/// Parse a PowerShell launch script (`launch-mfg.ps1`) or `.cmd` file and import its `LARP_*` vars & exe name!
pub fn import_from_ps1_script(
    script_path: &Path,
    launch: &mut LaunchConfig,
    paths: &mut PathConfig,
) -> Result<usize, String> {
    let raw = fs::read_to_string(script_path)
        .map_err(|e| tf!("Script okunamadı ({0}): {1}", script_path.display(), e))?;
    let mut imported = 0usize;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("rem ") || line.starts_with("REM ") {
            continue;
        }

        // Detect PowerShell $env:LARP_FOO = 'bar' or "bar"
        if let Some(rest) = line.strip_prefix("$env:") {
            if let Some((k, v_raw)) = rest.split_once('=') {
                let key = k.trim().to_string();
                let val_trimmed = v_raw.trim();
                // Skip dynamic Join-Path / $opt expressions (already handled via PathConfig)
                if val_trimmed.starts_with("Join-Path") || val_trimmed.starts_with('$') {
                    continue;
                }
                let val = val_trimmed
                    .trim_matches(|c| c == '\'' || c == '"')
                    .to_string();
                apply_imported_env_var(&key, &val, launch);
                imported += 1;
            }
        }
        // Detect CMD `set LARP_FOO=bar`
        else if let Some(rest) = line.strip_prefix("set ").or_else(|| line.strip_prefix("SET ")) {
            if let Some((k, v)) = rest.split_once('=') {
                let key = k.trim().to_string();
                let val = v.trim().trim_matches('"').to_string();
                if key.starts_with("LARP_") {
                    apply_imported_env_var(&key, &val, launch);
                    imported += 1;
                }
            }
        }
        // Detect `-SeriesS` flag in .cmd
        if line.contains("-SeriesS") {
            launch.console_mode = ConsoleMode::SeriesS;
        }
        // Detect active exe name like `(Join-Path $bin 'larp-tr.exe')`
        if line.contains("Start-Process") && line.contains("$bin") {
            if let Some(start) = line.find('\'') {
                let tail = &line[start + 1..];
                if let Some(end) = tail.find('\'') {
                    let candidate = &tail[..end];
                    if candidate.ends_with(".exe") {
                        paths.active_exe_name = candidate.to_string();
                    }
                }
            }
        }
        // Detect log filename like `Join-Path $logs 'play-mfg.log'`
        if line.contains("$logs") && line.contains(".log") {
            if let Some(start) = line.find('\'') {
                let tail = &line[start + 1..];
                if let Some(end) = tail.find('\'') {
                    let candidate = &tail[..end];
                    if candidate.ends_with(".log") {
                        paths.log_file_name = candidate.to_string();
                    }
                }
            }
        }
    }

    Ok(imported)
}

fn is_truthy(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

fn apply_imported_env_var(key: &str, val: &str, launch: &mut LaunchConfig) {
    match key {
        "LARP_HOST_NAME" => launch.host_name = val.to_string(),
        "LARP_MFG_UNLOCKER" => launch.mfg_unlocker = is_truthy(val),
        "LARP_MFG_UNLOCKER_DLL" => launch.mfg_unlocker_dll = val.to_string(),
        "LARP_FG_BACKEND" => launch.fg_backend = val.to_string(),
        "LARP_FRAME_GENERATOR" => launch.frame_generator = val.to_string(),
        "LARP_FRAME_GENERATION" => {} // never controlled by the launcher (game F10 value is used)
        "LARP_FG_HUDLESS" => launch.fg_hudless = is_truthy(val),
        "LARP_FG_PACE_MADE" => launch.fg_pace_made = is_truthy(val),
        "LARP_NO_MODS" => launch.no_mods = is_truthy(val),
        "LARP_TRAINER" => launch.trainer = is_truthy(val),
        "LARP_TRUEKEYS" => launch.truekeys = is_truthy(val),
        "LARP_RESOLUTION" => launch.resolution = val.to_string(),
        "LARP_DISPLAY_MODE" => launch.display_mode = val.to_string(),
        "LARP_FRAME_RATE" => launch.frame_rate = val.to_string(),
        "LARP_UPSCALER" => launch.upscaler = val.to_string(),
        "LARP_UPSCALER_SCALE" => launch.upscaler_scale = val.to_string(),
        "LARP_REFLEX" => launch.reflex = val.to_string(),
        "LARP_TEXTURE_DETAIL" => launch.texture_detail = val.to_string(),
        "LARP_HDR" => launch.hdr = is_truthy(val),
        "LARP_HDR_MAX_NITS" => launch.hdr_max_nits = val.to_string(),
        "LARP_HDR_PAPER_WHITE" => launch.hdr_paper_white = val.to_string(),
        "LARP_EXPOSURE" => launch.exposure = val.to_string(),
        "LARP_PERF_OVERLAY" => launch.perf_overlay = is_truthy(val),
        "LARP_SKIP_INTRO" => launch.skip_intro_env = is_truthy(val),
        "LARP_SKIP_BINK" => launch.skip_bink = val.to_string(),
        "LARP_DARK_TITLE" => launch.dark_title = val.to_string(),
        "LARP_STRETCH" => launch.stretch = is_truthy(val),
        "LARP_KEEP_GAME_TAA" => launch.keep_game_taa = is_truthy(val),
        "LARP_D3D12_DRED" => launch.d3d12_dred = is_truthy(val),
        "LARP_OPT_RELEASE_HELD" => launch.opt_release_held_zero = !is_truthy(val),
        "LARP_SOUND_THREADS" => launch.sound_threads = is_truthy(val),
        "LARP_AUDIO_LOCK" => launch.audio_lock = is_truthy(val),
        "LARP_AUDIO_NOALLOC" => launch.audio_noalloc = is_truthy(val),
        "LARP_DENORMALS" => launch.denormals = val.to_string(),
        "LARP_PLACED_NORMAL" => launch.placed_normal = is_truthy(val),
        "LARP_TEXHEAP_COMPACT" => launch.texheap_compact = is_truthy(val),
        "LARP_OWNERLESS_VIEWS" => launch.ownerless_views = val.to_string(),
        "LARP_KEEP_DRAWN_PIPELINES" => launch.keep_drawn_pipelines = is_truthy(val),
        "LARP_KEEP_GRAPHICS_PIPELINES" => launch.keep_graphics_pipelines = is_truthy(val),
        "LARP_PRELOAD_THREADS" => launch.preload_threads = val.to_string(),
        "LARP_PIPELINE_WAIT_MS" => launch.pipeline_wait_ms = val.to_string(),
        "LARP_NVIDIA_SHADOW_REPLACE" => launch.nvidia_shadow_replace = val.to_string(),
        "LARP_TEXTURE_AT_CACHE" => launch.texture_at_cache = is_truthy(val),
        "LARP_CVV" => launch.cvv = is_truthy(val),
        "LARP_AGILITY" => launch.disable_agility = !is_truthy(val),
        "LARP_NO_ADVISOR" => launch.no_advisor = is_truthy(val),
        "LARP_STACKS_AT_KILL" => launch.stacks_at_kill = is_truthy(val),
        "LARP_TITLE_WATCHDOG" => launch.disable_watchdog = !is_truthy(val),
        "LARP_DLSS_LOG" => launch.dlss_log = is_truthy(val),
        "LARP_DSTORAGE_WORKERS" => launch.dstorage_workers = val.to_string(),
        "LARP_DSTORAGE_STAGING_MB" => launch.dstorage_staging_mb = val.to_string(),
        "LARP_KEPT_MIPS_MB" => launch.kept_mips_mb = val.to_string(),
        "LARP_HOST_RAM_FLOOR_MB" => launch.host_ram_floor_mb = val.to_string(),
        "LARP_LOG" => launch.log_filter = val.to_string(),
        "LARP_CONTROLS" => launch.controls_mode = val.to_string(),
        "LARP_MOUSE_CAMERA" => launch.mouse_camera = val.to_string(),
        "LARP_KEYBOARD_DRIVING" => launch.keyboard_driving = is_truthy(val),
        "LARP_WALK_KEY" => launch.walk_key = val.to_string(),
        "LARP_WALK_SCALE" => launch.walk_scale = val.to_string(),
        "LARP_LMB_MELEE" => launch.lmb_melee = is_truthy(val),
        "LARP_ADS_SENS" => launch.ads_sens = val.to_string(),
        "LARP_PROMPTS" => launch.prompts = val.to_string(),
        "LARP_DS_TRIGGERS" => launch.ds_triggers = val.to_string(),
        "LARP_DS_LIGHTBAR" => launch.ds_lightbar = val.to_string(),
        "LARP_FLIGHT_MOUSE" => launch.flight_mouse = is_truthy(val),
        "LARP_MAP_MOUSE" => launch.map_mouse = is_truthy(val),
        "LARP_LANGUAGE" => launch.language = val.to_string(),
        other if other.starts_with("LARP_") => {
            if let Some(existing) = launch.custom_env.iter_mut().find(|e| e.key == other) {
                existing.value = val.to_string();
                existing.enabled = true;
            } else {
                launch.custom_env.push(CustomEnvVar {
                    key: other.to_string(),
                    value: val.to_string(),
                    enabled: true,
                });
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_url_migrates_to_larpcity() {
        let old = ["gamingwithhomie", "larp"].join("/");
        assert_eq!(migrated_repo_ref(&format!("https://github.com/{old}.git")).as_deref(), Some("https://github.com/larpcity/larp.git"));
        assert_eq!(migrated_repo_ref(&format!("https://github.com/{old}")).as_deref(), Some("https://github.com/larpcity/larp"));
        assert_eq!(migrated_repo_ref(&format!("HTTPS://GitHub.com/{old}/")).as_deref(), Some("https://github.com/larpcity/larp"));
        assert_eq!(migrated_repo_ref(&format!("git@github.com:{old}.git")).as_deref(), Some("git@github.com:larpcity/larp.git"));
        assert_eq!(migrated_repo_ref(&old).as_deref(), Some("larpcity/larp"));
        // Not the old repo: untouched.
        assert_eq!(migrated_repo_ref("https://github.com/larpcity/larp.git"), None);
        assert_eq!(migrated_repo_ref("https://github.com/someone/larp.git"), None);
        assert_eq!(migrated_repo_ref(&format!("https://github.com/{old}-fork.git")), None);
        assert_eq!(migrated_repo_ref("https://example.com/gamingwithhomie/larp.git"), None);

        let mut cfg = LauncherConfig::default();
        cfg.build.repo_url = format!("https://github.com/{old}.git");
        cfg.build.repo_slug = old.clone();
        assert!(cfg.migrate());
        assert_eq!(cfg.build.repo_url, LARP_REPO_URL);
        assert_eq!(cfg.build.repo_slug, LARP_REPO_SLUG);
        // A custom fork the user set stays.
        cfg.build.repo_url = "https://github.com/me/larp.git".into();
        cfg.migrate();
        assert_eq!(cfg.build.repo_url, "https://github.com/me/larp.git");
    }

    #[test]
    fn old_config_grows_a_separate_neo_workspace() {
        let raw = r#"{
            "paths": {"larp_dir": "C:\\Classic", "source_dir": "C:\\src-larp", "game_dir": "D:\\Game", "active_exe_name": "larp-tr.exe"},
            "build": {"branch": "amd-test", "repo_slug": "larpcity/larp", "repo_url": "https://github.com/larpcity/larp.git"}
        }"#;
        let (mut cfg, needs_save) = parse_config_str(raw).unwrap();
        assert!(needs_save);
        assert_eq!(cfg.edition, crate::edition::GameEdition::Larp);
        assert_eq!(cfg.paths.larp_dir, r"C:\Classic");
        assert_eq!(cfg.build.branch, "amd-test");
        assert_eq!(cfg.larp_ws.paths.active_exe_name, "larp-tr.exe");
        assert!(!crate::edition::same_dir(&cfg.neo_ws.paths.larp_dir, r"C:\Classic"));
        assert!(!crate::edition::same_dir(&cfg.neo_ws.paths.source_dir, r"C:\src-larp"));
        assert_eq!(cfg.neo_ws.build.repo_slug, crate::edition::NEO_REPO_SLUG);
        assert_eq!(cfg.neo_ws.paths.game_dir, r"D:\Game");
        cfg.activate(crate::edition::GameEdition::Neo);
        assert_eq!(cfg.build.repo_slug, crate::edition::NEO_REPO_SLUG);
        assert!(!crate::edition::same_dir(&cfg.paths.larp_dir, r"C:\Classic"));
        assert!(!cfg.launch.mfg_unlocker);
        cfg.activate(crate::edition::GameEdition::Larp);
        assert_eq!(cfg.paths.larp_dir, r"C:\Classic");
        assert_eq!(cfg.build.branch, "amd-test");
        assert_eq!(cfg.paths.active_exe_name, "larp-tr.exe");
        assert!(cfg.launch.mfg_unlocker);
    }

    #[test]
    fn old_config_grows_a_release_only_ayran_workspace_and_round_trips() {
        let raw = r#"{
            "paths": {"larp_dir": "C:\\Classic", "source_dir": "C:\\src-larp", "game_dir": "D:\\Game", "active_exe_name": "larp-tr.exe"},
            "build": {"branch": "amd-test", "repo_slug": "larpcity/larp", "repo_url": "https://github.com/larpcity/larp.git"}
        }"#;
        let (mut cfg, needs_save) = parse_config_str(raw).unwrap();
        assert!(needs_save);
        // LarpCity stays exactly as it was
        assert_eq!(cfg.edition, crate::edition::GameEdition::Larp);
        assert_eq!(cfg.paths.larp_dir, r"C:\Classic");
        assert_eq!(cfg.build.repo_slug, LARP_REPO_SLUG);
        assert_eq!(cfg.larp_ws.paths.active_exe_name, "larp-tr.exe");
        // Larp-Ayran: its own folder, no source checkout, copy of the game folder, release tracking defaults
        assert!(crate::edition::same_dir(&cfg.ayran_ws.paths.larp_dir, &crate::edition::default_ayran_runtime()));
        assert!(!crate::edition::same_dir(&cfg.ayran_ws.paths.larp_dir, r"C:\Classic"));
        assert!(cfg.ayran_ws.paths.source_dir.is_empty());
        assert_eq!(cfg.ayran_ws.paths.game_dir, r"D:\Game");
        assert_eq!(cfg.ayran.repo, crate::release_track::AYRAN_REPO);
        assert!(cfg.ayran.installed_tag.is_empty());
        assert!(!cfg.ayran_ws.build.auto_check_updates);

        cfg.activate(crate::edition::GameEdition::Ayran);
        assert_eq!(cfg.edition, crate::edition::GameEdition::Ayran);
        assert!(crate::edition::same_dir(&cfg.paths.larp_dir, &crate::edition::default_ayran_runtime()));
        assert!(!cfg.build_env_map(false).contains_key(NEVER_PASSED_ENV));
        assert_eq!(cfg.build_env_map(false).get("LARP_TEXHEAP_COMPACT").map(String::as_str), Some("0"));
        cfg.ayran.installed_tag = "v1.0.0".into();
        let json = serde_json::to_string(&cfg).unwrap();
        let (mut back, _) = parse_config_str(&json).unwrap();
        assert_eq!(back.edition, crate::edition::GameEdition::Ayran);
        assert_eq!(back.ayran.installed_tag, "v1.0.0");
        assert!(crate::edition::same_dir(&back.paths.larp_dir, &crate::edition::default_ayran_runtime()));
        back.activate(crate::edition::GameEdition::Larp);
        assert_eq!(back.paths.larp_dir, r"C:\Classic");
        assert_eq!(back.paths.active_exe_name, "larp-tr.exe");
        assert!(back.launch.mfg_unlocker);

        // A Larp-Ayran folder that points at the LarpCity folder is pulled apart.
        back.ayran_ws.paths.larp_dir = r"C:\Classic".into();
        assert!(back.separate_stores());
        assert!(!crate::edition::same_dir(&back.ayran_ws.paths.larp_dir, r"C:\Classic"));
        // The never-passed frame generation value is stripped from the stored workspace too.
        back.ayran_ws.launch.frame_generation = "off".into();
        assert!(back.migrate());
        assert_eq!(back.ayran_ws.launch.frame_generation, "auto");
    }

    #[test]
    fn default_env_contains_mfg_and_audio_switches() {
        let cfg = LauncherConfig {
            paths: PathConfig {
                larp_dir: r"C:\Larp".to_string(),
                game_dir: r"F:\Games\GTA6".to_string(),
                active_exe_name: "larp-tr.exe".to_string(),
                ..PathConfig::default()
            },
            build: BuildConfig::default(),
            launch: LaunchConfig::default(),
            active_profile_name: "Test".to_string(),
            profiles: vec![],
            language: None,
            window: WindowState::default(),
            github_token: String::new(),
            auto_update: true,
            extras: ExtrasConfig::default(),
            edition: crate::edition::GameEdition::Larp,
            larp_ws: crate::edition::Workspace::default(),
            neo_ws: crate::edition::Workspace::default(),
            ayran_ws: crate::edition::Workspace::default(),
            ayran: crate::release_track::TrackConfig::default(),
        };
        let env = cfg.build_env_map(false);
        assert_eq!(env.get("LARP_HOST_NAME").map(String::as_str), Some("victory.exe"));
        assert_eq!(env.get("LARP_MFG_UNLOCKER").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_FG_BACKEND").map(String::as_str), Some("streamline"));
        // Diagnostic / FPS-costing switches are off by default (v1.16.6).
        for k in ["LARP_D3D12_DRED", "LARP_PERF_OVERLAY", "LARP_DLSS_LOG", "LARP_STACKS_AT_KILL", "LARP_LOG", "LARP_CVV", "LARP_FRAME_GENERATION"] {
            assert!(env.get(k).is_none(), "{k} must not be set by default");
        }
        assert_eq!(env.get("LARP_OPT_RELEASE_HELD").map(String::as_str), Some("0"));
        assert_eq!(env.get("LARP_SOUND_THREADS").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_AUDIO_LOCK").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_AUDIO_NOALLOC").map(String::as_str), Some("1"));
        assert_eq!(env.get("LARP_DENORMALS").map(String::as_str), Some("flush"));
        assert_eq!(env.get("LARP_OWNERLESS_VIEWS").map(String::as_str), Some("1048576"));
        assert_eq!(env.get("LARP_TEXHEAP_COMPACT").map(String::as_str), Some("0"));

        let args = cfg.build_cli_args(false);
        assert_eq!(args[0], "run");
        assert!(args[1].ends_with("game_scarlett_master.exe"));
        assert!(args.contains(&"--execute".to_string()));
        assert!(args.contains(&"--console".to_string()));
        assert!(args.contains(&"series-s".to_string()));
        assert!(args.contains(&"-skipToIIS".to_string()));
    }

    #[test]
    fn mfg_in_mods_mfg_is_passed_as_dll_path() {
        let root = std::env::temp_dir().join(format!("larp-cfg-mfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("mods").join("mfg")).unwrap();
        fs::write(root.join("mods").join("mfg").join("winmm.dll"), b"mfg").unwrap();
        let mut cfg = LauncherConfig::default();
        cfg.paths.larp_dir = root.to_string_lossy().to_string();
        cfg.launch.mfg_unlocker = true;
        cfg.launch.mfg_unlocker_dll.clear();
        let want = root.join("mods").join("mfg").join("winmm.dll").to_string_lossy().to_string();
        assert_eq!(cfg.build_env_map(false).get("LARP_MFG_UNLOCKER_DLL"), Some(&want));
        // MFG off: nothing is forced on.
        cfg.launch.mfg_unlocker = false;
        assert!(cfg.build_env_map(false).get("LARP_MFG_UNLOCKER_DLL").is_none());
        // An unlocker larp finds itself (bin\mfg) wins; no env var needed.
        cfg.launch.mfg_unlocker = true;
        fs::create_dir_all(root.join("bin").join("mfg")).unwrap();
        fs::write(root.join("bin").join("mfg").join("winmm.dll"), b"mfg").unwrap();
        assert!(cfg.build_env_map(false).get("LARP_MFG_UNLOCKER_DLL").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn import_ps1_parses_env_exe_and_log() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("larp_ps1_import_{nanos}.ps1"));
        let script = r#"
$env:LARP_HOST_NAME = 'victory.exe'
$env:LARP_MFG_UNLOCKER = '1'
$env:LARP_FG_BACKEND = 'streamline'
$env:LARP_D3D12_DRED = '1'
$env:LARP_OPT_RELEASE_HELD = '0'
$env:LARP_OWNERLESS_VIEWS = '2097152'
$env:LARP_CUSTOM_FUTURE = '42'
$log = Join-Path $logs 'play-custom.log'
$p = Start-Process -FilePath (Join-Path $bin 'larp-tr.exe') -ArgumentList $args_
"#;
        fs::write(&tmp, script).unwrap();
        let mut launch = LaunchConfig::default();
        let mut paths = PathConfig::default();
        let count = import_from_ps1_script(&tmp, &mut launch, &mut paths).unwrap();
        let _ = fs::remove_file(&tmp);

        assert_eq!(count, 7);
        assert_eq!(paths.active_exe_name, "larp-tr.exe");
        assert_eq!(paths.log_file_name, "play-custom.log");
        assert_eq!(launch.ownerless_views, "2097152");
        assert!(launch.custom_env.iter().any(|c| c.key == "LARP_CUSTOM_FUTURE" && c.value == "42"));
    }

    #[test]
    fn texheap_compact_is_off_by_default_and_checkbox_turns_it_on() {
        let mut cfg = LauncherConfig::default();
        assert!(!cfg.launch.texheap_compact);
        assert_eq!(cfg.build_env_map(false).get("LARP_TEXHEAP_COMPACT").map(String::as_str), Some("0"));
        cfg.launch.texheap_compact = true;
        for preload in [false, true] {
            assert!(cfg.build_env_map(preload).get("LARP_TEXHEAP_COMPACT").is_none());
        }

        let mut launch = LaunchConfig::default();
        apply_imported_env_var("LARP_TEXHEAP_COMPACT", "1", &mut launch);
        assert!(launch.texheap_compact);
        apply_imported_env_var("LARP_TEXHEAP_COMPACT", "0", &mut launch);
        assert!(!launch.texheap_compact);
        assert!(launch.custom_env.iter().all(|c| c.key != "LARP_TEXHEAP_COMPACT"));

        // Configs saved before the field existed load with compaction off.
        let old: LaunchConfig = serde_json::from_str(r#"{"placed_normal": true}"#).unwrap();
        assert!(!old.texheap_compact);
    }

    #[test]
    fn truekeys_is_on_by_default_and_custom_env_round_trips() {
        let cfg = LauncherConfig::default();
        assert!(cfg.launch.truekeys);
        for preload in [false, true] {
            assert!(cfg.build_env_map(preload).get("LARP_TRUEKEYS").is_none());
        }

        let mut launch = LaunchConfig::default();
        apply_imported_env_var("LARP_TRUEKEYS", "0", &mut launch);
        assert!(!launch.truekeys);
        apply_imported_env_var("LARP_TRUEKEYS", "1", &mut launch);
        assert!(launch.truekeys);
        assert!(launch.custom_env.iter().all(|c| c.key != "LARP_TRUEKEYS"));

        let old: LaunchConfig = serde_json::from_str(r#"{"trainer": false}"#).unwrap();
        assert!(old.truekeys);
    }

    fn exe_tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("larp-exe-detect-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn exe_name_existing_custom_name_is_kept() {
        let bin = exe_tmp("custom");
        std::fs::write(bin.join("larp-tr.exe"), b"x").unwrap();
        std::fs::write(bin.join("larp-tr-prev12.exe"), b"x").unwrap();
        std::fs::write(bin.join("Larp-Launcher.exe"), b"x").unwrap();
        std::fs::write(bin.join("dxc.exe"), b"x").unwrap();
        // configured name is missing -> the one the user has
        assert_eq!(detect_game_exe_name(&bin, "larp.exe"), "larp-tr.exe");
        assert_eq!(detect_game_exe_name(&bin, ""), "larp-tr.exe");
        // a larp.exe next to it (e.g. from an UPDATE zip) does not take over the user's name
        std::fs::write(bin.join("larp.exe"), b"x").unwrap();
        assert_eq!(detect_game_exe_name(&bin, ""), "larp-tr.exe");
        // an existing configured name always wins
        assert_eq!(detect_game_exe_name(&bin, "larp.exe"), "larp.exe");
        assert_eq!(detect_game_exe_name(&bin, "larp-tr.exe"), "larp-tr.exe");
        let _ = std::fs::remove_dir_all(&bin);
    }

    #[test]
    fn exe_name_defaults_to_larp_exe_when_nothing_exists() {
        let bin = exe_tmp("empty");
        assert_eq!(detect_game_exe_name(&bin, ""), "larp.exe");
        assert_eq!(detect_game_exe_name(&bin.join("missing"), "  "), "larp.exe");
        // only non-game exes present
        std::fs::write(bin.join("Larp-Launcher-1.9.0.exe"), b"x").unwrap();
        std::fs::write(bin.join("larp.exe.larp_staging"), b"x").unwrap();
        std::fs::write(bin.join("larp-tr.new.exe"), b"x").unwrap();
        std::fs::write(bin.join("larp_snapshot_x.exe"), b"x").unwrap();
        std::fs::write(bin.join("crashpad_handler.exe"), b"x").unwrap();
        assert_eq!(detect_game_exe_name(&bin, ""), "larp.exe");
        // a configured name with no file yet is kept (user typed it)
        assert_eq!(detect_game_exe_name(&bin, "larp-mine.exe"), "larp-mine.exe");
        let _ = std::fs::remove_dir_all(&bin);
    }

    #[test]
    fn exe_candidates_ignore_launcher_helpers_and_backups() {
        assert!(is_game_exe_candidate("larp.exe"));
        assert!(is_game_exe_candidate("LARP-TR.EXE"));
        for n in ["Larp-Launcher.exe", "larp-tr-prev3.exe", "larp_old.exe", "larp-backup.exe", "larp.new.exe",
                  "larp (1).exe", "dxc.exe", "larp.exe.larp_old", "larp-tr - Kopya.exe"] {
            assert!(!is_game_exe_candidate(n), "{n}");
        }
    }

    #[test]
    fn launch_env_never_contains_larp_frame_generation() {
        let mut cfg = LauncherConfig::default();
        cfg.launch.frame_generation = "off".into(); // value saved by the 1.9.0 fix button
        cfg.launch.custom_env.push(CustomEnvVar {
            key: "LARP_FRAME_GENERATION".into(),
            value: "2x".into(),
            enabled: true,
        });
        for preload in [false, true] {
            let env = cfg.build_env_map(preload);
            assert!(!env.keys().any(|k| k.eq_ignore_ascii_case("LARP_FRAME_GENERATION")), "{env:?}");
        }
        assert!(!cfg.format_launch_preview(false).contains("LARP_FRAME_GENERATION"));
        // migration resets the stored value and drops the custom pin
        assert!(cfg.migrate());
        assert_eq!(cfg.launch.frame_generation, "auto");
        assert!(cfg.launch.custom_env.iter().all(|c| c.key != "LARP_FRAME_GENERATION"));
        assert!(!cfg.migrate());
        // importing an old .ps1/.cmd never brings it back
        let mut launch = LaunchConfig::default();
        apply_imported_env_var("LARP_FRAME_GENERATION", "off", &mut launch);
        assert_eq!(launch.frame_generation, "auto");
    }
}
