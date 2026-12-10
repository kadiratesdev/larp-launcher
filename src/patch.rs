//! Turkish patch (Sirius Çeviri) installer.
//!
//! The launcher never ships the patch. The user picks the official zip (or a folder / the two
//! loose files) and this module copies exactly two payload files, `winmm.dll` and
//! `siriusceviri.com.bin`, into `<larp_dir>\bin\`. Everything else in the archive is ignored.
//!
//! Safety rules:
//! * the caller blocks install/remove while the game or a build runs; here we also look for the
//!   game process by name,
//! * `bin\mfg\winmm.dll` (MFG Unlocker) is never touched,
//! * identical files are left alone, different ones are backed up to `bin\patch-backup\<ts>\`,
//! * writes go through `<name>.larp-tmp` and a rename,
//! * remove only deletes files that match a known package hash or one we recorded when installing.

use crate::i18n::tr;
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const PATCH_DLL: &str = "winmm.dll";
pub const PATCH_BIN: &str = "siriusceviri.com.bin";
pub const PATCH_FILES: [&str; 2] = [PATCH_DLL, PATCH_BIN];
pub const LOG_NAME: &str = "tr_yama.log";
pub const BACKUP_DIR: &str = "patch-backup";
#[cfg(test)]
pub const OFFICIAL_ZIP_NAME: &str = "GTA6_Turkce_Yama_PC_SiriusCeviri_2026-11-28.zip";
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

/// SHA-256 of the two payload files of the official 2026-11-28 package (lowercase hex).
pub const KNOWN_DLL_SHA: &str = "cf5a3285106a9860cdb0504ad7cd51364f530bc06182550d599c6011be156f4d";
pub const KNOWN_BIN_SHA: &str = "be18c3b3ac01ad87593071442fc3dbdfb5a0cb2e4333c9dacda36c4bb590cab1";
/// MFG Unlocker's `winmm.dll` is ~15 MB; the patch proxy is ~260 KB.
pub const MFG_DLL_MIN_SIZE: u64 = 5 * 1024 * 1024;
const MAX_ENTRY_BYTES: u64 = 1 << 30;
const STATE_FILE: &str = "patch-state.json";

fn known_sha(name: &str) -> &'static str {
    if name == PATCH_DLL { KNOWN_DLL_SHA } else { KNOWN_BIN_SHA }
}

// ---------------------------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Err,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub level: Level,
    pub text: String,
}

fn ln(level: Level, text: impl Into<String>) -> Line {
    Line { level, text: text.into() }
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub lines: Vec<Line>,
    pub ok: bool,
    /// Files were written (or restored/removed).
    pub changed: bool,
}

impl Outcome {
    fn fail(text: impl Into<String>) -> Self {
        Outcome { lines: vec![ln(Level::Err, text)], ok: false, changed: false }
    }
}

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

fn short(sha: &str) -> String {
    sha.chars().take(12).collect()
}

fn mb(size: u64) -> String {
    format!("{:.1}", size as f64 / 1_048_576.0)
}

// ---------------------------------------------------------------------------------------------
// Patch source: zip / folder / loose files
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum Source {
    Zip(PathBuf),
    Dir(PathBuf),
    Files { dll: PathBuf, bin: PathBuf },
}

fn file_name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

