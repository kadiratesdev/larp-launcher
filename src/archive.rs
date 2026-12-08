use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedBuild {
    pub id: String,
    pub archive_filename: String,
    pub commit_sha: String,
    pub short_sha: String,
    pub branch: String,
    pub commit_message: String,
    pub commit_date: String,
    pub built_at: String,
    pub profile: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub label: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub version: u32,
    pub entries: Vec<ArchivedBuild>,
}

impl Default for ArchiveManifest {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ActiveBinaryInfo {
    pub path: PathBuf,
    pub exists: bool,
    pub sha256: Option<String>,
    pub size_bytes: u64,
    pub modified: String,
    pub matched_archive_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LegacyBackupCandidate {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified: String,
}

pub fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut file =
        File::open(path).map_err(|e| tf!("Dosya açılamadı ({0}): {1}", path.display(), e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| tf!("Dosya okunamadı ({0}): {1}", path.display(), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

fn manifest_path(archive_dir: &Path) -> PathBuf {
    archive_dir.join("manifest.json")
}

pub fn load_manifest(archive_dir: &Path) -> ArchiveManifest {
    let path = manifest_path(archive_dir);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut manifest) = serde_json::from_str::<ArchiveManifest>(&raw) {
            // Keep only entries whose archive binary still exists on disk
            manifest
                .entries
                .retain(|e| archive_dir.join(&e.archive_filename).is_file());
            return manifest;
        }
    }
    ArchiveManifest::default()
}

pub fn save_manifest(archive_dir: &Path, manifest: &ArchiveManifest) -> Result<(), String> {
    fs::create_dir_all(archive_dir)
        .map_err(|e| tf!("Arşiv klasörü oluşturulamadı: {0}", e))?;
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|e| tf!("Arşiv manifesti serileştirilemedi: {0}", e))?;
    fs::write(manifest_path(archive_dir), json)
        .map_err(|e| tf!("Arşiv manifesti kaydedilemedi: {0}", e))
}

pub fn inspect_active_binary(
    active_exe_path: &Path,
    manifest: &ArchiveManifest,
) -> ActiveBinaryInfo {
    if !active_exe_path.is_file() {
        return ActiveBinaryInfo {
            path: active_exe_path.to_path_buf(),
            exists: false,
            sha256: None,
            size_bytes: 0,
            modified: String::new(),
            matched_archive_id: None,
        };
    }

    let modified = fs::metadata(active_exe_path)
        .and_then(|m| m.modified())
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%d.%m.%Y %H:%M").to_string()
        })
        .unwrap_or_default();

    match sha256_file(active_exe_path) {
        Ok((sha, size)) => {
            let matched = manifest
                .entries
                .iter()
                .find(|e| e.sha256.eq_ignore_ascii_case(&sha))
                .map(|e| e.id.clone());
            ActiveBinaryInfo {
                path: active_exe_path.to_path_buf(),
                exists: true,
                sha256: Some(sha),
                size_bytes: size,
                modified,
                matched_archive_id: matched,
            }
        }
        Err(_) => ActiveBinaryInfo {
            path: active_exe_path.to_path_buf(),
            exists: true,
            sha256: None,
            size_bytes: fs::metadata(active_exe_path).map(|m| m.len()).unwrap_or(0),
            modified,
            matched_archive_id: None,
        },
    }
}

