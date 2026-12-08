//! Save backups (v1.11.0).
//!
//! Copies every `data\<title>\saves` folder into a timestamped folder under
//! `<Larp>\save-backups\`. The original saves are only ever *read* here; the
//! single exception is [`restore`], which the user starts explicitly (with a
//! confirmation) and which first backs up the current saves, then copies the
//! backup's files over them without deleting anything.
//!
//! Pruning only removes folders that carry the launcher's marker file, so a
//! folder the user dropped into `save-backups\` by hand is never touched.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::PathConfig;

pub const BACKUP_DIR_NAME: &str = "save-backups";
pub const MARKER_FILE: &str = "larp-launcher-backup.json";

/// relative path ("<title>/saves/<file>") -> (size, mtime secs)
pub type Manifest = BTreeMap<String, (u64, i64)>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupMarker {
    pub created: String,
    pub reason: String,
    pub files: usize,
    pub bytes: u64,
    pub manifest: Manifest,
}

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub name: String,
    pub path: PathBuf,
    pub marker: BackupMarker,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupOutcome {
    Created { name: String, files: usize, bytes: u64, pruned: usize },
    /// Nothing changed since the newest backup.
    Unchanged { latest: String },
    /// There is no `data\*\saves` folder (or it is empty).
    NoSaves,
}

pub fn backups_root(p: &PathConfig) -> PathBuf {
    p.larp_path().join(BACKUP_DIR_NAME)
}

/// `data\<title>\saves` folders that exist.
pub fn save_dirs(p: &PathConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(p.resolved_data_dir()) else { return out };
    for e in rd.flatten() {
        let saves = e.path().join("saves");
        if saves.is_dir() {
            out.push((e.file_name().to_string_lossy().to_string(), saves));
        }
    }
    out.sort();
    out
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let path = e.path();
        if path.is_dir() {
            walk(&path, &rel, out);
        } else if path.is_file() {
            out.push((rel, path));
        }
    }
}