impl Source {
    /// Short label without directories (kept free of personal paths on purpose).
    pub fn label(&self) -> String {
        match self {
            Source::Zip(p) => file_name_of(p),
            Source::Dir(p) => format!("{}\\", file_name_of(p)),
            Source::Files { dll, bin } => format!("{} + {}", file_name_of(dll), file_name_of(bin)),
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self {
            Source::Zip(_) => tr("zip"),
            Source::Dir(_) => tr("klasör"),
            Source::Files { .. } => tr("dosyalar"),
        }
    }

    /// Interpret what the file dialog returned.
    pub fn from_picked(paths: &[PathBuf]) -> Result<Source, String> {
        match paths {
            [] => Err(tr("Hiçbir şey seçilmedi.").to_string()),
            [one] if one.is_dir() => Ok(Source::Dir(one.clone())),
            [one] if one.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) => {
                Ok(Source::Zip(one.clone()))
            }
            _ => {
                let mut dll = None;
                let mut bin = None;
                for p in paths {
                    let n = file_name_of(p).to_lowercase();
                    if n == PATCH_DLL {
                        dll = Some(p.clone());
                    } else if n == PATCH_BIN {
                        bin = Some(p.clone());
                    }
                }
                // One loose file picked: its sibling must sit next to it.
                if let (Some(d), None) = (&dll, &bin) {
                    let sib = d.with_file_name(PATCH_BIN);
                    if sib.is_file() {
                        bin = Some(sib);
                    }
                }
                if let (None, Some(b)) = (&dll, &bin) {
                    let sib = b.with_file_name(PATCH_DLL);
                    if sib.is_file() {
                        dll = Some(sib);
                    }
                }
                match (dll, bin) {
                    (Some(dll), Some(bin)) => Ok(Source::Files { dll, bin }),
                    _ => Err(tf!(
                        "Bir zip, bir klasör ya da {0} ile {1} dosyalarını seçin.",
                        PATCH_DLL,
                        PATCH_BIN
                    )),
                }
            }
        }
    }

    /// Stream one payload file through `sink`; returns the number of bytes read.
    fn stream(&self, name: &str, sink: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> Result<u64, String> {
        match self {
            Source::Zip(p) => {
                let f = File::open(p).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
                let mut ar = zip::ZipArchive::new(BufReader::new(f))
                    .map_err(|e| tf!("Zip okunamadı: {0}", e))?;
                let mut hit = None;
                for i in 0..ar.len() {
                    let e = ar.by_index_raw(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
                    if e.is_dir() {
                        continue;
                    }
                    let base = e.name().rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
                    if base == name {
                        if hit.is_some() {
                            return Err(tf!("Zip içinde birden fazla {0} var.", name));
                        }
                        hit = Some(i);
                    }
                }
                let idx = hit.ok_or_else(|| tf!("Zip içinde {0} yok.", name))?;
                let entry = ar.by_index(idx).map_err(|e| tf!("{0} okunamadı: {1}", name, e))?;
                copy_limited(entry, sink, name)
            }
            Source::Dir(d) => copy_limited(
                File::open(d.join(name)).map_err(|_| tf!("Klasörde {0} yok.", name))?,
                sink,
                name,
            ),
            Source::Files { dll, bin } => {
                let p = if name == PATCH_DLL { dll } else { bin };
                copy_limited(File::open(p).map_err(|e| tf!("{0} açılamadı: {1}", name, e))?, sink, name)
            }
        }
    }
}

fn copy_limited(r: impl Read, sink: &mut dyn FnMut(&[u8]) -> io::Result<()>, name: &str) -> Result<u64, String> {
    let mut r = r.take(MAX_ENTRY_BYTES + 1);
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf).map_err(|e| tf!("{0} okunamadı: {1}", name, e))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_ENTRY_BYTES {
            return Err(tf!("{0} beklenenden çok büyük.", name));
        }
        sink(&buf[..n]).map_err(|e| tf!("{0} yazılamadı: {1}", name, e))?;
    }
    Ok(total)
}

/// What the picked source contains.
#[derive(Clone, Debug)]
pub struct Payload {
    pub dll_sha: String,
    pub dll_size: u64,
    pub bin_sha: String,
    pub bin_size: u64,
}

impl Payload {
    pub fn official(&self) -> bool {
        self.dll_sha == KNOWN_DLL_SHA && self.bin_sha == KNOWN_BIN_SHA
    }
}

fn hash_entry(src: &Source, name: &str) -> Result<(String, u64), String> {
    let mut h = Sha256::new();
    let n = src.stream(name, &mut |b| {
        h.update(b);
        Ok(())
    })?;
    Ok((hex::encode(h.finalize()), n))
}

