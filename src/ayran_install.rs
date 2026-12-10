//! Installing a release-only project's package (Larp-Ayran). Never builds anything.
//!
//! Package layout (from `dist\package.ps1` of larp-ayran): `bin\larp.exe`, runtime DLLs and folders under
//! `bin\` (D3D12, dlss, streamline, shader-replace), `bin\launch.ps1` / `configure.ps1`, `*.cmd` at the root,
//! `options.ini`, `LICENSE`.
//!
//! Safety rules (all enforced by `classify`, covered by tests):
//! * `data\` (settings, saves), `cache\` (shader / pipeline cache), `mods\`, `versions\`, `logs\` and any
//!   folder named `saves` are never written, moved or deleted.
//! * `winmm.dll` (Turkish patch) and `siriusceviri.com.bin` are never written, wherever the package puts them.
//! * Per-user config files (`options.ini`, `user.env`, `settings.ini`, `controls.ini`, `game_dir.txt`) are only
//!   created when missing.
//! * The package's `bin\larp.exe` is deployed under the exe name already in `bin\` (the user's is
//!   `larp-tr.exe`); `larp.exe` when there is none. The old exe is archived first and the swap is atomic.
//! * Nothing is ever deleted: files that a newer package no longer ships stay where they are.

use crate::archive::{self, archive_and_deploy_new_build, load_manifest, sha256_file};
use crate::config::{PathConfig, detect_game_exe_name};
use crate::github::GhRelease;
use crate::i18n::tr;
use crate::release_track::{self as rt, TrackConfig};
use crate::tf;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Uncompressed size cap (zip bomb guard).
const MAX_UNPACKED: u64 = 6 * 1024 * 1024 * 1024;
const PACKAGE_EXE: &str = "larp.exe";

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `bin\larp.exe`: deployed under the user's exe name.
    Exe,
    Overwrite,
    KeepIfExists,
    Skip(&'static str),
}

/// Normalise a zip entry name into safe components; None when it is absolute or climbs out.
fn components(name: &str) -> Option<Vec<String>> {
    let norm = name.replace('\\', "/");
    if norm.starts_with('/') || norm.contains(':') {
        return None;
    }
    let parts: Vec<String> = norm.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
    if parts.is_empty() || parts.iter().any(|c| c == ".." || c == ".") {
        return None;
    }
    Some(parts)
}

/// What to do with the package file at `rel` (components, root folder already removed).
pub fn classify(rel: &[String]) -> Action {
    let lower: Vec<String> = rel.iter().map(|c| c.to_ascii_lowercase()).collect();
    let Some(file) = lower.last() else { return Action::Skip("boş") };
    if matches!(lower[0].as_str(), "data" | "cache" | "mods" | "versions" | "logs") {
        return Action::Skip("kullanıcı verisi");
    }
    if lower[..lower.len() - 1].iter().any(|c| c == "saves" || c == "larp-archive") {
        return Action::Skip("kayıt / arşiv");
    }
    if file == "winmm.dll" || file == "siriusceviri.com.bin" {
        return Action::Skip("Türkçe yama");
    }
    if lower.len() == 2 && lower[0] == "bin" && file == PACKAGE_EXE {
        return Action::Exe;
    }
    if matches!(file.as_str(), "options.ini" | "user.env" | "settings.ini" | "controls.ini" | "game_dir.txt") {
        return Action::KeepIfExists;
    }
    Action::Overwrite
}

/// Packages may wrap everything in one folder (`Larp-Ayran\bin\...`); the folder is dropped. A package that has
/// `bin\` at its root is used as is.
fn root_to_strip(names: &[Vec<String>]) -> usize {
    if names.is_empty() || names.iter().any(|p| p[0].eq_ignore_ascii_case("bin")) {
        return 0;
    }
    let first = &names[0][0];
    if names.iter().all(|p| p.len() > 1 && p[0].eq_ignore_ascii_case(first)) { 1 } else { 0 }
}