/// If the currently active exe is not yet in the archive (checked by SHA-256),
/// copy it into the archive first so replacing it never loses a build!
pub fn ensure_active_is_archived(
    archive_dir: &Path,
    active_exe_path: &Path,
    manifest: &mut ArchiveManifest,
) -> Result<Option<ArchivedBuild>, String> {
    if !active_exe_path.is_file() {
        return Ok(None);
    }
    let (sha, size) = sha256_file(active_exe_path)?;
    if manifest
        .entries
        .iter()
        .any(|e| e.sha256.eq_ignore_ascii_case(&sha))
    {
        return Ok(None);
    }

    fs::create_dir_all(archive_dir)
        .map_err(|e| tf!("Arşiv klasörü oluşturulamadı: {0}", e))?;

    let now = Local::now();
    let stamp = now.format("%Y%m%d-%H%M%S").to_string();
    let short_hash = &sha[..7.min(sha.len())];
    let id = format!("snap_{stamp}_{short_hash}");
    let archive_filename = format!("larp_snapshot_{stamp}_{short_hash}.exe");
    let dest = archive_dir.join(&archive_filename);

    fs::copy(active_exe_path, &dest)
        .map_err(|e| tf!("Mevcut sürüm arşivlenemedi: {0}", e))?;

    let modified_str = fs::metadata(active_exe_path)
        .and_then(|m| m.modified())
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%d.%m.%Y %H:%M").to_string()
        })
        .unwrap_or_else(|_| now.format("%d.%m.%Y %H:%M").to_string());

    let entry = ArchivedBuild {
        id,
        archive_filename,
        commit_sha: String::new(),
        short_sha: format!("~{short_hash}"),
        branch: "mevcut".to_string(),
        commit_message: tf!("Önceki aktif çalıştırılabilir ({0})", active_exe_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("larp.exe")),
        commit_date: modified_str.clone(),
        built_at: now.format("%d.%m.%Y %H:%M").to_string(),
        profile: "snapshot".to_string(),
        sha256: sha,
        size_bytes: size,
        label: tr("Otomatik Yedek").to_string(),
        pinned: false,
    };

    manifest.entries.insert(0, entry.clone());
    save_manifest(archive_dir, manifest)?;
    Ok(Some(entry))
}

/// Safely deploy `src_exe` to `active_exe_path` while preserving the EXACT filename.
/// Uses a staging copy + backup swap so a failure or file lock never corrupts the active binary.
pub fn deploy_exe_atomic(src_exe: &Path, active_exe_path: &Path) -> Result<(), String> {
    if !src_exe.is_file() {
        return Err(tf!("Kaynak exe bulunamadı: {0}", src_exe.display()));
    }
    if let Some(parent) = active_exe_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| tf!("Hedef bin klasörü oluşturulamadı: {0}", e))?;
    }

    let staging = active_exe_path.with_extension("exe.larp_staging");
    let old_bak = active_exe_path.with_extension("exe.larp_old");
    let _ = fs::remove_file(&staging);
    let _ = fs::remove_file(&old_bak);

    fs::copy(src_exe, &staging)
        .map_err(|e| tf!("Geçici kopya oluşturulamadı: {0}", e))?;

    if active_exe_path.exists() {
        if let Err(e) = fs::rename(active_exe_path, &old_bak) {
            let _ = fs::remove_file(&staging);
            return Err(tf!("Aktif dosya değiştirilemedi (oyun şu an açık olabilir, önce kapatın): {0}", e));
        }
    }

    if let Err(e) = fs::rename(&staging, active_exe_path) {
        // Roll back!
        if old_bak.exists() {
            let _ = fs::rename(&old_bak, active_exe_path);
        }
        let _ = fs::remove_file(&staging);
        return Err(tf!("Yeni sürüm aktif edilemedi: {0}", e));
    }

    let _ = fs::remove_file(&old_bak);
    Ok(())
}