fn mtime_secs(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Every save file: (relative path "<title>/saves/...", absolute path).
fn save_files(p: &PathConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for (title, dir) in save_dirs(p) {
        walk(&dir, &format!("{title}/saves"), &mut out);
    }
    out
}

pub fn current_manifest(p: &PathConfig) -> Manifest {
    save_files(p)
        .into_iter()
        .map(|(rel, path)| {
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            (rel, (size, mtime_secs(&path)))
        })
        .collect()
}

/// Launcher-made backups, newest first.
pub fn list_backups(p: &PathConfig) -> Vec<BackupInfo> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(backups_root(p)) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(text) = fs::read_to_string(path.join(MARKER_FILE)) else { continue };
        let Ok(marker) = serde_json::from_str::<BackupMarker>(&text) else { continue };
        out.push(BackupInfo {
            name: e.file_name().to_string_lossy().to_string(),
            path,
            marker,
        });
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

/// Creates a backup unless the newest one already has identical contents.
pub fn backup_now(p: &PathConfig, reason: &str, keep: u32) -> Result<BackupOutcome, String> {
    let files = save_files(p);
    if files.is_empty() {
        return Ok(BackupOutcome::NoSaves);
    }
    let manifest = current_manifest(p);
    if let Some(latest) = list_backups(p).first() {
        if latest.marker.manifest == manifest {
            return Ok(BackupOutcome::Unchanged { latest: latest.name.clone() });
        }
    }
    let root = backups_root(p);
    fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let base = if reason.is_empty() { stamp.clone() } else { format!("{stamp}-{reason}") };
    let mut name = base.clone();
    let mut n = 2;
    while root.join(&name).exists() || root.join(format!(".{name}.partial")).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    let partial = root.join(format!(".{name}.partial"));
    let mut bytes = 0u64;
    let copy = (|| -> Result<(), String> {
        for (rel, src) in &files {
            let dst = partial.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            fs::copy(src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
            // fs::copy's return value is not reliable everywhere; count the copied file.
            bytes += fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
        }
        let marker = BackupMarker {
            created: chrono::Local::now().to_rfc3339(),
            reason: reason.to_string(),
            files: files.len(),
            bytes,
            manifest: manifest.clone(),
        };
        let text = serde_json::to_string_pretty(&marker).map_err(|e| e.to_string())?;
        fs::write(partial.join(MARKER_FILE), text).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = copy {
        // Only our own half-written folder is removed.
        let _ = fs::remove_dir_all(&partial);
        return Err(e);
    }
    let final_dir = root.join(&name);
    fs::rename(&partial, &final_dir).map_err(|e| format!("{}: {e}", final_dir.display()))?;
    let pruned = prune(p, keep);
    Ok(BackupOutcome::Created { name, files: files.len(), bytes, pruned })
}

/// Keeps the newest `keep` launcher backups (at least 1) and removes older ones.
/// Folders without the launcher's marker are never removed.
pub fn prune(p: &PathConfig, keep: u32) -> usize {
    let keep = keep.max(1) as usize;
    let root = backups_root(p);
    let mut removed = 0;
    for b in list_backups(p).into_iter().skip(keep) {
        // Paranoia: only direct children of save-backups\ that still carry the marker.
        if b.path.parent() != Some(root.as_path()) || !b.path.join(MARKER_FILE).is_file() {
            continue;
        }
        if fs::remove_dir_all(&b.path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub restored_files: usize,
    pub safety_backup: BackupOutcome,
}

/// Restores `backup_name` over the current saves. Refuses while the game runs.
/// The current saves are backed up first; files that exist only in the current
/// saves are left alone (nothing is deleted).
pub fn restore(p: &PathConfig, backup_name: &str, keep: u32, game_running: bool) -> Result<RestoreOutcome, String> {
    if game_running {
        return Err(crate::i18n::tr("Oyun açıkken kayıt geri yüklenemez; önce oyunu kapatın.").to_string());
    }
    let root = backups_root(p);
    let src_root = root.join(backup_name);
    if backup_name.contains(['/', '\\']) || backup_name.starts_with('.') || !src_root.join(MARKER_FILE).is_file() {
        return Err(crate::tf!("Yedek bulunamadı: {0}", backup_name));
    }
    // Make sure the safety backup is not pruned away right after it was made.
    let safety_backup = backup_now(p, "geri-yukleme-oncesi", keep.max(2))?;
    let mut files = Vec::new();
    walk(&src_root, "", &mut files);
    let data = p.resolved_data_dir();
    let mut restored = 0;
    for (rel, src) in files {
        if rel == MARKER_FILE {
            continue;
        }
        // Only "<title>/saves/..." entries are restored.
        let mut parts = rel.splitn(3, '/');
        let (Some(title), Some("saves"), Some(_)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if title.is_empty() || title.starts_with('.') {
            continue;
        }
        let dst = data.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let tmp = dst.with_extension("larp-restore-tmp");
        fs::copy(&src, &tmp).map_err(|e| format!("{}: {e}", src.display()))?;
        if dst.exists() {
            fs::remove_file(&dst).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("{}: {e}", dst.display())
            })?;
        }
        fs::rename(&tmp, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        restored += 1;
    }
    Ok(RestoreOutcome { restored_files: restored, safety_backup })
}

pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{b} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-saves-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn cfg(root: &Path) -> PathConfig {
        PathConfig { larp_dir: root.to_string_lossy().to_string(), data_dir: String::new(), cache_dir: String::new(), ..Default::default() }
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn fake_backup(p: &PathConfig, name: &str) {
        let d = backups_root(p).join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(MARKER_FILE), "{}").unwrap();
    }

    #[test]
    fn backup_copies_and_skips_unchanged() {
        let root = tmp("copy");
        let p = cfg(&root);
        assert_eq!(backup_now(&p, "", 10).unwrap(), BackupOutcome::NoSaves);
        let save = root.join("data").join("7952987A").join("saves").join("slot1").join("save.bin");
        write(&save, "hello");
        let out = backup_now(&p, "test", 10).unwrap();
        let BackupOutcome::Created { name, files, bytes, .. } = out else { panic!("{out:?}") };
        assert_eq!((files, bytes), (1, 5));
        let copied = backups_root(&p).join(&name).join("7952987A").join("saves").join("slot1").join("save.bin");
        assert_eq!(fs::read_to_string(copied).unwrap(), "hello");
        // Original is untouched.
        assert_eq!(fs::read_to_string(&save).unwrap(), "hello");
        // Same contents -> no new folder.
        assert!(matches!(backup_now(&p, "test", 10).unwrap(), BackupOutcome::Unchanged { .. }));
        assert_eq!(list_backups(&p).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_keeps_newest_and_ignores_foreign_folders() {
        let root = tmp("prune");
        let p = cfg(&root);
        for i in 1..=5 {
            fake_backup(&p, &format!("2026120{i}-120000"));
        }
        let foreign = backups_root(&p).join("00000000-benim-yedegim");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join("x.txt"), "x").unwrap();
        assert_eq!(prune(&p, 2), 3);
        let names: Vec<String> = list_backups(&p).into_iter().map(|b| b.name).collect();
        assert_eq!(names, vec!["20261205-120000", "20261204-120000"]);
        assert!(foreign.join("x.txt").is_file());
        // keep = 0 still keeps one.
        assert_eq!(prune(&p, 0), 1);
        assert_eq!(list_backups(&p).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_backs_up_first_and_never_deletes() {
        let root = tmp("restore");
        let p = cfg(&root);
        let saves = root.join("data").join("7952987A").join("saves");
        write(&saves.join("a.sav"), "old-a");
        let BackupOutcome::Created { name: first, .. } = backup_now(&p, "", 10).unwrap() else { panic!() };
        // Player keeps playing: a.sav changes, b.sav appears.
        write(&saves.join("a.sav"), "new-a!");
        write(&saves.join("b.sav"), "b");
        assert!(restore(&p, &first, 10, true).is_err(), "must refuse while the game runs");
        assert_eq!(fs::read_to_string(saves.join("a.sav")).unwrap(), "new-a!");
        assert!(restore(&p, "../evil", 10, false).is_err());
        let out = restore(&p, &first, 10, false).unwrap();
        assert_eq!(out.restored_files, 1);
        assert!(matches!(out.safety_backup, BackupOutcome::Created { .. }));
        assert_eq!(fs::read_to_string(saves.join("a.sav")).unwrap(), "old-a");
        assert_eq!(fs::read_to_string(saves.join("b.sav")).unwrap(), "b", "extra file kept");
        // The safety backup holds the pre-restore state.
        let backups = list_backups(&p);
        assert_eq!(backups.len(), 2);
        let safety = backups.iter().find(|b| b.name != first).unwrap();
        assert_eq!(
            fs::read_to_string(safety.path.join("7952987A").join("saves").join("a.sav")).unwrap(),
            "new-a!"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
