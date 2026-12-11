//! TrueKeys (FiveNine/truekeys) as a one-click mod on the Modlar page.
//!
//! TrueKeys binds keyboard and mouse to the game's own action system (no fake gamepad). Its
//! official installer (`truekeys-installer.exe --install <game_folder>`) works in the game folder:
//! * `amd_fidelityfx_loader_xbox.dll` is renamed to `amd_fidelityfx_loader_xbox_original.dll`,
//! * `truekeys.dll` is put in its place under the loader's name (the "stand-in"),
//! * `truekeys.ini` and `input_icons_truekeys.gfx` are written next to them.
//!
//! The launcher downloads the official Windows zip from the GitHub release, checks its SHA-256,
//! unpacks it under `mods\` and runs the installer from there (it reads `truekeys.dll` from its
//! own folder). Disable / enable never runs `--uninstall`, so the user's `truekeys.ini` stays:
//! * disabled = stand-in at `mods\disabled\truekeys\truekeys.dll`, ini + gfx next to it, and the
//!   original loader DLL back under its own name in the game folder,
//! * enable   = the reverse.

use crate::i18n::tr;
use crate::mods::{self, InstallReport};
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const REPO: &str = "FiveNine/truekeys";
#[allow(dead_code)]
pub const PAGE: &str = "https://github.com/FiveNine/truekeys/releases";

pub const LOADER: &str = "amd_fidelityfx_loader_xbox.dll";
pub const LOADER_ORIGINAL: &str = "amd_fidelityfx_loader_xbox_original.dll";
pub const INI: &str = "truekeys.ini";
pub const GFX: &str = "input_icons_truekeys.gfx";
pub const DLL: &str = "truekeys.dll";
const INSTALLER: &str = "truekeys-installer.exe";
const DISABLED_SUB: &str = "truekeys";
const STATE_FILE: &str = "truekeys.json";
const GAME_EXES: [&str; 2] = ["game_scarlett_master.exe", "game.exe"];

/// Game build the installer accepts (it refuses every other build).
pub const SUPPORTED_GAME_SHA: &str = "e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993";
/// v0.4.0 hashes, pinned: the zip, the installer inside it and the DLL inside it.
const PINNED_TAG: &str = "v0.4.0";
const PINNED_ZIP_SHA: &str = "22faf0c886fd1ef7939a2787bcf7da924b9a5463c05e785fa7ffb491058fa9f0";
const PINNED_INSTALLER_SHA: &str = "f75dc973619c29f0173ece76ff87d5492aaef49fe7bd1a02396959ffe5641b2a";
const PINNED_DLL_SHA: &str = "ee6d42e0ce77f9414aa3fd6532e140caec485cfdd037651d2c06dc986cc23a84";

/// Sanity bounds for the downloaded zip (v0.4.0 is 2.1 MB).
const MIN_ZIP: u64 = 256 * 1024;
const MAX_ZIP: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 of the zip: GitHub's asset `digest`, else the release notes.
    pub sha256: Option<String>,
}

/// The newest release that has a `truekeys-*-windows.zip` asset.
pub fn fetch_latest(token: &str) -> Result<Release, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let mut req = agent
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .set("Accept", "application/vnd.github+json");
    let token = token.trim();
    if !token.is_empty() {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    let body = match req.call() {
        Ok(r) => r.into_string().map_err(|e| e.to_string())?,
        Err(e) => return Err(tf!("Sürüm sunucusuna bağlanılamadı: {0}", e)),
    };
    parse_release(&body)
}

fn is_zip_asset(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("truekeys-") && n.ends_with("-windows.zip")
}

pub fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| tf!("Sürüm bilgisi okunamadı: {0}", e))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let assets = v.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    for a in assets {
        let Some(name) = a.get("name").and_then(|n| n.as_str()).filter(|n| is_zip_asset(n)) else { continue };
        let url = a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
        if !is_official_url(&url) {
            return Err(tr("TrueKeys indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
        }
        let mut sha256 = a
            .get("digest")
            .and_then(|d| d.as_str())
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(|d| d.to_ascii_lowercase());
        if sha256.is_none() {
            sha256 = v.get("body").and_then(|b| b.as_str()).and_then(|b| sha_from_notes(b, name));
        }
        return Ok(Release { tag, url, size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0), sha256 });
    }
    Err(tf!("{0} sürümünde TrueKeys Windows zip'i yok.", tag))
}

