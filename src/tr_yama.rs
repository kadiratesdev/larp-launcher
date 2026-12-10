//! Turkish patch from emretascii/gta6-tr-yama (GitHub releases), installed into the active project's mods\.
//!
//! Package (GTA6-TR-Yama.zip): `winmm.dll` (proxy loader) + `tr_yama\` (translation tables and tr_yama.ini).
//! The DLL looks for `tr_yama` next to itself, so both go into `<larp>\mods\` (the mods-system layout that
//! larp's own mods loader reads).
//!
//! Safety:
//! * Nothing is deleted. Every file that would be replaced (winmm.dll, siriusceviri.com.bin, files in
//!   tr_yama\) is first copied to `mods\patch-backup\<stamp>-tr-yama\`.
//! * When a *different* patch is already there (the Sirius patch), the install only runs after the user
//!   confirmed it (`replace_existing`); otherwise it refuses.
//! * The download is checked against the SHA-256 GitHub publishes (`digest`) and must contain winmm.dll
//!   and the tr_yama folder.

use crate::github::{GhAsset, GhRelease};
use crate::i18n::tr;
use crate::mods::{self, InstallReport};
use crate::release_track::{self as rt, Provider, TrackConfig};
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const REPO: &str = "emretascii/gta6-tr-yama";
pub const ASSET: &str = "GTA6-TR-Yama.zip";
pub const DLL: &str = "winmm.dll";
pub const DATA_DIR: &str = "tr_yama";
const SIRIUS_BIN: &str = "siriusceviri.com.bin";
const RECORD: &str = "tr-yama-source.json";
const MAX_ZIP: u64 = 512 * 1024 * 1024;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

pub fn source() -> TrackConfig {
    TrackConfig {
        provider: Provider::GitHub,
        base_url: "https://github.com".to_string(),
        repo: REPO.to_string(),
        ..Default::default()
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub asset: GhAsset,
    /// SHA-256 GitHub publishes for the zip (`digest`), if any.
    pub sha256: Option<String>,
}

pub fn fetch_latest(github_token: &str) -> Result<Release, String> {
    let rel = rt::fetch_latest(&source(), github_token).map_err(|e| e.message())?;
    from_release(&rel)
}

pub fn from_release(rel: &GhRelease) -> Result<Release, String> {
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(ASSET))
        .or_else(|| rel.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with(".zip") && a.name.to_ascii_lowercase().contains("yama")))
        .ok_or_else(|| tf!("{0} sürümünde {1} yok.", rel.tag_name, ASSET))?;
    if !source().is_trusted_download(&asset.browser_download_url) {
        return Err(tr("Yama indirme adresi resmî depoda değil; indirilmedi.").to_string());
    }
    Ok(Release {
        tag: rel.tag_name.clone(),
        sha256: rt::digest_hex(asset),
        asset: asset.clone(),
    })
}

// ---------------------------------------------------------------------------------------------
// What is installed in this project's mods\
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Record {
    repo: String,
    tag: String,
    dll_sha256: String,
}

fn record_path(p: &crate::config::PathConfig) -> PathBuf {
    p.larp_path().join("versions").join(RECORD)
}

fn sha_file(path: &Path) -> Option<String> {
    let mut f = BufReader::new(File::open(path).ok()?);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub mods_dir: PathBuf,
    /// `<larp>\bin` exists: the game is installed in this project.
    pub game_installed: bool,
    pub dll_present: bool,
    pub data_present: bool,
    pub sirius_present: bool,
    /// Tag recorded when this launcher installed the new source and the DLL still matches.
    pub installed_tag: Option<String>,
}

impl Status {
    /// A different patch (Sirius) is installed in mods\.
    pub fn other_patch(&self) -> bool {
        self.sirius_present || (self.dll_present && self.installed_tag.is_none())
    }
    pub fn new_patch(&self) -> bool {
        self.installed_tag.is_some() && self.data_present
    }
}