/// Archive a freshly compiled build and deploy it to the fixed active exe name.
#[allow(clippy::too_many_arguments)]
pub fn archive_and_deploy_new_build(
    compiled_exe: &Path,
    archive_dir: &Path,
    active_exe_path: &Path,
    commit_sha: &str,
    branch: &str,
    commit_message: &str,
    commit_date: &str,
    profile: &str,
    manifest: &mut ArchiveManifest,
    deploy: bool,
) -> Result<ArchivedBuild, String> {
    // 1. Protect any untracked existing active exe first
    if deploy {
        let _ = ensure_active_is_archived(archive_dir, active_exe_path, manifest)?;
    }

    // 2. Hash compiled binary
    let (sha, size) = sha256_file(compiled_exe)?;
    fs::create_dir_all(archive_dir)
        .map_err(|e| tf!("Arşiv klasörü oluşturulamadı: {0}", e))?;

    let now = Local::now();
    let stamp = now.format("%Y%m%d-%H%M%S").to_string();
    let short_sha = if commit_sha.len() >= 7 {
        commit_sha[..7].to_string()
    } else if !commit_sha.is_empty() {
        commit_sha.to_string()
    } else {
        sha[..7.min(sha.len())].to_string()
    };

    // Check if an identical binary already exists in archive
    let entry = if let Some(existing_idx) = manifest
        .entries
        .iter()
        .position(|e| e.sha256.eq_ignore_ascii_case(&sha))
    {
        let mut entry = manifest.entries.remove(existing_idx);
        entry.built_at = now.format("%d.%m.%Y %H:%M").to_string();
        if !commit_sha.is_empty() {
            entry.commit_sha = commit_sha.to_string();
            entry.short_sha = short_sha;
        }
        if !commit_message.is_empty() {
            entry.commit_message = commit_message.to_string();
        }
        manifest.entries.insert(0, entry.clone());
        entry
    } else {
        let id = format!("{stamp}_{short_sha}");
        let archive_filename = format!("larp_{short_sha}_{stamp}.exe");
        let dest = archive_dir.join(&archive_filename);
        fs::copy(compiled_exe, &dest)
            .map_err(|e| tf!("Yeni derleme arşive kopyalanamadı: {0}", e))?;

        let entry = ArchivedBuild {
            id,
            archive_filename,
            commit_sha: commit_sha.to_string(),
            short_sha,
            branch: branch.to_string(),
            commit_message: commit_message.to_string(),
            commit_date: commit_date.to_string(),
            built_at: now.format("%d.%m.%Y %H:%M").to_string(),
            profile: profile.to_string(),
            sha256: sha,
            size_bytes: size,
            label: String::new(),
            pinned: false,
        };
        manifest.entries.insert(0, entry.clone());
        entry
    };

    // 3. Deploy to fixed active exe filename (so pipeline cache & NVIDIA profile stay intact!)
    //    Skipped while a larp release is the active version (the build is kept for the source slot).
    if deploy {
        deploy_exe_atomic(&archive_dir.join(&entry.archive_filename), active_exe_path)?;
    }
    save_manifest(archive_dir, manifest)?;
    Ok(entry)
}

/// Restore an archived build to the fixed active exe name.
pub fn restore_archived_build(
    archive_dir: &Path,
    active_exe_path: &Path,
    entry_id: &str,
    manifest: &mut ArchiveManifest,
) -> Result<ArchivedBuild, String> {
    let _ = ensure_active_is_archived(archive_dir, active_exe_path, manifest)?;

    let entry = manifest
        .entries
        .iter()
        .find(|e| e.id == entry_id)
        .cloned()
        .ok_or_else(|| tr("Arşiv kaydı bulunamadı.").to_string())?;

    let src = archive_dir.join(&entry.archive_filename);
    if !src.is_file() {
        return Err(tf!("Arşiv dosyası eksik: {0}", src.display()));
    }

    deploy_exe_atomic(&src, active_exe_path)?;
    Ok(entry)
}

/// Delete an archived build (refuses to delete if pinned; never deletes the active exe).
pub fn delete_archived_build(
    archive_dir: &Path,
    entry_id: &str,
    manifest: &mut ArchiveManifest,
) -> Result<(), String> {
    let idx = manifest
        .entries
        .iter()
        .position(|e| e.id == entry_id)
        .ok_or_else(|| tr("Arşiv kaydı bulunamadı.").to_string())?;
    if manifest.entries[idx].pinned {
        return Err(tr("Sabitlenmiş (pinned) sürüm silinemez. Önce sabitlemeyi kaldırın.").to_string());
    }
    let removed = manifest.entries.remove(idx);
    let file_path = archive_dir.join(&removed.archive_filename);
    if file_path.exists() {
        let _ = fs::remove_file(&file_path);
    }
    save_manifest(archive_dir, manifest)
}

/// Recursively sync compiled replacement shaders from `target/shader-replace/` to `bin/shader-replace/`.
pub fn sync_shader_replace(src_dir: &Path, dst_dir: &Path) -> Result<(usize, usize), String> {
    if !src_dir.is_dir() {
        return Ok((0, 0));
    }
    fs::create_dir_all(dst_dir)
        .map_err(|e| tf!("shader-replace klasörü oluşturulamadı: {0}", e))?;

    let mut copied = 0usize;
    let mut skipped = 0usize;
    sync_dir_recursive(src_dir, dst_dir, &mut copied, &mut skipped)?;
    Ok((copied, skipped))
}

