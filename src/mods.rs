//! Mods folder (`<larp>\mods\`).
//!
//! Larp loads mods itself (`apps/larp/src/mods.rs` upstream): every `.dll` / `.asi` that sits
//! directly in `<larp-root>\mods`, `<exe-dir>\mods` and `%LOCALAPPDATA%\larp\mods`, sorted by
//! name and deduplicated by file name, unless `LARP_NO_MODS=1`. Sub-folders are not scanned.
//! The launcher therefore only manages files:
//!
//! * active mod   = `mods\<name>.dll|.asi` (the game loads it at start),
//! * disabled mod = `mods\disabled\<name>.dll|.asi` (a sub-folder, so the game skips it),
//! * Turkish patch = `mods\winmm.dll` + `mods\siriusceviri.com.bin` (the patch looks for its
//!   `.bin` next to its own DLL and writes `tr_yama.log` there),
//! * MFG Unlocker = `mods\mfg\winmm.dll`, handed to larp's own MFG loader through
//!   `LARP_MFG_UNLOCKER_DLL` (it must load before the D3D12 device, which `mods\` does not
//!   guarantee, and it is also a `winmm.dll`, so it cannot share `mods\` with the patch).
//!
//! Nothing here deletes a file: disabling moves it, installs never overwrite a different file,
//! and moving an existing `bin\` patch into `mods\` is an explicit, separate action whose
//! originals go to `bin\patch-backup\<ts>-mods\`.

use crate::config::PathConfig;
use crate::i18n::tr;
use crate::patch::{self, KNOWN_DLL_SHA, MFG_DLL_MIN_SIZE, PATCH_BIN, PATCH_DLL};
use crate::tf;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub const MODS_DIR: &str = "mods";
pub const DISABLED_DIR: &str = "disabled";
pub const MFG_SUBDIR: &str = "mfg";
const MAX_FILE_BYTES: u64 = 1 << 30;

pub fn mods_dir(p: &PathConfig) -> PathBuf {
    p.larp_path().join(MODS_DIR)
}

pub fn disabled_dir(p: &PathConfig) -> PathBuf {
    mods_dir(p).join(DISABLED_DIR)
}

pub fn mods_mfg_dir(p: &PathConfig) -> PathBuf {
    mods_dir(p).join(MFG_SUBDIR)
}

/// MFG Unlocker inside `mods\mfg\` (`winmm.dll` or `MFGUnlocker.dll`), if present.
pub fn mods_mfg_dll(p: &PathConfig) -> Option<PathBuf> {
    let d = mods_mfg_dir(p);
    [d.join("winmm.dll"), d.join("MFGUnlocker.dll")].into_iter().find(|f| f.is_file())
}

/// MFG Unlocker in a folder larp searches by itself (`bin\mfg`, `<larp>\mfg`).
pub fn native_mfg_dll(p: &PathConfig) -> Option<PathBuf> {
    let bin = p.bin_dir().join("mfg");
    let root = p.larp_path().join("mfg");
    [bin.join("winmm.dll"), bin.join("MFGUnlocker.dll"), root.join("winmm.dll"), root.join("MFGUnlocker.dll")]
        .into_iter()
        .find(|f| f.is_file())
}

/// Where a new MFG Unlocker goes: the existing `bin\mfg\` when one is installed there (update in
/// place, never two copies), else `mods\mfg\`.
pub fn mfg_install_dir(p: &PathConfig) -> PathBuf {
    let bin_mfg = p.bin_dir().join("mfg");
    if bin_mfg.join("winmm.dll").is_file() || bin_mfg.join("MFGUnlocker.dll").is_file() {
        bin_mfg
    } else {
        mods_mfg_dir(p)
    }
}

/// `LARP_MFG_UNLOCKER_DLL` for an unlocker that only exists in `mods\mfg\` (larp does not look
/// there itself). `None` when larp finds one on its own or none is installed.
pub fn mfg_env_path(p: &PathConfig) -> Option<PathBuf> {
    if native_mfg_dll(p).is_some() {
        return None;
    }
    mods_mfg_dll(p)
}