#[derive(Debug, Clone, Default)]
pub struct InstallReport {
    pub tag: String,
    pub name: String,
    pub asset: String,
    pub asset_sha256: String,
    /// `api`, a checksum file name, or empty (the release published no hash).
    pub sha_source: String,
    pub exe_name: String,
    pub exe_sha256: String,
    pub written: usize,
    pub unchanged: usize,
    pub kept: usize,
    pub skipped: usize,
    pub lines: Vec<String>,
}

pub fn work_dir(p: &PathConfig) -> PathBuf {
    p.larp_path().join("versions").join("ayran")
}

fn safe_tag(tag: &str) -> Option<String> {
    let t = tag.trim();
    let ok = !t.is_empty()
        && t.len() <= 64
        && !t.starts_with('.')
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then(|| t.to_string())
}

/// Download, verify and install `rel` into `p.larp_dir`.
pub fn download_and_install(
    p: &PathConfig,
    tc: &TrackConfig,
    rel: &GhRelease,
    progress: &dyn Fn(u64, u64),
) -> Result<InstallReport, String> {
    tc.validate()?;
    let tag = safe_tag(&rel.tag_name).ok_or_else(|| tr("Geçersiz sürüm etiketi.").to_string())?;
    let asset = rt::pick_asset(&rel.assets, &tc.repo())
        .ok_or_else(|| tf!("{0} için indirilebilir Windows paketi (.zip) yok.", rel.tag_name))?
        .clone();
    let expected = rt::expected_sha(tc, rel, &asset);
    let dl_dir = work_dir(p).join("downloads");
    fs::create_dir_all(&dl_dir).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", dl_dir.display(), e))?;
    let zip_path = dl_dir.join(format!("{tag}.zip.part"));
    let sha = rt::download(tc, &asset, &zip_path, expected.as_ref().map(|e| e.0.as_str()), progress)?;
    let res = install_from_zip(p, &zip_path, &tag);
    let _ = fs::remove_file(&zip_path);
    let mut rep = res?;
    rep.tag = rel.tag_name.clone();
    rep.name = rel.name.clone().unwrap_or_default();
    rep.asset = asset.name.clone();
    rep.asset_sha256 = sha;
    rep.sha_source = expected.map(|e| e.1).unwrap_or_default();
    Ok(rep)
}

struct Planned {
    index: usize,
    rel: Vec<String>,
    action: Action,
}

/// Stage the package next to the install, then apply it. `tag` only names the staging folder.
pub fn install_from_zip(p: &PathConfig, zip_path: &Path, tag: &str) -> Result<InstallReport, String> {
    let f = File::open(zip_path).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| tf!("Zip okunamadı: {0}", e))?;

    // 1. Plan
    let mut names: Vec<(usize, Vec<String>)> = Vec::new();
    let mut unsafe_names = 0usize;
    for i in 0..ar.len() {
        let entry = ar.by_index(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if entry.is_dir() {
            continue;
        }
        match components(entry.name()) {
            Some(c) => names.push((i, c)),
            None => unsafe_names += 1,
        }
    }
    let strip = root_to_strip(&names.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>());
    let mut plan: Vec<Planned> = Vec::new();
    let mut skipped = unsafe_names;
    for (index, c) in names {
        let rel: Vec<String> = c[strip.min(c.len().saturating_sub(1))..].to_vec();
        match classify(&rel) {
            Action::Skip(_) => skipped += 1,
            action => plan.push(Planned { index, rel, action }),
        }
    }
    if !plan.iter().any(|x| x.action == Action::Exe) {
        return Err(tr("Paketin içinde bin\\larp.exe yok; kurulmadı.").to_string());
    }

    // 2. Stage everything first; nothing in the install folder changes until the whole package read fine.
    let stage = work_dir(p).join(format!("{tag}.partial"));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", stage.display(), e))?;
    let staged = stage_files(&mut ar, &plan, &stage);
    let result = staged.and_then(|()| apply_stage(p, &plan, &stage, skipped, tag));
    let _ = fs::remove_dir_all(&stage);
    result
}

