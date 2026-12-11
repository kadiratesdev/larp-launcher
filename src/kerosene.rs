//! Kerosene as a one-click mod on the Modlar page, beside World Smith Trainer VI.
//!
//! Source: the official larp package on ACDevkit/Kerosene (MIT), the asset whose name ends with
//! `-larp.zip`. GitHub's asset `digest` is checked before anything is placed. The victory/darner
//! zip is never used.
//!
//! Layout, the same one the project's larp install guide describes:
//! * `bin\xinput1_4.dll` — ViceHook's loader. larp.exe imports xinput, so this starts ViceHook
//!   when the process is still named `larp.exe` (before a Turkish-patch `LARP_HOST_NAME` rename),
//! * `mods\ViceHook.dll` — the script hook. Current larp loads this itself and leaves the `.asi`
//!   beside it to ViceHook, so the loader and the mods loader share one already-loaded DLL,
//! * `mods\Kerosene.asi` — the menu (F5 under larp),
//! * `mods\Kerosene\` — data. Files the menu writes itself (`settings.ini`, outfits, bookmarks)
//!   are kept when they already exist.
//!
//! Nothing is deleted. "Kaldır" moves the three modules to `mods\disabled\`. A `bin\xinput1_4.dll`
//! that was not ours is moved aside for the install and put back on remove.

use crate::i18n::tr;
use crate::mods::{self, InstallReport};
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const REPO: &str = "ACDevkit/Kerosene";
pub const PAGE: &str = "https://github.com/ACDevkit/Kerosene";
pub const XINPUT: &str = "xinput1_4.dll";
pub const VICEHOOK: &str = "ViceHook.dll";
pub const ASI: &str = "Kerosene.asi";
pub const DATA_DIR: &str = "Kerosene";
const STATE_FILE: &str = "trainer-kerosene.json";
const MIN_ZIP: u64 = 200 * 1024;
const MAX_ZIP: u64 = 32 * 1024 * 1024;
const MAX_ENTRY: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 from GitHub's asset `digest`.
    pub sha256: Option<String>,
}

pub fn is_larp_asset(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with("-larp.zip")
}

/// Only `https://github.com/ACDevkit/Kerosene/releases/download/...`.
pub fn is_official_url(url: &str) -> bool {
    url.strip_prefix("https://github.com/")
        .and_then(|rest| rest.strip_prefix(REPO))
        .is_some_and(|rest| rest.starts_with("/releases/download/"))
}

/// The newest release that publishes a `Kerosene-*-larp.zip` asset.
pub fn fetch_latest(token: &str) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = crate::github::api_get(&url, token, 300).map_err(|e| e.message())?;
    parse_release(&body)
}

pub fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| tf!("Sürüm bilgisi okunamadı: {0}", e))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let assets = v.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let Some(a) = assets.into_iter().find(|a| a.get("name").and_then(|n| n.as_str()).is_some_and(is_larp_asset)) else {
        return Err(tf!("{0} sürümünde larp paketi (Kerosene-*-larp.zip) yok.", tag));
    };
    let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
    let url = a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
    if !is_official_url(&url) {
        return Err(tr("Kerosene indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let sha256 = a
        .get("digest")
        .and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|d| d.to_ascii_lowercase());
    if sha256.is_none() {
        return Err(tr("Kerosene arşivinin SHA-256 değeri GitHub'da yok; kurulmadı.").to_string());
    }
    Ok(Release { tag, name, url, size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0), sha256 })
}

// ---------------------------------------------------------------------------------------------
// Installed state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    tag: String,
    zip_sha256: String,
    xinput_sha256: String,
    vicehook_sha256: String,
    asi_sha256: String,
    /// File name in `mods\disabled\` of a `bin\xinput1_4.dll` that was not ours.
    parked_xinput: String,
}

fn state_path() -> PathBuf {
    crate::patch::state_dir().join(STATE_FILE)
}

