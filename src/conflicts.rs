//! Central table of launch options that override or clash with each other (v1.9.0).
//!
//! Every rule is data in [`RULES`] plus one small detector; the UI and the launch check only read
//! [`evaluate`]. Nothing here changes a file by itself: a resolution is a button the user presses.
//!
//! Evidence (larp upstream `cb5d7f6`, OptiScaler 0.9.5 source, the user's logs of 2026-12-08):
//! * larp's own frame generation (`frame_generation` in `data\<title>\settings.ini`, overridden by
//!   `LARP_FRAME_GENERATION`) was on (2x, FSR) while OptiScaler had `FGInput=Upscaler`,
//!   `FGOutput=FSRFG`, `Enabled=true`. OptiScaler.log: "Frame count jumped too much" (15 times).
//! * larp `mods::load_mods` returns at once when `LARP_NO_MODS=1`, so no `mods\` mod is loaded.
//! * OptiScaler as a proxy (`bin\dxgi.dll` ...) plus `mods\optiscaler.dll` = two copies.

use crate::config::LauncherConfig;
use crate::i18n::tr;
use crate::tf;
use std::fs;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------------------------
// Facts read from disk / config
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// `mods\optiscaler.dll` is present (larp's mods loader loads it).
    pub optiscaler_active: bool,
    /// OptiScaler frame generation is on: `[FrameGen] Enabled=true` and `FGOutput` is not `nofg`.
    pub optiscaler_fg: bool,
    /// Text of OptiScaler's FG setting for messages, e.g. "Upscaler -> FSRFG".
    pub optiscaler_fg_text: String,
    /// Other OptiScaler copies that load as a proxy (`bin\dxgi.dll` ...).
    pub optiscaler_other_copies: Vec<PathBuf>,
    /// larp's own frame generation is on.
    pub larp_fg: bool,
    /// Where that came from, for messages.
    pub larp_fg_source: String,
    /// Launcher: MFG Unlocker on.
    pub mfg_unlocker: bool,
    /// Launcher: `LARP_NO_MODS=1`.
    pub no_mods: bool,
    /// Loadable mods directly in `mods\` (names).
    pub active_mods: Vec<String>,
}

fn read_text(p: &Path) -> Option<String> {
    let b = fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// Value of `key` inside `[section]` (case-insensitive), ignoring `;` comments.
pub fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for raw in text.lines() {
        let t = raw.trim().trim_start_matches('\u{feff}').trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_section = t[1..t.len() - 1].trim().eq_ignore_ascii_case(section);
            continue;
        }
        if !in_section || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// Top-level `key = value` of larp's settings.ini (no sections).
fn flat_ini_value(text: &str, key: &str) -> Option<String> {
    for raw in text.lines() {
        let t = raw.trim().trim_start_matches('\u{feff}').trim();
        if t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

pub(crate) fn fg_multiplier_on(v: &str) -> Option<bool> {
    let v = v.trim().to_ascii_lowercase();
    match v.as_str() {
        "" | "auto" | "default" => None,
        "off" | "0" => Some(false),
        _ => Some(true),
    }
}

/// larp settings.ini files: `<data>\<TITLEID>\settings.ini`.
fn larp_settings_files(cfg: &LauncherConfig) -> Vec<PathBuf> {
    let data = cfg.paths.resolved_data_dir();
    fs::read_dir(data)
        .map(|rd| rd.flatten().map(|e| e.path().join("settings.ini")).filter(|p| p.is_file()).collect())
        .unwrap_or_default()
}

pub fn gather(cfg: &LauncherConfig) -> Facts {
    let p = &cfg.paths;
    let mods = crate::mods::mods_dir(p);
    let mut f = Facts::default();

    let opti = mods.join(crate::optiscaler::DLL);
    f.optiscaler_active = opti.is_file();
    if f.optiscaler_active {
        if let Some(ini) = read_text(&crate::optiscaler::ini_path(p)) {
            let enabled = ini_value(&ini, "FrameGen", "Enabled").map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "on"));
            let input = ini_value(&ini, "FrameGen", "FGInput").unwrap_or_else(|| "auto".into());
            let output = ini_value(&ini, "FrameGen", "FGOutput").unwrap_or_else(|| "auto".into());
            let out_on = !matches!(output.to_ascii_lowercase().as_str(), "nofg" | "auto" | "");
            // Nukems input forces Nukems output in OptiScaler.
            let nukems = input.eq_ignore_ascii_case("nukems");
            f.optiscaler_fg = enabled == Some(true) && (out_on || nukems);
            f.optiscaler_fg_text = format!("{input} -> {output}");
        }
    }
    f.optiscaler_other_copies = crate::optiscaler::other_copies(p);

    // larp FG: launcher env wins, else settings.ini, else off.
    let l = &cfg.launch;
    if let Some(on) = fg_multiplier_on(&l.frame_generation) {
        f.larp_fg = on;
        f.larp_fg_source = tf!("launcher LARP_FRAME_GENERATION={0}", l.frame_generation.trim());
    } else {
        for s in larp_settings_files(cfg) {
            if let Some(v) = read_text(&s).and_then(|t| flat_ini_value(&t, "frame_generation")) {
                if let Some(on) = fg_multiplier_on(&v) {
                    f.larp_fg = on;
                    f.larp_fg_source = tf!("settings.ini frame_generation={0}", v);
                    break;
                }
            }
        }
        if f.larp_fg_source.is_empty() {
            f.larp_fg_source = tr("varsayılan (kapalı)").to_string();
        }
    }

    f.mfg_unlocker = l.mfg_unlocker;
    f.no_mods = l.no_mods;
    f.active_mods = fs::read_dir(&mods)
        .map(|rd| {
            let mut v: Vec<String> = rd
                .flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| crate::mods::is_loadable(n))
                .collect();
            v.sort();
            v
        })
        .unwrap_or_default();
    f
}

