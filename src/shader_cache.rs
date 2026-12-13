//! Shader cache info (v1.11.0). Read-only: the launcher never deletes a cache.
//!
//! larp keeps its pipeline cache in `<Larp>\cache` and the NVIDIA driver keeps its own
//! shader cache (`%LOCALAPPDATA%\NVIDIA\DXCache`) keyed by the exe name. Each game launch
//! records which exe / version last used the cache, so the UI can warn that a different
//! version (or a renamed exe) rebuilds the shaders on its first start.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::PathConfig;
use crate::tf;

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

// ---------------------------------------------------------------------------------------------
// Explicit "Shader pipeline cache'i temizle" (only from the button, after two confirmations).
// Never automatic. Only this project's cache\shaders and its pipeline folder are emptied;
// the NVIDIA driver cache, saves, dstorage and everything else stay untouched.
// ---------------------------------------------------------------------------------------------

/// The folders this button may empty, plus reasons a folder is refused.
pub struct ClearTargets {
    pub dirs: Vec<PathBuf>,
    pub refused: Vec<String>,
}

fn is_reparse(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        return fs::symlink_metadata(path)
            .map(|m| m.file_attributes() & 0x400 != 0)
            .unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
    }
}

fn norm(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

fn inside_or_same(child: &Path, parent: &Path) -> bool {
    let (c, p) = (norm(child), norm(parent));
    !p.is_empty() && (c == p || c.starts_with(&format!("{p}\\")))
}

/// Why dir must not be emptied, if any.
fn refusal(p: &PathConfig, dir: &Path) -> Option<String> {
    let n = norm(dir);
    if n.is_empty() || dir.parent().is_none() || dir.parent().and_then(Path::parent).is_none() {
        return Some(tf!("Güvenli olmayan klasör yolu: {0}", dir.display()));
    }
    if n.contains("\\nvidia\\") || n.ends_with("dxcache") || n.ends_with("glcache") {
        return Some(tf!("NVIDIA sürücü önbelleğine dokunulmaz: {0}", dir.display()));
    }
    let data = p.resolved_data_dir();
    let root = p.larp_path();
    if inside_or_same(&data, dir)
        || (!root.as_os_str().is_empty() && inside_or_same(&root, dir) && norm(&root) != n)
    {
        return Some(tf!("Kayıtları veya proje klasörünü içeren klasör temizlenmez: {0}", dir.display()));
    }
    if inside_or_same(dir, &data) {
        return Some(tf!("Veri / kayıt klasörü temizlenmez: {0}", dir.display()));
    }
    if is_reparse(dir) {
        return Some(tf!("Bağlantı (junction) olan klasör temizlenmez: {0}", dir.display()));
    }
    None
}

/// cache\shaders, plus the pipeline folder (pipeline_cache_dir when set, else cache\pipelines).
pub fn clear_targets(p: &PathConfig) -> ClearTargets {
    let cache = p.resolved_cache_dir();
    let pipelines = if p.pipeline_cache_dir.trim().is_empty() {
        cache.join("pipelines")
    } else {
        PathBuf::from(p.pipeline_cache_dir.trim())
    };
    let mut out = ClearTargets { dirs: Vec::new(), refused: Vec::new() };
    if let Some(why) = refusal(p, &cache) {
        out.refused.push(why);
        return out;
    }
    for dir in [cache.join("shaders"), pipelines] {
        if out.dirs.iter().any(|d| norm(d) == norm(&dir)) {
            continue;
        }
        match refusal(p, &dir) {
            Some(why) => out.refused.push(why),
            None => out.dirs.push(dir),
        }
    }
    out
}

fn measure(dir: &Path) -> (usize, u64) {
    let mut files = 0;
    let mut bytes = 0;
    let Ok(rd) = fs::read_dir(dir) else { return (0, 0) };
    for e in rd.flatten() {
        let path = e.path();
        if is_reparse(&path) {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let (f, b) = measure(&path);
            files += f;
            bytes += b;
        } else if ft.is_file() {
            files += 1;
            bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (files, bytes)
}

/// (files, bytes) currently in the folders the button would empty.
pub fn clearable_stat(p: &PathConfig) -> (usize, u64) {
    clear_targets(p).dirs.iter().fold((0, 0), |(f, b), d| {
        let (f2, b2) = measure(d);
        (f + f2, b + b2)
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ClearReport {
    pub files: usize,
    pub bytes: u64,
    pub errors: Vec<String>,
    pub refused: Vec<String>,
    pub cleared: Vec<PathBuf>,
}

/// Remove a directory's contents without following links. The folder itself stays.
fn empty_dir(dir: &Path, report: &mut ClearReport) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let result = if is_reparse(&path) {
            // Remove the link itself, never what it points at.
            fs::remove_dir(&path).or_else(|_| fs::remove_file(&path))
        } else if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let (f, b) = measure(&path);
            match fs::remove_dir_all(&path) {
                Ok(()) => {
                    report.files += f;
                    report.bytes += b;
                    Ok(())
                }
                Err(err) => Err(err),
            }
        } else {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(&path) {
                Ok(()) => {
                    report.files += 1;
                    report.bytes += len;
                    Ok(())
                }
                Err(err) => Err(err),
            }
        };
        if let Err(err) = result {
            report.errors.push(format!("{}: {err}", path.display()));
        }
    }
}

/// Empty this project's shader and pipeline cache folders. Explicit user action only.
pub fn clear_project_cache(p: &PathConfig) -> ClearReport {
    let targets = clear_targets(p);
    let mut report = ClearReport { refused: targets.refused, ..Default::default() };
    for dir in targets.dirs {
        if dir.is_dir() {
            empty_dir(&dir, &mut report);
        }
        report.cleared.push(dir);
    }
    report
}

#[cfg(test)]
mod clear_tests {
    use super::*;

    fn put(path: &Path, rel: &str, bytes: &[u8]) {
        let f = path.join(rel);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, bytes).unwrap();
    }

    fn paths(root: &Path) -> PathConfig {
        PathConfig {
            larp_dir: root.to_string_lossy().to_string(),
            data_dir: String::new(),
            cache_dir: String::new(),
            pipeline_cache_dir: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn clears_only_shaders_and_pipelines_and_reports_freed_size() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        put(&root, "cache/shaders/a.bin", &[1; 100]);
        put(&root, "cache/shaders/sub/b.bin", &[1; 50]);
        put(&root, "cache/pipelines/blobs/c.bin", &[1; 25]);
        put(&root, "cache/dstorage/keep.bin", &[1; 10]);
        put(&root, "data/7952987A/saves/save.bin", &[1; 10]);
        put(&root, "bin/larp.exe", &[1; 10]);
        put(&root, "mods/mod.bin", &[1; 10]);
        let nvidia = tmp.path().join("NVIDIA/DXCache");
        put(&nvidia, "x.bin", &[1; 10]);
        let p = paths(&root);

        assert_eq!(clearable_stat(&p), (3, 175));
        let r = clear_project_cache(&p);
        assert_eq!((r.files, r.bytes), (3, 175));
        assert!(r.errors.is_empty() && r.refused.is_empty(), "{r:?}");
        assert!(root.join("cache/shaders").is_dir());
        assert!(root.join("cache/pipelines").is_dir());
        assert_eq!(fs::read_dir(root.join("cache/shaders")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(root.join("cache/pipelines")).unwrap().count(), 0);
        assert!(root.join("cache/dstorage/keep.bin").is_file());
        assert!(root.join("data/7952987A/saves/save.bin").is_file());
        assert!(root.join("bin/larp.exe").is_file());
        assert!(root.join("mods/mod.bin").is_file());
        assert!(nvidia.join("x.bin").is_file());

        // Second run on an empty cache is harmless.
        let again = clear_project_cache(&p);
        assert_eq!((again.files, again.bytes), (0, 0));
    }

    #[test]
    fn custom_pipeline_folder_is_used_and_driver_or_data_folders_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        put(&root, "cache/shaders/a.bin", &[1; 10]);
        put(&root, "cache/pipelines/own.bin", &[1; 10]);
        let custom = tmp.path().join("custom-pipelines");
        put(&custom, "p.bin", &[1; 30]);
        let mut p = paths(&root);
        p.pipeline_cache_dir = custom.to_string_lossy().to_string();
        let r = clear_project_cache(&p);
        assert_eq!((r.files, r.bytes), (2, 40));
        assert!(root.join("cache/pipelines/own.bin").is_file(), "unused default folder stays");

        let dx = tmp.path().join("NVIDIA/DXCache");
        put(&dx, "x.bin", &[1; 10]);
        p.pipeline_cache_dir = dx.to_string_lossy().to_string();
        let r = clear_project_cache(&p);
        assert_eq!(r.refused.len(), 1);
        assert!(dx.join("x.bin").is_file());

        p.pipeline_cache_dir.clear();
        p.cache_dir = root.join("data").to_string_lossy().to_string();
        put(&root, "data/shaders/s.bin", &[1; 10]);
        let r = clear_project_cache(&p);
        assert!(!r.refused.is_empty());
        assert!(root.join("data/shaders/s.bin").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_never_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        put(&root, "cache/shaders/a.bin", &[1; 10]);
        let other = tmp.path().join("other-project-pipelines");
        put(&other, "keep.bin", &[1; 10]);
        fs::create_dir_all(root.join("cache")).unwrap();
        let link = root.join("cache/pipelines");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&other)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let r = clear_project_cache(&paths(&root));
        assert_eq!(r.files, 1);
        assert_eq!(r.refused.len(), 1);
        assert!(other.join("keep.bin").is_file(), "junction target untouched");
        assert!(link.exists(), "junction itself untouched");
        let _ = fs::remove_dir(&link);
    }
}