fn is_patch_dll(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => {
            m.len() < MFG_DLL_MIN_SIZE || patch::sha_file(path).is_ok_and(|s| s == KNOWN_DLL_SHA)
        }
        _ => false,
    }
}

/// Turkish patch files present in `dir` (a winmm.dll that is not an MFG Unlocker, or the .bin).
pub fn patch_present_in(dir: &Path) -> bool {
    dir.join(PATCH_BIN).is_file() || is_patch_dll(&dir.join(PATCH_DLL))
}

/// Folder the Turkish patch card works on: `mods\` for new installs, the old `bin\` while the
/// patch is still there (and not in `mods\`), so an existing install keeps working untouched.
pub fn patch_dir(p: &PathConfig) -> PathBuf {
    let mods = mods_dir(p);
    if patch_present_in(&mods) {
        return mods;
    }
    let bin = p.bin_dir();
    if patch_present_in(&bin) { bin } else { mods }
}

pub fn is_loadable(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with(".dll") || l.ends_with(".asi")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModKind {
    TurkishPatch,
    MfgUnlocker,
    ViceHook,
    WorldSmith,
    Kerosene,
    OptiScaler,
    Other,
}

impl ModKind {
    pub fn label(self) -> &'static str {
        match self {
            ModKind::TurkishPatch => tr("Türkçe yama (Sirius Çeviri)"),
            ModKind::MfgUnlocker => "MFG Unlocker",
            ModKind::ViceHook => tr("ViceHook (.asi yükleyici)"),
            ModKind::WorldSmith => "World Smith Trainer",
            ModKind::Kerosene => "Kerosene",
            ModKind::OptiScaler => "OptiScaler",
            ModKind::Other => tr("DLL/ASI modu"),
        }
    }
}

pub fn classify(name: &str, size: u64, path: Option<&Path>) -> ModKind {
    let l = name.to_ascii_lowercase();
    match l.as_str() {
        "winmm.dll" => {
            if size >= MFG_DLL_MIN_SIZE && !path.is_some_and(|p| patch::sha_file(p).is_ok_and(|s| s == KNOWN_DLL_SHA)) {
                ModKind::MfgUnlocker
            } else {
                ModKind::TurkishPatch
            }
        }
        "mfgunlocker.dll" => ModKind::MfgUnlocker,
        "vicehook.dll" => ModKind::ViceHook,
        "worldsmith.dll" => ModKind::WorldSmith,
        "kerosene.asi" => ModKind::Kerosene,
        "optiscaler.dll" | "optiscaler.asi" => ModKind::OptiScaler,
        _ => ModKind::Other,
    }
}

#[derive(Clone, Debug)]
pub struct ModEntry {
    pub file_name: String,
    pub size: u64,
    pub enabled: bool,
    pub kind: ModKind,
}

#[derive(Clone, Debug, Default)]
pub struct ModsReport {
    pub dir: PathBuf,
    pub exists: bool,
    pub mods: Vec<ModEntry>,
    /// Non-module files directly in `mods\` (data files such as `siriusceviri.com.bin`).
    pub data_files: Vec<(String, u64)>,
    /// Other folders larp also loads from, with the modules found there.
    pub other_dirs: Vec<(PathBuf, Vec<String>)>,
    pub mfg: Option<PathBuf>,
    pub mfg_native: Option<PathBuf>,
    pub patch_in_bin: bool,
    pub patch_in_mods: bool,
    pub warnings: Vec<String>,
}

impl ModsReport {
    pub fn active_count(&self) -> usize {
        self.mods.iter().filter(|m| m.enabled).count()
    }
}

fn list_files(dir: &Path) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    m.is_file().then(|| (e.file_name().to_string_lossy().to_string(), m.len()))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|(n, _)| n.to_ascii_lowercase());
    v
}

/// Other mods folders larp loads from (`bin\mods`, `%LOCALAPPDATA%\larp\mods`).
pub fn other_mod_dirs(p: &PathConfig) -> Vec<PathBuf> {
    let mut v = vec![p.bin_dir().join(MODS_DIR)];
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        v.push(local.join("larp").join(MODS_DIR));
    }
    v
}

