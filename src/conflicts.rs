//! Central table of launch options that override or clash with each other (v1.9.0).
//!
//! Every rule is data in [`RULES`] plus one small detector; the UI and the launch check only read
//! [`evaluate`]. Nothing here changes a file by itself: a resolution is a button the user presses.
//!
//! Evidence (larp upstream `cb5d7f6`, OptiScaler 0.9.5 source, the user's logs of 2026-12-08):
//! * OptiScaler frame generation (OptiFG) plus MFG Unlocker = two frame generators on one swapchain.
//! * larp's own frame generation (`LARP_FRAME_GENERATION`) is deliberately NOT part of any rule
//!   (v1.10.0): the user found that turning it off also stops OptiScaler from generating frames, so
//!   the launcher stays out of that parameter entirely and never sets or forces it.
//! * larp `mods::load_mods` returns at once when `LARP_NO_MODS=1`, so no `mods\` mod is loaded.
//! * OptiScaler as a proxy (`bin\dxgi.dll` ...) plus `mods\optiscaler.dll` = two copies.

use crate::config::LauncherConfig;
use crate::i18n::tr;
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
    /// OptiScaler's frame generation output is XeFG (the XeMFG bundle's profile). MFG Unlocker
    /// then drives that same XeFG, so MFG Unlocker + OptiScaler is the intended pair, not two generators.
    pub optiscaler_xefg: bool,
    /// Text of OptiScaler's FG setting for messages, e.g. "Upscaler -> FSRFG".
    pub optiscaler_fg_text: String,
    /// Other OptiScaler copies that load as a proxy (`bin\dxgi.dll` ...).
    pub optiscaler_other_copies: Vec<PathBuf>,
    /// A larp release is active but `bin\<exe>` was replaced after the switch.
    pub version_changed: bool,
    /// Tag of the active larp release (for messages).
    pub version_tag: String,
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
            f.optiscaler_xefg = output.eq_ignore_ascii_case("xefg") && !nukems;
            f.optiscaler_fg_text = format!("{input} -> {output}");
        }
    }
    f.optiscaler_other_copies = crate::optiscaler::other_copies(p);

    let l = &cfg.launch;
    let st = crate::larp_versions::load_state(p);
    if let Some(tag) = st.active_release() {
        f.version_tag = tag.to_string();
        f.version_changed = crate::larp_versions::deployed_changed(p);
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
        id: "optifg_vs_mfg",
        severity: Severity::Block,
        message: "OptiScaler kare üretimi (OptiFG) ile MFG Unlocker birlikte açık: iki kare üretimi üst üste biner. Birini kapatın.",
        fixes: &[(Fix::MfgOff, "MFG Unlocker'ı kapat"), (Fix::OptiScalerDisable, "OptiScaler'ı devre dışı bırak")],
        detect: |f| f.optiscaler_active && f.optiscaler_fg && f.mfg_unlocker && !f.optiscaler_xefg,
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
    Rule {
        id: "version_exe_changed",
        severity: Severity::Warn,
        message: "Seçili oyun sürümü ile bin içindeki oyun exe'si uyuşmuyor: exe son geçişten sonra elle değiştirilmiş. Oyun sürümleri sayfasından istediğiniz sürümü yeniden etkinleştirin (değişen exe kaybolmaz, saklanır).",
        fixes: &[],
        detect: |f| f.version_changed,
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
    }

    fn ids(f: &Facts) -> Vec<&'static str> {
        evaluate(f).iter().map(|h| h.rule.id).collect()
    }

    #[test]
    fn optifg_alone_is_fine_and_larp_fg_is_never_a_rule() {
        let f = Facts { optiscaler_active: true, optiscaler_fg: true, ..Default::default() };
        assert!(ids(&f).is_empty());
        assert!(RULES.iter().all(|r| r.id != "optifg_vs_larp_fg"));
    }

    #[test]
    fn no_fix_touches_larp_frame_generation() {
        let mut cfg = LauncherConfig::default();
        cfg.launch.frame_generation = "2x".into();
        cfg.launch.mfg_unlocker = true;
        cfg.launch.no_mods = true;
        for r in RULES {
            for (fix, _) in r.fixes {
                if *fix == Fix::OptiScalerDisable {
                    continue; // file move only, tested in optiscaler.rs
                }
                let _ = apply_fix(&mut cfg, *fix);
                assert_eq!(cfg.launch.frame_generation, "2x", "{:?}", fix);
            }
        }
    }

    #[test]
    fn hand_changed_version_exe_warns_only() {
        let f = Facts { version_changed: true, version_tag: "v1.2.4".into(), ..Default::default() };
        let h = evaluate(&f);
        assert_eq!(ids(&f), vec!["version_exe_changed"]);
        assert!(!blocks(&h));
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
    fn xefg_output_with_mfg_unlocker_is_the_xemfg_pair_not_a_conflict() {
        let f = Facts {
            optiscaler_active: true,
            optiscaler_fg: true,
            optiscaler_xefg: true,
            mfg_unlocker: true,
            ..Default::default()
        };
        assert!(ids(&f).is_empty());
        let other = Facts { optiscaler_xefg: false, ..f };
        assert_eq!(ids(&other), vec!["optifg_vs_mfg"]);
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
}