pub fn status(p: &crate::config::PathConfig) -> Status {
    let mods_dir = mods::mods_dir(p);
    let dll = mods_dir.join(DLL);
    let dll_sha = sha_file(&dll);
    let rec: Record = fs::read_to_string(record_path(p)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let installed_tag = if !rec.tag.is_empty() && rec.repo == REPO && dll_sha.as_deref() == Some(rec.dll_sha256.as_str()) {
        Some(rec.tag)
    } else {
        None
    };
    Status {
        game_installed: p.bin_dir().is_dir(),
        dll_present: dll.is_file(),
        data_present: mods_dir.join(DATA_DIR).is_dir(),
        sirius_present: mods_dir.join(SIRIUS_BIN).is_file(),
        installed_tag,
        mods_dir,
    }
}

// ---------------------------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------------------------

fn safe_parts(name: &str) -> Option<Vec<String>> {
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

/// Files of the package we install: `winmm.dll` and everything under `tr_yama\`. A single wrapper folder is
/// dropped. Returns (zip index, relative path under mods).
fn plan(ar: &mut zip::ZipArchive<BufReader<File>>) -> Result<Vec<(usize, PathBuf)>, String> {
    let mut all: Vec<(usize, Vec<String>)> = Vec::new();
    for i in 0..ar.len() {
        let Ok(e) = ar.by_index_raw(i) else { continue };
        if e.is_dir() {
            continue;
        }
        let Some(parts) = safe_parts(e.name()) else {
            return Err(tf!("Zip içinde güvensiz yol: {0}", e.name()));
        };
        all.push((i, parts));
    }
    // Wrapper folder: every entry shares a first component that is not `tr_yama` and no root winmm.dll.
    let strip = all.first().is_some_and(|(_, p)| {
        p.len() > 1
            && !p[0].eq_ignore_ascii_case(DATA_DIR)
            && all.iter().all(|(_, q)| q.len() > 1 && q[0].eq_ignore_ascii_case(&p[0]))
    });
    let mut out = Vec::new();
    for (i, mut parts) in all {
        if strip {
            parts.remove(0);
        }
        let first = parts[0].to_ascii_lowercase();
        let keep = (parts.len() == 1 && first == DLL) || (parts.len() >= 2 && first == DATA_DIR);
        if keep {
            out.push((i, parts.iter().collect::<PathBuf>()));
        }
    }
    let has_dll = out.iter().any(|(_, p)| p.components().count() == 1);
    let has_data = out.iter().any(|(_, p)| p.components().count() >= 2);
    if !has_dll || !has_data {
        return Err(tr("Paket winmm.dll ve tr_yama klasörünü içermiyor; kurulmadı.").to_string());
    }
    Ok(out)
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(d) = dst.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    fs::copy(src, dst).map(|_| ()).map_err(|e| tf!("{0} kopyalanamadı: {1}", src.display(), e))
}

/// Copy (never move) an existing file into the backup folder.
fn backup_file(mods_dir: &Path, file: &Path, backup_root: &Path, rep: &mut InstallReport) -> Result<(), String> {
    if !file.is_file() {
        return Ok(());
    }
    let rel = file.strip_prefix(mods_dir).unwrap_or(file);
    copy_file(file, &backup_root.join(rel))?;
    rep.lines.push((false, tf!("Yedek: mods\\{0} -> mods\\patch-backup\\{1}\\", rel.display(), backup_root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())));
    Ok(())
}


/// Download, verify and install `rel` into `<larp>\mods\`.
pub fn download_and_install(
    p: &crate::config::PathConfig,
    rel: &Release,
    exe_name: &str,
    replace_existing: bool,
) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if crate::patch::process_running(exe_name) {
        rep.ok = false;
        rep.lines.push((true, tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name)));
        return rep;
    }
    if !p.bin_dir().is_dir() {
        rep.ok = false;
        rep.lines.push((true, tr("Bu projede bin klasörü yok: önce oyunu kurun, sonra Türkçe yamayı kurun.").to_string()));
        return rep;
    }
    let st = status(p);
    if st.other_patch() && !replace_existing {
        rep.ok = false;
        rep.lines.push((true, tr("mods\\ içinde başka bir Türkçe yama var. Değiştirmek için onay gerekiyor; hiçbir şey değişmedi.").to_string()));
        return rep;
    }
    let work = p.larp_path().join("versions").join("tr-yama");
    if let Err(e) = fs::create_dir_all(&work) {
        rep.ok = false;
        rep.lines.push((true, tf!("{0} oluşturulamadı: {1}", work.display(), e)));
        return rep;
    }
    let zip_path = work.join("download.zip.part");
    rep.lines.push((false, tf!("Türkçe yama {0} indiriliyor…", rel.tag)));
    if rel.asset.size > MAX_ZIP {
        rep.ok = false;
        rep.lines.push((true, tr("Paket çok büyük; indirilmedi.").to_string()));
        return rep;
    }
    let sha = match rt::download(&source(), &rel.asset, &zip_path, rel.sha256.as_deref(), &|_, _| {}) {
        Ok(s) => s,
        Err(e) => {
            rep.ok = false;
            rep.lines.push((true, e));
            return rep;
        }
    };
    rep.lines.push((
        false,
        if rel.sha256.is_some() {
            tf!("Paket SHA-256 doğrulandı ({0}…).", &sha[..12])
        } else {
            tf!("Sürüm SHA-256 yayınlamadı; hesaplanan: {0}…", &sha[..12])
        },
    ));
    let r = install_zip(p, &zip_path, &rel.tag, &mut rep);
    let _ = fs::remove_file(&zip_path);
    if let Err(e) = r {
        rep.ok = false;
        rep.lines.push((true, e));
    }
    rep
}