fn sync_dir_recursive(
    src: &Path,
    dst: &Path,
    copied: &mut usize,
    skipped: &mut usize,
) -> Result<(), String> {
    let entries = fs::read_dir(src)
        .map_err(|e| tf!("Shader klasörü okunamadı ({0}): {1}", src.display(), e))?;
    for entry in entries.flatten() {
        let src_path = entry.path();
        let name = entry.file_name();
        let dst_path = dst.join(&name);
        if src_path.is_dir() {
            fs::create_dir_all(&dst_path)
                .map_err(|e| tf!("Alt klasör oluşturulamadı ({0}): {1}", dst_path.display(), e))?;
            sync_dir_recursive(&src_path, &dst_path, copied, skipped)?;
        } else if src_path.is_file() {
            let ext = src_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "part" {
                continue;
            }
            let same = if dst_path.is_file() {
                match (sha256_file(&src_path), sha256_file(&dst_path)) {
                    (Ok((a, sa)), Ok((b, sb))) => sa == sb && a == b,
                    _ => false,
                }
            } else {
                false
            };
            if same {
                *skipped += 1;
            } else {
                fs::copy(&src_path, &dst_path).map_err(|e| {
                    tf!("Shader kopyalanamadı ({0}): {1}", src_path.display(), e)
                })?;
                *copied += 1;
            }
        }
    }
    Ok(())
}

/// Scan `bin\` for legacy backup executables (like `larp-tr-prev12.exe`, `larp.exe`, etc.).
pub fn scan_legacy_backups(bin_dir: &Path, active_exe_name: &str) -> Vec<LegacyBackupCandidate> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(bin_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(ToString::to_string) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        if !lower.ends_with(".exe") || !lower.starts_with("larp") {
            continue;
        }
        if lower == active_exe_name.trim().to_ascii_lowercase() {
            continue;
        }
        let meta = entry.metadata().ok();
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified = meta
            .and_then(|m| m.modified().ok())
            .map(|t| {
                let dt: DateTime<Local> = t.into();
                dt.format("%d.%m.%Y %H:%M").to_string()
            })
            .unwrap_or_default();
        out.push(LegacyBackupCandidate {
            path,
            file_name,
            size_bytes,
            modified,
        });
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.file_name.cmp(&b.file_name)));
    out
}

