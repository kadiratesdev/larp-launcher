//! Self-update from the GitHub releases of kadiratesdev/larp-launcher.
//!
//! Flow (all in a background thread, never blocking the UI):
//! `releases/latest` (shared ETag/auth/back-off client) -> compare semver with this build ->
//! download `Larp-Launcher.exe` next to the running exe -> verify SHA-256 (release asset
//! `Larp-Launcher.exe.sha256`, else a SHA-256 in the release notes, else refuse) ->
//! when idle: rename the running exe to `.old`, move the new one in, relaunch, exit.

use crate::github::{self, GhError, GhRelease};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

pub const SELF_REPO: &str = "kadiratesdev/larp-launcher";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE_ASSET: &str = "Larp-Launcher.exe";
const SHA_ASSET: &str = "Larp-Launcher.exe.sha256";

#[derive(Clone, Debug)]
pub struct ReadyUpdate {
    pub path: PathBuf,
    pub tag: String,
    pub release_url: String,
    /// Installing an older version than the running one (turns auto-update off when applied).
    pub rollback: bool,
}

#[derive(Clone, Debug)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Downloading(u32),
    /// Verified and waiting for the app to be idle.
    Ready(ReadyUpdate),
    Applying(ReadyUpdate, Instant),
    Failed(String),
}

enum Msg {
    UpToDate { release_url: Option<String> },
    Progress(u32),
    Ready(ReadyUpdate),
    Failed(String),
}

pub struct UpdateState {
    pub phase: UpdatePhase,
    pub manual: bool,
    pub latest_tag: Option<String>,
    pub release_url: Option<String>,
    rx: Option<Receiver<Msg>>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self { phase: UpdatePhase::Idle, manual: false, latest_tag: None, release_url: None, rx: None }
    }
}

impl UpdateState {
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            UpdatePhase::Checking | UpdatePhase::Downloading(_) | UpdatePhase::Applying(..)
        ) || matches!(self.phase, UpdatePhase::Ready(_))
    }

    pub fn start(&mut self, token: String, manual: bool) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.manual = manual;
        self.phase = UpdatePhase::Checking;
        thread::spawn(move || {
            let r = run_update_job(&token, manual, &tx);
            if let Err(e) = r {
                log(&format!("update failed: {e}"));
                let _ = tx.send(Msg::Failed(e));
            }
        });
    }

    /// Install a specific release (switch / roll back). `rel` comes from the releases list.
    pub fn start_install(&mut self, rel: GhRelease) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.manual = true;
        self.phase = UpdatePhase::Checking;
        thread::spawn(move || {
            let r = download_release(&rel, &tx);
            if let Err(e) = r {
                log(&format!("install {} failed: {e}", rel.tag_name));
                let _ = tx.send(Msg::Failed(e));
            }
        });
    }

    /// Drain worker messages. Returns true when something changed.
    pub fn poll(&mut self) {
        let Some(ref rx) = self.rx else { return };
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::UpToDate { release_url } => {
                    self.phase = UpdatePhase::UpToDate;
                    if release_url.is_some() {
                        self.release_url = release_url;
                    }
                }
                Msg::Progress(p) => self.phase = UpdatePhase::Downloading(p),
                Msg::Ready(r) => {
                    self.latest_tag = Some(r.tag.clone());
                    self.release_url = Some(r.release_url.clone());
                    self.phase = UpdatePhase::Ready(r);
                }
                Msg::Failed(e) => self.phase = UpdatePhase::Failed(e),
            }
        }
    }
}

pub fn log_path() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Larp-Launcher").join("update.log")
}