/// Install from an already downloaded, verified zip.
pub fn install_zip(p: &crate::config::PathConfig, zip_path: &Path, tag: &str, rep: &mut InstallReport) -> Result<(), String> {
    let f = File::open(zip_path).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let items = plan(&mut ar)?;
    let mods_dir = mods::mods_dir(p);
    fs::create_dir_all(&mods_dir).map_err(|e| tf!("{0} oluşturulamadı: {1}", mods_dir.display(), e))?;
    let stage = p.larp_path().join("versions").join("tr-yama").join("stage");
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| tf!("{0} oluşturulamadı: {1}", stage.display(), e))?;
    let mut unpacked = 0u64;
    for (i, rel) in &items {
        let mut e = ar.by_index(*i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        let dst = stage.join(rel);
        if let Some(d) = dst.parent() {
            fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
        }
        let mut out = File::create(&dst).map_err(|e| tf!("{0} yazılamadı: {1}", dst.display(), e))?;
        let n = std::io::copy(&mut (&mut e).take(MAX_UNPACKED + 1), &mut out).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
        unpacked += n;
        if unpacked > MAX_UNPACKED {
            return Err(tr("Paket beklenenden çok büyük açılıyor; kurulmadı.").to_string());
        }
    }
    let staged_dll = stage.join(DLL);
    if !is_pe(&staged_dll) {
        return Err(tr("Paketteki winmm.dll bir Windows DLL'i değil; kurulmadı.").to_string());
    }

    // Backups of everything that will be replaced by different content.
    let backup_root = mods_dir.join("patch-backup").join(format!("{}-tr-yama", stamp()));
    let mut backed: Vec<PathBuf> = Vec::new();
    for (_, rel) in &items {
        let target = mods_dir.join(rel);
        if target.is_file() && sha_file(&target) != sha_file(&stage.join(rel)) {
            backed.push(target);
        }
    }
    let sirius = mods_dir.join(SIRIUS_BIN);
    if sirius.is_file() {
        backed.push(sirius);
    }
    let mut backed_any = false;
    for b in &backed {
        backup_file(&mods_dir, b, &backup_root, rep)?;
        backed_any = true;
    }
    let _ = backed_any;

    let mut written = 0;
    let mut same = 0;
    for (_, rel) in &items {
        let src = stage.join(rel);
        let target = mods_dir.join(rel);
        if target.is_file() && sha_file(&target) == sha_file(&src) {
            same += 1;
            continue;
        }
        let tmp = target.with_file_name(format!("{}.tr-yama-new", target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        copy_file(&src, &tmp)?;
        if target.exists() {
            fs::remove_file(&target).map_err(|e| tf!("{0} değiştirilemedi (oyun açık olabilir): {1}", target.display(), e))?;
        }
        fs::rename(&tmp, &target).map_err(|e| tf!("{0} yerine konamadı: {1}", target.display(), e))?;
        written += 1;
    }
    let _ = fs::remove_dir_all(&stage);
    let dll_sha = sha_file(&mods_dir.join(DLL)).unwrap_or_default();
    let rec = Record { repo: REPO.to_string(), tag: tag.to_string(), dll_sha256: dll_sha };
    if let Ok(j) = serde_json::to_string_pretty(&rec) {
        let rp = record_path(p);
        if let Some(d) = rp.parent() {
            let _ = fs::create_dir_all(d);
        }
        let _ = fs::write(rp, j);
    }
    rep.changed = written > 0;
    rep.lines.push((false, tf!("Türkçe yama {0} mods\\ içine kuruldu: {1} dosya yazıldı, {2} aynı.", tag, written, same)));
    Ok(())
}

fn is_pe(p: &Path) -> bool {
    let mut b = [0u8; 2];
    File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"MZ"
}

// ---------------------------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------------------------

enum Msg {
    Latest(Result<Release, String>),
    Done(InstallReport),
}

#[derive(Default)]
pub struct TrYamaUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: Status,
    checked_once: bool,
    last_check: Option<Instant>,
    status_at: Option<Instant>,
    status_key: String,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl TrYamaUi {
    fn chan(&mut self) -> Sender<Msg> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        self.tx.clone().unwrap()
    }

    pub fn check(&mut self, token: String) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.checked_once = true;
        self.last_check = Some(Instant::now());
        let tx = self.chan();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Latest(fetch_latest(&token)));
        });
    }

    pub fn ensure_checked(&mut self, token: String, offline: bool) {
        if offline {
            return;
        }
        if !self.checked_once || self.last_check.is_some_and(|t| t.elapsed() > Duration::from_secs(1800)) {
            self.check(token);
        }
    }

    pub fn start_install(&mut self, p: crate::config::PathConfig, rel: Release, exe: String, replace_existing: bool) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.log.clear();
        let tx = self.chan();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Done(download_and_install(&p, &rel, &exe, replace_existing)));
        });
    }

    /// Returns a toast when a job finished.
    pub fn poll(&mut self, p: &crate::config::PathConfig) -> Option<(String, bool)> {
        let mut toast = None;
        let mut refresh = false;
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    Msg::Latest(Ok(r)) => {
                        self.checking = false;
                        self.latest = Some(r);
                        self.latest_error = None;
                    }
                    Msg::Latest(Err(e)) => {
                        self.checking = false;
                        self.latest_error = Some(e);
                    }
                    Msg::Done(rep) => {
                        self.busy = false;
                        refresh = true;
                        toast = Some(if rep.ok {
                            (rep.lines.last().map(|(_, s)| s.clone()).unwrap_or_default(), false)
                        } else {
                            (rep.lines.iter().find(|(e, _)| *e).map(|(_, s)| s.clone()).unwrap_or_default(), true)
                        });
                        self.log = rep.lines;
                    }
                }
            }
        }
        let key = p.larp_dir.clone();
        if refresh || self.status_key != key || self.status_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.status = status(p);
            self.status_at = Some(Instant::now());
            self.status_key = key;
        }
        toast
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-tryama-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn paths(root: &Path) -> crate::config::PathConfig {
        let mut p = crate::config::PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    fn make_zip(path: &Path, wrapper: bool) {
        let f = File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opt = zip::write::SimpleFileOptions::default();
        let pre = if wrapper { "GTA6-TR-Yama/" } else { "" };
        w.start_file(format!("{pre}winmm.dll"), opt).unwrap();
        w.write_all(b"MZ new patch dll").unwrap();
        w.start_file(format!("{pre}tr_yama/tr_yama.ini"), opt).unwrap();
        w.write_all(b"[tr_yama]\n").unwrap();
        w.start_file(format!("{pre}tr_yama/01.tsv"), opt).unwrap();
        w.write_all(b"a\tb\n").unwrap();
        w.start_file(format!("{pre}README.md"), opt).unwrap();
        w.write_all(b"readme").unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn fresh_install_goes_to_mods_and_skips_readme() {
        let root = tmp("fresh");
        fs::create_dir_all(root.join("bin")).unwrap();
        let z = root.join("p.zip");
        make_zip(&z, true);
        let p = paths(&root);
        let mut rep = InstallReport { ok: true, ..Default::default() };
        install_zip(&p, &z, "v1.0.1", &mut rep).unwrap();
        assert!(root.join("mods/winmm.dll").is_file());
        assert!(root.join("mods/tr_yama/tr_yama.ini").is_file());
        assert!(!root.join("mods/README.md").exists());
        assert!(!root.join("bin/winmm.dll").exists());
        let st = status(&p);
        assert_eq!(st.installed_tag.as_deref(), Some("v1.0.1"));
        assert!(st.new_patch() && !st.other_patch());
    }

    #[test]
    fn existing_sirius_patch_is_backed_up_not_deleted() {
        let root = tmp("sirius");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods/winmm.dll"), b"MZ sirius dll").unwrap();
        fs::write(root.join("mods/siriusceviri.com.bin"), b"sirius data").unwrap();
        let p = paths(&root);
        assert!(status(&p).other_patch());
        let z = root.join("p.zip");
        make_zip(&z, false);
        let mut rep = InstallReport { ok: true, ..Default::default() };
        install_zip(&p, &z, "v1.0.1", &mut rep).unwrap();
        let backups: Vec<_> = fs::read_dir(root.join("mods/patch-backup")).unwrap().flatten().collect();
        assert_eq!(backups.len(), 1);
        let b = backups[0].path();
        assert_eq!(fs::read(b.join("winmm.dll")).unwrap(), b"MZ sirius dll");
        assert_eq!(fs::read(b.join("siriusceviri.com.bin")).unwrap(), b"sirius data");
        assert_eq!(fs::read(root.join("mods/siriusceviri.com.bin")).unwrap(), b"sirius data");
        assert_eq!(fs::read(root.join("mods/winmm.dll")).unwrap(), b"MZ new patch dll");
    }

    #[test]
    fn unsafe_zip_names_are_refused() {
        assert!(safe_parts("../winmm.dll").is_none());
        assert!(safe_parts("tr_yama/../../x").is_none());
        assert!(safe_parts("/abs").is_none());
        assert_eq!(safe_parts("tr_yama\\a.tsv").unwrap(), vec!["tr_yama".to_string(), "a.tsv".to_string()]);
    }
}