/// Import a legacy `.exe` backup into the launcher's archive directory (never deletes unless `move_file == true`).
pub fn import_legacy_exe(
    src_path: &Path,
    archive_dir: &Path,
    manifest: &mut ArchiveManifest,
    move_file: bool,
) -> Result<bool, String> {
    let (sha, size) = sha256_file(src_path)?;
    if manifest
        .entries
        .iter()
        .any(|e| e.sha256.eq_ignore_ascii_case(&sha))
    {
        return Ok(false);
    }

    fs::create_dir_all(archive_dir)
        .map_err(|e| tf!("Arşiv klasörü oluşturulamadı: {0}", e))?;

    let orig_name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("legacy.exe")
        .to_string();

    let dt: DateTime<Local> = fs::metadata(src_path)
        .and_then(|m| m.modified())
        .map(Into::into)
        .unwrap_or_else(|_| Local::now());
    let stamp = dt.format("%Y%m%d-%H%M%S").to_string();
    let short_hash = &sha[..7.min(sha.len())];
    let id = format!("imp_{stamp}_{short_hash}");
    let safe_stem: String = orig_name
        .trim_end_matches(".exe")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let archive_filename = format!("{safe_stem}_{short_hash}.exe");
    let dest = archive_dir.join(&archive_filename);

    if move_file {
        if fs::rename(src_path, &dest).is_err() {
            fs::copy(src_path, &dest)
                .map_err(|e| tf!("Yedek kopyalanamadı: {0}", e))?;
            let _ = fs::remove_file(src_path);
        }
    } else {
        fs::copy(src_path, &dest)
            .map_err(|e| tf!("Yedek arşive kopyalanamadı: {0}", e))?;
    }

    let entry = ArchivedBuild {
        id,
        archive_filename,
        commit_sha: String::new(),
        short_sha: format!("~{short_hash}"),
        branch: "yedek".to_string(),
        commit_message: tf!("İçe aktarıldı: {0}", orig_name),
        commit_date: dt.format("%d.%m.%Y %H:%M").to_string(),
        built_at: dt.format("%d.%m.%Y %H:%M").to_string(),
        profile: "imported".to_string(),
        sha256: sha,
        size_bytes: size,
        label: orig_name.trim_end_matches(".exe").to_string(),
        pinned: false,
    };

    manifest.entries.push(entry);
    save_manifest(archive_dir, manifest)?;
    Ok(true)
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        tf!("{0} GB", format!("{:.2}", b / GB))
    } else if b >= MB {
        tf!("{0} MB", format!("{:.1}", b / MB))
    } else if b >= KB {
        tf!("{0} KB", format!("{:.0}", b / KB))
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn archive_deploy_and_restore_preserves_fixed_filename() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("larp_launcher_test_{nanos}"));
        let bin_dir = root.join("bin");
        let archive_dir = bin_dir.join("larp-archive");
        let active_exe = bin_dir.join("larp-tr.exe");
        fs::create_dir_all(&bin_dir).unwrap();

        // Simulate existing active binary v0
        fs::write(&active_exe, b"binary-v0-original").unwrap();

        // Build v1
        let build_v1 = root.join("compiled_v1.exe");
        fs::write(&build_v1, b"binary-v1-commit-aaaaaaa").unwrap();
        let mut manifest = load_manifest(&archive_dir);
        let e1 = archive_and_deploy_new_build(
            &build_v1,
            &archive_dir,
            &active_exe,
            "aaaaaaa111111111111111111111111111111111",
            "main",
            "feat: first build",
            "2026-12-06",
            "release",
            &mut manifest,
            true,
        )
        .unwrap();

        assert_eq!(fs::read(&active_exe).unwrap(), b"binary-v1-commit-aaaaaaa");
        // Both v0 (auto-snapshot) and v1 are now archived!
        assert_eq!(manifest.entries.len(), 2);

        // Build v2
        let build_v2 = root.join("compiled_v2.exe");
        fs::write(&build_v2, b"binary-v2-commit-bbbbbbb").unwrap();
        let _e2 = archive_and_deploy_new_build(
            &build_v2,
            &archive_dir,
            &active_exe,
            "bbbbbbb222222222222222222222222222222222",
            "main",
            "feat: second build",
            "2026-12-06",
            "release",
            &mut manifest,
            true,
        )
        .unwrap();

        assert_eq!(fs::read(&active_exe).unwrap(), b"binary-v2-commit-bbbbbbb");
        assert_eq!(manifest.entries.len(), 3);

        // Restore v1 back to the exact same active filename
        restore_archived_build(&archive_dir, &active_exe, &e1.id, &mut manifest).unwrap();
        assert_eq!(fs::read(&active_exe).unwrap(), b"binary-v1-commit-aaaaaaa");

        let active_info = inspect_active_binary(&active_exe, &manifest);
        assert_eq!(active_info.matched_archive_id.as_deref(), Some(e1.id.as_str()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shader_replace_sync_copies_new_and_skips_identical() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("larp_shader_sync_{nanos}"));
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("nvidia-od")).unwrap();
        fs::write(src.join("a.compute.dxil"), b"dxil-bytes-1").unwrap();
        fs::write(src.join("nvidia-od").join("b.compute.dxil"), b"dxil-bytes-2").unwrap();
        fs::write(src.join("temp.dxil.part"), b"ignored").unwrap();

        let (c1, s1) = sync_shader_replace(&src, &dst).unwrap();
        assert_eq!((c1, s1), (2, 0));
        assert!(!dst.join("temp.dxil.part").exists());

        let (c2, s2) = sync_shader_replace(&src, &dst).unwrap();
        assert_eq!((c2, s2), (0, 2));

        let _ = fs::remove_dir_all(&root);
    }
}