fn log(line: &str) {
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

pub fn parse_ver(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|p| p.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(tag: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_ver(tag), parse_ver(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn exe_path() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".old");
    exe.with_file_name(name)
}

/// Remove a leftover `.old` from a previous update (called on every startup).
pub fn cleanup_old() {
    if let Ok(exe) = exe_path() {
        let old = old_path(&exe);
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
        let mut new_name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        new_name.push(".new.part");
        let part = exe.with_file_name(new_name);
        if part.exists() {
            let _ = std::fs::remove_file(part);
        }
    }
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(60))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (updater)"))
        .build()
}

fn find_hex64(text: &str, prefer_exe: bool) -> Option<String> {
    let mut fallback: Option<String> = None;
    for line in text.lines() {
        let l = line.to_ascii_lowercase();
        for tok in line.split(|c: char| !c.is_ascii_hexdigit()) {
            if tok.len() == 64 {
                let hit = tok.to_ascii_lowercase();
                if prefer_exe && l.contains("exe") && !l.contains("zip") {
                    return Some(hit);
                }
                if fallback.is_none() && !(prefer_exe && l.contains("zip")) {
                    fallback = Some(hit);
                }
            }
        }
    }
    fallback
}

/// The SHA-256 GitHub itself computed for the exe asset (digest = "sha256:<hex>").
fn exe_asset_digest(rel: &GhRelease) -> Option<String> {
    let a = rel.assets.iter().find(|a| a.name.eq_ignore_ascii_case(EXE_ASSET))?;
    let d = a.digest.as_deref()?.trim();
    let hex = d.strip_prefix("sha256:").or_else(|| d.strip_prefix("SHA256:"))?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
}

/// Where the expected hash comes from, in order: the .sha256 asset, GitHub's own digest of the
/// exe asset, a SHA-256 in the release notes. A .sha256 asset that cannot be downloaded no longer
/// fails the update by itself when one of the other sources has the hash.
fn pick_expected_sha(rel: &GhRelease, sha_asset_text: Option<&str>) -> Result<String, String> {
    if let Some(h) = sha_asset_text.and_then(|t| find_hex64(t, false)) {
        return Ok(h);
    }
    if let Some(h) = exe_asset_digest(rel) {
        return Ok(h);
    }
    if let Some(h) = rel.body.as_deref().and_then(|b| find_hex64(b, true)) {
        return Ok(h);
    }
    Err("no SHA-256 published for this release; refusing to update".to_string())
}

fn expected_sha(rel: &GhRelease) -> Result<String, String> {
    let txt = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(SHA_ASSET))
        .and_then(|a| http_agent().get(&a.browser_download_url).call().ok())
        .and_then(|r| r.into_string().ok());
    pick_expected_sha(rel, txt.as_deref())
}

fn run_update_job(token: &str, manual: bool, tx: &mpsc::Sender<Msg>) -> Result<(), String> {
    let max_age = if manual { 0 } else { 300 };
    let rel = github::fetch_latest_release(SELF_REPO, token, max_age).map_err(|e| match e {
        GhError::Offline => "offline".to_string(),
        other => other.message(),
    })?;
    if !is_newer(&rel.tag_name, CURRENT_VERSION) {
        let _ = tx.send(Msg::UpToDate { release_url: rel.html_url.clone() });
        return Ok(());
    }
    download_release(&rel, tx)
}

/// Why a release cannot be installed from inside the launcher (None = installable).
pub fn not_installable_reason(rel: &GhRelease) -> Option<&'static str> {
    if !rel.assets.iter().any(|a| a.name.eq_ignore_ascii_case(EXE_ASSET)) {
        return Some("no-exe");
    }
    let has_sha_asset = rel.assets.iter().any(|a| a.name.eq_ignore_ascii_case(SHA_ASSET));
    let has_body_sha = rel.body.as_deref().and_then(|b| find_hex64(b, true)).is_some();
    if !has_sha_asset && !has_body_sha && exe_asset_digest(rel).is_none() {
        return Some("no-sha");
    }
    None
}

fn download_release(rel: &GhRelease, tx: &mpsc::Sender<Msg>) -> Result<(), String> {
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(EXE_ASSET))
        .ok_or_else(|| format!("release {} has no {EXE_ASSET} asset", rel.tag_name))?;
    let expected = expected_sha(rel)?;
    let rollback = !is_newer(&rel.tag_name, CURRENT_VERSION);
    log(&format!("install {} -> {}: downloading {}", CURRENT_VERSION, rel.tag_name, asset.browser_download_url));

    let exe = exe_path()?;
    let mut part_name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    part_name.push(".new.part");
    let part = exe.with_file_name(part_name);
    let mut final_name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    final_name.push(".new");
    let new_path = exe.with_file_name(final_name);

    let resp = http_agent()
        .get(&asset.browser_download_url)
        .call()
        .map_err(|e| e.to_string())?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done: u64 = 0;
    let mut last_pct = 101u32;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if total > 0 {
            let pct = (done * 100 / total) as u32;
            if pct != last_pct {
                last_pct = pct;
                let _ = tx.send(Msg::Progress(pct));
            }
        }
    }
    drop(file);
    let got = hex::encode(hasher.finalize());
    if !got.eq_ignore_ascii_case(&expected) || done < 1_000_000 {
        let _ = std::fs::remove_file(&part);
        return Err(format!("SHA-256 mismatch (expected {expected}, got {got})"));
    }
    let _ = std::fs::remove_file(&new_path);
    std::fs::rename(&part, &new_path).map_err(|e| e.to_string())?;
    log("update downloaded and verified");
    let _ = tx.send(Msg::Ready(ReadyUpdate {
        path: new_path,
        tag: rel.tag_name.clone(),
        release_url: rel.html_url.clone().unwrap_or_default(),
        rollback,
    }));
    Ok(())
}