pub fn scan(p: &PathConfig, no_mods: bool) -> ModsReport {
    let dir = mods_dir(p);
    let mut r = ModsReport { exists: dir.is_dir(), dir: dir.clone(), ..Default::default() };
    for (name, size) in list_files(&dir) {
        if is_loadable(&name) {
            let kind = classify(&name, size, Some(&dir.join(&name)));
            r.mods.push(ModEntry { file_name: name, size, enabled: true, kind });
        } else {
            r.data_files.push((name, size));
        }
    }
    let dis = disabled_dir(p);
    for (name, size) in list_files(&dis) {
        if is_loadable(&name) {
            let kind = classify(&name, size, Some(&dis.join(&name)));
            r.mods.push(ModEntry { file_name: name, size, enabled: false, kind });
        }
    }
    for d in other_mod_dirs(p) {
        let found: Vec<String> = list_files(&d).into_iter().map(|(n, _)| n).filter(|n| is_loadable(n)).collect();
        if !found.is_empty() {
            r.other_dirs.push((d, found));
        }
    }
    r.mfg = mods_mfg_dll(p);
    r.mfg_native = native_mfg_dll(p);
    r.patch_in_bin = patch_present_in(&p.bin_dir());
    r.patch_in_mods = patch_present_in(&dir);

    // Warnings
    if no_mods && r.active_count() > 0 {
        r.warnings.push(tr("LARP_NO_MODS=1 açık: oyun mods klasöründeki hiçbir modu yüklemeyecek.").to_string());
    }
    if r.patch_in_bin && r.patch_in_mods {
        r.warnings.push(tr("Türkçe yama hem bin\\ hem mods\\ içinde: iki kez yüklenebilir. Birini kaldırın (bin\\ yedeklenerek taşınabilir).").to_string());
    }
    if r.mods.iter().any(|m| m.enabled && m.kind == ModKind::MfgUnlocker) {
        r.warnings.push(tr("mods\\ içinde MFG Unlocker var: larp onu D3D12'den önce yükleyemez. mods\\mfg\\ altına taşıyın.").to_string());
    }
    if r.mfg.is_some() && r.mfg_native.is_some() {
        r.warnings.push(tr("MFG Unlocker hem bin\\mfg hem mods\\mfg içinde: larp bin\\mfg'dekini kullanır.").to_string());
    }
    let has_patch_dll = r.mods.iter().any(|m| m.enabled && m.kind == ModKind::TurkishPatch);
    let has_patch_bin = r.data_files.iter().any(|(n, _)| n.eq_ignore_ascii_case(PATCH_BIN));
    if has_patch_dll != has_patch_bin && (has_patch_dll || has_patch_bin) {
        r.warnings.push(tr("Türkçe yama eksik: mods\\ içinde winmm.dll ile siriusceviri.com.bin birlikte olmalı.").to_string());
    }
    let mut lower: Vec<String> = r.mods.iter().filter(|m| m.enabled).map(|m| m.file_name.to_ascii_lowercase()).collect();
    for (d, names) in &r.other_dirs {
        for n in names {
            if lower.contains(&n.to_ascii_lowercase()) {
                r.warnings.push(tf!("{0} {1} içinde de var; larp aynı adlıdan yalnızca mods\\ içindekini yükler.", n, d.display()));
            }
        }
        lower.extend(names.iter().map(|n| n.to_ascii_lowercase()));
    }
    r
}

fn plain_name(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty()
        && !name.contains(['/', '\\', ':'])
        && name != "."
        && name != "..";
    if ok { Ok(name) } else { Err(tf!("Geçersiz dosya adı: {0}", name)) }
}

/// Enable (move `mods\disabled\x` -> `mods\x`) or disable (the other way) one module.
pub fn set_enabled(p: &PathConfig, file_name: &str, enable: bool) -> Result<String, String> {
    let name = plain_name(file_name)?;
    if !is_loadable(name) {
        return Err(tf!("{0} bir .dll/.asi değil.", name));
    }
    let (from, to_dir) = if enable {
        (disabled_dir(p).join(name), mods_dir(p))
    } else {
        (mods_dir(p).join(name), disabled_dir(p))
    };
    if !from.is_file() {
        return Err(tf!("{0} bulunamadı.", name));
    }
    let to = to_dir.join(name);
    if to.exists() {
        return Err(tf!("{0} hedefte zaten var; üzerine yazılmadı.", to.display()));
    }
    fs::create_dir_all(&to_dir).map_err(|e| tf!("{0} oluşturulamadı: {1}", to_dir.display(), e))?;
    fs::rename(&from, &to).map_err(|e| tf!("{0} taşınamadı (oyun açık olabilir): {1}", name, e))?;
    Ok(if enable { tf!("{0} etkinleştirildi.", name) } else { tf!("{0} devre dışı bırakıldı.", name) })
}