/// Only `https://github.com/FiveNine/truekeys/releases/download/...`. The URL is checked before
/// the request; GitHub's redirect to its object storage is followed by ureq.
pub fn is_official_url(url: &str) -> bool {
    if url.contains("..") || url.contains('\\') {
        return false;
    }
    let prefix = concat!("https://github.com/", "FiveNine/truekeys", "/releases/download/");
    url.strip_prefix(prefix).is_some_and(|tail| !tail.is_empty() && !tail.contains("://"))
}

/// Release notes list "SHA-256 ... `truekeys-0.4.0-windows.zip` `<64 hex>`" (either order on
/// one line): take the 64-hex token on the line that names the zip.
fn sha_from_notes(body: &str, asset: &str) -> Option<String> {
    let needle = asset.to_ascii_lowercase();
    for line in body.lines() {
        if !line.to_ascii_lowercase().contains(&needle) {
            continue;
        }
        for tok in line.split(|c: char| !c.is_ascii_hexdigit()) {
            if tok.len() == 64 {
                return Some(tok.to_ascii_lowercase());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Installed state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Release tag the launcher installed, the zip's SHA-256 and the SHA-256 of `truekeys.dll`.
    tag: String,
    zip_sha256: String,
    dll_sha256: String,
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

fn sha_file(p: &Path) -> Option<String> {
    let mut f = BufReader::new(File::open(p).ok()?);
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

fn game_dir(p: &crate::config::PathConfig) -> Option<PathBuf> {
    let g = p.game_dir.trim();
    (!g.is_empty()).then(|| PathBuf::from(g))
}

pub fn disabled_dir(p: &crate::config::PathConfig) -> PathBuf {
    mods::disabled_dir(p).join(DISABLED_SUB)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrueKeysStatus {
    /// Known stand-in DLL in place and the original backed up (a missing ini shows as a warning).
    pub installed: bool,
    /// Stand-in parked in `mods\disabled\truekeys\`.
    pub disabled: bool,
    /// The game exe is the build TrueKeys supports.
    pub game_hash_ok: bool,
    pub ini_exists: bool,
    /// `game_dir` is empty or missing.
    pub no_game_dir: bool,
    /// `amd_fidelityfx_loader_xbox_original.dll` exists but the loader is not a known TrueKeys DLL.
    pub foreign: bool,
    /// SHA-256 of the stand-in (active or disabled).
    pub dll_sha: Option<String>,
    pub installed_tag: Option<String>,
}

/// File-only status; `known` = SHA-256 values that count as a TrueKeys stand-in.
fn status_at(game: &Path, disabled: &Path, known: &[String]) -> TrueKeysStatus {
    let mut st = TrueKeysStatus { no_game_dir: !game.is_dir(), ..Default::default() };
    let loader = game.join(LOADER);
    let has_original = game.join(LOADER_ORIGINAL).is_file();
    st.ini_exists = game.join(INI).is_file();
    let loader_sha = if has_original && loader.is_file() { sha_file(&loader) } else { None };
    let is_known = loader_sha.as_deref().is_some_and(|s| known.iter().any(|k| k == s));
    if has_original && is_known {
        st.installed = true;
        st.dll_sha = loader_sha;
    } else if has_original {
        st.foreign = true;
    }
    let parked = disabled.join(DLL);
    if !st.installed && !has_original && parked.is_file() {
        st.disabled = true;
        st.dll_sha = sha_file(&parked);
    }
    st
}

fn known_dll_shas() -> (State, Vec<String>) {
    let rec = load_state();
    let mut known = vec![PINNED_DLL_SHA.to_string()];
    if !rec.dll_sha256.is_empty() {
        known.push(rec.dll_sha256.clone());
    }
    (rec, known)
}

/// The supported game exe in `game`, if one is there.
fn find_game_exe(game: &Path) -> Option<(PathBuf, bool)> {
    let mut found = None;
    for n in GAME_EXES {
        let f = game.join(n);
        if f.is_file() {
            let ok = crate::patch::sha_file(&f).is_ok_and(|s| s.eq_ignore_ascii_case(SUPPORTED_GAME_SHA));
            if ok {
                return Some((f, true));
            }
            found.get_or_insert((f, false));
        }
    }
    found
}

pub fn status(p: &crate::config::PathConfig) -> TrueKeysStatus {
    let (rec, known) = known_dll_shas();
    let Some(game) = game_dir(p) else {
        let parked = disabled_dir(p).join(DLL);
        let disabled = parked.is_file();
        return TrueKeysStatus { no_game_dir: true, disabled, dll_sha: if disabled { sha_file(&parked) } else { None }, ..Default::default() };
    };
    let mut st = status_at(&game, &disabled_dir(p), &known);
    st.game_hash_ok = find_game_exe(&game).is_some_and(|(_, ok)| ok);
    if let Some(sha) = st.dll_sha.as_deref() {
        if !rec.tag.is_empty() && sha == rec.dll_sha256 {
            st.installed_tag = Some(rec.tag);
        } else if sha == PINNED_DLL_SHA {
            st.installed_tag = Some(PINNED_TAG.to_string());
        }
    }
    st
}

/// Is the installed TrueKeys the newest release? `None` when it cannot be told.
pub fn is_latest(st: &TrueKeysStatus, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    st.dll_sha.as_ref()?;
    st.installed_tag.as_deref().map(|t| t == latest.tag)
}

// ---------------------------------------------------------------------------------------------
// Install / disable / enable / restore
// ---------------------------------------------------------------------------------------------

fn guard_game(exe_name: &str) -> Result<(), String> {
    for exe in [exe_name, GAME_EXES[0]] {
        if !exe.is_empty() && crate::patch::process_running(exe) {
            return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe));
        }
    }
    Ok(())
}

fn is_pe(p: &Path) -> bool {
    let mut b = [0u8; 2];
    File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"MZ"
}

fn download(rel: &Release, dest: &Path) -> Result<String, String> {
    if !is_official_url(&rel.url) {
        return Err(tr("TrueKeys indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let resp = agent.get(&rel.url).call().map_err(|e| tf!("TrueKeys indirilemedi: {0}", e))?;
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
        h.update(&buf[..n]);
        std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    }
    drop(out);
    if !(MIN_ZIP..=MAX_ZIP).contains(&total) || (rel.size > 0 && total != rel.size) {
        let _ = fs::remove_file(dest);
        return Err(tf!("İndirilen TrueKeys zip'i beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
    }
    let got = hex::encode(h.finalize());
    let pinned = (rel.tag == PINNED_TAG).then_some(PINNED_ZIP_SHA);
    if let Some(want) = rel.sha256.as_deref().or(pinned) {
        if got != want || pinned.is_some_and(|p| got != p) {
            let _ = fs::remove_file(dest);
            return Err(tr("TrueKeys zip SHA-256 doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string());
        }
    }
    Ok(got)
}

/// Unpack every safe entry of the zip into `dir`; returns the folder that holds the installer.
fn unpack(zip_path: &Path, dir: &Path) -> Result<PathBuf, String> {
    let f = File::open(zip_path).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let mut installer = None;
    for i in 0..ar.len() {
        let mut file = ar.by_index(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let Some(rel) = mods::safe_relative(&name) else {
            return Err(tf!("Zip içinde güvensiz yol: {0}", name));
        };
        let to = dir.join(&rel);
        if let Some(d) = to.parent() {
            fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
        }
        let mut out = File::create(&to).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
        std::io::copy(&mut file, &mut out).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if rel.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(INSTALLER)) {
            installer = to.parent().map(Path::to_path_buf);
        }
    }
    let Some(home) = installer else {
        return Err(tf!("Zip içinde {0} yok.", INSTALLER));
    };
    if !home.join(DLL).is_file() {
        return Err(tf!("Zip içinde {0}, {1} ile aynı klasörde değil.", DLL, INSTALLER));
    }
    Ok(home)
}

fn run_installer(exe: &Path, args: &[&std::ffi::OsStr]) -> Result<(bool, Vec<String>), String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    if let Some(d) = exe.parent() {
        cmd.current_dir(d);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| tf!("{0} çalıştırılamadı: {1}", INSTALLER, e))?;
    let mut lines: Vec<String> = Vec::new();
    for s in [&out.stdout, &out.stderr] {
        lines.extend(String::from_utf8_lossy(s).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from));
    }
    Ok((out.status.success(), lines))
}

/// Download the release, verify it, and run the official installer on the game folder.
pub fn install(p: &crate::config::PathConfig, rel: &Release, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    let fail = |rep: &mut InstallReport, e: String| {
        rep.lines.push((true, e));
        rep.ok = false;
    };
    if let Err(e) = guard_game(exe_name) {
        fail(&mut rep, e);
        return rep;
    }
    let Some(game) = game_dir(p).filter(|g| g.is_dir()) else {
        fail(&mut rep, tr("Oyun klasörü ayarlı değil ya da bulunamadı (Ayarlar > Oyun klasörü).").to_string());
        return rep;
    };
    match find_game_exe(&game) {
        Some((_, true)) => {}
        Some((f, false)) => {
            fail(&mut rep, tf!("{0} TrueKeys'in desteklediği oyun sürümü değil; kurulum yapılmadı.", f.display()));
            return rep;
        }
        None => {
            fail(&mut rep, tf!("Oyun klasöründe {0} yok.", GAME_EXES[0]));
            return rep;
        }
    }
    let before = status(p);
    if before.disabled {
        fail(&mut rep, tr("TrueKeys devre dışı; önce Etkinleştir ile geri açın.").to_string());
        return rep;
    }
    if before.foreign {
        fail(&mut rep, tf!("Oyun klasöründe {0} var ama yerindeki DLL tanınan bir TrueKeys değil; dokunulmadı.", LOADER_ORIGINAL));
        return rep;
    }

    let mods_dir = mods::mods_dir(p);
    let work = mods_dir.join("truekeys.larp-download");
    let _ = fs::remove_dir_all(&work);
    if let Err(e) = fs::create_dir_all(&work) {
        fail(&mut rep, tf!("{0} oluşturulamadı: {1}", work.display(), e));
        return rep;
    }
    let result = install_from(&game, rel, &work, &before, exe_name, &mut rep);
    let _ = fs::remove_dir_all(&work);
    if let Err(e) = result {
        fail(&mut rep, e);
    }
    rep
}

fn install_from(
    game: &Path,
    rel: &Release,
    work: &Path,
    before: &TrueKeysStatus,
    exe_name: &str,
    rep: &mut InstallReport,
) -> Result<(), String> {
    rep.lines.push((false, tf!("TrueKeys {0} indiriliyor...", rel.tag)));
    let zip_path = work.join("truekeys.zip");
    let zip_sha = download(rel, &zip_path)?;
    rep.lines.push((
        false,
        if rel.sha256.is_some() || rel.tag == PINNED_TAG {
            tf!("SHA-256 doğrulandı ({0}…).", &zip_sha[..12])
        } else {
            tf!("GitHub bu dosya için SHA-256 vermedi; yalnızca boyut denetlendi ({0}…).", &zip_sha[..12])
        },
    ));
    let home = unpack(&zip_path, &work.join("x"))?;
    let installer = home.join(INSTALLER);
    let dll = home.join(DLL);
    if !is_pe(&installer) || !is_pe(&dll) {
        return Err(tr("Zip içindeki installer veya truekeys.dll bir Windows programı değil.").to_string());
    }
    let dll_sha = sha_file(&dll).ok_or_else(|| tf!("{0} okunamadı.", DLL))?;
    if rel.tag == PINNED_TAG {
        let inst_sha = sha_file(&installer).unwrap_or_default();
        if inst_sha != PINNED_INSTALLER_SHA || dll_sha != PINNED_DLL_SHA {
            return Err(tr("Zip içindeki installer veya truekeys.dll beklenen SHA-256 değil; hiçbir şey kurulmadı.").to_string());
        }
    }
    if before.installed && before.dll_sha.as_deref() == Some(dll_sha.as_str()) {
        save_state(&State { tag: rel.tag.clone(), zip_sha256: zip_sha, dll_sha256: dll_sha });
        rep.lines.push((false, tf!("TrueKeys zaten bu sürüm ({0}); dokunulmadı.", rel.tag)));
        return Ok(());
    }
    guard_game(exe_name)?;

    let game_os = game.as_os_str();
    let arg = std::ffi::OsStr::new;
    if let Ok((_, lines)) = run_installer(&installer, &[arg("--status"), game_os]) {
        for l in lines.into_iter().take(6) {
            rep.lines.push((false, format!("installer: {l}")));
        }
    }
    // Update: the installer refuses a folder it already patched, so uninstall the old version
    // first. The user's truekeys.ini is kept aside and put back afterwards.
    let saved_ini = if before.installed {
        let keep = work.join("truekeys.ini.user");
        let has_ini = game.join(INI).is_file();
        if has_ini {
            fs::copy(game.join(INI), &keep).map_err(|e| tf!("{0} yedeklenemedi: {1}", INI, e))?;
        }
        let (ok, lines) = run_installer(&installer, &[arg("--uninstall"), game_os])?;
        for l in lines.into_iter().take(6) {
            rep.lines.push((false, format!("installer: {l}")));
        }
        if !ok || game.join(LOADER_ORIGINAL).exists() {
            return Err(tr("Eski TrueKeys kaldırılamadı; güncelleme yarıda bırakıldı.").to_string());
        }
        has_ini.then_some(keep)
    } else {
        None
    };
    let (ok, lines) = run_installer(&installer, &[arg("--install"), game_os])?;
    for l in lines.into_iter().take(10) {
        rep.lines.push((false, format!("installer: {l}")));
    }
    if let Some(keep) = saved_ini {
        if fs::copy(&keep, game.join(INI)).is_ok() {
            rep.lines.push((false, tf!("Kendi {0} dosyanız geri kondu.", INI)));
        }
    }
    let loader_sha = sha_file(&game.join(LOADER));
    if !ok || !game.join(LOADER_ORIGINAL).is_file() || loader_sha.as_deref() != Some(dll_sha.as_str()) {
        return Err(tr("TrueKeys installer başarısız oldu; oyun klasörü beklenen durumda değil.").to_string());
    }
    save_state(&State { tag: rel.tag.clone(), zip_sha256: zip_sha, dll_sha256: dll_sha });
    rep.changed = true;
    rep.lines.push((false, tf!("TrueKeys {0} kuruldu. Ayarlar oyun klasöründeki {1} içinde.", rel.tag, INI)));
    Ok(())
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    crate::mod_manage::move_path(from, to)
}

/// Put the original loader DLL back under its own name. The stand-in goes to
/// `mods\disabled\truekeys\truekeys.dll` (never left next to the game). Used by "Kaldır".
pub fn restore_original(p: &crate::config::PathConfig) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let Some(game) = game_dir(p) else { return Ok(lines) };
    let loader = game.join(LOADER);
    let original = game.join(LOADER_ORIGINAL);
    let dis = disabled_dir(p);
    if original.is_file() {
        if loader.is_file() {
            let to = crate::mod_manage::unique_in(&dis, DLL);
            move_file(&loader, &to)?;
            lines.push(tf!("TrueKeys {0} -> mods\\disabled\\truekeys\\ (silinmedi).", LOADER));
        }
        if let Err(e) = fs::rename(&original, &loader) {
            return Err(tf!("{0} geri adlandırılamadı: {1}", LOADER_ORIGINAL, e));
        }
        lines.push(tf!("Oyunun özgün {0} dosyası yerine kondu.", LOADER));
    } else if loader.is_file() {
        let (_, known) = known_dll_shas();
        if sha_file(&loader).is_some_and(|s| known.contains(&s)) {
            let to = crate::mod_manage::unique_in(&dis, DLL);
            move_file(&loader, &to)?;
            lines.push(tf!("Özgün yedeği olmayan TrueKeys {0} oyun klasöründen çıkarıldı.", LOADER));
        }
    }
    Ok(lines)
}

/// "Devre dışı": park the stand-in, ini and gfx in `mods\disabled\truekeys\` and put the original
/// loader DLL back. Never runs `--uninstall`, so the user's settings stay.
pub fn disable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = disable_inner(p, exe_name, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
    }
    rep
}

fn disable_inner(p: &crate::config::PathConfig, exe_name: &str, rep: &mut InstallReport) -> Result<(), String> {
    guard_game(exe_name)?;
    let Some(game) = game_dir(p) else {
        return Err(tr("Oyun klasörü ayarlı değil.").to_string());
    };
    let loader = game.join(LOADER);
    let original = game.join(LOADER_ORIGINAL);
    let dis = disabled_dir(p);
    if !original.exists() && dis.join(DLL).is_file() {
        rep.lines.push((false, tr("TrueKeys zaten devre dışı.").to_string()));
        return Ok(());
    }
    if !original.is_file() {
        return Err(tf!("{0} yok (elle silinmiş olabilir); oyun klasörüne dokunulmadı.", LOADER_ORIGINAL));
    }
    if !loader.is_file() {
        return Err(tf!("Oyun klasöründe {0} yok; oyun klasörüne dokunulmadı.", LOADER));
    }
    for n in [DLL, INI, GFX] {
        if dis.join(n).exists() {
            return Err(tf!("{0} hedefte zaten var; üzerine yazılmadı.", dis.join(n).display()));
        }
    }
    move_file(&loader, &dis.join(DLL))?;
    if let Err(e) = fs::rename(&original, &loader) {
        let _ = move_file(&dis.join(DLL), &loader);
        return Err(tf!("{0} geri adlandırılamadı: {1}", LOADER_ORIGINAL, e));
    }
    rep.changed = true;
    rep.lines.push((false, tf!("TrueKeys DLL'i mods\\disabled\\truekeys\\ içinde; oyunun özgün {0} dosyası yerinde.", LOADER)));
    for n in [INI, GFX] {
        let f = game.join(n);
        if f.is_file() {
            move_file(&f, &dis.join(n))?;
            rep.lines.push((false, tf!("{0} -> mods\\disabled\\truekeys\\ (silinmedi).", n)));
        }
    }
    rep.lines.push((false, tr("TrueKeys devre dışı: oyun onu artık yüklemez. Etkinleştir ile geri gelir.").to_string()));
    Ok(())
}

/// The reverse of [`disable`].
pub fn enable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = enable_inner(p, exe_name, &mut rep) {
        rep.lines.push((true, e));
        rep.ok = false;
    }
    rep
}

fn enable_inner(p: &crate::config::PathConfig, exe_name: &str, rep: &mut InstallReport) -> Result<(), String> {
    guard_game(exe_name)?;
    let Some(game) = game_dir(p).filter(|g| g.is_dir()) else {
        return Err(tr("Oyun klasörü ayarlı değil ya da bulunamadı.").to_string());
    };
    let dis = disabled_dir(p);
    let parked = dis.join(DLL);
    if !parked.is_file() {
        rep.lines.push((false, tr("Devre dışı TrueKeys yok.").to_string()));
        return Ok(());
    }
    let loader = game.join(LOADER);
    let original = game.join(LOADER_ORIGINAL);
    if original.exists() {
        return Err(tf!("{0} zaten var; üzerine yazılmadı.", original.display()));
    }
    if !loader.is_file() {
        return Err(tf!("Oyun klasöründe {0} yok; TrueKeys geri takılamaz.", LOADER));
    }
    for n in [INI, GFX] {
        if dis.join(n).is_file() && game.join(n).exists() {
            return Err(tf!("{0} zaten var; üzerine yazılmadı.", game.join(n).display()));
        }
    }
    fs::rename(&loader, &original).map_err(|e| tf!("{0} yedeğe alınamadı: {1}", LOADER, e))?;
    if let Err(e) = move_file(&parked, &loader) {
        let _ = fs::rename(&original, &loader);
        return Err(e);
    }
    rep.changed = true;
    rep.lines.push((false, tf!("TrueKeys DLL'i yeniden {0} olarak takıldı; özgünü {1}.", LOADER, LOADER_ORIGINAL)));
    for n in [INI, GFX] {
        let f = dis.join(n);
        if f.is_file() {
            move_file(&f, &game.join(n))?;
        }
    }
    let _ = fs::remove_dir(&dis);
    rep.lines.push((false, tr("TrueKeys yeniden etkin.").to_string()));
    Ok(())
}

/// Files "Kaldır" moves to patch-backup (after [`restore_original`]): ini, gfx and the parked copies.
pub fn owned_paths(p: &crate::config::PathConfig) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(game) = game_dir(p) {
        v.push(game.join(INI));
        v.push(game.join(GFX));
    }
    v.push(disabled_dir(p));
    v
}

// ---------------------------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------------------------

enum Msg {
    Latest(Result<Release, String>),
    Done(InstallReport),
}

#[derive(Default)]
pub struct TrueKeysUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: TrueKeysStatus,
    last_check: Option<Instant>,
    checked_once: bool,
    status_at: Option<Instant>,
    status_job: crate::bgstatus::Pending<TrueKeysStatus>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl TrueKeysUi {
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

    /// First check when the page is opened, and again every 30 minutes.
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

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-truekeys-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("game")).unwrap();
        fs::create_dir_all(d.join("larp")).unwrap();
        d
    }

    fn paths(root: &Path) -> crate::config::PathConfig {
        let mut p = crate::config::PathConfig::default();
        p.larp_dir = root.join("larp").to_string_lossy().to_string();
        p.game_dir = root.join("game").to_string_lossy().to_string();
        p
    }

    const STANDIN: &[u8] = b"MZtruekeys-standin";
    const ORIGINAL: &[u8] = b"MZamd-loader";

    fn standin_sha() -> String {
        hex::encode(Sha256::digest(STANDIN))
    }

    fn fake_install(game: &Path) {
        fs::write(game.join(LOADER), STANDIN).unwrap();
        fs::write(game.join(LOADER_ORIGINAL), ORIGINAL).unwrap();
        fs::write(game.join(INI), b"[keys]\nuser=1\n").unwrap();
        fs::write(game.join(GFX), b"gfx").unwrap();
    }

    #[test]
    fn release_json_gives_zip_digest_or_notes_sha() {
        let body = r#"{"tag_name":"v0.4.0","assets":[
          {"name":"truekeys-0.4.0-linux.tar.gz","browser_download_url":"https://github.com/FiveNine/truekeys/releases/download/v0.4.0/truekeys-0.4.0-linux.tar.gz","size":10},
          {"name":"truekeys-0.4.0-windows.zip","browser_download_url":"https://github.com/FiveNine/truekeys/releases/download/v0.4.0/truekeys-0.4.0-windows.zip","size":2150000,"digest":"sha256:22FAF0C886FD1EF7939A2787BCF7DA924B9A5463C05E785FA7FFB491058FA9F0"}]}"#;
        let r = parse_release(body).unwrap();
        assert_eq!(r.tag, "v0.4.0");
        assert_eq!(r.size, 2150000);
        assert_eq!(r.sha256.as_deref(), Some(PINNED_ZIP_SHA));

        let body = r#"{"tag_name":"v0.4.0","body":"SHA-256:\n- `truekeys-installer.exe` f75dc973619c29f0173ece76ff87d5492aaef49fe7bd1a02396959ffe5641b2a\n- `truekeys-0.4.0-windows.zip` 22faf0c886fd1ef7939a2787bcf7da924b9a5463c05e785fa7ffb491058fa9f0\n","assets":[
          {"name":"truekeys-0.4.0-windows.zip","browser_download_url":"https://github.com/FiveNine/truekeys/releases/download/v0.4.0/truekeys-0.4.0-windows.zip","size":2150000}]}"#;
        assert_eq!(parse_release(body).unwrap().sha256.as_deref(), Some(PINNED_ZIP_SHA));

        let body = r#"{"tag_name":"v0.4.0","assets":[{"name":"truekeys-0.4.0-linux.tar.gz","browser_download_url":"https://github.com/FiveNine/truekeys/releases/download/v0.4.0/x","size":1}]}"#;
        assert!(parse_release(body).is_err());
    }

    #[test]
    fn unofficial_download_url_is_refused() {
        let body = r#"{"tag_name":"x","assets":[{"name":"truekeys-0.4.0-windows.zip","browser_download_url":"https://evil.example/truekeys-0.4.0-windows.zip","size":1}]}"#;
        assert!(parse_release(body).is_err());
        assert!(is_official_url("https://github.com/FiveNine/truekeys/releases/download/v0.4.0/truekeys-0.4.0-windows.zip"));
        assert!(!is_official_url("https://github.com/Other/truekeys/releases/download/v0.4.0/truekeys-0.4.0-windows.zip"));
        assert!(!is_official_url("https://objects.githubusercontent.com/github-production-release-asset/truekeys.zip"));
        assert!(!is_official_url("https://github.com/FiveNine/truekeys/releases/download/../../evil/x.zip"));
        assert!(!is_official_url("https://github.com/FiveNine/truekeys/releases/download/"));
        assert!(!is_official_url("http://github.com/FiveNine/truekeys/releases/download/v0.4.0/x.zip"));
    }

    #[test]
    fn status_tells_installed_disabled_absent_and_foreign() {
        let root = tmp("status");
        let game = root.join("game");
        let dis = root.join("larp").join("mods").join("disabled").join("truekeys");
        let known = vec![standin_sha()];

        let st = status_at(&game, &dis, &known);
        assert!(!st.installed && !st.disabled && !st.foreign && !st.no_game_dir);

        fake_install(&game);
        let st = status_at(&game, &dis, &known);
        assert!(st.installed && !st.disabled && st.ini_exists, "{st:?}");
        assert_eq!(st.dll_sha.as_deref(), Some(standin_sha().as_str()));

        let st = status_at(&game, &dis, &[PINNED_DLL_SHA.to_string()]);
        assert!(!st.installed && st.foreign, "unknown stand-in is not counted as TrueKeys");

        fs::remove_file(game.join(LOADER_ORIGINAL)).unwrap();
        fs::write(game.join(LOADER), ORIGINAL).unwrap();
        fs::create_dir_all(&dis).unwrap();
        fs::write(dis.join(DLL), STANDIN).unwrap();
        let st = status_at(&game, &dis, &known);
        assert!(!st.installed && st.disabled && !st.foreign, "{st:?}");

        assert!(status_at(&root.join("missing"), &dis, &known).no_game_dir);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_original_puts_the_game_dll_back() {
        let root = tmp("restore");
        let game = root.join("game");
        let p = paths(&root);
        fake_install(&game);
        let lines = restore_original(&p).unwrap();
        assert!(!lines.is_empty());
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), ORIGINAL);
        assert!(!game.join(LOADER_ORIGINAL).exists());
        assert_eq!(fs::read(disabled_dir(&p).join(DLL)).unwrap(), STANDIN);
        assert!(game.join(INI).is_file(), "ini is left for the remove step to back up");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disable_parks_outside_the_game_folder_and_enable_restores() {
        let root = tmp("toggle");
        let game = root.join("game");
        let p = paths(&root);
        fake_install(&game);
        let r = disable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed, "{:?}", r.lines);
        let dis = disabled_dir(&p);
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), ORIGINAL);
        assert!(!game.join(LOADER_ORIGINAL).exists() && !game.join(INI).exists() && !game.join(GFX).exists());
        assert_eq!(fs::read(dis.join(DLL)).unwrap(), STANDIN);
        assert_eq!(fs::read(dis.join(INI)).unwrap(), b"[keys]\nuser=1\n");
        assert!(status(&p).disabled);

        let r = enable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed, "{:?}", r.lines);
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), STANDIN);
        assert_eq!(fs::read(game.join(LOADER_ORIGINAL)).unwrap(), ORIGINAL);
        assert_eq!(fs::read(game.join(INI)).unwrap(), b"[keys]\nuser=1\n");
        assert!(game.join(GFX).is_file());
        assert!(!dis.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disable_without_original_backup_stops() {
        let root = tmp("noorig");
        let game = root.join("game");
        let p = paths(&root);
        fake_install(&game);
        fs::remove_file(game.join(LOADER_ORIGINAL)).unwrap();
        let r = disable(&p, "no-such-game.exe");
        assert!(!r.ok && !r.changed, "{:?}", r.lines);
        assert_eq!(fs::read(game.join(LOADER)).unwrap(), STANDIN);
        assert!(game.join(INI).is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sha_from_notes_needs_the_zip_line() {
        let notes = "truekeys.dll ee6d42e0ce77f9414aa3fd6532e140caec485cfdd037651d2c06dc986cc23a84\n";
        assert_eq!(sha_from_notes(notes, "truekeys-0.4.0-windows.zip"), None);
    }
}