fn rel_path(rel: &[String]) -> PathBuf {
    rel.iter().collect()
}

fn stage_files(ar: &mut zip::ZipArchive<File>, plan: &[Planned], stage: &Path) -> Result<(), String> {
    let mut total = 0u64;
    for item in plan {
        let mut entry = ar.by_index(item.index).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        let target = stage.join(rel_path(&item.rel));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", parent.display(), e))?;
        }
        let mut out = File::create(&target).map_err(|e| tf!("Yazma hatası: {0}", e))?;
        let left = MAX_UNPACKED.saturating_sub(total);
        let n = io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(|e| tf!("Yazma hatası: {0}", e))?;
        total += n;
        if total > MAX_UNPACKED {
            return Err(tr("Paket beklenenden çok büyük açılıyor; kurulmadı.").to_string());
        }
    }
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    match (sha256_file(a), sha256_file(b)) {
        (Ok(x), Ok(y)) => x.0 == y.0,
        _ => false,
    }
}

/// The exe name the package's larp.exe is deployed as: the configured name when that file is in bin\, else the
/// game exe already there (larp-tr.exe wins over larp.exe), else larp.exe. A configured name with no file behind it
/// is ignored, so a fresh folder always gets larp.exe.
pub fn exe_name_for_install(p: &PathConfig) -> String {
    let configured = p.active_exe_name.trim();
    if !configured.is_empty() && p.bin_dir().join(configured).is_file() {
        return configured.to_string();
    }
    detect_game_exe_name(&p.bin_dir(), "")
}

fn apply_stage(p: &PathConfig, plan: &[Planned], stage: &Path, skipped: usize, tag: &str) -> Result<InstallReport, String> {
    let root = p.larp_path();
    let bin = p.bin_dir();
    fs::create_dir_all(&bin).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", bin.display(), e))?;
    let mut rep = InstallReport { skipped, ..Default::default() };

    // Everything except the exe first; the exe goes last so a failure leaves the old, working exe.
    for item in plan.iter().filter(|x| x.action != Action::Exe) {
        let src = stage.join(rel_path(&item.rel));
        let dest = root.join(rel_path(&item.rel));
        if item.action == Action::KeepIfExists && dest.exists() {
            rep.kept += 1;
            continue;
        }
        if dest.is_file() && same_file(&src, &dest) {
            rep.unchanged += 1;
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", parent.display(), e))?;
        }
        let tmp = dest.with_file_name(format!(
            "{}.ayran_new",
            dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        ));
        let _ = fs::remove_file(&tmp);
        fs::copy(&src, &tmp).map_err(|e| tf!("Dosya kopyalanamadı ({0}): {1}", dest.display(), e))?;
        if let Err(e) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(tf!(
                "{0} değiştirilemedi (oyun açık olabilir): {1}. Exe değiştirilmedi.",
                dest.display(),
                e
            ));
        }
        rep.written += 1;
    }

    // Exe: keep the name already in bin\ (larp-tr.exe), else larp.exe.
    let staged_exe = stage.join("bin").join(PACKAGE_EXE);
    let exe_name = exe_name_for_install(p);
    let active = bin.join(&exe_name);
    let archive_dir = p.resolved_archive_dir();
    let mut manifest = load_manifest(&archive_dir);
    archive_and_deploy_new_build(
        &staged_exe,
        &archive_dir,
        &active,
        "",
        "ayran",
        &format!("larp-ayran {tag}"),
        "",
        "release",
        &mut manifest,
        true,
    )?;
    let (exe_sha, _) = archive::sha256_file(&active)?;
    rep.exe_name = exe_name;
    rep.exe_sha256 = exe_sha;
    rep.written += 1;
    rep.lines = vec![tf!(
        "{0}: {1} dosya yazıldı, {2} aynı, {3} kullanıcı dosyası korundu, {4} atlandı (kayıt, mod, cache, winmm.dll).",
        rep.exe_name,
        rep.written,
        rep.unchanged,
        rep.kept,
        rep.skipped
    )];
    Ok(rep)
}

