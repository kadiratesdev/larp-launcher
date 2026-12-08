//! Mod profiles (v1.11.0): named sets of enabled modules in `mods\`.
//!
//! Switching uses the existing enable/disable mechanism ([`crate::mods::set_enabled`]),
//! which only moves `.dll`/`.asi` files between `mods\` and `mods\disabled\` and refuses
//! to overwrite. Nothing is deleted, and `bin\` (including `bin\winmm.dll`) is never touched.

use crate::config::{ModProfile, PathConfig};
use crate::mods;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfilePlan {
    /// In `mods\disabled\`, will move to `mods\`.
    pub enable: Vec<String>,
    /// In `mods\`, will move to `mods\disabled\`.
    pub disable: Vec<String>,
    /// Named in the profile but found nowhere.
    pub missing: Vec<String>,
}

impl ProfilePlan {
    #[allow(dead_code)]
    pub fn is_noop(&self) -> bool {
        self.enable.is_empty() && self.disable.is_empty()
    }
}

/// Currently enabled modules in `mods\` (sorted, as on disk).
pub fn capture(p: &PathConfig) -> Vec<String> {
    let mut v: Vec<String> = mods::scan(p, false).mods.into_iter().filter(|m| m.enabled).map(|m| m.file_name).collect();
    v.sort_by_key(|n| n.to_ascii_lowercase());
    v
}

fn contains(list: &[String], name: &str) -> bool {
    list.iter().any(|n| n.eq_ignore_ascii_case(name))
}

pub fn plan(p: &PathConfig, profile: &ModProfile) -> ProfilePlan {
    let report = mods::scan(p, false);
    let mut out = ProfilePlan::default();
    for m in &report.mods {
        let want = contains(&profile.enabled, &m.file_name);
        if m.enabled && !want {
            out.disable.push(m.file_name.clone());
        } else if !m.enabled && want && !report.mods.iter().any(|o| o.enabled && o.file_name.eq_ignore_ascii_case(&m.file_name)) {
            out.enable.push(m.file_name.clone());
        }
    }
    for name in &profile.enabled {
        if !report.mods.iter().any(|m| m.file_name.eq_ignore_ascii_case(name)) {
            out.missing.push(name.clone());
        }
    }
    out
}

/// Name of the saved profile that matches the current `mods\` state, if any.
pub fn matching_profile<'a>(p: &PathConfig, profiles: &'a [ModProfile]) -> Option<&'a ModProfile> {
    let now = capture(p);
    profiles.iter().find(|pr| {
        pr.enabled.len() == now.len() && pr.enabled.iter().all(|n| contains(&now, n))
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub enabled: Vec<String>,
    pub disabled: Vec<String>,
    pub missing: Vec<String>,
}

/// Switches `mods\` to `profile`. Refuses while the game runs. On a failed move the
/// moves already done are reverted so `mods\` is not left half-switched.
pub fn apply(p: &PathConfig, profile: &ModProfile, game_running: bool) -> Result<ApplyReport, String> {
    if game_running {
        return Err(crate::i18n::tr("Oyun açıkken mod profili değiştirilemez; önce oyunu kapatın.").to_string());
    }
    let plan = plan(p, profile);
    let mut done: Vec<(String, bool)> = Vec::new();
    let mut fail = None;
    for (name, enable) in plan.disable.iter().map(|n| (n, false)).chain(plan.enable.iter().map(|n| (n, true))) {
        match mods::set_enabled(p, name, enable) {
            Ok(_) => done.push((name.clone(), enable)),
            Err(e) => {
                fail = Some(e);
                break;
            }
        }
    }
    if let Some(e) = fail {
        for (name, enable) in done.iter().rev() {
            let _ = mods::set_enabled(p, name, !enable);
        }
        return Err(e);
    }
    Ok(ApplyReport { enabled: plan.enable, disabled: plan.disable, missing: plan.missing })
}

/// Adds or replaces (case-insensitive name match) a profile with the current state.
pub fn save_current(p: &PathConfig, profiles: &mut Vec<ModProfile>, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(crate::i18n::tr("Profil adı boş olamaz.").to_string());
    }
    let enabled = capture(p);
    if let Some(existing) = profiles.iter_mut().find(|pr| pr.name.eq_ignore_ascii_case(name)) {
        existing.enabled = enabled;
    } else {
        profiles.push(ModProfile { name: name.to_string(), enabled });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-modprof-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("mods").join("disabled")).unwrap();
        fs::create_dir_all(d.join("bin")).unwrap();
        d
    }

    fn paths(root: &Path) -> PathConfig {
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    fn profile(name: &str, enabled: &[&str]) -> ModProfile {
        ModProfile { name: name.into(), enabled: enabled.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn switch_profiles_moves_only_mods() {
        let root = tmp("switch");
        let p = paths(&root);
        fs::write(root.join("mods").join("a.asi"), "a").unwrap();
        fs::write(root.join("mods").join("winmm.dll"), "patch").unwrap();
        fs::write(root.join("mods").join("siriusceviri.com.bin"), "bin").unwrap();
        fs::write(root.join("mods").join("disabled").join("b.dll"), "b").unwrap();
        fs::write(root.join("bin").join("winmm.dll"), "bin-patch").unwrap();

        let mut profiles = Vec::new();
        save_current(&p, &mut profiles, "Türkçe").unwrap();
        assert_eq!(profiles[0].enabled, vec!["a.asi".to_string(), "winmm.dll".to_string()]);
        assert_eq!(matching_profile(&p, &profiles).map(|x| x.name.as_str()), Some("Türkçe"));

        let only_b = profile("Sadece B", &["B.dll", "ghost.asi"]);
        assert!(apply(&p, &only_b, true).is_err(), "refuses while the game runs");
        assert!(root.join("mods").join("a.asi").is_file());

        let rep = apply(&p, &only_b, false).unwrap();
        assert_eq!(rep.enabled, vec!["b.dll".to_string()]);
        assert_eq!(rep.missing, vec!["ghost.asi".to_string()]);
        assert!(root.join("mods").join("b.dll").is_file());
        assert!(root.join("mods").join("disabled").join("a.asi").is_file());
        assert!(root.join("mods").join("disabled").join("winmm.dll").is_file());
        // Data files and bin\ untouched.
        assert!(root.join("mods").join("siriusceviri.com.bin").is_file());
        assert_eq!(fs::read_to_string(root.join("bin").join("winmm.dll")).unwrap(), "bin-patch");

        // Back again.
        apply(&p, &profiles[0], false).unwrap();
        assert!(root.join("mods").join("a.asi").is_file());
        assert!(root.join("mods").join("winmm.dll").is_file());
        assert!(root.join("mods").join("disabled").join("b.dll").is_file());
        assert!(plan(&p, &profiles[0]).is_noop());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_switch_rolls_back() {
        let root = tmp("rollback");
        let p = paths(&root);
        fs::write(root.join("mods").join("a.asi"), "a").unwrap();
        fs::write(root.join("mods").join("disabled").join("b.dll"), "b").unwrap();
        // A directory named b.dll in mods\ makes the enable move fail (no overwrite).
        fs::create_dir_all(root.join("mods").join("b.dll")).unwrap();
        let pr = profile("x", &["b.dll"]);
        assert!(apply(&p, &pr, false).is_err());
        assert!(root.join("mods").join("a.asi").is_file(), "a.asi moved back");
        assert!(root.join("mods").join("disabled").join("b.dll").is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