/// Read both payload files from the source (streamed, nothing is extracted to disk).
pub fn inspect(src: &Source) -> Result<Payload, String> {
    let (dll_sha, dll_size) = hash_entry(src, PATCH_DLL)?;
    let (bin_sha, bin_size) = hash_entry(src, PATCH_BIN)?;
    if dll_size == 0 || bin_size == 0 {
        return Err(tr("Yama dosyalarından biri boş.").to_string());
    }
    if dll_sha != KNOWN_DLL_SHA && dll_size >= MFG_DLL_MIN_SIZE {
        return Err(tf!(
            "{0} {1} MB; bu yama değil, MFG Unlocker'a benziyor.",
            PATCH_DLL,
            mb(dll_size)
        ));
    }
    Ok(Payload { dll_sha, dll_size, bin_sha, bin_size })
}

/// Look for the official zip in a folder (exact name first, then a similar name). Used by tests.
#[cfg(test)]
pub fn find_zip(dir: &Path) -> Option<PathBuf> {
    let exact = dir.join(OFFICIAL_ZIP_NAME);
    if exact.is_file() {
        return Some(exact);
    }
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for e in fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let looks = name.ends_with(".zip")
            && (name.starts_with("gta6_turkce_yama") || (name.contains("sirius") && name.contains("yama")));
        if !looks || !e.path().is_file() {
            continue;
        }
        let m = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        if best.as_ref().is_none_or(|(t, _)| m > *t) {
            best = Some((m, e.path()));
        }
    }
    best.map(|(_, p)| p)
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

// ---------------------------------------------------------------------------------------------
// Status of bin\
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct FileStatus {
    pub present: bool,
    pub size: u64,
    pub sha: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct DirStatus {
    pub bin_dir_ok: bool,
    pub dll: FileStatus,
    pub bin: FileStatus,
    pub log_mtime: Option<SystemTime>,
    pub backups: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NoBinDir,
    NotInstalled,
    Official,
    Custom,
    Partial,
    /// `bin\winmm.dll` is a ~15 MB DLL (MFG Unlocker), not the patch.
    MfgInPlace,
}

impl FileStatus {
    pub fn known(&self, name: &str) -> bool {
        self.sha.as_deref() == Some(known_sha(name))
    }
}

impl DirStatus {
    pub fn dll_is_mfg(&self) -> bool {
        self.dll.present && self.dll.size >= MFG_DLL_MIN_SIZE && !self.dll.known(PATCH_DLL)
    }

    pub fn kind(&self) -> Kind {
        if !self.bin_dir_ok {
            Kind::NoBinDir
        } else if self.dll_is_mfg() {
            Kind::MfgInPlace
        } else if !self.dll.present && !self.bin.present {
            Kind::NotInstalled
        } else if !self.dll.present || !self.bin.present {
            Kind::Partial
        } else if self.dll.known(PATCH_DLL) && self.bin.known(PATCH_BIN) {
            Kind::Official
        } else {
            Kind::Custom
        }
    }
}

fn file_status(path: &Path) -> FileStatus {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => FileStatus { present: true, size: m.len(), sha: sha_file(path).ok() },
        _ => FileStatus::default(),
    }
}

/// `<larp>\mods\` that does not exist yet but will be created on install.
fn is_new_mods_dir(dir: &Path) -> bool {
    file_name_of(dir).eq_ignore_ascii_case(crate::mods::MODS_DIR)
        && !dir.exists()
        && dir.parent().is_some_and(|p| p.join("bin").is_dir())
}

pub fn scan(bin_dir: &Path) -> DirStatus {
    if is_new_mods_dir(bin_dir) {
        return DirStatus { bin_dir_ok: true, ..Default::default() };
    }
    if !bin_dir.is_dir() {
        return DirStatus::default();
    }
    let backups = fs::read_dir(bin_dir.join(BACKUP_DIR))
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0);
    DirStatus {
        bin_dir_ok: true,
        dll: file_status(&bin_dir.join(PATCH_DLL)),
        bin: file_status(&bin_dir.join(PATCH_BIN)),
        log_mtime: fs::metadata(bin_dir.join(LOG_NAME)).and_then(|m| m.modified()).ok(),
        backups,
    }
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

/// `bin\winmm.dll` / `mods\winmm.dll`: the file as the user sees it.
fn at(dir: &Path, name: &str) -> String {
    format!("{}\\{}", file_name_of(dir), name)
}