/// Written next to the install so the state survives a deleted launcher config.
pub fn write_installed_json(p: &PathConfig, rep: &InstallReport) {
    let dir = work_dir(p);
    let _ = fs::create_dir_all(&dir);
    let json = serde_json::json!({
        "tag": rep.tag,
        "name": rep.name,
        "asset": rep.asset,
        "asset_sha256": rep.asset_sha256,
        "sha_source": rep.sha_source,
        "exe": rep.exe_name,
        "exe_sha256": rep.exe_sha256,
        "installed_at": chrono::Local::now().to_rfc3339(),
    });
    let _ = fs::write(dir.join("installed.json"), serde_json::to_string_pretty(&json).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn c(s: &str) -> Vec<String> {
        components(s).unwrap()
    }

    #[test]
    fn classify_protects_user_data_and_the_turkish_patch() {
        assert_eq!(classify(&c("bin/larp.exe")), Action::Exe);
        assert_eq!(classify(&c("bin/Larp.EXE")), Action::Exe);
        assert_eq!(classify(&c("bin/msvcp140.dll")), Action::Overwrite);
        assert_eq!(classify(&c("bin/dlss/nvngx_dlss.dll")), Action::Overwrite);
        assert_eq!(classify(&c("bin/shader-replace/a/b.dxil")), Action::Overwrite);
        assert_eq!(classify(&c("series-s.cmd")), Action::Overwrite);
        assert_eq!(classify(&c("options.ini")), Action::KeepIfExists);
        assert_eq!(classify(&c("bin/user.env")), Action::KeepIfExists);
        for p in [
            "data/7952987A/saves/slot0.sav",
            "data/settings.ini",
            "cache/pipelines/x.blob",
            "mods/winmm.dll",
            "versions/state.json",
            "bin/winmm.dll",
            "WINMM.DLL",
            "bin/siriusceviri.com.bin",
            "bin/sub/saves/a.sav",
            "bin/larp-archive/old.exe",
            "logs/play.log",
        ] {
            assert!(matches!(classify(&c(p)), Action::Skip(_)), "{p}");
        }
        // a second exe in bin\ is not the game exe
        assert_eq!(classify(&c("bin/tool/larp.exe")), Action::Overwrite);
    }

    #[test]
    fn unsafe_entry_names_are_refused() {
        assert!(components("../evil.dll").is_none());
        assert!(components("bin/../../evil.dll").is_none());
        assert!(components("/abs/evil.dll").is_none());
        assert!(components("C:/evil.dll").is_none());
        assert!(components("bin\\..\\evil.dll").is_none());
        assert_eq!(c("bin\\larp.exe"), vec!["bin".to_string(), "larp.exe".to_string()]);
    }

    #[test]
    fn single_root_folder_is_dropped_only_when_bin_is_not_at_the_root() {
        let wrapped = vec![c("Larp-Ayran/bin/larp.exe"), c("Larp-Ayran/series-s.cmd")];
        assert_eq!(root_to_strip(&wrapped), 1);
        let flat = vec![c("bin/larp.exe"), c("series-s.cmd")];
        assert_eq!(root_to_strip(&flat), 0);
        let mixed = vec![c("bin/larp.exe"), c("LICENSE")];
        assert_eq!(root_to_strip(&mixed), 0);
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opt = zip::write::SimpleFileOptions::default();
        for (n, b) in entries {
            z.start_file(*n, opt).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    fn tmp(tag: &str) -> (PathBuf, PathConfig) {
        let root = std::env::temp_dir().join(format!("larp-ayran-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = PathConfig { larp_dir: root.to_string_lossy().to_string(), ..PathConfig::default() };
        (root, p)
    }

    #[test]
    fn install_keeps_saves_cache_mods_winmm_options_and_the_exe_name() {
        let (root, mut p) = tmp("full");
        let seed: Vec<(&str, &[u8])> = vec![
            ("data/7952987A/saves/slot0.sav", b"SAVE-DATA"),
            ("data/settings.ini", b"[s]"),
            ("cache/pipelines/a.blob", b"BLOB"),
            ("mods/winmm.dll", b"PATCH"),
            ("mods/siriusceviri.com.bin", b"TR"),
            ("bin/winmm.dll", b"OLD-WINMM"),
            ("bin/larp-tr.exe", b"OLD-EXE"),
            ("options.ini", b"USER-OPTIONS"),
        ];
        for (n, b) in &seed {
            let path = root.join(n);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b).unwrap();
        }
        p.active_exe_name = "larp-tr.exe".into();
        let z = root.join("pkg.zip");
        make_zip(
            &z,
            &[
                ("Larp-Ayran/bin/larp.exe", b"NEW-EXE"),
                ("Larp-Ayran/bin/winmm.dll", b"EVIL-WINMM"),
                ("Larp-Ayran/bin/msvcp140.dll", b"RUNTIME"),
                ("Larp-Ayran/bin/dlss/nvngx.dll", b"DLSS"),
                ("Larp-Ayran/data/7952987A/saves/slot0.sav", b"OVERWRITE-ATTEMPT"),
                ("Larp-Ayran/cache/pipelines/a.blob", b"X"),
                ("Larp-Ayran/mods/winmm.dll", b"X"),
                ("Larp-Ayran/options.ini", b"PACKAGE-OPTIONS"),
                ("Larp-Ayran/series-s.cmd", b"@echo off"),
                ("Larp-Ayran/../escape.txt", b"X"),
            ],
        );
        let rep = install_from_zip(&p, &z, "v1.0.0").unwrap();
        assert_eq!(rep.exe_name, "larp-tr.exe");
        assert_eq!(fs::read(root.join("bin/larp-tr.exe")).unwrap(), b"NEW-EXE");
        assert!(!root.join("bin/larp.exe").exists());
        assert_eq!(fs::read(root.join("bin/msvcp140.dll")).unwrap(), b"RUNTIME");
        assert_eq!(fs::read(root.join("bin/dlss/nvngx.dll")).unwrap(), b"DLSS");
        assert_eq!(fs::read(root.join("series-s.cmd")).unwrap(), b"@echo off");
        for (n, b) in &seed {
            if *n == "bin/larp-tr.exe" {
                continue;
            }
            assert_eq!(&fs::read(root.join(n)).unwrap(), b, "{n} must be untouched");
        }
        assert!(!root.parent().unwrap().join("escape.txt").exists());
        assert!(!root.join("versions/ayran/v1.0.0.partial").exists());
        // the old exe was archived, so the swap is reversible
        let archived: Vec<_> = fs::read_dir(root.join("bin/larp-archive")).unwrap().flatten().collect();
        assert!(archived.iter().any(|e| fs::read(e.path()).map(|b| b == b"OLD-EXE").unwrap_or(false)));
        // a second run changes nothing but is allowed
        let rep2 = install_from_zip(&p, &z, "v1.0.0").unwrap();
        assert!(rep2.unchanged >= 3);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fresh_install_names_the_exe_larp_exe_and_a_package_without_exe_changes_nothing() {
        let (root, mut p) = tmp("fresh");
        p.active_exe_name = "larp-tr.exe".into(); // configured, but no such file in this fresh folder
        let z = root.join("pkg.zip");
        make_zip(&z, &[("bin/larp.exe", b"EXE"), ("bin/a.dll", b"A")]);
        let rep = install_from_zip(&p, &z, "v1").unwrap();
        assert_eq!(rep.exe_name, "larp.exe");
        assert_eq!(fs::read(root.join("bin/larp.exe")).unwrap(), b"EXE");

        let (root2, p2) = tmp("noexe");
        let z2 = root2.join("pkg.zip");
        make_zip(&z2, &[("bin/a.dll", b"A")]);
        assert!(install_from_zip(&p2, &z2, "v1").is_err());
        assert!(!root2.join("bin/a.dll").exists());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }
}
