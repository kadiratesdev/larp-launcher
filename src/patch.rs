//! Shared helpers for the launcher: SHA-256 cache, game-process check, launch-time record
//! and the source compatibility check (larpcity/larp#1751) shown on the Build tab.

use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PATCH_DLL: &str = "winmm.dll";
pub const PR_URL: &str = "https://github.com/larpcity/larp/pull/1751";
/// Merge commit of larpcity/larp#1751 (host_name::apply before menu_choices).
pub const FIX_COMMIT: &str = "bf53ca5d0a249dcb73e5353830d1493288cc82ad";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFix {
    /// `host_name::apply` runs before `menu_choices`, or FIX_COMMIT is an ancestor of HEAD.
    Present,
    /// The source is readable and the call order is still the old one.
    Missing,
    /// No source, unreadable main.rs, or git objects are incomplete — do not scare the user.
    Unknown,
}

fn strip_rust_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut block = false;
    let mut string = false;
    while i < b.len() {
        if block {
            if b[i] == b'*' && i + 1 < b.len() && b[i + 1] == b'/' {
                block = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if string {
            if b[i] == b'\\' && i + 1 < b.len() {
                out.push(b[i] as char);
                out.push(b[i + 1] as char);
                i += 2;
                continue;
            }
            if b[i] == b'"' {
                string = false;
            }
            out.push(b[i] as char);
            i += 1;
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            block = true;
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            string = true;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// `Some(true)` if apply is before menu_choices(, `Some(false)` if the old order remains, `None` if this is not the larp main.
pub fn fix_in_main_src(src: &str) -> Option<bool> {
    let code = strip_rust_comments(src);
    let apply = code.find("host_name::apply");
    let menu = code.find("menu_choices(");
    match (apply, menu) {
        (Some(a), Some(m)) => Some(a < m),
        (Some(_), None) => Some(true),
        (None, Some(_)) => Some(false),
        (None, None) => None,
    }
}

fn find_larp_main(source_dir: &Path) -> Option<PathBuf> {
    for rel in ["apps/larp/src/main.rs", "src/main.rs"] {
        let p = source_dir.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn git_has_fix_commit(source_dir: &Path) -> Option<bool> {
    if !source_dir.join(".git").exists() {
        return None;
    }
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(source_dir)
        .args(["merge-base", "--is-ancestor", FIX_COMMIT, "HEAD"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.status() {
        Ok(s) if s.success() => Some(true),
        Ok(s) if s.code() == Some(1) => Some(false),
        _ => None,
    }
}

/// Read-only: never fetches, never writes. Cheap (one small file and maybe one git query).
pub fn detect_source_fix(source_dir: &Path) -> SourceFix {
    if source_dir.as_os_str().is_empty() || !source_dir.is_dir() {
        return SourceFix::Unknown;
    }
    let from_text = find_larp_main(source_dir)
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| fix_in_main_src(&s));
    if from_text == Some(true) {
        return SourceFix::Present;
    }
    if git_has_fix_commit(source_dir) == Some(true) {
        return SourceFix::Present;
    }
    match from_text {
        Some(false) => SourceFix::Missing,
        None => SourceFix::Unknown,
        Some(true) => SourceFix::Present,
    }
}

/// MFG Unlocker's `winmm.dll` is ~15 MB; the Turkish patch proxy is small.
pub const MFG_DLL_MIN_SIZE: u64 = 5 * 1024 * 1024;
/// SHA-256 of the old proxy `winmm.dll`: a big winmm.dll with this hash is not MFG Unlocker.
pub const KNOWN_DLL_SHA: &str = "cf5a3285106a9860cdb0504ad7cd51364f530bc06182550d599c6011be156f4d";
const STATE_FILE: &str = "patch-state.json";

// ---------------------------------------------------------------------------------------------
// Hashing helpers
// ---------------------------------------------------------------------------------------------

type HashCache = Mutex<HashMap<PathBuf, (u64, Option<SystemTime>, String)>>;

fn hash_cache() -> &'static HashCache {
    static C: OnceLock<HashCache> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// SHA-256 of a file (lowercase hex). Cached by (size, mtime) so rescans stay cheap.
pub fn sha_file(path: &Path) -> io::Result<String> {
    let meta = fs::metadata(path)?;
    let key = (meta.len(), meta.modified().ok());
    if let Ok(c) = hash_cache().lock() {
        if let Some((s, m, h)) = c.get(path) {
            if *s == key.0 && *m == key.1 {
                return Ok(h.clone());
            }
        }
    }
    let mut f = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let hex = hex::encode(h.finalize());
    if let Ok(mut c) = hash_cache().lock() {
        c.insert(path.to_path_buf(), (key.0, key.1, hex.clone()));
    }
    Ok(hex)
}

// ---------------------------------------------------------------------------------------------
// State (installed-by-us record + last launch)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledFile {
    pub name: String,
    pub sha256: String,
    /// Backup of the file we replaced, if there was one.
    pub backup: Option<String>,
    pub installed_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PatchState {
    pub installed: Vec<InstalledFile>,
    pub last_launch_ms: Option<u64>,
}

pub fn state_dir() -> PathBuf {
    crate::config::LauncherConfig::config_file_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn load_state(dir: &Path) -> PatchState {
    fs::read_to_string(dir.join(STATE_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(dir: &Path, st: &PatchState) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| tf!("Yama durumu kaydedilemedi: {0}", e))?;
    let json = serde_json::to_string_pretty(st).map_err(|e| tf!("Yama durumu kaydedilemedi: {0}", e))?;
    fs::write(dir.join(STATE_FILE), json).map_err(|e| tf!("Yama durumu kaydedilemedi: {0}", e))
}

fn ms_of(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Remember when the game was last started from the launcher (used by Verify).
pub fn record_launch(dir: &Path) {
    let mut st = load_state(dir);
    st.last_launch_ms = Some(ms_of(SystemTime::now()));
    let _ = save_state(dir, &st);
}

/// Is a process with this image name running (the game)?
pub fn process_running(exe_name: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let name = exe_name.trim();
        if name.is_empty() {
            return false;
        }
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {name}"), "/NH", "/FO", "CSV"])
            .creation_flags(0x0800_0000)
            .output();
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout)
                .to_lowercase()
                .contains(&format!("\"{}\"", name.to_lowercase())),
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = exe_name;
        false
    }
}

/// Like process_running, for the render path: never starts tasklist on the UI thread. The answer is at
/// most a couple of seconds old and is refreshed on a worker thread. Action guards use the exact one.
pub fn process_running_cached(exe_name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    type Cache = Mutex<HashMap<String, (Instant, bool, bool)>>;
    static C: OnceLock<Cache> = OnceLock::new();
    let cache = C.get_or_init(|| Mutex::new(HashMap::new()));
    let key = exe_name.trim().to_ascii_lowercase();
    if key.is_empty() {
        return false;
    }
    let mut start = false;
    let out = {
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        match c.get_mut(&key) {
            Some(e) => {
                if e.0.elapsed() > Duration::from_secs(2) && !e.2 {
                    e.2 = true;
                    start = true;
                }
                e.1
            }
            None => {
                c.insert(key.clone(), (Instant::now(), false, true));
                start = true;
                false
            }
        }
    };
    if start {
        let name = exe_name.trim().to_string();
        crate::bgstatus::spawn_tracked(move || {
            let v = process_running(&name);
            let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
            c.insert(key, (Instant::now(), v, false));
        });
    }
    out
}

pub struct PatchUi {
    pub source_fix: SourceFix,
    source_fix_dir: String,
}

impl PatchUi {
    pub fn new() -> Self {
        PatchUi { source_fix: SourceFix::Unknown, source_fix_dir: String::new() }
    }

    pub fn ensure_source_fix(&mut self, source_dir: PathBuf) {
        let key = source_dir.to_string_lossy().to_string();
        if self.source_fix_dir != key {
            self.source_fix_dir = key;
            self.source_fix = detect_source_fix(&source_dir);
        }
    }
}

impl Default for PatchUi {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
