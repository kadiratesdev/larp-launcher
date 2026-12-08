//! Shader cache info (v1.11.0). Read-only: the launcher never deletes a cache.
//!
//! larp keeps its pipeline cache in `<Larp>\cache` and the NVIDIA driver keeps its own
//! shader cache (`%LOCALAPPDATA%\NVIDIA\DXCache`) keyed by the exe name. Each game launch
//! records which exe / version last used the cache, so the UI can warn that a different
//! version (or a renamed exe) rebuilds the shaders on its first start.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::PathConfig;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CacheOwner {
    pub exe_name: String,
    pub version_label: String,
    pub exe_size: u64,
    pub exe_mtime: i64,
    pub at: String,
}

pub fn nv_dxcache_dir() -> Option<PathBuf> {
    let d = dirs::data_local_dir()?.join("NVIDIA").join("DXCache");
    d.is_dir().then_some(d)
}

fn owner_path(p: &PathConfig) -> PathBuf {
    crate::larp_versions::store_dir(p).join("cache-owner.json")
}

/// (size, mtime secs) of `bin\<exe>`.
pub fn exe_fingerprint(p: &PathConfig) -> Option<(u64, i64)> {
    let m = fs::metadata(p.active_exe_path()).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some((m.len(), mtime))
}

pub fn load_owner(p: &PathConfig) -> Option<CacheOwner> {
    serde_json::from_str(&fs::read_to_string(owner_path(p)).ok()?).ok()
}

/// Called right before the game starts.
pub fn record_launch(p: &PathConfig, version_label: &str) {
    let Some((size, mtime)) = exe_fingerprint(p) else { return };
    let o = CacheOwner {
        exe_name: p.active_exe_name.clone(),
        version_label: version_label.to_string(),
        exe_size: size,
        exe_mtime: mtime,
        at: chrono::Local::now().format("%d.%m.%Y %H:%M").to_string(),
    };
    let path = owner_path(p);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, serde_json::to_string_pretty(&o).unwrap_or_default());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// Exe renamed: the NVIDIA cache (keyed by exe name) starts from zero.
    ExeName { was: String },
    /// Same name, different exe (other version / new build): shaders rebuild once.
    ExeChanged { was_label: String },
}

/// Does the current `bin\<exe>` differ from the one that last used the cache?
pub fn mismatch(owner: Option<&CacheOwner>, exe_name: &str, fingerprint: Option<(u64, i64)>) -> Option<Mismatch> {
    let o = owner?;
    if !o.exe_name.eq_ignore_ascii_case(exe_name) {
        return Some(Mismatch::ExeName { was: o.exe_name.clone() });
    }
    let (size, mtime) = fingerprint?;
    if o.exe_size != size || o.exe_mtime != mtime {
        return Some(Mismatch::ExeChanged { was_label: o.version_label.clone() });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatch_rules() {
        let o = CacheOwner { exe_name: "larp-tr.exe".into(), version_label: "v1.2.4".into(), exe_size: 10, exe_mtime: 5, at: String::new() };
        assert_eq!(mismatch(None, "larp-tr.exe", Some((10, 5))), None);
        assert_eq!(mismatch(Some(&o), "LARP-TR.exe", Some((10, 5))), None);
        assert_eq!(mismatch(Some(&o), "larp.exe", Some((10, 5))), Some(Mismatch::ExeName { was: "larp-tr.exe".into() }));
        assert_eq!(mismatch(Some(&o), "larp-tr.exe", Some((11, 5))), Some(Mismatch::ExeChanged { was_label: "v1.2.4".into() }));
    }

    #[test]
    fn record_and_load() {
        let root = std::env::temp_dir().join(format!("larp-shcache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join("larp-tr.exe"), "exe").unwrap();
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p.active_exe_name = "larp-tr.exe".into();
        record_launch(&p, "v1.2.4");
        let o = load_owner(&p).unwrap();
        assert_eq!((o.exe_name.as_str(), o.version_label.as_str(), o.exe_size), ("larp-tr.exe", "v1.2.4", 3));
        assert_eq!(mismatch(Some(&o), &p.active_exe_name, exe_fingerprint(&p)), None);
        let _ = fs::remove_dir_all(&root);
    }
}
