//! Common disable / enable / remove for the ready-made mods and for plain files under "Kurulu modlar".
//!
//! Nothing is ever deleted:
//! * disable = move the loadable file(s) into mods\disabled\ (a sub-folder larp does not scan;
//!   MFG Unlocker goes to mods\disabled\mfg\, so it never collides with the Turkish patch winmm.dll),
//! * enable  = move them back,
//! * remove  = move every file of the mod into mods\patch-backup\<stamp>-<mod>-removed\.
//! Trainer, Kerosene, OptiScaler and TrueKeys keep their own disable / enable code.

use crate::config::PathConfig;
use crate::i18n::tr;
use crate::mods::{self, InstallReport};
use crate::tf;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const WINMM: &str = "winmm.dll";
const TR_DATA: &str = "tr_yama";
const STATE_FILE: &str = "mod-actions.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadyMod {
    TrYama,
    Mfg,
    Trainer,
    Kerosene,
    OptiScaler,
    XeMfg,
    TrueKeys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Absent,
    Active,
    Disabled,
}

impl ReadyMod {
    pub fn id(self) -> &'static str {
        match self {
            ReadyMod::TrYama => "tr-yama",
            ReadyMod::Mfg => "mfg",
            ReadyMod::Trainer => "trainer",
            ReadyMod::Kerosene => "kerosene",
            ReadyMod::OptiScaler => "optiscaler",
            ReadyMod::XeMfg => "xemfg",
            ReadyMod::TrueKeys => "truekeys",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ReadyMod::TrYama => "Türkçe yama",
            ReadyMod::Mfg => "MFG Unlocker",
            ReadyMod::Trainer => "Trainer",
            ReadyMod::Kerosene => "Kerosene",
            ReadyMod::OptiScaler => "OptiScaler",
            ReadyMod::XeMfg => "XeMFG + OptiScaler",
            ReadyMod::TrueKeys => "TrueKeys",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    mfg_disabled: bool,
    xemfg_disabled: bool,
}

fn state_path(p: &PathConfig) -> PathBuf {
    mods::mods_dir(p).join(STATE_FILE)
}

fn load_state(p: &PathConfig) -> State {
    fs::read_to_string(state_path(p)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_state(p: &PathConfig, s: &State) -> Result<(), String> {
    let path = state_path(p);
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

pub fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn guard_game(exe_name: &str) -> Result<(), String> {
    if crate::patch::process_running(exe_name) {
        return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    Ok(())
}

pub fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        copy_dir(from, to)?;
        fs::remove_dir_all(from).map_err(|e| tf!("{0} taşınamadı: {1}", from.display(), e))
    } else {
        fs::copy(from, to).map_err(|e| tf!("{0} taşınamadı: {1}", from.display(), e))?;
        fs::remove_file(from).map_err(|e| tf!("{0} taşınamadı: {1}", from.display(), e))
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let src = e.path();
        let dst = to.join(e.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn backup_root(p: &PathConfig, id: &str) -> PathBuf {
    let base = mods::mods_dir(p).join("patch-backup");
    let st = stamp();
    let mut cand = base.join(format!("{st}-{id}-removed"));
    let mut i = 1;
    while cand.exists() {
        cand = base.join(format!("{st}-{id}-removed-{i}"));
        i += 1;
    }
    cand
}

fn rel_of(p: &PathConfig, path: &Path) -> PathBuf {
    path.strip_prefix(p.larp_path()).map(Path::to_path_buf).unwrap_or_else(|_| {
        PathBuf::from(path.file_name().map(|n| n.to_os_string()).unwrap_or_default())
    })
}

fn shown(rel: &Path) -> String {
    rel.to_string_lossy().replace('/', "\\")
}
// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

fn tr_active(p: &PathConfig) -> PathBuf {
    mods::mods_dir(p).join(WINMM)
}
fn tr_disabled(p: &PathConfig) -> PathBuf {
    mods::disabled_dir(p).join(WINMM)
}
fn mfg_disabled_dir(p: &PathConfig) -> PathBuf {
    mods::disabled_dir(p).join("mfg")
}

fn mfg_active_files(p: &PathConfig) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut dirs = vec![mods::mods_mfg_dir(p), p.bin_dir().join("mfg"), p.larp_path().join("mfg")];
    dirs.dedup();
    for d in dirs {
        for n in [WINMM, "MFGUnlocker.dll"] {
            if d.join(n).is_file() {
                v.push(d.join(n));
            }
        }
    }
    v
}

fn mfg_disabled_files(p: &PathConfig) -> Vec<PathBuf> {
    let d = mfg_disabled_dir(p);
    [WINMM, "MFGUnlocker.dll"].iter().map(|n| d.join(n)).filter(|f| f.is_file()).collect()
}

fn xe_disabled_marker(p: &PathConfig) -> PathBuf {
    mods::disabled_dir(p).join("xemfg")
}

const ALL_MODS: [ReadyMod; 7] = [
    ReadyMod::TrYama,
    ReadyMod::Mfg,
    ReadyMod::Trainer,
    ReadyMod::Kerosene,
    ReadyMod::OptiScaler,
    ReadyMod::XeMfg,
    ReadyMod::TrueKeys,
];
#[cfg(not(test))]
const PRESENCE_TTL: std::time::Duration = std::time::Duration::from_millis(2500);

#[cfg(not(test))]
struct CacheEntry {
    at: std::time::Instant,
    val: Presence,
    inflight: bool,
}

#[cfg(not(test))]
type PresenceCache = std::sync::Mutex<std::collections::HashMap<(String, ReadyMod), CacheEntry>>;

#[cfg(not(test))]
fn presence_cache() -> &'static PresenceCache {
    static C: std::sync::OnceLock<PresenceCache> = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Is the mod present / disabled? Called from the render path, so it never touches the disk
/// there: it returns the last known answer and refreshes it on a worker thread every few
/// seconds (and right after invalidate()). Logic that must be exact uses presence_uncached.
pub fn presence(p: &PathConfig, m: ReadyMod) -> Presence {
    #[cfg(test)]
    {
        presence_uncached(p, m)
    }
    #[cfg(not(test))]
    {
        let key = (p.larp_path().to_string_lossy().to_string(), m);
        let mut start = false;
        let out = {
            let mut c = presence_cache().lock().unwrap_or_else(|e| e.into_inner());
            match c.get_mut(&key) {
                Some(e) => {
                    if e.at.elapsed() > PRESENCE_TTL && !e.inflight {
                        e.inflight = true;
                        start = true;
                    }
                    e.val
                }
                None => {
                    c.insert(key.clone(), CacheEntry { at: std::time::Instant::now(), val: Presence::Absent, inflight: true });
                    start = true;
                    Presence::Absent
                }
            }
        };
        if start {
            let pc = p.clone();
            crate::bgstatus::spawn_tracked(move || {
                let v = presence_uncached(&pc, m);
                let mut c = presence_cache().lock().unwrap_or_else(|e| e.into_inner());
                c.insert(key, CacheEntry { at: std::time::Instant::now(), val: v, inflight: false });
            });
        }
        out
    }
}

/// Why the TrueKeys tick on the main screen cannot be on (None = TrueKeys is really installed
/// and active). The tick is a preference; the game folder decides whether it can take effect.
pub fn truekeys_tick_blocker(pres: Presence) -> Option<&'static str> {
    match pres {
        Presence::Active => None,
        Presence::Disabled => Some("TrueKeys devre dışı — Modlar > TrueKeys > Etkinleştir"),
        Presence::Absent => Some("TrueKeys kurulu değil — Modlar > TrueKeys > Kur"),
    }
}

/// The tick as the player sees it: on only when it is wanted AND the mod is really there.
pub fn truekeys_tick_effective(want: bool, pres: Presence) -> bool {
    want && truekeys_tick_blocker(pres).is_none()
}

/// Mark every cached answer stale (after any action): the next frame starts a refresh.
pub fn invalidate() {
    #[cfg(not(test))]
    {
        let mut c = presence_cache().lock().unwrap_or_else(|e| e.into_inner());
        for e in c.values_mut() {
            e.at = std::time::Instant::now() - PRESENCE_TTL - std::time::Duration::from_millis(1);
        }
    }
}

/// Fill the cache at startup so the Modlar page opens with the right badges.
pub fn prewarm(p: &PathConfig) {
    for m in ALL_MODS {
        let _ = presence(p, m);
    }
}

pub fn presence_uncached(p: &PathConfig, m: ReadyMod) -> Presence {
    match m {
        ReadyMod::TrYama => {
            if tr_active(p).is_file() {
                Presence::Active
            } else if tr_disabled(p).is_file() {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
        ReadyMod::Mfg => {
            if !mfg_active_files(p).is_empty() {
                Presence::Active
            } else if load_state(p).mfg_disabled && !mfg_disabled_files(p).is_empty() {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
        ReadyMod::Trainer => {
            let st = crate::trainer::status(p);
            if st.active {
                Presence::Active
            } else if !st.disabled.is_empty() {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
        ReadyMod::Kerosene => {
            let st = crate::kerosene::status(p);
            if st.active() || st.partial() {
                Presence::Active
            } else if st.disabled {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
        ReadyMod::OptiScaler => {
            let st = crate::optiscaler::status(p, false);
            if st.active {
                Presence::Active
            } else if !st.disabled.is_empty() {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
        ReadyMod::XeMfg => {
            if crate::xemfg::load_manifest(p).is_none() {
                Presence::Absent
            } else if load_state(p).xemfg_disabled && xe_disabled_marker(p).is_dir() {
                Presence::Disabled
            } else {
                Presence::Active
            }
        }
        ReadyMod::TrueKeys => {
            let st = crate::truekeys::status(p);
            if st.installed {
                Presence::Active
            } else if st.disabled {
                Presence::Disabled
            } else {
                Presence::Absent
            }
        }
    }
}

pub fn view_folder(p: &PathConfig, m: ReadyMod) -> PathBuf {
    if m == ReadyMod::Mfg {
        if let Some(f) = mfg_active_files(p).first() {
            return f.parent().map(Path::to_path_buf).unwrap_or_else(|| mods::mods_mfg_dir(p));
        }
        if presence_uncached(p, m) == Presence::Disabled {
            return mfg_disabled_dir(p);
        }
        return mods::mods_mfg_dir(p);
    }
    if m == ReadyMod::TrueKeys {
        if presence_uncached(p, m) == Presence::Disabled || p.game_dir.trim().is_empty() {
            return crate::truekeys::disabled_dir(p);
        }
        return PathBuf::from(p.game_dir.trim());
    }
    mods::mods_dir(p)
}
fn report() -> InstallReport {
    InstallReport { ok: true, ..Default::default() }
}

fn fail(rep: &mut InstallReport, e: String) {
    rep.lines.push((true, e));
    rep.ok = false;
}

fn move_logged(p: &PathConfig, from: &Path, to: &Path, rep: &mut InstallReport) -> Result<(), String> {
    move_path(from, to)?;
    rep.changed = true;
    rep.lines.push((false, tf!("{0} -> {1} (silinmedi).", shown(&rel_of(p, from)), shown(&rel_of(p, to)))));
    Ok(())
}

pub fn unique_in(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let st = stamp();
    let mut i = 0;
    loop {
        let cand = if i == 0 { dir.join(format!("{stem}-{st}{ext}")) } else { dir.join(format!("{stem}-{st}-{i}{ext}")) };
        if !cand.exists() {
            return cand;
        }
        i += 1;
    }
}

fn list_dir(d: &Path) -> Vec<PathBuf> {
    fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn lower(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for q in list_dir(dir) {
        if q.is_dir() {
            out.extend(walk_files(&q));
        } else {
            out.push(q);
        }
    }
    out.sort();
    out
}

/// Loadable files of the XeMFG bundle (top-level OptiScaler DLL and the MFG Unlocker DLL).
fn xe_loadable_entries(p: &PathConfig, man: &crate::xemfg::Manifest) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in &man.entries {
        let rel = PathBuf::from(e.rel.replace('\\', "/"));
        let s = rel.to_string_lossy().to_ascii_lowercase();
        let loadable = matches!(
            s.as_str(),
            "mods/optiscaler.dll" | "mods/mfg/winmm.dll" | "bin/mfg/winmm.dll" | "mods/mfg/mfgunlocker.dll" | "bin/mfg/mfgunlocker.dll"
        );
        if loadable && p.larp_path().join(&rel).is_file() {
            v.push(rel);
        }
    }
    v
}
pub fn disable(p: &PathConfig, m: ReadyMod, exe_name: &str) -> InstallReport {
    match m {
        ReadyMod::Trainer => return crate::trainer::disable(p, exe_name),
        ReadyMod::Kerosene => return crate::kerosene::disable(p, exe_name),
        ReadyMod::OptiScaler => return crate::optiscaler::disable(p, exe_name),
        ReadyMod::TrueKeys => return crate::truekeys::disable(p, exe_name),
        _ => {}
    }
    let mut rep = report();
    if let Err(e) = guard_game(exe_name) {
        fail(&mut rep, e);
        return rep;
    }
    match m {
        ReadyMod::TrYama => {
            let from = tr_active(p);
            if !from.is_file() {
                rep.lines.push((false, tr("mods\\winmm.dll yok.").to_string()));
                return rep;
            }
            let to = tr_disabled(p);
            if to.exists() {
                fail(&mut rep, tf!("{0} hedefte zaten var; üzerine yazılmadı.", to.display()));
                return rep;
            }
            if let Err(e) = move_logged(p, &from, &to, &mut rep) {
                fail(&mut rep, e);
                return rep;
            }
            rep.lines.push((false, tr("Türkçe yama devre dışı: winmm.dll mods\\disabled\\ içinde, oyun onu yüklemez. mods\\tr_yama\\ yerinde duruyor.").to_string()));
        }
        ReadyMod::Mfg => {
            let files = mfg_active_files(p);
            if files.is_empty() {
                rep.lines.push((false, tr("MFG Unlocker kurulu değil.").to_string()));
                return rep;
            }
            let dst_dir = mfg_disabled_dir(p);
            for f in files {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let to = unique_in(&dst_dir, &name);
                if let Err(e) = move_logged(p, &f, &to, &mut rep) {
                    fail(&mut rep, e);
                    return rep;
                }
            }
            let mut st = load_state(p);
            st.mfg_disabled = true;
            if let Err(e) = save_state(p, &st) {
                fail(&mut rep, e);
            }
            rep.lines.push((false, tr("MFG Unlocker devre dışı: mods\\disabled\\mfg\\ içinde; launcher LARP_MFG_UNLOCKER_DLL vermez, larp onu yüklemez.").to_string()));
        }
        ReadyMod::XeMfg => {
            let Some(man) = crate::xemfg::load_manifest(p) else {
                rep.lines.push((false, tr("XeMFG kurulu değil.").to_string()));
                return rep;
            };
            let dst = xe_disabled_marker(p);
            for rel in xe_loadable_entries(p, &man) {
                let from = p.larp_path().join(&rel);
                let to = dst.join(&rel);
                if to.exists() {
                    fail(&mut rep, tf!("{0} hedefte zaten var; üzerine yazılmadı.", to.display()));
                    return rep;
                }
                if let Err(e) = move_logged(p, &from, &to, &mut rep) {
                    fail(&mut rep, e);
                    return rep;
                }
            }
            let mut st = load_state(p);
            st.xemfg_disabled = true;
            if mfg_active_files(p).is_empty() && !mfg_disabled_files(p).is_empty() {
                st.mfg_disabled = true;
            }
            if let Err(e) = save_state(p, &st) {
                fail(&mut rep, e);
            }
            rep.lines.push((false, tr("XeMFG devre dışı: yüklenebilir DLL dosyaları mods\\disabled\\xemfg\\ içinde. Etkinleştir ile geri gelir.").to_string()));
        }
        _ => {}
    }
    rep
}
pub fn enable(p: &PathConfig, m: ReadyMod, exe_name: &str) -> InstallReport {
    match m {
        ReadyMod::Trainer => return crate::trainer::enable(p, exe_name),
        ReadyMod::Kerosene => return crate::kerosene::enable(p, exe_name),
        ReadyMod::OptiScaler => return crate::optiscaler::enable(p, exe_name),
        ReadyMod::TrueKeys => return crate::truekeys::enable(p, exe_name),
        _ => {}
    }
    let mut rep = report();
    if let Err(e) = guard_game(exe_name) {
        fail(&mut rep, e);
        return rep;
    }
    match m {
        ReadyMod::TrYama => {
            let from = tr_disabled(p);
            let to = tr_active(p);
            if !from.is_file() {
                rep.lines.push((false, tr("Devre dışı Türkçe yama yok.").to_string()));
                return rep;
            }
            if to.exists() {
                fail(&mut rep, tf!("{0} zaten var; üzerine yazılmadı.", to.display()));
                return rep;
            }
            if let Err(e) = move_logged(p, &from, &to, &mut rep) {
                fail(&mut rep, e);
            }
        }
        ReadyMod::Mfg => {
            let files = mfg_disabled_files(p);
            if files.is_empty() {
                rep.lines.push((false, tr("Devre dışı MFG Unlocker yok.").to_string()));
                return rep;
            }
            let dst = mods::mods_mfg_dir(p);
            for f in files {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let to = dst.join(name);
                if to.exists() {
                    fail(&mut rep, tf!("{0} zaten var; üzerine yazılmadı.", to.display()));
                    return rep;
                }
                if let Err(e) = move_logged(p, &f, &to, &mut rep) {
                    fail(&mut rep, e);
                    return rep;
                }
            }
            let mut st = load_state(p);
            st.mfg_disabled = false;
            let _ = save_state(p, &st);
        }
        ReadyMod::XeMfg => {
            let src = xe_disabled_marker(p);
            if !src.is_dir() {
                rep.lines.push((false, tr("Devre dışı XeMFG yok.").to_string()));
                return rep;
            }
            for f in walk_files(&src) {
                let rel = f.strip_prefix(&src).map(Path::to_path_buf).unwrap_or_default();
                let to = p.larp_path().join(&rel);
                if to.exists() {
                    fail(&mut rep, tf!("{0} zaten var; üzerine yazılmadı.", to.display()));
                    return rep;
                }
                if let Err(e) = move_logged(p, &f, &to, &mut rep) {
                    fail(&mut rep, e);
                    return rep;
                }
            }
            let _ = fs::remove_dir_all(&src);
            let mut st = load_state(p);
            st.xemfg_disabled = false;
            let _ = save_state(p, &st);
        }
        _ => {}
    }
    rep
}
fn owned_paths(p: &PathConfig, m: ReadyMod) -> Vec<PathBuf> {
    let mods_dir = mods::mods_dir(p);
    let dis = mods::disabled_dir(p);
    let mut v: Vec<PathBuf> = Vec::new();
    match m {
        ReadyMod::TrYama => {
            v.push(tr_active(p));
            v.push(tr_disabled(p));
            v.push(mods_dir.join(TR_DATA));
            v.push(p.larp_path().join("versions").join("tr-yama-source.json"));
        }
        ReadyMod::Mfg => {
            v.extend(mfg_active_files(p));
            v.extend(mfg_disabled_files(p));
        }
        ReadyMod::Trainer => {
            v.push(mods_dir.join(crate::trainer::DLL));
            for e in list_dir(&dis) {
                let n = lower(&e);
                if n == "worldsmith.dll" || (n.starts_with("worldsmith-") && n.ends_with(".dll")) {
                    v.push(e);
                }
            }
        }
        ReadyMod::Kerosene => {
            v.push(mods_dir.join(crate::kerosene::VICEHOOK));
            v.push(mods_dir.join(crate::kerosene::ASI));
            v.push(mods_dir.join(crate::kerosene::DATA_DIR));
            for e in list_dir(&dis) {
                let n = lower(&e);
                if n.starts_with("vicehook") || n.starts_with("kerosene") {
                    v.push(e);
                }
            }
        }
        ReadyMod::OptiScaler => {
            v.push(mods_dir.join(crate::optiscaler::DLL));
            v.push(mods_dir.join(crate::optiscaler::LIBS_DIR));
            for e in list_dir(&dis) {
                let n = lower(&e);
                if n.starts_with("optiscaler") {
                    v.push(e);
                }
            }
        }
        ReadyMod::XeMfg => {}
        ReadyMod::TrueKeys => v.extend(crate::truekeys::owned_paths(p)),
    }
    v.into_iter().filter(|q| q.exists()).collect()
}

/// "Kaldır": move the mod files to mods\patch-backup\<stamp>-<mod>-removed\. Never deletes.
pub fn remove(p: &PathConfig, m: ReadyMod, exe_name: &str) -> InstallReport {
    if m == ReadyMod::XeMfg {
        // XeMFG uninstall also puts back files it replaced; disabled copies go to the same backup.
        let mut rep = crate::xemfg::uninstall(p, exe_name);
        let src = xe_disabled_marker(p);
        if src.is_dir() {
            let root = backup_root(p, "xemfg-disabled");
            match move_path(&src, &root) {
                Ok(()) => {
                    rep.changed = true;
                    rep.lines.push((false, tf!("Devre dışı XeMFG dosyaları -> {0}", shown(&rel_of(p, &root)))));
                }
                Err(e) => fail(&mut rep, e),
            }
        }
        let mut st = load_state(p);
        st.xemfg_disabled = false;
        let _ = save_state(p, &st);
        return rep;
    }
    let mut rep = report();
    if let Err(e) = guard_game(exe_name) {
        fail(&mut rep, e);
        return rep;
    }
    if m == ReadyMod::TrueKeys {
        // The stand-in must not stay in the game folder: put the original loader DLL back first.
        match crate::truekeys::restore_original(p) {
            Ok(lines) => {
                rep.changed |= !lines.is_empty();
                rep.lines.extend(lines.into_iter().map(|l| (false, l)));
            }
            Err(e) => {
                fail(&mut rep, e);
                return rep;
            }
        }
    }
    let files = owned_paths(p, m);
    if files.is_empty() {
        rep.lines.push((false, tf!("{0}: kaldırılacak dosya yok.", m.label())));
        return rep;
    }
    let root = backup_root(p, m.id());
    for f in files {
        let rel = rel_of(p, &f);
        let to = root.join(&rel);
        if let Err(e) = move_logged(p, &f, &to, &mut rep) {
            fail(&mut rep, e);
            return rep;
        }
    }
    if m == ReadyMod::Mfg {
        let mut st = load_state(p);
        st.mfg_disabled = false;
        let _ = save_state(p, &st);
    }
    rep.lines.push((false, tf!("{0} kaldırıldı. Dosyalar {1} içinde (silinmedi).", m.label(), shown(&rel_of(p, &root)))));
    rep
}

/// Plain file from "Kurulu modlar": remove = move to patch-backup.
pub fn remove_file(p: &PathConfig, file_name: &str, enabled: bool, exe_name: &str) -> Result<String, String> {
    guard_game(exe_name)?;
    if file_name.is_empty() || file_name.contains(['/', '\\', ':']) || file_name == "." || file_name == ".." {
        return Err(tf!("Geçersiz dosya adı: {0}", file_name));
    }
    let from = if enabled { mods::mods_dir(p).join(file_name) } else { mods::disabled_dir(p).join(file_name) };
    if !from.is_file() {
        return Err(tf!("{0} bulunamadı.", file_name));
    }
    let id = file_name.replace('.', "-").to_ascii_lowercase();
    let root = backup_root(p, &id);
    let to = root.join(rel_of(p, &from));
    move_path(&from, &to)?;
    Ok(tf!("{0} kaldırıldı. Dosya {1} içinde (silinmedi).", file_name, shown(&rel_of(p, &root))))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-modactions-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn paths(root: &Path) -> PathConfig {
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    fn backups(mods: &Path) -> Vec<PathBuf> {
        let mut v = list_dir(&mods.join("patch-backup"));
        v.sort();
        v
    }

    #[test]
    fn tr_yama_disable_enable_remove_round_trip() {
        let root = tmp("tr");
        let mods = root.join("mods");
        fs::create_dir_all(mods.join("tr_yama")).unwrap();
        fs::write(mods.join("winmm.dll"), b"TR").unwrap();
        fs::write(mods.join("tr_yama").join("a.tsv"), b"x").unwrap();
        let p = paths(&root);
        assert_eq!(presence(&p, ReadyMod::TrYama), Presence::Active);

        let r = disable(&p, ReadyMod::TrYama, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::TrYama), Presence::Disabled);
        assert!(!mods.join("winmm.dll").exists());
        assert!(mods.join("disabled").join("winmm.dll").is_file());
        assert!(mods.join("tr_yama").is_dir());

        let r = enable(&p, ReadyMod::TrYama, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::TrYama), Presence::Active);
        assert_eq!(fs::read(mods.join("winmm.dll")).unwrap(), b"TR");

        let r = remove(&p, ReadyMod::TrYama, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::TrYama), Presence::Absent);
        let b = backups(&mods);
        assert_eq!(b.len(), 1);
        assert!(b[0].file_name().unwrap().to_string_lossy().ends_with("-tr-yama-removed"));
        assert_eq!(fs::read(b[0].join("mods").join("winmm.dll")).unwrap(), b"TR");
        assert!(b[0].join("mods").join("tr_yama").join("a.tsv").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mfg_disable_keeps_it_apart_from_tr_yama_and_enable_restores() {
        let root = tmp("mfg");
        let mods = root.join("mods");
        fs::create_dir_all(mods.join("mfg")).unwrap();
        fs::write(mods.join("winmm.dll"), b"TR").unwrap();
        fs::write(mods.join("mfg").join("winmm.dll"), b"MFG").unwrap();
        let p = paths(&root);
        let r = disable(&p, ReadyMod::Mfg, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::Mfg), Presence::Disabled);
        assert!(mods::mfg_env_path(&p).is_none());
        assert_eq!(fs::read(mods.join("disabled").join("mfg").join("winmm.dll")).unwrap(), b"MFG");
        assert_eq!(fs::read(mods.join("winmm.dll")).unwrap(), b"TR", "Turkish patch untouched");

        let r = enable(&p, ReadyMod::Mfg, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::Mfg), Presence::Active);
        assert_eq!(fs::read(mods.join("mfg").join("winmm.dll")).unwrap(), b"MFG");

        let r = remove(&p, ReadyMod::Mfg, "");
        assert!(r.ok, "{:?}", r.lines);
        assert!(!mods.join("mfg").join("winmm.dll").exists());
        assert_eq!(fs::read(mods.join("winmm.dll")).unwrap(), b"TR");
        let b = backups(&mods);
        assert_eq!(b.len(), 1);
        assert_eq!(fs::read(b[0].join("mods").join("mfg").join("winmm.dll")).unwrap(), b"MFG");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disabled_tr_yama_can_be_removed_to_backup() {
        let root = tmp("trdis");
        let mods = root.join("mods");
        fs::create_dir_all(mods.join("disabled")).unwrap();
        fs::write(mods.join("disabled").join("winmm.dll"), b"TR").unwrap();
        let p = paths(&root);
        assert_eq!(presence(&p, ReadyMod::TrYama), Presence::Disabled);
        let r = remove(&p, ReadyMod::TrYama, "");
        assert!(r.ok, "{:?}", r.lines);
        assert!(!mods.join("disabled").join("winmm.dll").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn truekeys_tick_follows_the_real_install_state() {
        assert!(truekeys_tick_effective(true, Presence::Active));
        assert!(!truekeys_tick_effective(false, Presence::Active));
        assert!(!truekeys_tick_effective(true, Presence::Absent));
        assert!(!truekeys_tick_effective(true, Presence::Disabled));
        assert!(truekeys_tick_blocker(Presence::Active).is_none());
        assert!(truekeys_tick_blocker(Presence::Absent).unwrap().contains("kurulu değil"));
        assert!(truekeys_tick_blocker(Presence::Disabled).unwrap().contains("devre dışı"));
    }

    #[test]
    fn truekeys_disable_enable_remove_restores_the_game_dll() {
        use crate::truekeys::{GFX, INI, LOADER, LOADER_ORIGINAL};
        let root = tmp("truekeys");
        let game = root.join("game");
        let larp = root.join("larp");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&larp).unwrap();
        fs::write(game.join(LOADER), b"MZstandin").unwrap();
        fs::write(game.join(LOADER_ORIGINAL), b"MZoriginal").unwrap();
        fs::write(game.join(INI), b"user").unwrap();
        fs::write(game.join(GFX), b"gfx").unwrap();
        let mut p = paths(&larp);
        p.game_dir = game.to_string_lossy().to_string();

        let r = disable(&p, ReadyMod::TrueKeys, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(presence(&p, ReadyMod::TrueKeys), Presence::Disabled);
        assert_eq!(view_folder(&p, ReadyMod::TrueKeys), crate::truekeys::disabled_dir(&p));

        let r = enable(&p, ReadyMod::TrueKeys, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), b"MZstandin");

        let r = remove(&p, ReadyMod::TrueKeys, "");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), b"MZoriginal");
        assert!(!game.join(LOADER_ORIGINAL).exists());
        assert!(!game.join(INI).exists() && !game.join(GFX).exists());
        assert_eq!(presence(&p, ReadyMod::TrueKeys), Presence::Absent);
        let b = backups(&larp.join("mods"));
        assert_eq!(b.len(), 1);
        assert_eq!(fs::read(b[0].join(INI)).unwrap(), b"user");
        assert_eq!(fs::read(b[0].join("mods").join("disabled").join("truekeys").join("truekeys.dll")).unwrap(), b"MZstandin");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn plain_file_remove_moves_to_backup() {
        let root = tmp("file");
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join("a.asi"), b"A").unwrap();
        let p = paths(&root);
        remove_file(&p, "a.asi", true, "").unwrap();
        assert!(!mods.join("a.asi").exists());
        assert_eq!(backups(&mods).len(), 1);
        assert!(remove_file(&p, "..\\x", true, "").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