fn load_state() -> State {
    fs::read_to_string(state_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_state(st: &State) {
    let p = state_path();
    if let Some(d) = p.parent() {
        let _ = fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_string_pretty(st) {
        let _ = fs::write(p, j);
    }
}

fn sha_bytes(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

/// Status paths: cached by size + mtime, so a rescan does not re-read whole files.
fn sha_file_cached(p: &Path) -> Option<String> {
    crate::patch::sha_file(p).ok()
}

fn sha_file(p: &Path) -> Option<String> {
    let mut f = File::open(p).ok()?;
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

fn is_pe(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MZ")
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// A second Kerosene/ViceHook module (renamed, or the real name in another mods folder).
fn is_extra_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.ends_with(".asi") && n.starts_with("kerosene") && n != "kerosene.asi")
        || (n.ends_with(".dll") && n.starts_with("vicehook") && n != "vicehook.dll")
}

fn is_module_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "kerosene.asi" || n == "vicehook.dll" || is_extra_name(&n)
}

fn our_xinput_disabled(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("xinput1_4") && n.ends_with(".dll") && !n.contains("previous")
}

fn free_disabled(p: &crate::config::PathConfig, preferred: &str) -> PathBuf {
    let dir = mods::disabled_dir(p);
    let first = dir.join(preferred);
    if !first.exists() {
        return first;
    }
    let path = Path::new(preferred);
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let ext = path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut i = 0u32;
    loop {
        let name = if i == 0 {
            format!("{stem}-{stamp}.{ext}")
        } else {
            format!("{stem}-{stamp}-{i}.{ext}")
        };
        let cand = dir.join(name);
        if !cand.exists() {
            return cand;
        }
        i += 1;
    }
}

fn move_aside(p: &crate::config::PathConfig, from: &Path, preferred: &str, rep: &mut InstallReport) -> Result<PathBuf, String> {
    let to = free_disabled(p, preferred);
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    fs::rename(from, &to).map_err(|e| tf!("{0} taşınamadı (oyun açık olabilir): {1}", from.file_name().unwrap_or_default().to_string_lossy(), e))?;
    let shown = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    rep.lines.push((false, tf!("{0} -> mods\\disabled\\{1} (silinmedi).", from.file_name().unwrap_or_default().to_string_lossy(), shown)));
    Ok(to)
}

fn write_new(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| tf!("{0} oluşturulamadı: {1}", parent.display(), e))?;
    }
    let mut tmp_name = dest.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".larp-tmp");
    let tmp = dest.with_file_name(tmp_name);
    fs::write(&tmp, bytes).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    if dest.exists() {
        let _ = fs::remove_file(&tmp);
        return Err(tf!("{0} hedefte zaten var; üzerine yazılmadı.", dest.display()));
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        tf!("{0} yerine konamadı: {1}", dest.file_name().unwrap_or_default().to_string_lossy(), e)
    })
}

/// Replace `dest` with `bytes`. Same contents are left untouched.
fn write_data(dest: &Path, bytes: &[u8], rep: &mut InstallReport) -> Result<(), String> {
    if dest.is_file() && sha_file(dest).as_deref() == Some(sha_bytes(bytes).as_str()) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| tf!("{0} oluşturulamadı: {1}", parent.display(), e))?;
    }
    let mut tmp_name = dest.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".larp-tmp");
    let tmp = dest.with_file_name(tmp_name);
    fs::write(&tmp, bytes).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    if dest.exists() {
        if let Err(e) = fs::remove_file(dest) {
            let _ = fs::remove_file(&tmp);
            return Err(tf!("{0} taşınamadı (oyun açık olabilir): {1}", dest.display(), e));
        }
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        tf!("{0} yerine konamadı: {1}", dest.display(), e)
    })?;
    rep.changed = true;
    Ok(())
}

fn keep_user_file(rel: &Path) -> bool {
    let name = lower_name(rel);
    name == "settings.ini"
        || rel.components().any(|c| match c {
            std::path::Component::Normal(s) => {
                let s = s.to_string_lossy();
                s.eq_ignore_ascii_case("outfits") || s.eq_ignore_ascii_case("bookmarks")
            }
            _ => false,
        })
}

struct Payload {
    xinput: Vec<u8>,
    vicehook: Vec<u8>,
    asi: Vec<u8>,
    data: Vec<(PathBuf, Vec<u8>)>,
}

fn read_entry<R: Read>(file: &mut zip::read::ZipFile<'_, R>) -> Result<Vec<u8>, String> {
    if file.size() > MAX_ENTRY {
        return Err(tf!("Arşivdeki {0} çok büyük.", file.name()));
    }
    let mut buf = Vec::new();
    file.take(MAX_ENTRY + 1).read_to_end(&mut buf).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    if buf.len() as u64 > MAX_ENTRY {
        return Err(tf!("Arşivdeki {0} çok büyük.", file.name()));
    }
    Ok(buf)
}

fn module_kind(rel: &str) -> Option<&'static str> {
    let n = rel.replace('\\', "/").to_ascii_lowercase();
    if n == "bin/xinput1_4.dll" {
        Some(XINPUT)
    } else if n == "mods/vicehook.dll" {
        Some(VICEHOOK)
    } else if n == "mods/kerosene.asi" {
        Some(ASI)
    } else {
        None
    }
}