// ---------------------------------------------------------------------------------------------
// Install files / zip into mods\
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct InstallReport {
    pub ok: bool,
    pub lines: Vec<(bool, String)>,
    pub changed: bool,
}

impl InstallReport {
    fn info(&mut self, s: String) {
        self.lines.push((false, s));
    }
    fn err(&mut self, s: String) {
        self.ok = false;
        self.lines.push((true, s));
    }
}

/// Relative target for an archive entry, or `None` when it is unsafe (absolute, `..`, empty).
pub fn safe_relative(name: &str) -> Option<PathBuf> {
    let norm = name.replace('\\', "/");
    if norm.starts_with('/') || norm.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in Path::new(&norm).components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Strip one top folder shared by every entry (`MyMod/MyMod.asi` -> `MyMod.asi`).
pub fn strip_common_root(paths: &[PathBuf]) -> Vec<PathBuf> {
    let first = paths.first().and_then(|p| p.components().next());
    let all_share = first.is_some()
        && paths.iter().all(|p| p.components().count() > 1 && p.components().next() == first);
    if all_share {
        paths.iter().map(|p| p.components().skip(1).collect()).collect()
    } else {
        paths.to_vec()
    }
}

/// Where one payload file lands: an MFG Unlocker goes to `mods\mfg\winmm.dll`, everything else
/// keeps its relative path inside `mods\`.
pub fn target_for(mods: &Path, rel: &Path, size: u64) -> PathBuf {
    let base = rel.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let is_mfg = base == "mfgunlocker.dll" || (base == "winmm.dll" && size >= MFG_DLL_MIN_SIZE);
    if is_mfg { mods.join(MFG_SUBDIR).join("winmm.dll") } else { mods.join(rel) }
}

fn sha_reader(mut r: impl Read) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Write one file through `<name>.larp-tmp` + rename; never overwrite a different file.
fn place(rep: &mut InstallReport, mods: &Path, target: &Path, mut open: impl FnMut() -> io::Result<Box<dyn Read>>) {
    let shown = target.strip_prefix(mods.parent().unwrap_or(mods)).unwrap_or(target).display().to_string();
    if target.is_file() {
        let same = (|| -> io::Result<bool> {
            let a = sha_reader(open()?)?;
            let b = sha_reader(BufReader::new(File::open(target)?))?;
            Ok(a == b)
        })();
        match same {
            Ok(true) => rep.info(tf!("{0}: aynı dosya zaten var, dokunulmadı.", shown)),
            Ok(false) => rep.err(tf!("{0}: farklı bir dosya zaten var; üzerine yazılmadı. Önce devre dışı bırakın ya da elle kaldırın.", shown)),
            Err(e) => rep.err(tf!("{0} okunamadı: {1}", shown, e)),
        }
        return;
    }
    let res = (|| -> io::Result<()> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp_name = target.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(".larp-tmp");
        let tmp = target.with_file_name(tmp_name);
        let r = (|| -> io::Result<()> {
            let mut out = File::create(&tmp)?;
            let mut src = open()?.take(MAX_FILE_BYTES + 1);
            let n = io::copy(&mut src, &mut out)?;
            if n > MAX_FILE_BYTES {
                return Err(io::Error::other("file too large"));
            }
            out.sync_all()?;
            drop(out);
            fs::rename(&tmp, target)
        })();
        if r.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        r
    })();
    match res {
        Ok(()) => {
            rep.changed = true;
            rep.info(tf!("{0} kuruldu.", shown));
        }
        Err(e) => rep.err(tf!("{0} yazılamadı: {1}", shown, e)),
    }
}

