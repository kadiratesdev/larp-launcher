//! World Smith Trainer VI (worldsmith.dll) as a one-click mod on the Modlar page.
//!
//! Source: the official GitHub releases of worldsmithh/WorldSmithTrainerVI (GPL-3.0), the same
//! `worldsmith.dll` asset AmericasLauncher's auto mod installer uses. The asset's SHA-256 comes
//! from GitHub's `digest` field and is checked before anything is placed.
//!
//! Layout, the same as every other mod on the Modlar page:
//! * active   = `<larp>\mods\worldsmith.dll` (larp's own mods loader loads it at start),
//! * disabled = `<larp>\mods\disabled\worldsmith*.dll`.
//! Nothing is deleted: "Kaldır" moves the file to `mods\disabled\`, and an update moves the old
//! version there first. The trainer's own settings live in `%LOCALAPPDATA%\worldsmith` and are
//! never touched.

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

pub const REPO: &str = "WorldSmith/WorldSmithTrainerVI";
pub const PAGE: &str = "https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/releases";

pub const DLL: &str = "worldsmith.dll";
const STATE_FILE: &str = "trainer-worldsmith.json";
/// Sanity bounds for the downloaded DLL (releases so far are 5–7 MB).
const MIN_DLL: u64 = 512 * 1024;
const MAX_DLL: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 from GitHub's asset `digest`, if GitHub gave one.
    pub sha256: Option<String>,
}

/// The newest release that has a `worldsmith.dll` asset.
pub fn fetch_latest(token: &str) -> Result<Release, String> {
    let _ = token; // Forgejo releases of WorldSmith are public; no token is sent.
    let body = match ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build()
        .get(&format!("https://git.gtahub.st/api/v1/repos/{REPO}/releases/latest"))
        .set("Accept", "application/json")
        .call()
    {
        Ok(r) => r.into_string().map_err(|e| e.to_string())?,
        Err(e) => return Err(tf!("Sürüm sunucusuna bağlanılamadı: {0}", e)),
    };
    parse_release(&body)
}

pub fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| tf!("Sürüm bilgisi okunamadı: {0}", e))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let assets = v.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    for a in assets {
        if a.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(DLL)) {
            let url = a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
            if !is_official_url(&url) {
                return Err(tr("worldsmith.dll indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
            }
            let mut sha256 = a
                .get("digest")
                .and_then(|d| d.as_str())
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(|d| d.to_ascii_lowercase());
            if sha256.is_none() {
                sha256 = v.get("body").and_then(|b| b.as_str()).and_then(sha_from_notes);
            }
            return Ok(Release { tag, url, size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0), sha256 });
        }
    }
    Err(tf!("{0} sürümünde worldsmith.dll yok.", tag))
}

/// Only `https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/releases/download/...` (or its attachments).
pub fn is_official_url(url: &str) -> bool {
    if url.contains("..") || url.contains('\\') {
        return false;
    }
    let prefixes = [
        concat!("https://git.gtahub.st/", "WorldSmith/WorldSmithTrainerVI", "/releases/download/"),
    ];
    prefixes.iter().any(|p| url.strip_prefix(p).is_some_and(|tail| !tail.is_empty() && !tail.contains("://")))
}