/// Swap the exe, relaunch with the same arguments and exit. On failure the old exe is kept.
pub fn apply_and_relaunch(ready: &ReadyUpdate) -> Result<(), String> {
    let exe = exe_path()?;
    let old = old_path(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("rename running exe: {e}"))?;
    if let Err(e) = std::fs::rename(&ready.path, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("move new exe: {e}"));
    }
    log(&format!("swapped exe -> {}, relaunching", ready.tag));
    let args: Vec<String> = std::env::args().skip(1).collect();
    match std::process::Command::new(&exe).args(&args).spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => {
            // Roll back so the user keeps a working launcher.
            let _ = std::fs::rename(&exe, &ready.path);
            let _ = std::fs::rename(&old, &exe);
            Err(format!("relaunch: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "62123a282ffbbff743435af6a837859cf282775701b4f4341e92d7c2d11a2c26";

    fn rel(json_assets: &str, body: &str) -> GhRelease {
        serde_json::from_str(&format!(
            r#"{{"tag_name":"v9.9.9","name":null,"published_at":null,"html_url":null,"body":{},"assets":{}}}"#,
            serde_json::to_string(body).unwrap(),
            json_assets
        ))
        .unwrap()
    }

    fn exe_asset(digest: Option<&str>) -> String {
        match digest {
            Some(d) => format!(r#"{{"name":"Larp-Launcher.exe","browser_download_url":"https://x/e","size":1,"digest":"{d}"}}"#),
            None => r#"{"name":"Larp-Launcher.exe","browser_download_url":"https://x/e","size":1}"#.to_string(),
        }
    }

    #[test]
    fn sha256_asset_formats_are_all_read() {
        let r = rel(&format!("[{}]", exe_asset(None)), "");
        for txt in [
            format!("{H}  Larp-Launcher.exe\n"),
            format!("{H} *Larp-Launcher.exe\r\n"),
            format!("{}\n", H.to_ascii_uppercase()),
            format!("{H}"),
        ] {
            assert_eq!(pick_expected_sha(&r, Some(&txt)).unwrap(), H);
        }
    }

    #[test]
    fn release_without_sha_asset_uses_github_digest_then_body() {
        // v1.16.3 shipped only the exe: GitHub's own digest of that asset is enough.
        let r = rel(&format!("[{}]", exe_asset(Some(&format!("sha256:{H}")))), "# v9.9.9");
        assert_eq!(pick_expected_sha(&r, None).unwrap(), H);
        assert!(not_installable_reason(&r).is_none());

        let r = rel(&format!("[{}]", exe_asset(None)), &format!("notes\nLarp-Launcher.exe SHA-256: {H}"));
        assert_eq!(pick_expected_sha(&r, None).unwrap(), H);
        assert!(not_installable_reason(&r).is_none());
    }

    #[test]
    fn unreadable_sha_asset_falls_back_and_nothing_published_is_refused() {
        let r = rel(&format!("[{}]", exe_asset(Some(&format!("sha256:{H}")))), "");
        assert_eq!(pick_expected_sha(&r, Some("not a hash")).unwrap(), H);

        let r = rel(&format!("[{}]", exe_asset(None)), "no hash here");
        assert!(pick_expected_sha(&r, None).is_err());
        assert_eq!(not_installable_reason(&r), Some("no-sha"));
        let r = rel(&format!("[{}]", exe_asset(Some("sha1:abcd"))), "");
        assert!(pick_expected_sha(&r, None).is_err());
    }
}