/// Install picked files / one zip into `mods\`. The Turkish patch is handled by the patch card
/// (`patch::Source`), so callers route it there first.
pub fn install_into(mods: &Path, picked: &[PathBuf]) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = fs::create_dir_all(mods) {
        rep.err(tf!("{0} oluşturulamadı: {1}", mods.display(), e));
        return rep;
    }
    for src in picked {
        let is_zip = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            install_zip(&mut rep, mods, src);
        } else if src.is_file() {
            let name = src.file_name().map(PathBuf::from).unwrap_or_default();
            let size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
            let target = target_for(mods, &name, size);
            let s = src.clone();
            place(&mut rep, mods, &target, move || Ok(Box::new(BufReader::new(File::open(&s)?))));
        } else if src.is_dir() {
            rep.err(tf!("{0}: klasör seçildi; mod dosyalarını ya da zipini seçin.", src.display()));
        }
    }
    if rep.ok && rep.changed {
        rep.info(tr("Tamam. Oyun bir sonraki açılışta mods\\ içindeki .dll/.asi dosyalarını kendisi yükler.").to_string());
    }
    rep
}

fn install_zip(rep: &mut InstallReport, mods: &Path, zip_path: &Path) {
    let open_ar = || -> Result<zip::ZipArchive<BufReader<File>>, String> {
        let f = File::open(zip_path).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
        zip::ZipArchive::new(BufReader::new(f)).map_err(|e| tf!("Zip okunamadı: {0}", e))
    };
    let mut ar = match open_ar() {
        Ok(a) => a,
        Err(e) => return rep.err(e),
    };
    let mut entries: Vec<(usize, PathBuf, u64)> = Vec::new();
    for i in 0..ar.len() {
        let Ok(e) = ar.by_index_raw(i) else { continue };
        if e.is_dir() {
            continue;
        }
        match safe_relative(e.name()) {
            Some(rel) => entries.push((i, rel, e.size())),
            None => rep.err(tf!("Zip içinde güvensiz yol atlandı: {0}", e.name())),
        }
    }
    let rels: Vec<PathBuf> = entries.iter().map(|(_, r, _)| r.clone()).collect();
    let stripped = strip_common_root(&rels);
    if !stripped.iter().any(|r| r.components().count() == 1 && is_loadable(&r.to_string_lossy()))
        && !stripped.iter().any(|r| target_for(mods, r, u64::MAX).starts_with(mods.join(MFG_SUBDIR)))
    {
        rep.info(tr("Uyarı: zipin en üst seviyesinde .dll/.asi yok; larp alt klasörleri yüklemez.").to_string());
    }
    for ((idx, _, size), rel) in entries.into_iter().zip(stripped) {
        let target = target_for(mods, &rel, size);
        let zp = zip_path.to_path_buf();
        place(rep, mods, &target, move || {
            let f = File::open(&zp)?;
            let mut ar = zip::ZipArchive::new(BufReader::new(f)).map_err(io::Error::other)?;
            let mut e = ar.by_index(idx).map_err(io::Error::other)?;
            let mut buf = Vec::new();
            (&mut e).take(MAX_FILE_BYTES + 1).read_to_end(&mut buf)?;
            Ok(Box::new(io::Cursor::new(buf)))
        });
    }
}

/// Does the picked set look like the Turkish patch (so the patch flow should install it)?
pub fn picked_is_turkish_patch(picked: &[PathBuf]) -> bool {
    picked.iter().any(|p| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if n == PATCH_BIN {
            return true;
        }
        if n.ends_with(".zip") {
            if let Ok(f) = File::open(p) {
                if let Ok(mut ar) = zip::ZipArchive::new(BufReader::new(f)) {
                    return (0..ar.len()).any(|i| {
                        ar.by_index_raw(i).is_ok_and(|e| {
                            e.name().rsplit(['/', '\\']).next().unwrap_or("").eq_ignore_ascii_case(PATCH_BIN)
                        })
                    });
                }
            }
        }
        false
    })
}

// ---------------------------------------------------------------------------------------------
// Opt-in: move an existing bin\ Turkish patch into mods\
// ---------------------------------------------------------------------------------------------