/// Forgejo has no asset `digest`; the release notes list the hashes
/// ("of `worldsmith.dll` inside it `<64 hex>`"). Take the hash that follows the dll's name.
fn sha_from_notes(body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(DLL) {
        let at = from + i + DLL.len();
        let window = &body[at..(at + 160).min(body.len())];
        for tok in window.split(|c: char| !c.is_ascii_hexdigit()) {
            if tok.len() == 64 {
                return Some(tok.to_ascii_lowercase());
            }
        }
        from = at;
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Installed state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Release tag the launcher installed, and the SHA-256 of that file.
    tag: String,
    sha256: String,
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

/// Status paths: cached by size + mtime, so a rescan does not re-read whole files.
fn sha_file_cached(p: &Path) -> Option<String> {
    crate::patch::sha_file(p).ok()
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

/// Disabled copies: `mods\disabled\worldsmith.dll`, `worldsmith-<stamp>.dll`.
fn disabled_copies(p: &crate::config::PathConfig) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(mods::disabled_dir(p))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|q| {
                    q.is_file()
                        && q.file_name().is_some_and(|n| {
                            let n = n.to_string_lossy().to_ascii_lowercase();
                            n == DLL || (n.starts_with("worldsmith-") && n.ends_with(".dll"))
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn free_disabled_path(p: &crate::config::PathConfig) -> PathBuf {
    let dir = mods::disabled_dir(p);
    let first = dir.join(DLL);
    if !first.exists() {
        return first;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut cand = dir.join(format!("worldsmith-{stamp}.dll"));
    let mut i = 1;
    while cand.exists() {
        cand = dir.join(format!("worldsmith-{stamp}-{i}.dll"));
        i += 1;
    }
    cand
}

#[derive(Clone, Debug, Default)]
pub struct TrainerStatus {
    pub active: bool,
    pub disabled: Vec<PathBuf>,
    pub sha: Option<String>,
    /// Tag recorded when the launcher installed this exact file.
    pub installed_tag: Option<String>,
}

pub fn status(p: &crate::config::PathConfig) -> TrainerStatus {
    let active = mods::mods_dir(p).join(DLL);
    let mut st = TrainerStatus { active: active.is_file(), disabled: disabled_copies(p), ..Default::default() };
    let file = if st.active { Some(active) } else { st.disabled.last().cloned() };
    st.sha = file.as_deref().and_then(sha_file_cached);
    let rec = load_state();
    if !rec.tag.is_empty() && st.sha.as_deref() == Some(rec.sha256.as_str()) {
        st.installed_tag = Some(rec.tag);
    }
    st
}

/// Is the installed file the newest release? `None` when it cannot be told.
pub fn is_latest(st: &TrainerStatus, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    let sha = st.sha.as_deref()?;
    if let Some(want) = latest.sha256.as_deref() {
        return Some(sha == want);
    }
    st.installed_tag.as_deref().map(|t| t == latest.tag)
}

// ---------------------------------------------------------------------------------------------
// Install / update / remove / enable
// ---------------------------------------------------------------------------------------------

fn guard_game(exe_name: &str) -> Result<(), String> {
    if crate::patch::process_running(exe_name) {
        return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    Ok(())
}

fn download(rel: &Release, dest: &Path) -> Result<String, String> {
    if !is_official_url(&rel.url) {
        return Err(tr("worldsmith.dll indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let resp = agent.get(&rel.url).call().map_err(|e| tf!("worldsmith.dll indirilemedi: {0}", e))?;
    let mut reader = resp.into_reader().take(MAX_DLL + 1);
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
    if !(MIN_DLL..=MAX_DLL).contains(&total) || (rel.size > 0 && total != rel.size) {
        let _ = fs::remove_file(dest);
        return Err(tf!("İndirilen worldsmith.dll beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
    }
    let got = hex::encode(h.finalize());
    if !is_pe(dest) {
        let _ = fs::remove_file(dest);
        return Err(tr("İndirilen dosya bir Windows DLL'i değil.").to_string());
    }
    if let Some(want) = rel.sha256.as_deref() {
        if got != want {
            let _ = fs::remove_file(dest);
            return Err(tr("worldsmith.dll SHA-256 doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string());
        }
    }
    Ok(got)
}

fn is_pe(p: &Path) -> bool {
    let mut b = [0u8; 2];
    File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"MZ"
}

fn move_to_disabled(p: &crate::config::PathConfig, from: &Path, rep: &mut InstallReport) -> Result<PathBuf, String> {
    let to = free_disabled_path(p);
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    fs::rename(from, &to).map_err(|e| tf!("{0} taşınamadı (oyun açık olabilir): {1}", DLL, e))?;
    rep.lines.push((false, tf!("Eski {0} -> mods\\disabled\\{1} (silinmedi).", DLL, to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())));
    Ok(to)
}

/// Download the release, verify it, and put it in `mods\worldsmith.dll`. An older active copy is
/// moved to `mods\disabled\` first; a copy that is already the same file is left alone.
pub fn install(p: &crate::config::PathConfig, rel: &Release, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let mods_dir = mods::mods_dir(p);
    let target = mods_dir.join(DLL);
    let tmp = mods_dir.join("worldsmith.dll.larp-download");
    if let Err(e) = fs::create_dir_all(&mods_dir) {
        rep.lines.push((true, tf!("{0} oluşturulamadı: {1}", mods_dir.display(), e)));
        rep.ok = false;
        return rep;
    }
    rep.lines.push((false, tf!("World Smith Trainer {0} indiriliyor...", rel.tag)));
    let sha = match download(rel, &tmp) {
        Ok(s) => s,
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    };
    rep.lines.push((
        false,
        if rel.sha256.is_some() {
            tf!("SHA-256 doğrulandı ({0}…).", &sha[..12])
        } else {
            tf!("GitHub bu dosya için SHA-256 vermedi; yalnızca boyut denetlendi ({0}…).", &sha[..12])
        },
    ));
    if let Err(e) = guard_game(exe_name) {
        let _ = fs::remove_file(&tmp);
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    if target.is_file() && sha_file(&target).as_deref() == Some(sha.as_str()) {
        let _ = fs::remove_file(&tmp);
        save_state(&State { tag: rel.tag.clone(), sha256: sha });
        rep.lines.push((false, tf!("mods\\{0} zaten bu sürüm ({1}); dokunulmadı.", DLL, rel.tag)));
        return rep;
    }
    if target.is_file() {
        if let Err(e) = move_to_disabled(p, &target, &mut rep) {
            let _ = fs::remove_file(&tmp);
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    }
    if let Err(e) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        rep.lines.push((true, tf!("{0} yerine konamadı: {1}", DLL, e)));
        rep.ok = false;
        return rep;
    }
    save_state(&State { tag: rel.tag.clone(), sha256: sha });
    rep.changed = true;
    rep.lines.push((false, tf!("mods\\{0} kuruldu ({1}). Oyunu başlatın ve F8'e basın.", DLL, rel.tag)));
    rep
}

/// "Kaldır": move the active trainer to `mods\disabled\`. Nothing is deleted.
pub fn disable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let active = mods::mods_dir(p).join(DLL);
    if !active.is_file() {
        rep.lines.push((false, tf!("mods\\{0} yok.", DLL)));
        return rep;
    }
    match move_to_disabled(p, &active, &mut rep) {
        Ok(_) => {
            rep.changed = true;
            rep.lines.push((false, tr("Trainer devre dışı: oyun onu artık yüklemez. Etkinleştir ile geri gelir.").to_string()));
        }
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
        }
    }
    rep
}

/// Move the newest disabled copy back to `mods\worldsmith.dll` (only if none is active).
pub fn enable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let active = mods::mods_dir(p).join(DLL);
    if active.exists() {
        rep.lines.push((true, tf!("mods\\{0} zaten var; üzerine yazılmadı.", DLL)));
        rep.ok = false;
        return rep;
    }
    let Some(from) = disabled_copies(p).pop() else {
        rep.lines.push((false, tr("Devre dışı trainer yok.").to_string()));
        return rep;
    };
    match fs::rename(&from, &active) {
        Ok(()) => {
            rep.changed = true;
            rep.lines.push((false, tf!("mods\\{0} yeniden etkin.", DLL)));
        }
        Err(e) => {
            rep.lines.push((true, tf!("{0} taşınamadı: {1}", DLL, e)));
            rep.ok = false;
        }
    }
    rep
}

// ---------------------------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------------------------

enum Msg {
    Latest(Result<Release, String>),
    Done(InstallReport),
}

#[derive(Default)]
pub struct TrainerUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: TrainerStatus,
    last_check: Option<Instant>,
    checked_once: bool,
    status_at: Option<Instant>,
    status_job: crate::bgstatus::Pending<TrainerStatus>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl TrainerUi {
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

impl PartialEq for TrainerStatus {
    fn eq(&self, o: &Self) -> bool {
        self.active == o.active && self.disabled == o.disabled && self.sha == o.sha && self.installed_tag == o.installed_tag
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-trainer-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        d
    }

    fn paths(root: &Path) -> crate::config::PathConfig {
        let mut p = crate::config::PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    #[test]
    fn release_json_gives_dll_digest() {
        let body = r#"{"tag_name":"v2026.12.06","assets":[
          {"name":"Install.cmd","browser_download_url":"https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/releases/download/v2026.12.06/Install.cmd","size":2552},
          {"name":"worldsmith.dll","browser_download_url":"https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/releases/download/v2026.12.06/worldsmith.dll","size":7007232,"digest":"sha256:22CF7837A63690CD15A98936A4F34E43F55D41F9A28CA60094A5812E5CA3777C"}]}"#;
        let r = parse_release(body).unwrap();
        assert_eq!(r.tag, "v2026.12.06");
        assert_eq!(r.size, 7007232);
        assert_eq!(r.sha256.as_deref(), Some("22cf7837a63690cd15a98936a4f34e43f55d41f9a28ca60094a5812e5ca3777c"));
    }

    #[test]
    fn unofficial_download_url_is_refused() {
        let body = r#"{"tag_name":"x","assets":[{"name":"worldsmith.dll","browser_download_url":"https://evil.example/worldsmith.dll","size":1}]}"#;
        assert!(parse_release(body).is_err());
        assert!(!is_official_url("https://git.gtahub.st/other/WorldSmithTrainerVI/releases/download/x/worldsmith.dll"));
        assert!(is_official_url("https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/releases/download/x/worldsmith.dll"));
        assert!(!is_official_url("https://github.com/worldsmithh/WorldSmithTrainerVI/releases/download/x/worldsmith.dll"));
    }

    #[test]
    fn disable_moves_and_enable_restores_without_deleting() {
        let root = tmp("toggle");
        let p = paths(&root);
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods").join(DLL), b"MZtrainer").unwrap();
        let r = disable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed, "{:?}", r.lines);
        assert!(!root.join("mods").join(DLL).exists());
        assert!(root.join("mods").join("disabled").join(DLL).is_file());
        let st = status(&p);
        assert!(!st.active && st.disabled.len() == 1);
        let r = enable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed);
        assert!(root.join("mods").join(DLL).is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn second_disabled_copy_gets_its_own_name() {
        let root = tmp("names");
        let p = paths(&root);
        fs::create_dir_all(root.join("mods").join("disabled")).unwrap();
        fs::write(root.join("mods").join("disabled").join(DLL), b"old").unwrap();
        fs::write(root.join("mods").join(DLL), b"new").unwrap();
        assert!(disable(&p, "no-such-game.exe").ok);
        assert_eq!(fs::read(root.join("mods").join("disabled").join(DLL)).unwrap(), b"old");
        assert_eq!(status(&p).disabled.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn latest_check_uses_digest_then_tag() {
        let st = TrainerStatus { active: true, sha: Some("aa".into()), ..Default::default() };
        let rel = Release { tag: "v2".into(), url: String::new(), size: 0, sha256: Some("aa".into()) };
        assert_eq!(is_latest(&st, Some(&rel)), Some(true));
        let rel2 = Release { sha256: Some("bb".into()), ..rel.clone() };
        assert_eq!(is_latest(&st, Some(&rel2)), Some(false));
        assert_eq!(is_latest(&st, None), None);
    }
}
