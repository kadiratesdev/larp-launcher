//! Two independent projects: LarpCity (`larpcity/larp`, Rust) and LarpCity Neo
//! (`larpcity/larpcity-neo`, C++). Each has its own folder, source checkout,
//! launch settings and archive. The launcher asks which one to open at startup.

use crate::config::{
    BuildConfig, BuildProfile, ConsoleMode, ExtrasConfig, LaunchConfig, NamedProfile, PathConfig,
    ToolchainMode,
};
use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const NEO_REPO_URL: &str = "https://github.com/larpcity/larpcity-neo.git";
pub const NEO_REPO_SLUG: &str = "larpcity/larpcity-neo";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameEdition {
    Larp,
    Neo,
}

impl Default for GameEdition {
    fn default() -> Self {
        Self::Larp
    }
}

impl GameEdition {
    pub fn is_neo(self) -> bool {
        matches!(self, Self::Neo)
    }

    pub fn is_larp(self) -> bool {
        matches!(self, Self::Larp)
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "neo" | "larpcity-neo" | "cpp" => Some(Self::Neo),
            "larp" | "classic" | "rust" => Some(Self::Larp),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Larp => "LarpCity",
            Self::Neo => "LarpCity Neo",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Larp => tr("Rust sürümü. larpcity/larp. Modlar, Türkçe yama ve resmi sürüm arşivi bu projededir."),
            Self::Neo => tr("Deneysel C++ sürümü. larpcity/larpcity-neo. Yalnızca kendi LarpNeo klasörü. Windows, NVIDIA."),
        }
    }

    /// CMake preset for a Neo build. The bool is true when Tracy was asked and ignored.
    pub fn cmake_preset(self, profile: BuildProfile) -> (&'static str, bool) {
        match profile {
            BuildProfile::Diag => ("msvc-debug", false),
            BuildProfile::Tracy => ("msvc-release", true),
            BuildProfile::Release => ("msvc-release", false),
        }
    }
}

/// What the picker does on a normal launch: always ask.
/// `LARP_EDITION=larp|neo` skips the screen. Headless captures stay on LarpCity.
pub fn startup_edition() -> Option<GameEdition> {
    if let Ok(v) = std::env::var("LARP_EDITION") {
        if let Some(ed) = GameEdition::parse(&v) {
            return Some(ed);
        }
    }
    let capture = std::env::var("LARP_CAPTURE_BMP")
        .ok()
        .is_some_and(|s| !s.is_empty())
        || std::env::var("LARP_START_TAB")
            .ok()
            .is_some_and(|s| !s.is_empty())
        || std::env::vars().any(|(k, _)| k.starts_with("LARP_CAPTURE_"));
    if capture { Some(GameEdition::Larp) } else { None }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub paths: PathConfig,
    pub build: BuildConfig,
    pub launch: LaunchConfig,
    pub active_profile_name: String,
    pub profiles: Vec<NamedProfile>,
    pub extras: ExtrasConfig,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            paths: PathConfig::default(),
            build: BuildConfig::default(),
            launch: LaunchConfig::default(),
            active_profile_name: String::new(),
            profiles: Vec::new(),
            extras: ExtrasConfig::default(),
        }
    }
}

impl Workspace {
    pub fn from_live(cfg: &crate::config::LauncherConfig) -> Self {
        Self {
            paths: cfg.paths.clone(),
            build: cfg.build.clone(),
            launch: cfg.launch.clone(),
            active_profile_name: cfg.active_profile_name.clone(),
            profiles: cfg.profiles.clone(),
            extras: cfg.extras.clone(),
        }
    }

    pub fn write_live(&self, cfg: &mut crate::config::LauncherConfig) {
        cfg.paths = self.paths.clone();
        cfg.build = self.build.clone();
        cfg.launch = self.launch.clone();
        cfg.active_profile_name = self.active_profile_name.clone();
        cfg.profiles = self.profiles.clone();
        cfg.extras = self.extras.clone();
    }

    pub fn neo(game_dir: &str) -> Self {
        let launch = neo_launch();
        let mut series_x = launch.clone();
        series_x.console_mode = ConsoleMode::SeriesX;
        Self {
            paths: neo_paths(game_dir),
            build: neo_build(),
            launch: launch.clone(),
            active_profile_name: "Neo Series S".to_string(),
            profiles: vec![
                NamedProfile { name: "Neo Series S".to_string(), launch },
                NamedProfile { name: "Neo Series X".to_string(), launch: series_x },
            ],
            extras: ExtrasConfig::default(),
        }
    }
}

pub fn default_neo_runtime() -> String {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("LarpNeo").to_string_lossy().to_string()
}

pub fn default_neo_source() -> String {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Larp-Launcher").join("repo-neo").to_string_lossy().to_string()
}