// ---------------------------------------------------------------------------------------------
// Rule table
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Launch is blocked until the user resolves it.
    Block,
    /// Shown as a warning; launch is allowed.
    Warn,
}

/// What a resolution button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Set launcher `LARP_FRAME_GENERATION=off`.
    LarpFgOff,
    /// Turn launcher MFG Unlocker off.
    MfgOff,
    /// Turn launcher `LARP_NO_MODS` off.
    NoModsOff,
    /// Move `mods\optiscaler.dll` to `mods\disabled\` (never deleted).
    OptiScalerDisable,
}

#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub id: &'static str,
    pub severity: Severity,
    /// Turkish message (also the i18n key).
    pub message: &'static str,
    pub fixes: &'static [(Fix, &'static str)],
    pub detect: fn(&Facts) -> bool,
}

pub const RULES: &[Rule] = &[
    Rule {
        id: "optifg_vs_larp_fg",
        severity: Severity::Block,
        message: "OptiScaler kare üretimi (OptiFG) ile larp'ın kendi kare üretimi birlikte açık. OptiFG her kareyi atlıyor (\"Frame count jumped too much\"). Birini kapatın.",
        fixes: &[
            (Fix::LarpFgOff, "larp kare üretimini kapat (LARP_FRAME_GENERATION=off)"),
            (Fix::OptiScalerDisable, "OptiScaler'ı devre dışı bırak"),
        ],
        detect: |f| f.optiscaler_active && f.optiscaler_fg && f.larp_fg,
    },
    Rule {
        id: "optifg_vs_mfg",
        severity: Severity::Block,
        message: "OptiScaler kare üretimi (OptiFG) ile MFG Unlocker birlikte açık: iki kare üretimi üst üste biner. Birini kapatın.",
        fixes: &[(Fix::MfgOff, "MFG Unlocker'ı kapat"), (Fix::OptiScalerDisable, "OptiScaler'ı devre dışı bırak")],
        detect: |f| f.optiscaler_active && f.optiscaler_fg && f.mfg_unlocker,
    },
    Rule {
        id: "two_optiscaler",
        severity: Severity::Block,
        message: "OptiScaler iki yerde: mods\\optiscaler.dll ve oyun exe'sinin yanında proxy olarak. İki kopya çakışır; birini mods\\disabled\\ klasörüne taşıyın.",
        fixes: &[(Fix::OptiScalerDisable, "mods\\optiscaler.dll'i devre dışı bırak")],
        detect: |f| f.optiscaler_active && !f.optiscaler_other_copies.is_empty(),
    },
    Rule {
        id: "no_mods_vs_mods",
        severity: Severity::Warn,
        message: "LARP_NO_MODS=1 açık: mods\\ içindeki modlar (Türkçe yama, trainer, OptiScaler) yüklenmeyecek.",
        fixes: &[(Fix::NoModsOff, "Modları aç (LARP_NO_MODS kapat)")],
        detect: |f| f.no_mods && !f.active_mods.is_empty(),
    },
];