fn guard_bin_dir(bin_dir: &Path) -> Result<(), String> {
    if file_name_of(bin_dir).eq_ignore_ascii_case("mfg") {
        return Err(tr("bin\\mfg klasörüne yama kurulmaz.").to_string());
    }
    // New installs go to <larp>\mods\ (larp's own mods loader), which may not exist yet.
    if file_name_of(bin_dir).eq_ignore_ascii_case(crate::mods::MODS_DIR)
        && bin_dir.parent().is_some_and(|p| p.join("bin").is_dir())
    {
        let _ = fs::create_dir_all(bin_dir);
    }
    if !bin_dir.is_dir() {
        return Err(tr("bin klasörü bulunamadı. Ayarlar > Dizinler bölümünden Larp klasörünü kontrol edin.").to_string());
    }
    Ok(())
}

fn timestamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn tmp_path(target: &Path) -> PathBuf {
    let mut n = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    n.push(".larp-tmp");
    target.with_file_name(n)
}

/// Copy `from` over `to` through a temp file + rename.
fn replace_with_file(from: &Path, to: &Path) -> Result<(), String> {
    let tmp = tmp_path(to);
    let res = fs::copy(from, &tmp)
        .map(|_| ())
        .and_then(|_| fs::rename(&tmp, to))
        .map_err(|e| tf!("{0} yazılamadı: {1}", file_name_of(to), e));
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// Stream a payload file into `target` via a temp file, verify its hash, then rename into place.
fn write_payload(src: &Source, name: &str, target: &Path, expect_sha: &str) -> Result<(), String> {
    let tmp = tmp_path(target);
    let res = (|| -> Result<(), String> {
        let mut out = File::create(&tmp).map_err(|e| tf!("{0} yazılamadı: {1}", name, e))?;
        let mut h = Sha256::new();
        src.stream(name, &mut |b| {
            h.update(b);
            out.write_all(b)
        })?;
        out.sync_all().map_err(|e| tf!("{0} yazılamadı: {1}", name, e))?;
        drop(out);
        if hex::encode(h.finalize()) != expect_sha {
            return Err(tf!("{0} kaynak okunurken değişti; kurulum iptal.", name));
        }
        fs::rename(&tmp, target).map_err(|e| tf!("{0} yerine konamadı (oyun açık olabilir): {1}", name, e))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

// ---------------------------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------------------------

pub fn install(src: &Source, bin_dir: &Path, state_dir: &Path, exe_name: &str) -> Outcome {
    if let Err(e) = guard_bin_dir(bin_dir) {
        return Outcome::fail(e);
    }
    if process_running(exe_name) {
        return Outcome::fail(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    let payload = match inspect(src) {
        Ok(p) => p,
        Err(e) => return Outcome::fail(tf!("Yama kaynağı okunamadı: {0}", e)),
    };

    let mut out = Outcome { ok: true, ..Default::default() };
    if !payload.official() {
        out.lines.push(ln(
            Level::Warn,
            tr("Paket bilinen resmî paketle eşleşmiyor; yine de kuruluyor. Yalnızca siriusceviri.com'dan indirdiğiniz dosyaları kullanın."),
        ));
    }

    let mut st = load_state(state_dir);
    let ts = timestamp();
    let backup_root = bin_dir.join(BACKUP_DIR).join(&ts);
    // (target, backup) for everything written, so a failure can roll back.
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let mut new_records: Vec<InstalledFile> = Vec::new();

    for name in PATCH_FILES {
        let want = if name == PATCH_DLL { &payload.dll_sha } else { &payload.bin_sha };
        let target = bin_dir.join(name);

        let mut backup: Option<PathBuf> = None;
        if target.is_file() {
            let have = match sha_file(&target) {
                Ok(h) => h,
                Err(e) => {
                    rollback(&done);
                    return Outcome::fail(tf!("{0} okunamadı: {1}", at(bin_dir, name), e));
                }
            };
            if &have == want {
                out.lines.push(ln(
                    Level::Info,
                    tf!("{0}: aynı dosya zaten kurulu, dokunulmadı.", at(bin_dir, name)),
                ));
                continue;
            }
            // Different content: keep a copy before replacing it.
            let size = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            let b = backup_root.join(name);
            if let Err(e) = fs::create_dir_all(&backup_root).and_then(|_| fs::copy(&target, &b).map(|_| ())) {
                rollback(&done);
                return Outcome::fail(tf!("{0} yedeklenemedi: {1}", at(bin_dir, name), e));
            }
            if name == PATCH_DLL && size >= MFG_DLL_MIN_SIZE && have != KNOWN_DLL_SHA {
                out.lines.push(ln(
                    Level::Warn,
                    tf!(
                        "bin\\winmm.dll {0} MB ve MFG Unlocker'a benziyor; bin\\{1}\\{2}\\ altına yedeklendi. bin\\mfg\\winmm.dll'e dokunulmadı.",
                        mb(size),
                        BACKUP_DIR,
                        ts
                    ),
                ));
            } else {
                out.lines.push(ln(
                    Level::Warn,
                    tf!(
                        "{0} farklı/bilinmeyen bir dosyaydı; {1}\\{2}\\ altına yedeklendi.",
                        at(bin_dir, name),
                        at(bin_dir, BACKUP_DIR),
                        ts
                    ),
                ));
            }
            backup = Some(b);
        }

        if let Err(e) = write_payload(src, name, &target, want) {
            rollback(&done);
            let mut o = Outcome::fail(e);
            o.lines.insert(0, ln(Level::Warn, tr("Kurulum yarıda kaldı, yapılan değişiklikler geri alındı.")));
            return o;
        }
        out.lines.push(ln(Level::Ok, tf!("{0} kuruldu ({1} MB).", at(bin_dir, name), mb(if name == PATCH_DLL { payload.dll_size } else { payload.bin_size }))));
        out.changed = true;
        done.push((target, backup.clone()));
        new_records.push(InstalledFile {
            name: name.to_string(),
            sha256: want.clone(),
            backup: backup.map(|b| b.to_string_lossy().to_string()),
            installed_at: chrono::Local::now().to_rfc3339(),
        });
    }

    if out.changed {
        for r in new_records {
            // Keep the oldest backup if we installed over our own file before.
            let prev_backup = st.installed.iter().find(|i| i.name == r.name).and_then(|i| i.backup.clone());
            st.installed.retain(|i| i.name != r.name);
            st.installed.push(InstalledFile { backup: r.backup.clone().or(prev_backup), ..r });
        }
        if let Err(e) = save_state(state_dir, &st) {
            out.lines.push(ln(Level::Warn, e));
        }
        out.lines.push(ln(Level::Ok, tr("Kurulum tamamlandı.")));
    } else {
        out.lines.push(ln(Level::Info, tr("İki dosya da zaten güncel, hiçbir şey değişmedi.")));
    }
    out
}

fn rollback(done: &[(PathBuf, Option<PathBuf>)]) {
    for (target, backup) in done.iter().rev() {
        match backup {
            Some(b) if b.is_file() => {
                let _ = replace_with_file(b, target);
            }
            _ => {
                let _ = fs::remove_file(target);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Remove
// ---------------------------------------------------------------------------------------------

pub fn remove(bin_dir: &Path, state_dir: &Path, exe_name: &str) -> Outcome {
    if let Err(e) = guard_bin_dir(bin_dir) {
        return Outcome::fail(e);
    }
    if process_running(exe_name) {
        return Outcome::fail(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    let mut st = load_state(state_dir);
    let mut out = Outcome { ok: true, ..Default::default() };
    let mut state_dirty = false;

    for name in PATCH_FILES {
        let target = bin_dir.join(name);
        let rec = st.installed.iter().find(|i| i.name == name).cloned();
        if !target.is_file() {
            out.lines.push(ln(Level::Info, tf!("{0}: yok, atlandı.", at(bin_dir, name))));
            continue;
        }
        let have = match sha_file(&target) {
            Ok(h) => h,
            Err(e) => {
                out.ok = false;
                out.lines.push(ln(Level::Err, tf!("{0} okunamadı: {1}", at(bin_dir, name), e)));
                continue;
            }
        };
        let ours = have == known_sha(name) || rec.as_ref().is_some_and(|r| r.sha256 == have);
        if !ours {
            out.lines.push(ln(
                Level::Warn,
                tf!("{0} bilinmeyen veya değiştirilmiş; silinmedi.", at(bin_dir, name)),
            ));
            continue;
        }
        if let Err(e) = fs::remove_file(&target) {
            out.ok = false;
            out.lines.push(ln(Level::Err, tf!("{0} silinemedi (oyun açık olabilir): {1}", at(bin_dir, name), e)));
            continue;
        }
        out.changed = true;
        out.lines.push(ln(Level::Ok, tf!("{0} silindi.", at(bin_dir, name))));
        if let Some(r) = rec {
            if let Some(b) = r.backup.as_deref().map(PathBuf::from) {
                if b.is_file() {
                    match replace_with_file(&b, &target) {
                        Ok(()) => out.lines.push(ln(Level::Ok, tf!("{0} önceki dosya yedekten geri yüklendi.", at(bin_dir, name)))),
                        Err(e) => {
                            out.ok = false;
                            out.lines.push(ln(Level::Err, e));
                        }
                    }
                } else {
                    out.lines.push(ln(Level::Warn, tf!("{0} için yedek bulunamadı.", at(bin_dir, name))));
                }
            }
            st.installed.retain(|i| i.name != name);
            state_dirty = true;
        }
    }

    if state_dirty {
        if let Err(e) = save_state(state_dir, &st) {
            out.lines.push(ln(Level::Warn, e));
        }
    }
    if out.ok {
        out.lines.push(if out.changed {
            ln(Level::Ok, tr("Kaldırma tamamlandı. LARP_HOST_NAME ayarına dokunulmadı."))
        } else {
            ln(Level::Info, tr("Kaldırılacak bir şey yok."))
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Verify
// ---------------------------------------------------------------------------------------------

pub fn verify(bin_dir: &Path, state_dir: &Path, host_name: &str) -> Outcome {
    let mut out = Outcome { ok: true, ..Default::default() };
    if !bin_dir.is_dir() && !is_new_mods_dir(bin_dir) {
        return Outcome::fail(tr("bin klasörü bulunamadı."));
    }
    let s = scan(bin_dir);
    for (name, fs_) in [(PATCH_DLL, &s.dll), (PATCH_BIN, &s.bin)] {
        if !fs_.present {
            out.ok = false;
            out.lines.push(ln(Level::Err, tf!("{0} yok.", at(bin_dir, name))));
        } else if name == PATCH_DLL && s.dll_is_mfg() {
            out.ok = false;
            out.lines.push(ln(
                Level::Err,
                tf!("bin\\winmm.dll {0} MB; yama değil, MFG Unlocker'a benziyor.", mb(fs_.size)),
            ));
        } else if fs_.known(name) {
            out.lines.push(ln(Level::Ok, tf!("{0}: resmî paket ({1}…).", at(bin_dir, name), short(fs_.sha.as_deref().unwrap_or("")))));
        } else {
            out.lines.push(ln(
                Level::Warn,
                tf!("{0}: bilinmeyen paket ({1}…); çalışabilir ama doğrulanamadı.", at(bin_dir, name), short(fs_.sha.as_deref().unwrap_or(""))),
            ));
        }
    }
    if s.dll.present && s.bin.present && s.dll.known(PATCH_DLL) != s.bin.known(PATCH_BIN) {
        out.lines.push(ln(
            Level::Warn,
            tr("İki dosya farklı paketlerden olabilir; ikisini de aynı zipten kurun."),
        ));
    }
    if !host_name.trim().eq_ignore_ascii_case("victory.exe") {
        out.ok = false;
        out.lines.push(ln(
            Level::Warn,
            tr("LARP_HOST_NAME victory.exe değil; yama yalnızca bu adla açılır (Ayarlar > Görüntü ve MFG)."),
        ));
    }

    let launch = load_state(state_dir).last_launch_ms;
    match (s.log_mtime, launch) {
        (None, _) => out.lines.push(ln(
            Level::Info,
            tf!("{0} henüz yok: oyunu launcher'dan başlatıp yeniden doğrulayın.", LOG_NAME),
        )),
        (Some(_), None) => out.lines.push(ln(
            Level::Info,
            tf!("{0} var ama bu launcher ile başlatma kaydı yok: oyunu buradan başlatıp yeniden doğrulayın.", LOG_NAME),
        )),
        (Some(m), Some(l)) => {
            // Allow a little clock/filesystem slack.
            if ms_of(m) + 2_000 >= l {
                out.lines.push(ln(Level::Ok, tf!("{0} son başlatmadan sonra güncellenmiş: yama yüklendi.", LOG_NAME)));
            } else {
                out.ok = false;
                out.lines.push(ln(
                    Level::Warn,
                    tf!("{0} son başlatmadan eski: yama yüklenmemiş. Derlemenin host_name::apply sırasını (7 Aralık 2026'dan itibaren main'de, PR #1751) ve LARP_HOST_NAME'i kontrol edin.", LOG_NAME),
                ));
            }
        }
    }
    out.lines.push(ln(
        if out.ok { Level::Ok } else { Level::Warn },
        if out.ok { tr("Doğrulama tamam.") } else { tr("Doğrulamada uyarılar var.") },
    ));
    out
}

// ---------------------------------------------------------------------------------------------
// UI-facing state: background jobs
// ---------------------------------------------------------------------------------------------

pub enum Msg {
    Payload(Result<Payload, String>),
    Status(DirStatus),
    Done { kind: Op, outcome: Outcome },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Install,
    Remove,
    Verify,
}

pub struct PatchUi {
    pub source: Option<Source>,
    pub payload: Option<Result<Payload, String>>,
    pub status: Option<DirStatus>,
    pub log: Vec<Line>,
    pub confirm_remove: bool,
    pub busy: bool,
    pub inspecting: bool,
    pub scanning: bool,
    /// bin dir the current `status` belongs to; a change triggers a rescan.
    pub scanned_dir: String,
    missing_scan_at: Option<Instant>,
    pub source_fix: SourceFix,
    source_fix_dir: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl PatchUi {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        PatchUi {
            source: None,
            payload: None,
            status: None,
            log: Vec::new(),
            confirm_remove: false,
            busy: false,
            inspecting: false,
            scanning: false,
            missing_scan_at: None,
            scanned_dir: String::new(),
            source_fix: SourceFix::Unknown,
            source_fix_dir: String::new(),
            tx,
            rx,
        }
    }

    pub fn working(&self) -> bool {
        self.busy || self.inspecting || self.scanning
    }

    pub fn set_source(&mut self, src: Source) {
        self.payload = None;
        self.inspecting = true;
        let s = src.clone();
        self.source = Some(src);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Payload(inspect(&s)));
        });
    }

    /// Inspect a picked zip/folder/file source and immediately install it into `bin_dir`.
    pub fn pick_and_install(&mut self, src: Source, bin_dir: PathBuf, exe_name: String) {
        if self.busy {
            return;
        }
        self.payload = None;
        self.log.clear();
        self.busy = true;
        self.inspecting = true;
        self.confirm_remove = false;
        let s = src.clone();
        self.source = Some(src);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let inspected = inspect(&s);
            let ok_inspect = inspected.is_ok();
            let err_msg = inspected.as_ref().err().cloned();
            let _ = tx.send(Msg::Payload(inspected));
            let outcome = if ok_inspect {
                let sd = state_dir();
                install(&s, &bin_dir, &sd, &exe_name)
            } else {
                Outcome::fail(err_msg.unwrap_or_else(|| tr("Yama kaynağı okunamadı.").to_string()))
            };
            let _ = tx.send(Msg::Done { kind: Op::Install, outcome });
        });
    }

    /// Scan `bin\` once per directory (and again after every finished job).
    pub fn ensure_source_fix(&mut self, source_dir: PathBuf) {
        let key = source_dir.to_string_lossy().to_string();
        if self.source_fix_dir != key {
            self.source_fix_dir = key;
            self.source_fix = detect_source_fix(&source_dir);
        }
    }

    pub fn ensure_scanned(&mut self, bin_dir: PathBuf) {
        if self.scanning {
            return;
        }
        if self.scanned_dir != bin_dir.to_string_lossy() {
            self.rescan(bin_dir);
            return;
        }
        // The folder can appear after the first scan (Larp-Ayran is installed later, the project is
        // switched, ...). A "missing" status for the same path is re-checked every few seconds.
        let missing = self.status.as_ref().is_some_and(|s| !s.bin_dir_ok);
        let due = self.missing_scan_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
        if missing && due && (bin_dir.is_dir() || is_new_mods_dir(&bin_dir)) {
            self.missing_scan_at = Some(Instant::now());
            self.rescan(bin_dir);
        }
    }

    pub fn rescan(&mut self, bin_dir: PathBuf) {
        self.scanned_dir = bin_dir.to_string_lossy().to_string();
        self.scanning = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Status(scan(&bin_dir)));
        });
    }

    pub fn start(&mut self, op: Op, bin_dir: PathBuf, exe_name: String, host_name: String) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.confirm_remove = false;
        let src = self.source.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let sd = state_dir();
            let outcome = match op {
                Op::Install => match src {
                    Some(s) => install(&s, &bin_dir, &sd, &exe_name),
                    None => Outcome::fail(tr("Önce yama zipini seçin.")),
                },
                Op::Remove => remove(&bin_dir, &sd, &exe_name),
                Op::Verify => verify(&bin_dir, &sd, &host_name),
            };
            let _ = tx.send(Msg::Done { kind: op, outcome });
        });
    }

    /// Drain finished jobs. Returns whether `config` changed and an optional toast message.
    pub fn poll(&mut self, config: &mut crate::config::LauncherConfig) -> PatchPollResult {
        let mut res = PatchPollResult::default();
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Payload(p) => {
                    self.inspecting = false;
                    self.payload = Some(p);
                }
                Msg::Status(s) => {
                    self.scanning = false;
                    self.status = Some(s);
                }
                Msg::Done { kind, mut outcome } => {
                    self.busy = false;
                    self.inspecting = false;
                    if kind == Op::Install && outcome.ok {
                        let in_mods = Path::new(&self.scanned_dir)
                            .file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case(crate::mods::MODS_DIR));
                        if in_mods && config.launch.no_mods {
                            config.launch.no_mods = false;
                            res.config_changed = true;
                            outcome.lines.push(ln(
                                Level::Ok,
                                tr("LARP_NO_MODS kapatıldı: yama mods\\ içinden yüklenir."),
                            ));
                        }
                        let h = config.launch.host_name.trim().to_string();
                        if h.is_empty() {
                            config.launch.host_name = "victory.exe".to_string();
                            res.config_changed = true;
                            outcome.lines.push(ln(Level::Ok, tr("LARP_HOST_NAME boştu, victory.exe olarak ayarlandı.")));
                        } else if !h.eq_ignore_ascii_case("victory.exe") {
                            config.launch.host_name = "victory.exe".to_string();
                            res.config_changed = true;
                            outcome.lines.push(ln(
                                Level::Ok,
                                tf!("LARP_HOST_NAME \"{0}\" yerine victory.exe olarak ayarlandı (Türkçe yama için).", h),
                            ));
                        }
                        res.toast = Some((
                            if outcome.changed {
                                tr("Türkçe yama kuruldu! Oyunu başlattığınızda Türkçe açılacak.").to_string()
                            } else {
                                tr("Türkçe yama zaten güncel ve hazır.").to_string()
                            },
                            false,
                        ));
                    } else if kind == Op::Install && !outcome.ok {
                        if let Some(err) = outcome.lines.iter().find(|l| l.level == Level::Err) {
                            res.toast = Some((err.text.clone(), true));
                        }
                    } else if kind == Op::Remove && outcome.ok && outcome.changed {
                        res.toast = Some((tr("Türkçe yama kaldırıldı.").to_string(), false));
                    }
                    self.log = outcome.lines;
                    // Force a rescan on the next frame.
                    self.scanned_dir.clear();
                }
            }
        }
        res
    }
}

#[derive(Default)]
pub struct PatchPollResult {
    pub config_changed: bool,
    pub toast: Option<(String, bool)>,
}

impl Default for PatchUi {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