pub fn neo_paths(game_dir: &str) -> PathConfig {
    let mut p = PathConfig::default();
    p.larp_dir = default_neo_runtime();
    p.source_dir = default_neo_source();
    p.game_dir = game_dir.to_string();
    p.active_exe_name = "larp.exe".to_string();
    p.archive_dir.clear();
    p.cache_dir.clear();
    p.pipeline_cache_dir.clear();
    p.data_dir.clear();
    p.dlss_dir.clear();
    p.fsr_dir.clear();
    p.streamline_dir.clear();
    p.shader_replace_dir.clear();
    p.controls_ini.clear();
    p.log_file_name = "play.log".to_string();
    p
}

pub fn neo_build() -> BuildConfig {
    let mut b = BuildConfig::default();
    b.repo_url = NEO_REPO_URL.to_string();
    b.repo_slug = NEO_REPO_SLUG.to_string();
    b.branch = "main".to_string();
    b.pr_number.clear();
    b.profile = BuildProfile::Release;
    b.feature_diagnostics = false;
    b.feature_aftermath = false;
    b.toolchain = ToolchainMode::Custom("1.98.1".to_string());
    b.custom_toolchain_input = "1.98.1".to_string();
    b.run_tests_before_build = false;
    b.sync_shader_replace = false;
    b
}

/// Neo has no mods loader, trainer, MFG unlocker, Turkish host rename or DualSense.
fn neo_launch() -> LaunchConfig {
    let mut l = LaunchConfig::default();
    l.host_name.clear();
    l.mfg_unlocker = false;
    l.mfg_unlocker_dll.clear();
    l.fg_backend = "auto".to_string();
    l.trainer = false;
    l.no_mods = true;
    l.language = "en".to_string();
    l.ds_triggers = "auto".to_string();
    l.ds_lightbar.clear();
    l
}

pub fn same_dir(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        s.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_ascii_lowercase()
    }
    let a = norm(a);
    !a.is_empty() && a == norm(b)
}

/// Compiled replacement shaders, not the HLSL sources. Neo's C++ build does not
/// produce this folder; the GPU layer refuses to start without it.
pub fn shader_replace_ready(dir: &Path) -> bool {
    fn walk(dir: &Path, depth: u32) -> bool {
        if depth > 2 {
            return false;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() && walk(&path, depth + 1) {
                return true;
            }
            if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("dxil")) {
                return true;
            }
        }
        false
    }
    dir.is_dir() && walk(dir, 0)
}

/// Where a Neo runtime can copy compiled shaders from. The submodule's own
/// `target/shader-replace` wins; a classic LarpCity install is only a donor.
pub fn neo_shader_candidates(source_dir: &Path, classic_shader_dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![
        source_dir.join("third_party").join("larp").join("target").join("shader-replace"),
        source_dir.join("target").join("shader-replace"),
    ];
    if classic_shader_dir.as_os_str().is_empty() {
        return out;
    }
    out.push(classic_shader_dir.to_path_buf());
    out
}

/// Fill `dest` once, from the first candidate that already contains `.dxil` files.
/// `Ok(None)` means `dest` was already usable, or no donor existed.
pub fn seed_neo_shader_replace(dest: &Path, candidates: &[PathBuf]) -> Result<Option<String>, String> {
    if shader_replace_ready(dest) {
        return Ok(None);
    }
    let Some(src) = candidates.iter().find(|p| shader_replace_ready(p)) else {
        return Ok(None);
    };
    if same_dir(&dest.to_string_lossy(), &src.to_string_lossy()) {
        return Ok(None);
    }
    let (copied, skipped) = crate::archive::sync_shader_replace(src, dest)?;
    Ok(Some(tf!(
        "shader-replace kopyalandı: {0} -> {1} ({2} yeni, {3} aynı). LarpCity klasörüne yazılmadı.",
        src.display(),
        dest.display(),
        copied,
        skipped
    )))
}

/// Neo must never share the classic runtime or source checkout.
pub fn separate_paths(classic: &PathConfig, neo: &mut PathConfig) {
    if same_dir(&neo.larp_dir, &classic.larp_dir) {
        let fallback = default_neo_runtime();
        neo.larp_dir = if same_dir(&fallback, &classic.larp_dir) {
            format!("{}-neo", fallback.trim_end_matches(['\\', '/']))
        } else {
            fallback
        };
    }
    if same_dir(&neo.source_dir, &classic.source_dir) {
        let fallback = default_neo_source();
        neo.source_dir = if same_dir(&fallback, &classic.source_dir) {
            format!("{}-neo", fallback.trim_end_matches(['\\', '/']))
        } else {
            fallback
        };
    }
}

const NEO_DROPPED_ENV: &[&str] = &[
    "LARP_HOST_NAME",
    "LARP_MFG_UNLOCKER",
    "LARP_MFG_UNLOCKER_DLL",
    "LARP_NO_MODS",
    "LARP_TRAINER",
    "LARP_DS_TRIGGERS",
    "LARP_DS_LIGHTBAR",
];

pub fn sanitize_neo_env(env: &mut BTreeMap<String, String>) {
    env.retain(|k, _| {
        if NEO_DROPPED_ENV.iter().any(|d| k.eq_ignore_ascii_case(d)) {
            return false;
        }
        !k.eq_ignore_ascii_case("LARP_LANGUAGE")
    });
}