/// Copy `bin\winmm.dll` + `bin\siriusceviri.com.bin` into `mods\`, check the copies, then move the
/// originals to `bin\patch-backup\<ts>-mods\` (nothing is deleted). Only called from an explicit
/// button with a confirmation.
pub fn migrate_patch_to_mods(p: &PathConfig) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    let bin = p.bin_dir();
    let mods = mods_dir(p);
    let dll = bin.join(PATCH_DLL);
    let data = bin.join(PATCH_BIN);
    if !is_patch_dll(&dll) || !data.is_file() {
        rep.err(tr("bin\\ içinde taşınacak tam bir Türkçe yama yok (winmm.dll + siriusceviri.com.bin).").to_string());
        return rep;
    }
    if let Err(e) = fs::create_dir_all(&mods) {
        rep.err(tf!("{0} oluşturulamadı: {1}", mods.display(), e));
        return rep;
    }
    for name in [PATCH_DLL, PATCH_BIN] {
        let s = bin.join(name);
        place(&mut rep, &mods, &mods.join(name), move || Ok(Box::new(BufReader::new(File::open(&s)?))));
    }
    if !rep.ok {
        rep.err(tr("Taşıma durduruldu; bin\\ içindeki dosyalara dokunulmadı.").to_string());
        return rep;
    }
    for name in [PATCH_DLL, PATCH_BIN] {
        let a = patch::sha_file(&bin.join(name)).ok();
        let b = patch::sha_file(&mods.join(name)).ok();
        if a.is_none() || a != b {
            rep.err(tf!("mods\\{0} doğrulanamadı; bin\\ içindeki dosyalara dokunulmadı.", name));
            return rep;
        }
    }
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let backup = bin.join(patch::BACKUP_DIR).join(format!("{ts}-mods"));
    if let Err(e) = fs::create_dir_all(&backup) {
        rep.err(tf!("{0} oluşturulamadı: {1}", backup.display(), e));
        return rep;
    }
    for name in [PATCH_DLL, PATCH_BIN, patch::LOG_NAME] {
        let from = bin.join(name);
        if !from.is_file() {
            continue;
        }
        match fs::rename(&from, backup.join(name)) {
            Ok(()) => rep.info(tf!("bin\\{0} -> bin\\{1}\\{2}-mods\\ (yedek).", name, patch::BACKUP_DIR, ts)),
            Err(e) => rep.err(tf!("bin\\{0} yedeğe taşınamadı: {1}", name, e)),
        }
    }
    rep.changed = true;
    if rep.ok {
        rep.info(tr("Türkçe yama artık mods\\ içinden yükleniyor.").to_string());
    }
    rep
}

// ---------------------------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------------------------

pub struct ModsUi {
    pub report: Option<ModsReport>,
    pub log: Vec<(bool, String)>,
    pub busy: bool,
    pub confirm_migrate: bool,
    pub dirty: bool,
    pub last_scan: Option<std::time::Instant>,
    tx: Sender<InstallReport>,
    rx: Receiver<InstallReport>,
}

impl Default for ModsUi {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        ModsUi { report: None, log: Vec::new(), busy: false, confirm_migrate: false, dirty: true, last_scan: None, tx, rx }
    }
}

impl ModsUi {
    pub fn refresh(&mut self, p: &PathConfig, no_mods: bool) {
        self.report = Some(scan(p, no_mods));
        self.dirty = false;
        self.last_scan = Some(std::time::Instant::now());
    }