fn data_rel(rel: &str) -> Option<PathBuf> {
    let norm = rel.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    let prefix = "mods/kerosene/";
    if !lower.starts_with(prefix) || lower.ends_with('/') {
        return None;
    }
    mods::safe_relative(&norm[prefix.len()..])
}

/// Pull the larp layout out of the zip. Other entries (install.bat, licences) are ignored.
fn read_payload(bytes: &[u8]) -> Result<Payload, String> {
    let mut ar = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let mut xinput = None;
    let mut vicehook = None;
    let mut asi = None;
    let mut data = Vec::new();
    for i in 0..ar.len() {
        let mut file = ar.by_index(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        if mods::safe_relative(&name.replace('\\', "/")).is_none() {
            return Err(tf!("Zip içinde güvensiz yol: {0}", name));
        }
        if let Some(kind) = module_kind(&name) {
            let buf = read_entry(&mut file)?;
            let slot = match kind {
                XINPUT => &mut xinput,
                VICEHOOK => &mut vicehook,
                _ => &mut asi,
            };
            if slot.is_some() {
                return Err(tf!("Arşivde {0} birden fazla.", kind));
            }
            *slot = Some(buf);
        } else if let Some(rel) = data_rel(&name) {
            data.push((rel, read_entry(&mut file)?));
        }
    }
    let (Some(xinput), Some(vicehook), Some(asi)) = (xinput, vicehook, asi) else {
        return Err(tr("Arşivde bin\\xinput1_4.dll, mods\\ViceHook.dll veya mods\\Kerosene.asi yok.").to_string());
    };
    if data.is_empty() {
        return Err(tr("Arşivde mods\\Kerosene\\ veri klasörü yok.").to_string());
    }
    for (label, buf) in [(XINPUT, &xinput), (VICEHOOK, &vicehook), (ASI, &asi)] {
        if !is_pe(buf) {
            return Err(tf!("Arşivdeki {0} bir Windows programı değil.", label));
        }
    }
    Ok(Payload { xinput, vicehook, asi, data })
}

fn guard_game(exe_name: &str) -> Result<(), String> {
    if crate::patch::process_running(exe_name) {
        return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    Ok(())
}

fn download(rel: &Release, dest: &Path) -> Result<(), String> {
    if !is_official_url(&rel.url) {
        return Err(tr("Kerosene indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let Some(want) = rel.sha256.as_deref() else {
        return Err(tr("Kerosene arşivinin SHA-256 değeri GitHub'da yok; kurulmadı.").to_string());
    };
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let resp = agent.get(&rel.url).call().map_err(|e| tf!("Kerosene indirilemedi: {0}", e))?;
    let mut reader = resp.into_reader().take(MAX_ZIP + 1);
    let mut out = File::create(dest).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| tf!("İndirme yarıda kesildi: {0}", e))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_ZIP {
            drop(out);
            let _ = fs::remove_file(dest);
            return Err(tf!("İndirilen Kerosene arşivi beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    }
    drop(out);
    if total < MIN_ZIP || (rel.size > 0 && total != rel.size) {
        let _ = fs::remove_file(dest);
        return Err(tf!("İndirilen Kerosene arşivi beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
    }
    let got = hex::encode(h.finalize());
    if got != want {
        let _ = fs::remove_file(dest);
        return Err(tr("Kerosene SHA-256 doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string());
    }
    Ok(())
}

fn place_module(p: &crate::config::PathConfig, dest: &Path, bytes: &[u8], disabled_name: &str, rep: &mut InstallReport) -> Result<(), String> {
    let sha = sha_bytes(bytes);
    if dest.is_file() && sha_file(dest).as_deref() == Some(sha.as_str()) {
        rep.lines.push((false, tf!("mods\\{0} zaten bu sürüm; dokunulmadı.", dest.file_name().unwrap_or_default().to_string_lossy())));
        return Ok(());
    }
    if dest.is_file() {
        move_aside(p, dest, disabled_name, rep)?;
    }
    write_new(dest, bytes)?;
    rep.changed = true;
    rep.lines.push((false, tf!("{0} kuruldu.", dest.strip_prefix(p.larp_path()).unwrap_or(dest).display())));
    Ok(())
}

fn list_dir_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect())
        .unwrap_or_default()
}

fn move_renamed_copies(p: &crate::config::PathConfig, rep: &mut InstallReport) -> Result<(), String> {
    let dir = mods::mods_dir(p);
    let extras: Vec<PathBuf> = list_dir_files(&dir).into_iter().filter(|q| is_extra_name(&lower_name(q))).collect();
    for from in extras {
        let name = from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "extra.dll".into());
        let to = move_aside(p, &from, &name, rep)?;
        rep.lines.push((
            false,
            tf!("Fazla kopya kenara alındı: {0}", to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
        ));
    }
    Ok(())
}

/// Download is done by [`install`]. Tests and the installer share this path.
pub fn install_bytes(p: &crate::config::PathConfig, rel: &Release, zip_bytes: &[u8], exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let payload = match read_payload(zip_bytes) {
        Ok(v) => v,
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    };
    let xsha = sha_bytes(&payload.xinput);
    let vsha = sha_bytes(&payload.vicehook);
    let asha = sha_bytes(&payload.asi);
    let zip_sha = rel.sha256.clone().unwrap_or_else(|| sha_bytes(zip_bytes));
    let mods_dir = mods::mods_dir(p);
    let bin = p.bin_dir();
    if let Err(e) = fs::create_dir_all(&mods_dir).and_then(|_| fs::create_dir_all(&bin)) {
        rep.lines.push((true, tf!("{0} oluşturulamadı: {1}", mods_dir.display(), e)));
        rep.ok = false;
        return rep;
    }
    if let Err(e) = move_renamed_copies(p, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }

    let mut kept = 0u32;
    let mut data_written = 0u32;
    for (rel_path, bytes) in &payload.data {
        let dest = mods_dir.join(DATA_DIR).join(rel_path);
        if keep_user_file(rel_path) && dest.is_file() {
            kept += 1;
            continue;
        }
        let before = dest.is_file();
        if let Err(e) = write_data(&dest, bytes, &mut rep) {
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
        if !before || sha_file(&dest).as_deref() == Some(sha_bytes(bytes).as_str()) {
            data_written += 1;
        }
    }
    if kept > 0 {
        rep.lines.push((false, tf!("mods\\Kerosene\\ içindeki {0} ayar dosyası duruyor.", kept)));
    }
    rep.lines.push((false, tf!("mods\\Kerosene\\ kuruldu ({0} dosya).", data_written)));

    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    if let Err(e) = place_module(p, &mods_dir.join(VICEHOOK), &payload.vicehook, VICEHOOK, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    if let Err(e) = place_module(p, &mods_dir.join(ASI), &payload.asi, ASI, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }

    let xdest = bin.join(XINPUT);
    let mut state = load_state();
    if xdest.is_file() && sha_file(&xdest).as_deref() != Some(xsha.as_str()) {
        let existing = sha_file(&xdest);
        let ours = existing.as_deref() == Some(state.xinput_sha256.as_str()) && !state.xinput_sha256.is_empty();
        let preferred = if ours { XINPUT.to_string() } else { "xinput1_4-previous.dll".into() };
        match move_aside(p, &xdest, &preferred, &mut rep) {
            Ok(to) => {
                if !ours {
                    state.parked_xinput = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    rep.lines.push((
                        false,
                        tf!("bin\\xinput1_4.dll başka bir moda aitti; mods\\disabled\\{0} içine alındı (silinmedi).", state.parked_xinput),
                    ));
                }
            }
            Err(e) => {
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
        }
    }
    if let Err(e) = place_module(p, &xdest, &payload.xinput, XINPUT, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    // place_module says "mods\..." for a file that was already current. The xinput line above is enough.
    state.tag = rel.tag.clone();
    state.zip_sha256 = zip_sha;
    state.xinput_sha256 = xsha;
    state.vicehook_sha256 = vsha;
    state.asi_sha256 = asha;
    save_state(&state);
    rep.lines.push((false, tf!("Kerosene {0} kuruldu. Oyunu başlatın ve F5'e basın.", rel.tag)));
    rep
}

pub fn install(p: &crate::config::PathConfig, rel: &Release, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    if rel.sha256.is_none() || !is_official_url(&rel.url) || !is_larp_asset(&rel.name) {
        rep.lines.push((true, tr("Kerosene indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string()));
        rep.ok = false;
        return rep;
    }
    let tmp = std::env::temp_dir().join(format!("larp-kerosene-{}-{}.zip", std::process::id(), chrono::Local::now().format("%H%M%S")));
    rep.lines.push((false, tf!("Kerosene {0} indiriliyor...", rel.tag)));
    if let Err(e) = download(rel, &tmp) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let bytes = match fs::read(&tmp) {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            rep.lines.push((true, tf!("Zip okunamadı: {0}", e)));
            rep.ok = false;
            return rep;
        }
    };
    let _ = fs::remove_file(&tmp);
    let sha = sha_bytes(&bytes);
    rep.lines.push((false, tf!("SHA-256 doğrulandı ({0}…).", &sha[..12.min(sha.len())])));
    let mut done = install_bytes(p, rel, &bytes, exe_name);
    if rep.lines.len() > 1 {
        done.lines.splice(0..0, rep.lines);
    }
    done
}

fn restore_parked(p: &crate::config::PathConfig, state: &mut State, rep: &mut InstallReport) -> Result<(), String> {
    if state.parked_xinput.is_empty() {
        return Ok(());
    }
    let from = mods::disabled_dir(p).join(&state.parked_xinput);
    let dest = p.bin_dir().join(XINPUT);
    if !from.is_file() {
        state.parked_xinput.clear();
        return Ok(());
    }
    if dest.exists() {
        return Err(tr("bin\\xinput1_4.dll duruyor; önceki dosya geri konmadı.").to_string());
    }
    if let Some(d) = dest.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    fs::rename(&from, &dest).map_err(|e| tf!("{0} taşınamadı: {1}", XINPUT, e))?;
    state.parked_xinput.clear();
    rep.changed = true;
    rep.lines.push((false, tr("Önceki xinput1_4.dll geri kondu.").to_string()));
    Ok(())
}

/// "Kaldır": move the three modules to `mods\disabled\`. The data folder stays.
pub fn disable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let mut state = load_state();
    let mods_dir = mods::mods_dir(p);
    for (path, preferred) in [(mods_dir.join(VICEHOOK), VICEHOOK), (mods_dir.join(ASI), ASI)] {
        if path.is_file() {
            if let Err(e) = move_aside(p, &path, preferred, &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
            rep.changed = true;
        }
    }
    let xdest = p.bin_dir().join(XINPUT);
    if xdest.is_file() {
        let sha = sha_file(&xdest);
        if sha.as_deref() == Some(state.xinput_sha256.as_str()) && !state.xinput_sha256.is_empty() {
            if let Err(e) = move_aside(p, &xdest, XINPUT, &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
            rep.changed = true;
            if let Err(e) = restore_parked(p, &mut state, &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                save_state(&state);
                return rep;
            }
        } else {
            rep.lines.push((false, tr("bin\\xinput1_4.dll Kerosene yükleyicisi değil; olduğu yerde bırakıldı.").to_string()));
        }
    } else if let Err(e) = restore_parked(p, &mut state, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
        save_state(&state);
        return rep;
    }
    save_state(&state);
    if rep.changed {
        rep.lines.push((false, tr("Kerosene devre dışı: oyun onu artık yüklemez. Etkinleştir ile geri gelir. mods\\Kerosene\\ ayarları duruyor.").to_string()));
    } else if rep.ok {
        rep.lines.push((false, tr("Kaldırılacak Kerosene dosyası yok.").to_string()));
    }
    rep
}

fn take_disabled(p: &crate::config::PathConfig, pred: impl Fn(&str) -> bool) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = list_dir_files(&mods::disabled_dir(p)).into_iter().filter(|q| pred(&lower_name(q))).collect();
    v.sort();
    v.pop()
}

/// Move the disabled modules back. A foreign `bin\xinput1_4.dll` is parked again first.
pub fn enable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let state = load_state();
    let mods_dir = mods::mods_dir(p);
    let restore = |from: PathBuf, dest: PathBuf, rep: &mut InstallReport| -> Result<(), String> {
        if dest.exists() {
            return Err(tf!("{0} hedefte zaten var; üzerine yazılmadı.", dest.display()));
        }
        if let Some(d) = dest.parent() {
            fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
        }
        fs::rename(&from, &dest).map_err(|e| tf!("{0} taşınamadı: {1}", dest.file_name().unwrap_or_default().to_string_lossy(), e))?;
        rep.changed = true;
        rep.lines.push((false, tf!("{0} yeniden etkin.", dest.strip_prefix(p.larp_path()).unwrap_or(&dest).display())));
        Ok(())
    };
    let mut restored = false;
    if !mods_dir.join(VICEHOOK).exists() {
        if let Some(from) = take_disabled(p, |n| n == "vicehook.dll" || (n.starts_with("vicehook-") && n.ends_with(".dll"))) {
            if let Err(e) = restore(from, mods_dir.join(VICEHOOK), &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
            restored = true;
        }
    }
    if !mods_dir.join(ASI).exists() {
        if let Some(from) = take_disabled(p, |n| n == "kerosene.asi" || (n.starts_with("kerosene-") && n.ends_with(".asi") && !n.contains("previous"))) {
            if let Err(e) = restore(from, mods_dir.join(ASI), &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
            restored = true;
        }
    }
    let mut state = state;
    let xdest = p.bin_dir().join(XINPUT);
    if xdest.is_file() && sha_file(&xdest).as_deref() != Some(state.xinput_sha256.as_str()) {
        match move_aside(p, &xdest, "xinput1_4-previous.dll", &mut rep) {
            Ok(to) => {
                state.parked_xinput = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                rep.lines.push((
                    false,
                    tf!("bin\\xinput1_4.dll başka bir moda aitti; mods\\disabled\\{0} içine alındı (silinmedi).", state.parked_xinput),
                ));
            }
            Err(e) => {
                rep.lines.push((true, e));
                rep.ok = false;
                save_state(&state);
                return rep;
            }
        }
    }
    if !xdest.exists() {
        if let Some(from) = take_disabled(p, our_xinput_disabled) {
            if let Err(e) = restore(from, xdest, &mut rep) {
                rep.lines.push((true, e));
                rep.ok = false;
                save_state(&state);
                return rep;
            }
            restored = true;
        }
    }
    save_state(&state);
    if !restored && rep.ok {
        rep.lines.push((false, tr("Devre dışı Kerosene yok.").to_string()));
    } else if rep.ok {
        rep.lines.push((false, tr("Kerosene yeniden etkin. Oyunu başlatın ve F5'e basın.").to_string()));
    }
    rep
}

#[derive(Clone, Debug, Default)]
pub struct KeroseneStatus {
    pub xinput: bool,
    pub vicehook: bool,
    pub asi: bool,
    pub data: bool,
    pub disabled: bool,
    pub installed_tag: Option<String>,
    pub zip_sha: Option<String>,
    pub extras: Vec<PathBuf>,
}

impl KeroseneStatus {
    pub fn active(&self) -> bool {
        self.xinput && self.vicehook && self.asi
    }
    pub fn partial(&self) -> bool {
        !self.active() && (self.xinput || self.vicehook || self.asi)
    }
}

fn disabled_has_modules(p: &crate::config::PathConfig) -> bool {
    list_dir_files(&mods::disabled_dir(p)).iter().any(|q| {
        let n = lower_name(q);
        n == "vicehook.dll"
            || n == "kerosene.asi"
            || (n.starts_with("vicehook-") && n.ends_with(".dll"))
            || (n.starts_with("kerosene-") && n.ends_with(".asi"))
            || our_xinput_disabled(&n)
    })
}

pub fn status(p: &crate::config::PathConfig) -> KeroseneStatus {
    let mods_dir = mods::mods_dir(p);
    let xinput = p.bin_dir().join(XINPUT);
    let vice = mods_dir.join(VICEHOOK);
    let asi = mods_dir.join(ASI);
    let mut st = KeroseneStatus {
        xinput: xinput.is_file(),
        vicehook: vice.is_file(),
        asi: asi.is_file(),
        data: mods_dir.join(DATA_DIR).is_dir(),
        disabled: false,
        ..Default::default()
    };
    st.disabled = !st.active() && disabled_has_modules(p);
    let rec = load_state();
    let files_match = st.active()
        && sha_file_cached(&xinput).as_deref() == Some(rec.xinput_sha256.as_str())
        && sha_file_cached(&vice).as_deref() == Some(rec.vicehook_sha256.as_str())
        && sha_file_cached(&asi).as_deref() == Some(rec.asi_sha256.as_str())
        && !rec.zip_sha256.is_empty();
    if files_match {
        st.installed_tag = Some(rec.tag);
        st.zip_sha = Some(rec.zip_sha256);
    }
    for q in list_dir_files(&mods_dir) {
        if is_extra_name(&lower_name(&q)) {
            st.extras.push(q);
        }
    }
    for dir in mods::other_mod_dirs(p) {
        for q in list_dir_files(&dir) {
            if is_module_name(&lower_name(&q)) {
                st.extras.push(q);
            }
        }
    }
    st.extras.sort();
    st
}

pub fn is_latest(st: &KeroseneStatus, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    let want = latest.sha256.as_deref()?;
    let got = st.zip_sha.as_deref()?;
    Some(got == want)
}

// ---------------------------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------------------------

enum Msg {
    Latest(Result<Release, String>),
    Done(InstallReport),
}

#[derive(Default)]
pub struct KeroseneUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: KeroseneStatus,
    last_check: Option<Instant>,
    checked_once: bool,
    status_at: Option<Instant>,
    status_job: crate::bgstatus::Pending<KeroseneStatus>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl KeroseneUi {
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

    pub fn ensure_checked(&mut self, token: String) {
        if !self.checked_once || self.last_check.is_some_and(|t| t.elapsed() > Duration::from_secs(1800)) {
            self.check(token);
        }
    }

    fn run(&mut self, job: impl FnOnce() -> InstallReport + Send + 'static) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.log.clear();
        let tx = self.chan();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Done(job()));
        });
    }

    pub fn start_install(&mut self, p: crate::config::PathConfig, rel: Release, exe: String) {
        self.run(move || install(&p, &rel, &exe));
    }

    pub fn start_disable(&mut self, p: crate::config::PathConfig, exe: String) {
        self.run(move || disable(&p, &exe));
    }

    pub fn start_enable(&mut self, p: crate::config::PathConfig, exe: String) {
        self.run(move || enable(&p, &exe));
    }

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
        if let Some(s) = self.status_job.take() {
            self.status = s;
            self.status_at = Some(Instant::now());
        }
        if self.status_job.want(refresh, self.status_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3))) {
            let pc = p.clone();
            self.status_job.start(move || status(&pc));
        }
        toast
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// `install_bytes` records the tag in the launcher state dir. Tests point that dir at the
    /// scratch folder and take turns so parallel tests do not share the env var.
    static STATE_LOCK: Mutex<()> = Mutex::new(());

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-kerosene-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        d
    }

    fn paths(root: &Path) -> crate::config::PathConfig {
        let mut p = crate::config::PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    fn sample_zip(settings: &[u8]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        let files: &[(&str, &[u8])] = &[
            ("install.bat", b"@echo off"),
            ("bin/xinput1_4.dll", b"MZxinput-new"),
            ("mods/ViceHook.dll", b"MZvicehook"),
            ("mods/Kerosene.asi", b"MZkerosene-asi"),
            ("mods/Kerosene/vehicles.txt", b"cars"),
            ("mods/Kerosene/settings.ini", settings),
            ("mods/Kerosene/themes/dark.ini", b"theme"),
        ];
        for (n, b) in files {
            w.start_file(*n, o).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap();
        cursor.into_inner()
    }

    fn rel() -> Release {
        Release {
            tag: "v0.9.2-alpha".into(),
            name: "Kerosene-0.9.2-alpha-larp.zip".into(),
            url: "https://github.com/ACDevkit/Kerosene/releases/download/v0.9.2-alpha/Kerosene-0.9.2-alpha-larp.zip".into(),
            size: 0,
            sha256: Some("abc".into()),
        }
    }

    #[test]
    fn release_json_picks_the_larp_zip_only() {
        let body = r#"{"tag_name":"v0.9.2-alpha","assets":[
          {"name":"Kerosene-0.9.2-alpha-victory-darner.zip","browser_download_url":"https://github.com/ACDevkit/Kerosene/releases/download/v0.9.2-alpha/Kerosene-0.9.2-alpha-victory-darner.zip","size":10,"digest":"sha256:aaaa"},
          {"name":"Kerosene-0.9.2-alpha-larp.zip","browser_download_url":"https://github.com/ACDevkit/Kerosene/releases/download/v0.9.2-alpha/Kerosene-0.9.2-alpha-larp.zip","size":20,"digest":"sha256:35D5CD041BB3907B96E83989BE2D07F9DCDCEEDE6AB087BB013FA14ECF42FFC5"}]}"#;
        let r = parse_release(body).unwrap();
        assert_eq!(r.name, "Kerosene-0.9.2-alpha-larp.zip");
        assert_eq!(r.size, 20);
        assert_eq!(r.sha256.as_deref(), Some("35d5cd041bb3907b96e83989be2d07f9dcdceede6ab087bb013fa14ecf42ffc5"));
        assert!(is_official_url(&r.url));
        assert!(!is_larp_asset("Kerosene-0.9.2-alpha-victory-darner.zip"));
    }

    #[test]
    fn unofficial_or_digestless_release_is_refused() {
        let evil = r#"{"tag_name":"x","assets":[{"name":"Kerosene-x-larp.zip","browser_download_url":"https://evil.example/k.zip","size":1,"digest":"sha256:aa"}]}"#;
        assert!(parse_release(evil).is_err());
        let nodigest = r#"{"tag_name":"x","assets":[{"name":"Kerosene-x-larp.zip","browser_download_url":"https://github.com/ACDevkit/Kerosene/releases/download/x/Kerosene-x-larp.zip","size":1}]}"#;
        assert!(parse_release(nodigest).is_err());
        let only_victory = r#"{"tag_name":"x","assets":[{"name":"Kerosene-x-victory-darner.zip","browser_download_url":"https://github.com/ACDevkit/Kerosene/releases/download/x/a.zip","size":1,"digest":"sha256:aa"}]}"#;
        assert!(parse_release(only_victory).is_err());
    }

    #[test]
    fn install_keeps_settings_and_parks_a_foreign_loader() {
        let _guard = STATE_LOCK.lock().unwrap();
        let root = tmp("install");
        unsafe { std::env::set_var("LARP_CONFIG_FILE", root.join("launcher-config.json")) };
        let p = paths(&root);
        fs::write(root.join("bin").join(XINPUT), b"MZforeign").unwrap();
        fs::create_dir_all(root.join("mods").join(DATA_DIR)).unwrap();
        fs::write(root.join("mods").join(DATA_DIR).join("settings.ini"), b"keep-me").unwrap();
        fs::write(root.join("mods").join("Kerosene-old.asi"), b"MZold").unwrap();
        let r = install_bytes(&p, &rel(), &sample_zip(b"from-zip"), "no-such-game.exe");
        assert!(r.ok, "{:?}", r.lines);
        assert_eq!(fs::read(root.join("bin").join(XINPUT)).unwrap(), b"MZxinput-new");
        assert_eq!(fs::read(root.join("mods").join(VICEHOOK)).unwrap(), b"MZvicehook");
        assert_eq!(fs::read(root.join("mods").join(ASI)).unwrap(), b"MZkerosene-asi");
        assert_eq!(fs::read(root.join("mods").join(DATA_DIR).join("settings.ini")).unwrap(), b"keep-me");
        assert_eq!(fs::read(root.join("mods").join(DATA_DIR).join("vehicles.txt")).unwrap(), b"cars");
        assert_eq!(fs::read(root.join("mods").join(DATA_DIR).join("themes").join("dark.ini")).unwrap(), b"theme");
        assert!(!root.join("mods").join("Kerosene-old.asi").exists());
        let parked = fs::read_dir(root.join("mods").join("disabled")).unwrap().flatten().any(|e| {
            e.file_name().to_string_lossy().to_ascii_lowercase().contains("previous")
                && fs::read(e.path()).unwrap() == b"MZforeign"
        });
        assert!(parked, "foreign loader was not parked");
        let st = status(&p);
        assert!(st.active() && st.installed_tag.as_deref() == Some("v0.9.2-alpha"));
        assert!(st.extras.is_empty());

        let d = disable(&p, "no-such-game.exe");
        assert!(d.ok && d.changed, "{:?}", d.lines);
        assert!(!root.join("mods").join(VICEHOOK).exists());
        assert!(!root.join("mods").join(ASI).exists());
        assert_eq!(fs::read(root.join("bin").join(XINPUT)).unwrap(), b"MZforeign");
        assert_eq!(fs::read(root.join("mods").join(DATA_DIR).join("settings.ini")).unwrap(), b"keep-me");
        let st = status(&p);
        assert!(!st.active() && st.disabled);

        let e = enable(&p, "no-such-game.exe");
        assert!(e.ok && e.changed, "{:?}", e.lines);
        assert_eq!(fs::read(root.join("mods").join(ASI)).unwrap(), b"MZkerosene-asi");
        assert_eq!(fs::read(root.join("mods").join(VICEHOOK)).unwrap(), b"MZvicehook");
        assert_eq!(fs::read(root.join("bin").join(XINPUT)).unwrap(), b"MZxinput-new");
        unsafe { std::env::remove_var("LARP_CONFIG_FILE") };
        let _ = fs::remove_dir_all(&root);
        drop(_guard);
    }

    #[test]
    fn incomplete_archive_writes_nothing() {
        let root = tmp("badzip");
        let p = paths(&root);
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("bin/xinput1_4.dll", o).unwrap();
        w.write_all(b"MZonly").unwrap();
        w.finish().unwrap();
        let r = install_bytes(&p, &rel(), &cursor.into_inner(), "no-such-game.exe");
        assert!(!r.ok);
        assert!(!root.join("bin").join(XINPUT).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unsafe_zip_path_is_refused() {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("../bin/xinput1_4.dll", o).unwrap();
        w.write_all(b"MZnope").unwrap();
        w.finish().unwrap();
        assert!(read_payload(&cursor.into_inner()).is_err());
    }
}