pub fn sanitize_neo_args(args: &mut Vec<String>) {
    // Neo's `run` parser accepts execute, console, stream-budget and card-budget.
    // `--lang` is a classic larp flag and makes Neo exit before the title starts.
    // Tokens after `--` belong to the game and stay as they are.
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    let mut title_args = false;
    while i < args.len() {
        if title_args {
            out.push(args[i].clone());
            i += 1;
            continue;
        }
        if args[i] == "--" {
            title_args = true;
            out.push(args[i].clone());
            i += 1;
            continue;
        }
        if args[i] == "--lang" {
            i += 2;
            continue;
        }
        if args[i].starts_with("--lang=") {
            i += 1;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    *args = out;
}

/// Confirm a freshly checked-out tree matches the edition before compiling.
pub fn source_mismatch(edition: GameEdition, has_cmake: bool, has_cargo: bool) -> Option<&'static str> {
    match edition {
        GameEdition::Neo if !has_cmake => {
            Some(tr("Bu klasörde CMakeLists.txt yok. Neo deposu klonlanmamış olabilir."))
        }
        GameEdition::Larp if has_cmake && !has_cargo => {
            Some(tr("Bu klasör LarpCity Neo kaynağı (CMake). Açılışta LarpCity Neo'yu seçin."))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neo_paths_stay_apart_from_classic() {
        let classic = PathConfig {
            larp_dir: default_neo_runtime(),
            source_dir: default_neo_source(),
            game_dir: r"D:\Game".into(),
            ..PathConfig::default()
        };
        let mut neo = neo_paths(r"D:\Game");
        separate_paths(&classic, &mut neo);
        assert!(!same_dir(&neo.larp_dir, &classic.larp_dir));
        assert!(!same_dir(&neo.source_dir, &classic.source_dir));
        assert_eq!(neo.game_dir, r"D:\Game");
    }

    #[test]
    fn neo_env_drops_mods_host_and_foreign_language() {
        let mut env = BTreeMap::new();
        env.insert("LARP_HOST_NAME".into(), "victory.exe".into());
        env.insert("LARP_MFG_UNLOCKER".into(), "1".into());
        env.insert("LARP_TRAINER".into(), "1".into());
        env.insert("LARP_LANGUAGE".into(), "en".into());
        env.insert("LARP_FRAME_RATE".into(), "60".into());
        env.insert("LARP_CACHE_DIR".into(), r"C:\LarpNeo\cache".into());
        sanitize_neo_env(&mut env);
        assert!(!env.contains_key("LARP_HOST_NAME"));
        assert!(!env.contains_key("LARP_MFG_UNLOCKER"));
        assert!(!env.contains_key("LARP_TRAINER"));
        assert!(!env.contains_key("LARP_LANGUAGE"));
        assert_eq!(env.get("LARP_FRAME_RATE").map(String::as_str), Some("60"));
    }

    #[test]
    fn neo_args_drop_lang_including_english() {
        let mut args = vec![
            "run".into(),
            "g.exe".into(),
            "--execute".into(),
            "--console".into(),
            "series-s".into(),
            "--lang".into(),
            "en".into(),
            "--".into(),
            "-skipToIIS".into(),
        ];
        sanitize_neo_args(&mut args);
        assert!(!args.iter().any(|a| a == "--lang" || a == "en"));
        assert!(args.iter().any(|a| a == "--console"));
        assert!(args.iter().any(|a| a == "-skipToIIS"));
    }

    #[test]
    fn neo_shader_seed_copies_dxil_and_does_not_repeat() {
        let root = std::env::temp_dir().join(format!("larp-neo-shaders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("classic").join("shader-replace");
        let nested = src.join("heap-2097152");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(src.join("aabbccddeeff0011.pixel.dxil"), b"dxil").unwrap();
        std::fs::write(nested.join("aabbccddeeff0011.pixel.dxil"), b"wide").unwrap();
        std::fs::write(src.join("note.hlsl"), b"source").unwrap();
        let dest = root.join("LarpNeo").join("bin").join("shader-replace");
        let msg = seed_neo_shader_replace(&dest, &[src.clone()]).unwrap();
        assert!(msg.is_some());
        assert_eq!(std::fs::read(dest.join("aabbccddeeff0011.pixel.dxil")).unwrap(), b"dxil");
        assert_eq!(std::fs::read(dest.join("heap-2097152").join("aabbccddeeff0011.pixel.dxil")).unwrap(), b"wide");
        assert!(seed_neo_shader_replace(&dest, &[src]).unwrap().is_none());
        let missing = root.join("empty");
        assert!(seed_neo_shader_replace(&missing, &[root.join("nope")]).unwrap().is_none());
        assert!(!missing.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn source_guard_rejects_the_wrong_tree() {
        assert!(source_mismatch(GameEdition::Neo, false, false).is_some());
        assert!(source_mismatch(GameEdition::Larp, true, false).is_some());
        assert!(source_mismatch(GameEdition::Larp, false, true).is_none());
        assert!(source_mismatch(GameEdition::Neo, true, false).is_none());
    }
}