    pub fn start_install(&mut self, mods: PathBuf, picked: Vec<PathBuf>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.log.clear();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(install_into(&mods, &picked));
        });
    }

    pub fn start_migrate(&mut self, p: PathConfig) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.confirm_migrate = false;
        self.log.clear();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(migrate_patch_to_mods(&p));
        });
    }

    /// Drain finished jobs; returns a toast `(text, is_error)`.
    pub fn poll(&mut self) -> Option<(String, bool)> {
        let mut toast = None;
        while let Ok(rep) = self.rx.try_recv() {
            self.busy = false;
            self.dirty = true;
            toast = Some(if rep.ok {
                (tr("Mod işlemi tamamlandı.").to_string(), false)
            } else {
                (rep.lines.iter().find(|(e, _)| *e).map(|(_, s)| s.clone()).unwrap_or_default(), true)
            });
            self.log = rep.lines;
        }
        toast
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-mods-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn paths(root: &Path) -> PathConfig {
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    #[test]
    fn safe_relative_rejects_escapes() {
        assert!(safe_relative("../x.dll").is_none());
        assert!(safe_relative("/abs.dll").is_none());
        assert!(safe_relative("C:/x.dll").is_none());
        assert!(safe_relative("a/../../x.dll").is_none());
        assert_eq!(safe_relative("a\\b.asi").unwrap(), PathBuf::from("a").join("b.asi"));
        assert_eq!(safe_relative("./m.dll").unwrap(), PathBuf::from("m.dll"));
    }

    #[test]
    fn common_root_is_stripped_only_when_shared() {
        let v = vec![PathBuf::from("Mod/a.asi"), PathBuf::from("Mod/cfg/a.ini")];
        assert_eq!(strip_common_root(&v), vec![PathBuf::from("a.asi"), PathBuf::from("cfg/a.ini")]);
        let w = vec![PathBuf::from("a.asi"), PathBuf::from("Mod/x.ini")];
        assert_eq!(strip_common_root(&w), w);
    }

    #[test]
    fn mfg_goes_to_mods_mfg() {
        let m = Path::new("M");
        assert_eq!(target_for(m, Path::new("MFGUnlocker.dll"), 10), m.join("mfg").join("winmm.dll"));
        assert_eq!(target_for(m, Path::new("winmm.dll"), MFG_DLL_MIN_SIZE), m.join("mfg").join("winmm.dll"));
        assert_eq!(target_for(m, Path::new("winmm.dll"), 268_288), m.join("winmm.dll"));
        assert_eq!(target_for(m, Path::new("x.asi"), 1), m.join("x.asi"));
    }

    #[test]
    fn classify_known_names() {
        assert_eq!(classify("winmm.dll", 268_288, None), ModKind::TurkishPatch);
        assert_eq!(classify("winmm.dll", 15_782_400, None), ModKind::MfgUnlocker);
        assert_eq!(classify("ViceHook.dll", 1, None), ModKind::ViceHook);
        assert_eq!(classify("worldsmith.dll", 1, None), ModKind::WorldSmith);
        assert_eq!(classify("Kerosene.asi", 1, None), ModKind::Kerosene);
        assert_eq!(classify("foo.asi", 1, None), ModKind::Other);
    }

    #[test]
    fn empty_install_scans_clean_and_patch_dir_defaults_to_mods() {
        let root = tmp("empty");
        fs::create_dir_all(root.join("bin")).unwrap();
        let p = paths(&root);
        let r = scan(&p, false);
        assert!(!r.exists && r.mods.is_empty() && r.warnings.is_empty());
        assert_eq!(patch_dir(&p), root.join("mods"));
        assert_eq!(mfg_install_dir(&p), root.join("mods").join("mfg"));
        assert!(mfg_env_path(&p).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_bin_patch_keeps_bin_and_bin_mfg_is_kept() {
        let root = tmp("legacy");
        let bin = root.join("bin");
        fs::create_dir_all(bin.join("mfg")).unwrap();
        fs::write(bin.join(PATCH_DLL), b"patch").unwrap();
        fs::write(bin.join(PATCH_BIN), b"data").unwrap();
        fs::write(bin.join("mfg").join("winmm.dll"), b"mfg").unwrap();
        let p = paths(&root);
        assert_eq!(patch_dir(&p), bin);
        assert_eq!(mfg_install_dir(&p), bin.join("mfg"));
        assert!(mfg_env_path(&p).is_none());
        let r = scan(&p, false);
        assert!(r.patch_in_bin && !r.patch_in_mods);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mods_mfg_is_passed_through_env_only_without_native() {
        let root = tmp("mfgenv");
        fs::create_dir_all(root.join("mods").join("mfg")).unwrap();
        fs::write(root.join("mods").join("mfg").join("winmm.dll"), b"mfg").unwrap();
        let p = paths(&root);
        assert_eq!(mfg_env_path(&p), Some(root.join("mods").join("mfg").join("winmm.dll")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn toggle_moves_between_mods_and_disabled() {
        let root = tmp("toggle");
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods").join("a.asi"), b"x").unwrap();
        fs::write(root.join("mods").join("notes.txt"), b"x").unwrap();
        let p = paths(&root);
        set_enabled(&p, "a.asi", false).unwrap();
        assert!(root.join("mods").join("disabled").join("a.asi").is_file());
        let r = scan(&p, false);
        assert_eq!(r.mods.len(), 1);
        assert!(!r.mods[0].enabled);
        assert_eq!(r.data_files.len(), 1);
        set_enabled(&p, "a.asi", true).unwrap();
        assert!(root.join("mods").join("a.asi").is_file());
        assert!(set_enabled(&p, "../x.dll", true).is_err());
        assert!(set_enabled(&p, "notes.txt", false).is_err());
        // a same-name file in the target is never overwritten
        fs::create_dir_all(root.join("mods").join("disabled")).unwrap();
        fs::write(root.join("mods").join("disabled").join("a.asi"), b"y").unwrap();
        assert!(set_enabled(&p, "a.asi", false).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_copies_files_and_never_overwrites_different_ones() {
        let root = tmp("install");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.asi"), b"one").unwrap();
        let mods = root.join("mods");
        let r = install_into(&mods, &[src.join("a.asi")]);
        assert!(r.ok && r.changed, "{:?}", r.lines);
        assert_eq!(fs::read(mods.join("a.asi")).unwrap(), b"one");
        let r = install_into(&mods, &[src.join("a.asi")]);
        assert!(r.ok && !r.changed);
        fs::write(src.join("a.asi"), b"two").unwrap();
        let r = install_into(&mods, &[src.join("a.asi")]);
        assert!(!r.ok);
        assert_eq!(fs::read(mods.join("a.asi")).unwrap(), b"one");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_zip_strips_root_and_routes_mfg() {
        let root = tmp("zip");
        let zp = root.join("m.zip");
        {
            let f = File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let o: zip::write::SimpleFileOptions = Default::default();
            w.start_file("Pack/cool.asi", o).unwrap();
            w.write_all(b"asi").unwrap();
            w.start_file("Pack/MFGUnlocker.dll", o).unwrap();
            w.write_all(b"mfg").unwrap();
            w.start_file("Pack/../evil.dll", o).unwrap();
            w.write_all(b"evil").unwrap();
            w.finish().unwrap();
        }
        let mods = root.join("mods");
        let r = install_into(&mods, &[zp.clone()]);
        assert!(mods.join("cool.asi").is_file(), "{:?}", r.lines);
        assert!(mods.join("mfg").join("winmm.dll").is_file());
        assert!(!root.join("evil.dll").exists() && !mods.join("evil.dll").exists());
        assert!(!r.ok, "unsafe entry is reported");
        assert!(!picked_is_turkish_patch(&[zp]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_copies_then_backs_up_bin() {
        let root = tmp("migrate");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(PATCH_DLL), b"patch").unwrap();
        fs::write(bin.join(PATCH_BIN), b"data").unwrap();
        let p = paths(&root);
        let r = migrate_patch_to_mods(&p);
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(fs::read(root.join("mods").join(PATCH_DLL)).unwrap(), b"patch");
        assert_eq!(fs::read(root.join("mods").join(PATCH_BIN)).unwrap(), b"data");
        assert!(!bin.join(PATCH_DLL).exists());
        let backups: Vec<_> = fs::read_dir(bin.join(patch::BACKUP_DIR)).unwrap().flatten().collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].path().join(PATCH_DLL).is_file());
        assert_eq!(patch_dir(&p), root.join("mods"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_refuses_when_mods_has_a_different_patch() {
        let root = tmp("migrate2");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(bin.join(PATCH_DLL), b"patch").unwrap();
        fs::write(bin.join(PATCH_BIN), b"data").unwrap();
        fs::write(root.join("mods").join(PATCH_DLL), b"other").unwrap();
        let r = migrate_patch_to_mods(&paths(&root));
        assert!(!r.ok);
        assert!(bin.join(PATCH_DLL).is_file() && bin.join(PATCH_BIN).is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