#[derive(Clone, Debug)]
pub struct Hit {
    pub rule: &'static Rule,
}

pub fn evaluate(f: &Facts) -> Vec<Hit> {
    RULES.iter().filter(|r| (r.detect)(f)).map(|rule| Hit { rule }).collect()
}

/// OptiScaler is installed and its frame generation is on.
pub fn optifg_on(f: &Facts) -> bool {
    f.optiscaler_active && f.optiscaler_fg
}

pub fn blocks(hits: &[Hit]) -> bool {
    hits.iter().any(|h| h.rule.severity == Severity::Block)
}

/// Apply a resolution the user chose. Returns a message.
pub fn apply_fix(cfg: &mut LauncherConfig, fix: Fix) -> Result<String, String> {
    match fix {
        Fix::LarpFgOff => {
            cfg.launch.frame_generation = "off".to_string();
            Ok(tr("larp kare üretimi kapatıldı (LARP_FRAME_GENERATION=off).").to_string())
        }
        Fix::MfgOff => {
            cfg.launch.mfg_unlocker = false;
            Ok(tr("MFG Unlocker kapatıldı.").to_string())
        }
        Fix::NoModsOff => {
            cfg.launch.no_mods = false;
            Ok(tr("Modlar açıldı (LARP_NO_MODS kapalı).").to_string())
        }
        Fix::OptiScalerDisable => {
            let r = crate::optiscaler::disable(&cfg.paths, &cfg.paths.active_exe_name);
            if r.ok {
                Ok(r.lines.last().map(|(_, s)| s.clone()).unwrap_or_default())
            } else {
                Err(r.lines.iter().find(|(e, _)| *e).map(|(_, s)| s.clone()).unwrap_or_default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_section_values() {
        let t = "[Upscalers]\nEnabled=false\n[FrameGen]\nEnabled = true\nFGInput = Upscaler\nFGOutput = FSRFG\n";
        assert_eq!(ini_value(t, "FrameGen", "Enabled").as_deref(), Some("true"));
        assert_eq!(ini_value(t, "FrameGen", "FGOutput").as_deref(), Some("FSRFG"));
        assert_eq!(ini_value(t, "Upscalers", "Enabled").as_deref(), Some("false"));
        assert_eq!(flat_ini_value("; frame_generation = off\nframe_generation = 2x\n", "frame_generation").as_deref(), Some("2x"));
    }

    fn ids(f: &Facts) -> Vec<&'static str> {
        evaluate(f).iter().map(|h| h.rule.id).collect()
    }

    #[test]
    fn optifg_and_larp_fg_block() {
        let f = Facts { optiscaler_active: true, optiscaler_fg: true, larp_fg: true, ..Default::default() };
        assert_eq!(ids(&f), vec!["optifg_vs_larp_fg"]);
        assert!(blocks(&evaluate(&f)));
    }

    #[test]
    fn optiscaler_without_fg_is_fine_with_larp_fg() {
        let f = Facts { optiscaler_active: true, optiscaler_fg: false, larp_fg: true, ..Default::default() };
        assert!(ids(&f).is_empty());
    }

    #[test]
    fn optifg_and_mfg_block_and_two_copies() {
        let f = Facts {
            optiscaler_active: true,
            optiscaler_fg: true,
            mfg_unlocker: true,
            optiscaler_other_copies: vec![PathBuf::from("bin/dxgi.dll")],
            ..Default::default()
        };
        assert_eq!(ids(&f), vec!["optifg_vs_mfg", "two_optiscaler"]);
    }

    #[test]
    fn no_mods_with_mods_warns_only() {
        let f = Facts { no_mods: true, active_mods: vec!["worldsmith.dll".into()], ..Default::default() };
        let h = evaluate(&f);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].rule.severity, Severity::Warn);
        assert!(!blocks(&h));
        let f2 = Facts { no_mods: true, ..Default::default() };
        assert!(ids(&f2).is_empty());
    }

    #[test]
    fn multiplier_parsing() {
        assert_eq!(fg_multiplier_on("2x"), Some(true));
        assert_eq!(fg_multiplier_on("off"), Some(false));
        assert_eq!(fg_multiplier_on("auto"), None);
        assert_eq!(fg_multiplier_on("default"), None);
    }
}
