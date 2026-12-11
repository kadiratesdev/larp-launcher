//! XeMFG bundle on the Modlar page: OptiScaler + XeSS frame generation + MFG Unlocker.
//!
//! Source: the community bundle eziogg/XeMFG-on-larp ("Optiscaler + MFG Unlocker with XeMFG
//! config"). It has no licence file; the launcher only downloads the release asset from the
//! author's GitHub release, on the user's click, and never re-hosts it. The asset is a 7z
//! (BCJ2 + LZMA2) whose SHA-256 comes from GitHub's own asset digest and is checked before
//! anything is extracted.
//!
//! The bundle's own instructions copy bin\ into larp's bin\ and use a proxy winmm.dll and a proxy
//! dxgi.dll there. The launcher does NOT do that:
//! * bin\winmm.dll would be a second winmm.dll next to the Turkish patch (mods\winmm.dll) and next
//!   to larp's own bin\winmm.dll loader, and bin\dxgi.dll would be a proxy that larp's own D3D12
//!   hooks and the DLSS/Streamline files must share the folder with;
//! * the bundle's dxgi.dll is byte-identical to the OptiScaler the OptiScaler card installs, and
//!   its Intel libraries are identical too, so those go the OptiScaler way: mods\optiscaler.dll
//!   (loaded by larp's own mods loader) and mods\optiscaler\ (sub-folder, never loaded as a mod);
//! * MFG Unlocker goes where the launcher already puts it: mods\mfg\winmm.dll (or the existing
//!   bin\mfg\ copy, updated in place). It is loaded by larp's own MFG loader before the D3D12
//!   device, when the launcher's MFG Unlocker option is on. This card never turns that option
//!   on, never sets an environment variable and never passes LARP_FRAME_GENERATION.
//!
//! Nothing is deleted: a replaced file is moved to mods\xemfg\backup\<stamp>\, uninstall moves
//! the files this card added to mods\patch-backup\<stamp>\ and puts the originals back. What was
//! installed is recorded in mods\xemfg\install.json (a sub-folder, so larp does not load it).

use crate::config::PathConfig;
use crate::i18n::tr;
use crate::mods::{self, InstallReport, ModKind};
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const REPO: &str = "eziogg/XeMFG-on-larp";
pub const PAGE: &str = "https://github.com/eziogg/XeMFG-on-larp";
const STATE_DIR: &str = "xemfg";
const MANIFEST: &str = "install.json";
const MIN_ARCHIVE: u64 = 5 * 1024 * 1024;
const MAX_ARCHIVE: u64 = 400 * 1024 * 1024;

/// Release assets whose files were reviewed (Authenticode, PE imports, hashes, strings) before
/// this version shipped. An asset not in this list is shown with a warning and needs a separate,
/// explicit confirmation.
pub const REVIEWED: &[&str] = &["637c369b978e0e64d8710764ad9f09d1efed363f385f332969b68bd7cd2d55fa"];

/// OptiScaler.ini keys the bundle's XeMFG profile sets. Everything else in the ini stays as the
/// user has it; the author's absolute paths (F:\larp\...) are never copied.
const PROFILE: &[(&str, &str, &str)] = &[
    ("Upscalers", "Dx12Upscaler", "dlss"),
    ("FrameGen", "Enabled", "true"),
    ("FrameGen", "FGInput", "Upscaler"),
    ("FrameGen", "FGOutput", "XeFG"),
    ("FrameGen", "FTInput", "0"),
    ("FrameGen", "UIPremultipliedAlpha", "true"),
    ("XeFG", "InterpolationCount", "5"),
    ("OptiFG", "HUDFix", "true"),
    ("OptiFG", "MakeDepthCopy", "true"),
    ("OptiFG", "MakeMVCopy", "true"),
    ("Menu", "Scale", "0.85"),
    ("NvApi", "DontUseFakenvapiForXeLLOnNvidia", "true"),
    ("Hotfix", "ManualInputPolling", "true"),
];

/// Archive entry (lower case, without the leading bin/) -> role.
const WANTED: &[&str] = &[
    "dxgi.dll",
    "winmm.dll",
    "libxess.dll",
    "libxell.dll",
    "libxess_fg.dll",
    "optiscaler.ini",
    "rtxmfg-universal.json",
    "rtx40mfg-ui.ini",
    "rtx40mfg-ui-layout.ini",
    "rtxmfg-xess/libxell.dll",
    "rtxmfg-xess/libxess_fg.dll",
];

/// Settings files MFG Unlocker keeps next to the game exe (bin\). Never overwritten once present.
const CONFIG_FILES: &[(&str, &str)] = &[
    ("rtxmfg-universal.json", "RTXMFG-Universal.json"),
    ("rtx40mfg-ui.ini", "RTX40MFG-UI.ini"),
    ("rtx40mfg-ui-layout.ini", "RTX40MFG-UI-layout.ini"),
];

// ---------------------------------------------------------------------------------------------
// Release lookup
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub asset: String,
    /// github.com/<repo>/releases/download/... (primary download).
    pub url: String,
    /// api.github.com/repos/<repo>/releases/assets/<id> (second route, another host).
    pub api_url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 from GitHub's asset digest.
    pub sha256: Option<String>,
    pub published: String,
}

impl Release {
    pub fn reviewed(&self) -> bool {
        self.sha256.as_deref().is_some_and(|s| REVIEWED.contains(&s))
    }
}

/// Only https://github.com/eziogg/XeMFG-on-larp/releases/download/...
pub fn is_official_url(url: &str) -> bool {
    url.strip_prefix("https://github.com/")
        .and_then(|rest| rest.strip_prefix(REPO))
        .is_some_and(|rest| rest.starts_with("/releases/download/"))
}

pub fn fetch_latest(token: &str) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=10");
    let body = crate::github::api_get(&url, token, 300).map_err(|e| e.message())?;
    parse_releases(&body)
}

/// The newest stable release that has a .7z or .zip asset.
pub fn parse_releases(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| tf!("Sürüm bilgisi okunamadı: {0}", e))?;
    let list = match &v {
        serde_json::Value::Array(a) => a.clone(),
        o @ serde_json::Value::Object(_) => vec![o.clone()],
        _ => Vec::new(),
    };
    for r in list {
        let flag = |k: &str| r.get(k).and_then(|x| x.as_bool()) == Some(true);
        if flag("draft") || flag("prerelease") {
            continue;
        }
        let tag = r.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
        let published = r.get("published_at").and_then(|t| t.as_str()).unwrap_or("").to_string();
        for a in r.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default() {
            let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let l = name.to_ascii_lowercase();
            if !(l.ends_with(".7z") || l.ends_with(".zip")) {
                continue;
            }
            let url = a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
            if !is_official_url(&url) {
                return Err(tr("XeMFG indirme adresi yazarın resmî GitHub deposunda değil; indirilmedi.").to_string());
            }
            let id = a.get("id").and_then(|i| i.as_u64()).unwrap_or(0);
            return Ok(Release {
                tag,
                asset: name.to_string(),
                url,
                api_url: if id > 0 { format!("https://api.github.com/repos/{REPO}/releases/assets/{id}") } else { String::new() },
                size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                sha256: a
                    .get("digest")
                    .and_then(|d| d.as_str())
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(|d| d.to_ascii_lowercase()),
                published,
            });
        }
    }
    Err(tr("XeMFG deposunda indirilebilir bir sürüm bulunamadı.").to_string())
}

// ---------------------------------------------------------------------------------------------
// Paths and small helpers
// ---------------------------------------------------------------------------------------------

fn state_dir(p: &PathConfig) -> PathBuf {
    mods::mods_dir(p).join(STATE_DIR)
}

fn manifest_path(p: &PathConfig) -> PathBuf {
    state_dir(p).join(MANIFEST)
}

fn rel_of(p: &PathConfig, path: &Path) -> String {
    path.strip_prefix(p.larp_path()).unwrap_or(path).display().to_string().replace('/', "\\")
}

fn abs_of(p: &PathConfig, rel: &str) -> PathBuf {
    p.larp_path().join(rel.replace('\\', "/"))
}

/// Status paths: cached by size + mtime, so a rescan does not re-read whole files.
fn sha_file_cached(path: &Path) -> Option<String> {
    crate::patch::sha_file(path).ok()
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

fn sha_bytes(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(path)?;
    f.write_all(data)?;
    f.sync_all()
}

fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?;
    }
    fs::rename(from, to)
}

fn guard_game(exe_name: &str) -> Result<(), String> {
    if crate::patch::process_running(exe_name) {
        return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    Ok(())
}

fn contains_text(b: &[u8], needle: &str) -> bool {
    let n = needle.as_bytes();
    if b.windows(n.len()).any(|w| w == n) {
        return true;
    }
    let wide: Vec<u8> = n.iter().flat_map(|c| [*c, 0]).collect();
    b.windows(wide.len()).any(|w| w == wide.as_slice())
}

fn is_pe(b: &[u8]) -> bool {
    b.len() > 1024 && &b[..2] == b"MZ"
}

// ---------------------------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// The file did not exist; uninstall moves it away.
    Added,
    /// A different file was there; it is in the backup and uninstall puts it back.
    Replaced,
    /// An identical file was already there (for example from the OptiScaler card); never touched.
    Same,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    /// Path relative to the larp folder.
    pub rel: String,
    pub sha256: String,
    pub action: Action,
    /// For Replaced: where the original now lives (relative to the larp folder).
    #[serde(default)]
    pub restore: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IniChange {
    pub section: String,
    pub key: String,
    /// Value before the card set it; None = the key was not there.
    pub old: Option<String>,
    pub new: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub tag: String,
    pub archive_sha256: String,
    pub installed_at: String,
    pub entries: Vec<Entry>,
    /// mods\OptiScaler.ini was created by this card (nothing of the user's was in it).
    pub ini_created: bool,
    pub ini_sha256: String,
    pub ini_changes: Vec<IniChange>,
}

pub fn load_manifest(p: &PathConfig) -> Option<Manifest> {
    let s = fs::read_to_string(manifest_path(p)).ok()?;
    serde_json::from_str(&s).ok()
}

fn save_manifest(p: &PathConfig, m: &Manifest) -> Result<(), String> {
    let j = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
    write_new(&manifest_path(p), j.as_bytes()).map_err(|e| tf!("Kurulum kaydı yazılamadı: {0}", e))
}

// ---------------------------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct XeStatus {
    pub installed: bool,
    pub tag: Option<String>,
    pub archive_sha: Option<String>,
    pub installed_at: String,
    /// Recorded files that are gone.
    pub missing: Vec<String>,
    /// Recorded files that differ from what was installed (user or another card changed them).
    pub modified: Vec<String>,
    /// Reasons an install is refused (second OptiScaler / MFG Unlocker copies).
    pub blockers: Vec<String>,
    pub no_mods: bool,
    /// Launcher option "MFG Unlocker" (larp loads the unlocker only when it is on).
    pub mfg_option_on: bool,
    /// Streamline runtime that MFG Unlocker needs (bin\streamline) is there.
    pub streamline_present: bool,
}

impl XeStatus {
    pub fn healthy(&self) -> bool {
        self.installed && self.missing.is_empty() && self.modified.is_empty()
    }
}

/// Reasons not to install: a second OptiScaler, or a second MFG Unlocker.
pub fn blockers(p: &PathConfig) -> Vec<String> {
    let mut v = Vec::new();
    for o in crate::optiscaler::other_copies(p) {
        v.push(tf!(
            "Başka bir OptiScaler kopyası var: {0}. Paketi elle kurduysanız bin\\dxgi.dll ve bin\\winmm.dll dosyalarını kaldırın; iki kopya çakışır.",
            o.display()
        ));
    }
    let w = p.bin_dir().join("winmm.dll");
    if let Ok(m) = fs::metadata(&w) {
        if m.is_file() && mods::classify("winmm.dll", m.len(), Some(&w)) == ModKind::MfgUnlocker {
            v.push(tf!("{0} bir MFG Unlocker kopyası; ikinci kopya çakışır, kurulum kapalı.", w.display()));
        }
    }
    if mods::native_mfg_dll(p).is_some() && mods::mods_mfg_dll(p).is_some() {
        v.push(tr("bin\\mfg ve mods\\mfg içinde iki MFG Unlocker kopyası var; birini kaldırın.").to_string());
    }
    v
}

pub fn status(p: &PathConfig, no_mods: bool, mfg_option_on: bool) -> XeStatus {
    let mut st = XeStatus {
        blockers: blockers(p),
        no_mods,
        mfg_option_on,
        streamline_present: p.bin_dir().join("streamline").is_dir(),
        ..Default::default()
    };
    if let Some(m) = load_manifest(p) {
        st.installed = !m.entries.is_empty();
        st.tag = Some(m.tag.clone());
        st.archive_sha = Some(m.archive_sha256.clone());
        st.installed_at = m.installed_at.clone();
        for e in &m.entries {
            let f = abs_of(p, &e.rel);
            if !f.is_file() {
                st.missing.push(e.rel.clone());
            } else if sha_file_cached(&f).as_deref() != Some(e.sha256.as_str()) {
                st.modified.push(e.rel.clone());
            }
        }
    }
    st
}

/// Is the installed bundle the newest release? None when it cannot be told.
pub fn is_latest(st: &XeStatus, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    if !st.installed {
        return None;
    }
    match (st.archive_sha.as_deref(), latest.sha256.as_deref()) {
        (Some(a), Some(b)) if !a.is_empty() => Some(a == b),
        _ => st.tag.as_deref().map(|t| t == latest.tag),
    }
}

// ---------------------------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------------------------

/// A clear Turkish message for the usual network failures, with the raw reason appended.
pub fn friendly_net_error(raw: &str) -> String {
    let l = raw.to_ascii_lowercase();
    let short: String = raw.chars().take(220).collect();
    if l.contains("10060") || l.contains("timed out") || l.contains("did not properly respond") || l.contains("connection attempt failed") {
        tf!(
            "Sunucuya bağlanılamadı: zaman aşımı (os error 10060). GitHub dosya sunucusu yanıt vermedi; internet bağlantınızı, VPN/proxy ve güvenlik duvarını denetleyip biraz sonra yeniden deneyin. ({0})",
            short
        )
    } else if l.contains("10061") || l.contains("refused") {
        tf!("Sunucu bağlantıyı reddetti (os error 10061). Güvenlik duvarı veya proxy engelliyor olabilir. ({0})", short)
    } else if l.contains("dns") || l.contains("11001") || l.contains("failed to lookup") || l.contains("no such host") {
        tf!("Sunucu adı çözülemedi (DNS). İnternet bağlantınızı denetleyin. ({0})", short)
    } else if l.contains("403") || l.contains("429") {
        tf!("GitHub isteği geri çevirdi (sınır doldu olabilir); Ayarlar'a GitHub belirteci ekleyip yeniden deneyin. ({0})", short)
    } else {
        tf!("XeMFG indirilemedi: {0}", short)
    }
}

enum DlErr {
    /// Connection, timeout, HTTP status: worth a retry or the other route.
    Net(String),
    /// Wrong size, type or hash: stop at once.
    Bad(String),
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout(Duration::from_secs(900))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build()
}

fn try_download(url: &str, headers: &[(&str, String)], rel: &Release, dest: &Path) -> Result<String, DlErr> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(c, _)) => return Err(DlErr::Net(format!("HTTP {c}"))),
        Err(e) => return Err(DlErr::Net(e.to_string())),
    };
    let mut reader = resp.into_reader().take(MAX_ARCHIVE + 1);
    let mut out = File::create(dest).map_err(|e| DlErr::Bad(tf!("Geçici dosya yazılamadı: {0}", e)))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| DlErr::Net(format!("download interrupted: {e}")))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| DlErr::Bad(tf!("Geçici dosya yazılamadı: {0}", e)))?;
    }
    drop(out);
    let bad = |m: String| {
        let _ = fs::remove_file(dest);
        Err(DlErr::Bad(m))
    };
    if !(MIN_ARCHIVE..=MAX_ARCHIVE).contains(&total) || (rel.size > 0 && total != rel.size) {
        return bad(tf!("İndirilen XeMFG arşivi beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
    }
    let mut magic = [0u8; 6];
    let known = File::open(dest).and_then(|mut f| f.read_exact(&mut magic)).is_ok()
        && (&magic == b"7z\xBC\xAF\x27\x1C" || &magic[..4] == b"PK\x03\x04");
    if !known {
        return bad(tr("İndirilen dosya 7z/zip arşivi değil.").to_string());
    }
    let got = hex::encode(h.finalize());
    match rel.sha256.as_deref() {
        Some(want) if got == want => Ok(got),
        Some(_) => bad(tr("XeMFG SHA-256 doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string()),
        None => bad(tr("GitHub bu dosya için SHA-256 vermedi; doğrulanamayan arşiv kurulmadı.").to_string()),
    }
}

/// Download with 3 tries on the release URL (3 s, 8 s back-off), then 2 tries through the API
/// asset URL (api.github.com, another host; uses the GitHub token when one is set).
fn download(rel: &Release, dest: &Path, token: &str, rep: &mut InstallReport) -> Result<String, String> {
    if !is_official_url(&rel.url) {
        return Err(tr("XeMFG indirme adresi yazarın resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let mut routes: Vec<(String, Vec<(&str, String)>, &str)> = vec![(rel.url.clone(), vec![], "github.com")];
    if rel.api_url.starts_with(&format!("https://api.github.com/repos/{REPO}/releases/assets/")) {
        let mut h = vec![("Accept", "application/octet-stream".to_string())];
        if !token.trim().is_empty() {
            h.push(("Authorization", format!("Bearer {}", token.trim())));
        }
        routes.push((rel.api_url.clone(), h, "api.github.com"));
    }
    let mut last = String::new();
    for (ri, (url, headers, host)) in routes.iter().enumerate() {
        let tries = if ri == 0 { 3 } else { 2 };
        for attempt in 0..tries {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(if attempt == 1 { 3 } else { 8 }));
            }
            match try_download(url, headers, rel, dest) {
                Ok(sha) => return Ok(sha),
                Err(DlErr::Bad(m)) => return Err(m),
                Err(DlErr::Net(m)) => {
                    rep.lines.push((false, tf!("İndirme denemesi {0}/{1} ({2}) başarısız: {3}", attempt + 1, tries, host, m.chars().take(160).collect::<String>())));
                    last = m;
                }
            }
        }
    }
    Err(friendly_net_error(&last))
}

// ---------------------------------------------------------------------------------------------
// Extract + validate
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Payload {
    /// Lower-case normalised entry name (no leading bin/) -> bytes, only the WANTED entries.
    pub files: HashMap<String, Vec<u8>>,
}

fn normalise(name: &str) -> String {
    let n = name.replace('\\', "/").to_ascii_lowercase();
    let n = n.trim_start_matches("./").to_string();
    if let Some(r) = n.strip_prefix("bin/") {
        return r.to_string();
    }
    if let Some(i) = n.find("/bin/") {
        return n[i + 5..].to_string();
    }
    n
}

fn extract(archive: &Path) -> Result<Payload, String> {
    let mut magic = [0u8; 4];
    File::open(archive).and_then(|mut f| f.read_exact(&mut magic)).map_err(|e| tf!("Arşiv okunamadı: {0}", e))?;
    if &magic == b"PK\x03\x04" {
        extract_zip(archive)
    } else {
        extract_7z(archive)
    }
}

fn extract_7z(archive: &Path) -> Result<Payload, String> {
    let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
        .map_err(|e| tf!("7z arşivi açılamadı: {0}", e))?;
    let mut out = Payload::default();
    let mut err: Option<String> = None;
    let res = reader.for_each_entries(|e, rd| {
        if e.is_directory() {
            io::copy(rd, &mut io::sink())?;
            return Ok(true);
        }
        let name = normalise(e.name());
        if WANTED.contains(&name.as_str()) {
            if e.size() > 512 * 1024 * 1024 {
                err = Some(tf!("Arşivdeki {0} beklenmedik boyutta.", name));
                return Ok(false);
            }
            let mut buf = Vec::with_capacity(e.size() as usize);
            rd.read_to_end(&mut buf)?;
            out.files.entry(name).or_insert(buf);
        } else {
            // Solid archive: every entry must be read for the next one's checksum to verify.
            io::copy(rd, &mut io::sink())?;
        }
        Ok(true)
    });
    if let Err(e) = res {
        return Err(tf!("7z arşivi açılamadı: {0}", e));
    }
    if let Some(e) = err {
        return Err(e);
    }
    Ok(out)
}

fn extract_zip(archive: &Path) -> Result<Payload, String> {
    let f = File::open(archive).map_err(|e| tf!("Arşiv okunamadı: {0}", e))?;
    let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| tf!("Zip arşivi açılamadı: {0}", e))?;
    let mut out = Payload::default();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| tf!("Zip arşivi açılamadı: {0}", e))?;
        if e.is_dir() {
            continue;
        }
        let name = normalise(e.name());
        if WANTED.contains(&name.as_str()) {
            if e.size() > 512 * 1024 * 1024 {
                return Err(tf!("Arşivdeki {0} beklenmedik boyutta.", name));
            }
            let mut buf = Vec::with_capacity(e.size() as usize);
            e.read_to_end(&mut buf).map_err(|e| tf!("Zip arşivi okunamadı: {0}", e))?;
            out.files.entry(name).or_insert(buf);
        }
    }
    Ok(out)
}

impl Payload {
    fn get(&self, k: &str) -> Option<&Vec<u8>> {
        self.files.get(k)
    }

    /// An Intel library for beside MFG Unlocker: the bundle's RTXMFG-XeSS copy, else the main one.
    fn xess_lib(&self, name: &str) -> Option<&Vec<u8>> {
        self.files.get(&format!("rtxmfg-xess/{name}")).or_else(|| self.files.get(name))
    }

    /// Sanity checks on what came out of the (hash-verified) archive.
    pub fn validate(&self) -> Result<(), String> {
        let need = |k: &str| self.get(k).ok_or_else(|| tf!("Arşivde {0} yok.", k));
        let dxgi = need("dxgi.dll")?;
        if !is_pe(dxgi) || !contains_text(dxgi, "OptiScaler") {
            return Err(tr("Arşivdeki dxgi.dll OptiScaler gibi görünmüyor; kurulmadı.").to_string());
        }
        let mfg = need("winmm.dll")?;
        if !is_pe(mfg) || mfg.len() < 5 * 1024 * 1024 || !contains_text(mfg, "MFG Unlocker") {
            return Err(tr("Arşivdeki winmm.dll MFG Unlocker gibi görünmüyor; kurulmadı.").to_string());
        }
        for k in ["libxess.dll", "libxell.dll", "libxess_fg.dll"] {
            if !is_pe(need(k)?) {
                return Err(tf!("Arşivdeki {0} bir Windows DLL'i değil.", k));
            }
        }
        for k in ["libxell.dll", "libxess_fg.dll"] {
            if !self.xess_lib(k).is_some_and(|b| is_pe(b)) {
                return Err(tf!("Arşivdeki RTXMFG-XeSS\\{0} bir Windows DLL'i değil.", k));
            }
        }
        let ini = String::from_utf8_lossy(need("optiscaler.ini")?).to_string();
        if !ini.contains("[FrameGen]") {
            return Err(tr("Arşivdeki OptiScaler.ini beklenen biçimde değil.").to_string());
        }
        let json = need("rtxmfg-universal.json")?;
        if serde_json::from_slice::<serde_json::Value>(json).is_err() {
            return Err(tr("Arşivdeki RTXMFG-Universal.json geçerli değil.").to_string());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// OptiScaler.ini
// ---------------------------------------------------------------------------------------------

/// A fresh ini from the bundle's: every uncommented value that is an absolute path of the
/// author's machine becomes auto, OptiDllPath points at mods\optiscaler, the launcher's log
/// defaults apply, and the XeMFG profile is set by the caller.
pub fn fresh_ini(archive_ini: &[u8], opti_dll_path: &str) -> String {
    let text = String::from_utf8_lossy(archive_ini).to_string();
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<String> = text
        .split(nl)
        .map(|l| {
            let t = l.trim_start();
            if t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
                return l.to_string();
            }
            match t.split_once('=') {
                Some((k, v)) if v.contains(":\\") || v.contains(":/") || v.trim_start().starts_with("\\\\") => {
                    format!("{}=auto", k.trim())
                }
                _ => l.to_string(),
            }
        })
        .collect();
    let t = lines.join(nl);
    let t = crate::optiscaler::set_ini_value(&t, "Libraries", "OptiDllPath", opti_dll_path);
    let t = crate::optiscaler::set_ini_value(&t, "Log", "LogToFile", "true");
    let t = crate::optiscaler::set_ini_value(&t, "Log", "LogLevel", "2");
    crate::optiscaler::set_ini_value(&t, "Hotfix", "CheckForUpdate", "false")
}

fn same_value(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

// ---------------------------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A DLL: a different file is moved to the backup and replaced.
    Binary,
    /// A settings file: an existing one is the user's and stays.
    Config,
}

struct Target {
    path: PathBuf,
    data: Vec<u8>,
    kind: Kind,
}

fn mfg_target(p: &PathConfig) -> PathBuf {
    let dir = mods::mfg_install_dir(p);
    let existing_alt = dir.join("MFGUnlocker.dll");
    if existing_alt.is_file() && !dir.join("winmm.dll").is_file() {
        existing_alt
    } else {
        dir.join("winmm.dll")
    }
}

fn plan(p: &PathConfig, pl: &Payload) -> Result<Vec<Target>, String> {
    let g = |k: &str| pl.get(k).cloned().ok_or_else(|| tf!("Arşivde {0} yok.", k));
    let mods_dir = mods::mods_dir(p);
    let libs = crate::optiscaler::libs_dir(p);
    let mfg = mfg_target(p);
    let mfg_dir = mfg.parent().map(Path::to_path_buf).unwrap_or_else(|| mods::mods_mfg_dir(p));
    let mut v = vec![
        Target { path: mods_dir.join(crate::optiscaler::DLL), data: g("dxgi.dll")?, kind: Kind::Binary },
        Target { path: libs.join("libxess.dll"), data: g("libxess.dll")?, kind: Kind::Binary },
        Target { path: libs.join("libxell.dll"), data: g("libxell.dll")?, kind: Kind::Binary },
        Target { path: libs.join("libxess_fg.dll"), data: g("libxess_fg.dll")?, kind: Kind::Binary },
        Target { path: mfg, data: g("winmm.dll")?, kind: Kind::Binary },
    ];
    for k in ["libxell.dll", "libxess_fg.dll"] {
        let d = pl.xess_lib(k).cloned().ok_or_else(|| tf!("Arşivde {0} yok.", k))?;
        v.push(Target { path: mfg_dir.join("RTXMFG-XeSS").join(k), data: d, kind: Kind::Binary });
    }
    for (key, name) in CONFIG_FILES {
        if let Some(d) = pl.get(key) {
            v.push(Target { path: p.bin_dir().join(name), data: d.clone(), kind: Kind::Config });
        }
    }
    Ok(v)
}

struct Undo {
    target: PathBuf,
    backup: Option<PathBuf>,
}

fn rollback(done: &[Undo]) {
    for u in done.iter().rev() {
        let _ = fs::remove_file(&u.target);
        if let Some(b) = &u.backup {
            let _ = move_file(b, &u.target);
        }
    }
}

/// Place the files and the ini profile. Used by install() and the tests.
pub fn apply(p: &PathConfig, pl: &Payload, tag: &str, archive_sha: &str, stamp: &str, rep: &mut InstallReport) -> Result<(), String> {
    pl.validate()?;
    let bl = blockers(p);
    if !bl.is_empty() {
        return Err(bl.join(" "));
    }
    let prior = load_manifest(p).unwrap_or_default();
    let targets = plan(p, pl)?;
    let backup_root = state_dir(p).join("backup").join(stamp);
    let mut entries: Vec<Entry> = Vec::new();
    let mut done: Vec<Undo> = Vec::new();

    for t in &targets {
        let rel = rel_of(p, &t.path);
        let new_sha = sha_bytes(&t.data);
        let prior_e = prior.entries.iter().find(|e| e.rel.eq_ignore_ascii_case(&rel)).cloned();
        let cur = if t.path.is_file() { sha_file(&t.path) } else { None };
        let ours_before = match (&prior_e, &cur) {
            (Some(e), Some(c)) => e.action != Action::Same && e.sha256 == *c,
            _ => false,
        };
        match cur {
            None => {
                if let Err(e) = write_new(&t.path, &t.data) {
                    rollback(&done);
                    return Err(tf!("{0} yazılamadı: {1}", rel, e));
                }
                done.push(Undo { target: t.path.clone(), backup: None });
                entries.push(Entry { rel: rel.clone(), sha256: new_sha, action: Action::Added, restore: None });
                rep.lines.push((false, tf!("{0} eklendi.", rel)));
            }
            Some(c) if c == new_sha => {
                match prior_e {
                    Some(e) if e.action != Action::Same && e.sha256 == c => entries.push(e),
                    _ => entries.push(Entry { rel: rel.clone(), sha256: new_sha, action: Action::Same, restore: None }),
                }
                rep.lines.push((false, tf!("{0} zaten güncel; dokunulmadı.", rel)));
            }
            Some(_) if t.kind == Kind::Config => {
                if let Some(e) = prior_e {
                    entries.push(e);
                }
                rep.lines.push((false, tf!("{0} zaten var; ayarlarınız korundu, dokunulmadı.", rel)));
            }
            Some(c) => {
                let bak = backup_root.join(rel.replace('\\', "/"));
                if let Err(e) = move_file(&t.path, &bak) {
                    rollback(&done);
                    return Err(tf!("{0} yedeklenemedi (oyun açık olabilir): {1}", rel, e));
                }
                if let Err(e) = write_new(&t.path, &t.data) {
                    let _ = move_file(&bak, &t.path);
                    rollback(&done);
                    return Err(tf!("{0} yazılamadı: {1}", rel, e));
                }
                done.push(Undo { target: t.path.clone(), backup: Some(bak.clone()) });
                let (action, restore) = match (&prior_e, ours_before) {
                    // Updating a file this card wrote earlier: the original stays where it was.
                    (Some(e), true) => (e.action, e.restore.clone()),
                    _ => (Action::Replaced, Some(rel_of(p, &bak))),
                };
                let _ = c;
                entries.push(Entry { rel: rel.clone(), sha256: new_sha, action, restore });
                rep.lines.push((false, tf!("{0} değiştirildi; eskisi mods\\xemfg\\backup\\{1}\\ içinde.", rel, stamp)));
            }
        }
    }

    // OptiScaler.ini: keep the user's file, set only the profile keys and remember the old values.
    let ini = crate::optiscaler::ini_path(p);
    let mut m = Manifest {
        tag: tag.to_string(),
        archive_sha256: archive_sha.to_string(),
        installed_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        entries,
        ini_created: prior.ini_created,
        ..Default::default()
    };
    let ini_res: Result<(), String> = (|| {
        if ini.is_file() {
            let text = fs::read_to_string(&ini).map_err(|e| tf!("OptiScaler.ini okunamadı: {0}", e))?;
            let mut out = text.clone();
            let mut changes: Vec<IniChange> = Vec::new();
            for (s, k, v) in PROFILE {
                let cur = crate::conflicts::ini_value(&out, s, k);
                let prior_c = prior.ini_changes.iter().find(|c| c.section == *s && c.key == *k);
                if cur.as_deref().is_some_and(|c| same_value(c, v)) {
                    if let Some(pc) = prior_c {
                        changes.push(pc.clone());
                    }
                    continue;
                }
                let old = match prior_c {
                    Some(pc) if cur.as_deref().is_some_and(|c| same_value(c, &pc.new)) => pc.old.clone(),
                    _ => cur,
                };
                out = crate::optiscaler::set_ini_value(&out, s, k, v);
                changes.push(IniChange { section: s.to_string(), key: k.to_string(), old, new: v.to_string() });
            }
            if out != text {
                let bak = backup_root.join("mods").join(crate::optiscaler::INI);
                if let Some(d) = bak.parent() {
                    fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                fs::copy(&ini, &bak).map_err(|e| tf!("OptiScaler.ini yedeklenemedi: {0}", e))?;
                write_new(&ini, out.as_bytes()).map_err(|e| tf!("OptiScaler.ini yazılamadı: {0}", e))?;
                rep.lines.push((false, tf!("mods\\OptiScaler.ini: {0} ayar XeMFG profiline çevrildi (eski ayarlar kayıtlı, yedek: mods\\xemfg\\backup\\{1}\\).", changes.len(), stamp)));
            } else {
                rep.lines.push((false, tr("mods\\OptiScaler.ini zaten XeMFG profilinde.").to_string()));
            }
            m.ini_changes = changes;
            m.ini_sha256 = sha_file(&ini).unwrap_or_default();
        } else {
            let mut t = fresh_ini(pl.get("optiscaler.ini").map(|v| v.as_slice()).unwrap_or_default(), &crate::optiscaler::opti_dll_path_value(p));
            for (s, k, v) in PROFILE {
                t = crate::optiscaler::set_ini_value(&t, s, k, v);
            }
            write_new(&ini, t.as_bytes()).map_err(|e| tf!("OptiScaler.ini yazılamadı: {0}", e))?;
            m.ini_created = true;
            m.ini_sha256 = sha_bytes(t.as_bytes());
            rep.lines.push((false, tr("mods\\OptiScaler.ini XeMFG profiliyle yazıldı (yazarın F:\\ yolları alınmadı, kütüphane yolları otomatik).").to_string()));
        }
        Ok(())
    })();
    if let Err(e) = ini_res {
        rollback(&done);
        return Err(e);
    }
    if let Err(e) = save_manifest(p, &m) {
        rollback(&done);
        return Err(e);
    }
    Ok(())
}

/// Download, verify, extract, validate and place the bundle.
/// approved = the archive digest the user confirmed for an asset that is not in REVIEWED.
pub fn install(p: &PathConfig, rel: &Release, exe_name: &str, token: &str, approved: Option<&str>) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    macro_rules! fail {
        ($e:expr) => {{
            rep.lines.push((true, $e));
            rep.ok = false;
            return rep;
        }};
    }
    if let Err(e) = guard_game(exe_name) {
        fail!(e);
    }
    let bl = blockers(p);
    if !bl.is_empty() {
        for b in bl {
            rep.lines.push((true, b));
        }
        rep.ok = false;
        return rep;
    }
    let Some(want) = rel.sha256.clone() else {
        fail!(tr("GitHub bu dosya için SHA-256 vermedi; doğrulanamayan arşiv kurulmadı.").to_string());
    };
    if !rel.reviewed() && approved != Some(want.as_str()) {
        fail!(tr("Bu sürüm launcher'ın incelediği listede değil; onay verilmeden kurulmaz.").to_string());
    }
    let sd = state_dir(p);
    if let Err(e) = fs::create_dir_all(&sd) {
        fail!(tf!("{0} oluşturulamadı: {1}", sd.display(), e));
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let tmp = sd.join(format!("download-{stamp}.larp-download"));
    rep.lines.push((false, tf!("XeMFG {0} indiriliyor ({1})...", rel.tag, rel.asset)));
    match download(rel, &tmp, token, &mut rep) {
        Ok(sha) => rep.lines.push((false, tf!("Arşiv SHA-256 doğrulandı ({0}…).", &sha[..12]))),
        Err(e) => fail!(e),
    }
    let ex = extract(&tmp);
    let _ = fs::remove_file(&tmp);
    let pl = match ex {
        Ok(x) => x,
        Err(e) => fail!(e),
    };
    if let Err(e) = guard_game(exe_name) {
        fail!(e);
    }
    if !rel.reviewed() {
        rep.lines.push((false, tr("Uyarı: bu sürüm incelenmiş listede değil, onayınızla kuruldu.").to_string()));
    }
    match apply(p, &pl, &rel.tag, &want, &stamp, &mut rep) {
        Ok(()) => {
            rep.changed = true;
            rep.lines.push((
                false,
                tf!("XeMFG {0} kuruldu. Menüler oyunda: Insert = OptiScaler, F8 = MFG Unlocker.", rel.tag),
            ));
        }
        Err(e) => fail!(e),
    }
    rep
}

// ---------------------------------------------------------------------------------------------
// Uninstall
// ---------------------------------------------------------------------------------------------

/// Put everything back: files this card added move to mods\patch-backup\<stamp>\, replaced
/// files return from the backup, the ini keys the card changed get their old values. A file
/// changed since the install is left alone and reported.
pub fn uninstall(p: &PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let Some(m) = load_manifest(p) else {
        rep.lines.push((true, tr("XeMFG kurulum kaydı yok; kaldırılacak bir şey bulunamadı.").to_string()));
        rep.ok = false;
        return rep;
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let removed = mods::mods_dir(p).join("patch-backup").join(format!("{stamp}-xemfg-removed"));
    let mut left = 0usize;
    for e in m.entries.iter().rev() {
        let f = abs_of(p, &e.rel);
        if e.action == Action::Same {
            rep.lines.push((false, tf!("{0}: kurulumdan önce de aynıydı, dokunulmadı.", e.rel)));
            continue;
        }
        if !f.exists() {
            // Gone already; still put an original back when there is one.
            if let Some(r) = &e.restore {
                let _ = move_file(&abs_of(p, r), &f);
            }
            continue;
        }
        if sha_file(&f).as_deref() != Some(e.sha256.as_str()) {
            left += 1;
            rep.lines.push((false, tf!("{0} kurulumdan sonra değişmiş; olduğu gibi bırakıldı.", e.rel)));
            continue;
        }
        let to = removed.join(e.rel.replace('\\', "/"));
        if let Err(err) = move_file(&f, &to) {
            rep.lines.push((true, tf!("{0} kaldırılamadı (oyun açık olabilir): {1}", e.rel, err)));
            rep.ok = false;
            return rep;
        }
        if let Some(r) = &e.restore {
            match move_file(&abs_of(p, r), &f) {
                Ok(()) => rep.lines.push((false, tf!("{0} eski haline döndürüldü.", e.rel))),
                Err(err) => {
                    rep.lines.push((true, tf!("{0} yedekten geri konamadı: {1}", e.rel, err)));
                    rep.ok = false;
                }
            }
        } else {
            rep.lines.push((false, tf!("{0} kaldırıldı (mods\\patch-backup\\{1}-xemfg-removed\\ içine taşındı, silinmedi).", e.rel, stamp)));
        }
    }
    // Empty folders this card made.
    for d in [mods::mods_mfg_dir(p).join("RTXMFG-XeSS"), mods::mods_mfg_dir(p), p.bin_dir().join("mfg").join("RTXMFG-XeSS")] {
        let _ = fs::remove_dir(d);
    }

    // OptiScaler.ini
    let ini = crate::optiscaler::ini_path(p);
    if m.ini_created {
        if ini.is_file() && sha_file(&ini).as_deref() == Some(m.ini_sha256.as_str()) {
            match move_file(&ini, &removed.join("mods").join(crate::optiscaler::INI)) {
                Ok(()) => rep.lines.push((false, tr("mods\\OptiScaler.ini (kartın yazdığı) mods\\patch-backup içine taşındı.").to_string())),
                Err(e) => rep.lines.push((true, tf!("OptiScaler.ini kaldırılamadı: {0}", e))),
            }
        } else if ini.is_file() {
            left += 1;
            rep.lines.push((false, tr("mods\\OptiScaler.ini sonradan değiştirilmiş; bırakıldı (XeMFG ayarları içinde kalmış olabilir).").to_string()));
        }
    } else if ini.is_file() && !m.ini_changes.is_empty() {
        if let Ok(text) = fs::read_to_string(&ini) {
            let mut out = text.clone();
            let mut reverted = 0;
            for c in &m.ini_changes {
                let cur = crate::conflicts::ini_value(&out, &c.section, &c.key);
                if cur.as_deref().is_some_and(|v| same_value(v, &c.new)) {
                    let old = c.old.clone().unwrap_or_else(|| "auto".to_string());
                    out = crate::optiscaler::set_ini_value(&out, &c.section, &c.key, &old);
                    reverted += 1;
                }
            }
            if out != text {
                let bak = removed.join("mods").join("OptiScaler.ini.before-uninstall");
                let _ = fs::create_dir_all(bak.parent().unwrap_or(&removed));
                let _ = fs::copy(&ini, &bak);
                match write_new(&ini, out.as_bytes()) {
                    Ok(()) => rep.lines.push((false, tf!("mods\\OptiScaler.ini: {0} ayar eski değerine döndürüldü (siz değiştirdiyseniz dokunulmadı).", reverted))),
                    Err(e) => rep.lines.push((true, tf!("OptiScaler.ini yazılamadı: {0}", e))),
                }
            }
        }
    }

    // Record: move it away too (so the card shows "not installed" and nothing is deleted).
    if let Err(e) = move_file(&manifest_path(p), &removed.join(MANIFEST)) {
        rep.lines.push((true, tf!("Kurulum kaydı taşınamadı: {0}", e)));
        rep.ok = false;
        return rep;
    }
    rep.changed = true;
    if rep.ok {
        rep.lines.push((
            false,
            if left == 0 {
                tr("XeMFG kaldırıldı; kurulumdan önceki dosyalar geri konuldu.").to_string()
            } else {
                tf!("XeMFG kaldırıldı; {0} dosya değiştirilmiş olduğu için bırakıldı.", left)
            },
        ));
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
pub struct XeUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: XeStatus,
    last_check: Option<Instant>,
    checked_once: bool,
    status_at: Option<Instant>,
    status_job: crate::bgstatus::Pending<XeStatus>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl XeUi {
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

    pub fn start_install(&mut self, p: PathConfig, rel: Release, exe: String, token: String, approved: Option<String>) {
        self.run(move || install(&p, &rel, &exe, &token, approved.as_deref()));
    }

    pub fn start_uninstall(&mut self, p: PathConfig, exe: String) {
        self.run(move || uninstall(&p, &exe));
    }

    /// Returns a toast when a job finished.
    pub fn poll(&mut self, p: &PathConfig, no_mods: bool, mfg_option_on: bool) -> Option<(String, bool)> {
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
            self.status_job.start(move || status(&pc, no_mods, mfg_option_on));
        }
        toast
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-xemfg-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        d
    }

    fn paths(root: &Path) -> PathConfig {
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p
    }

    fn pe(extra: &str, size: usize, fill: u8) -> Vec<u8> {
        let mut v = vec![fill; size];
        v[0] = b'M';
        v[1] = b'Z';
        v.extend_from_slice(extra.as_bytes());
        v
    }

    const INI: &str = "[Upscalers]\r\nDx12Upscaler=auto\r\n\r\n[FrameGen]\r\nEnabled=auto\r\nFGInput=auto\r\nFGOutput=auto\r\nFTInput=auto\r\nUIPremultipliedAlpha=auto\r\n\r\n[Libraries]\r\nFfxDx12Path = F:\\larp\\bin\\fsr\\amd_fidelityfx_loader_dx12.dll\r\nNvngxFeaturePath = F:\\larp\\bin\\dlss\r\nOptiDllPath=auto\r\n; Example path: C:\\Windows\\Fonts\\comic.ttf\r\n\r\n[XeFG]\r\nInterpolationCount=auto\r\n\r\n[OptiFG]\r\nHUDFix=auto\r\nMakeDepthCopy=auto\r\nMakeMVCopy=auto\r\n\r\n[Menu]\r\nScale=auto\r\n\r\n[NvApi]\r\nDontUseFakenvapiForXeLLOnNvidia=auto\r\n\r\n[Hotfix]\r\nManualInputPolling=auto\r\nCheckForUpdate=auto\r\n\r\n[Log]\r\nLogToFile=auto\r\nLogLevel=auto\r\n";

    fn payload(opti_tag: &str) -> Payload {
        let mut f = HashMap::new();
        f.insert("dxgi.dll".to_string(), pe(&format!("OptiScaler {opti_tag}"), 4096, 1));
        f.insert("winmm.dll".to_string(), pe("MFG Unlocker 1.7.3", 5 * 1024 * 1024 + 10, 2));
        for (n, b) in [("libxess.dll", 3u8), ("libxell.dll", 4), ("libxess_fg.dll", 5)] {
            f.insert(n.to_string(), pe(n, 2048, b));
        }
        f.insert("rtxmfg-xess/libxell.dll".to_string(), pe("x1", 2048, 4));
        f.insert("rtxmfg-xess/libxess_fg.dll".to_string(), pe("x2", 2048, 5));
        f.insert("optiscaler.ini".to_string(), INI.as_bytes().to_vec());
        f.insert("rtxmfg-universal.json".to_string(), br#"{"multiplier":6}"#.to_vec());
        f.insert("rtx40mfg-ui.ini".to_string(), b"ToggleKey=119\r\n".to_vec());
        f.insert("rtx40mfg-ui-layout.ini".to_string(), b"x=1\r\n".to_vec());
        Payload { files: f }
    }

    /// A project with the Turkish patch, saves, shader cache and the exe.
    fn project(tag: &str) -> (PathBuf, PathConfig) {
        let root = tmp(tag);
        let p = paths(&root);
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods").join("winmm.dll"), b"TURKISH-PATCH").unwrap();
        fs::create_dir_all(root.join("data").join("S").join("saves")).unwrap();
        fs::write(root.join("data").join("S").join("saves").join("a.sav"), b"SAVE").unwrap();
        fs::create_dir_all(root.join("cache")).unwrap();
        fs::write(root.join("cache").join("c.bin"), b"SHADER").unwrap();
        fs::write(root.join("bin").join("larp-tr.exe"), b"EXE").unwrap();
        (root, p)
    }

    fn run_apply(p: &PathConfig, pl: &Payload, stamp: &str) -> Result<InstallReport, String> {
        let mut rep = InstallReport { ok: true, ..Default::default() };
        apply(p, pl, "XeMFG", "abc", stamp, &mut rep).map(|_| rep)
    }

    #[test]
    fn release_list_picks_first_stable_archive_and_flags_reviewed() {
        let body = r#"[{"tag_name":"next","draft":false,"prerelease":true,"assets":[{"name":"a.7z","browser_download_url":"https://github.com/eziogg/XeMFG-on-larp/releases/download/next/a.7z","size":1}]},
          {"tag_name":"XeMFG","draft":false,"prerelease":false,"published_at":"2026-12-07T13:59:21Z","assets":[
            {"name":"notes.txt","browser_download_url":"https://github.com/eziogg/XeMFG-on-larp/releases/download/XeMFG/notes.txt","size":3},
            {"id":4242,"name":"bin.7z","browser_download_url":"https://github.com/eziogg/XeMFG-on-larp/releases/download/XeMFG/bin.7z","size":41364152,"digest":"sha256:637C369B978E0E64D8710764AD9F09D1EFED363F385F332969B68BD7CD2D55FA"}]}]"#;
        let r = parse_releases(body).unwrap();
        assert_eq!(r.tag, "XeMFG");
        assert_eq!(r.asset, "bin.7z");
        assert_eq!(r.size, 41364152);
        assert!(r.reviewed());
        assert_eq!(r.api_url, "https://api.github.com/repos/eziogg/XeMFG-on-larp/releases/assets/4242");
        let other = body.replace("637C369B", "00000000").replace("637c369b", "00000000");
        assert!(!parse_releases(&other).unwrap().reviewed());
    }

    #[test]
    fn unofficial_download_urls_are_refused() {
        let evil = r#"[{"tag_name":"v1","assets":[{"name":"bin.7z","browser_download_url":"https://evil.example/bin.7z","size":1}]}]"#;
        assert!(parse_releases(evil).is_err());
        assert!(is_official_url("https://github.com/eziogg/XeMFG-on-larp/releases/download/XeMFG/bin.7z"));
        assert!(!is_official_url("https://github.com/eziogg/XeMFG-on-larp-fake/releases/download/XeMFG/bin.7z"));
        assert!(!is_official_url("https://github.com/someone/XeMFG-on-larp/releases/download/XeMFG/bin.7z"));
        assert!(parse_releases("[]").is_err());
    }

    #[test]
    fn entry_names_are_normalised() {
        assert_eq!(normalise("bin/dxgi.dll"), "dxgi.dll");
        assert_eq!(normalise("bin\\RTXMFG-XeSS\\libxell.dll"), "rtxmfg-xess/libxell.dll");
        assert_eq!(normalise("XeMFG-on-larp/bin/winmm.dll"), "winmm.dll");
        assert_eq!(normalise("./OptiScaler.ini"), "optiscaler.ini");
    }

    #[test]
    fn timeout_10060_gets_a_clear_turkish_message() {
        let raw = "https://x: Connection Failed: Connect error: A connection attempt failed because the connected party did not properly respond after a period of time (os error 10060)";
        let m = friendly_net_error(raw);
        assert!(m.contains("zaman aşımı") && m.contains("10060"), "{m}");
        assert!(friendly_net_error("dns error: failed to lookup address").contains("DNS"));
        assert!(friendly_net_error("HTTP 403").contains("belirteci"));
        assert!(friendly_net_error("weird").contains("indirilemedi"));
    }

    #[test]
    fn fresh_ini_drops_the_authors_paths() {
        let t = fresh_ini(INI.as_bytes(), "..\\mods\\optiscaler");
        assert!(!t.contains("F:\\larp"), "{t}");
        assert_eq!(crate::conflicts::ini_value(&t, "Libraries", "FfxDx12Path").as_deref(), Some("auto"));
        assert_eq!(crate::conflicts::ini_value(&t, "Libraries", "NvngxFeaturePath").as_deref(), Some("auto"));
        assert_eq!(crate::conflicts::ini_value(&t, "Libraries", "OptiDllPath").as_deref(), Some("..\\mods\\optiscaler"));
        assert_eq!(crate::conflicts::ini_value(&t, "Hotfix", "CheckForUpdate").as_deref(), Some("false"));
        // The comment line with an example path is left alone.
        assert!(t.contains("; Example path: C:\\Windows\\Fonts\\comic.ttf"));
    }

    #[test]
    fn validate_rejects_a_swapped_dll() {
        let mut pl = payload("a");
        assert!(pl.validate().is_ok());
        pl.files.insert("winmm.dll".into(), pe("not it", 6 * 1024 * 1024, 2));
        assert!(pl.validate().is_err());
        let mut pl = payload("a");
        pl.files.insert("dxgi.dll".into(), b"MZ tiny".to_vec());
        assert!(pl.validate().is_err());
        let mut pl = payload("a");
        pl.files.remove("libxess.dll");
        assert!(pl.validate().is_err());
    }

    #[test]
    fn install_uses_no_proxy_names_and_leaves_patch_saves_and_cache_alone() {
        let (root, p) = project("layout");
        let patch_before = sha_file(&root.join("mods").join("winmm.dll"));
        let rep = run_apply(&p, &payload("0.9.5"), "20261210-000001").unwrap();
        assert!(rep.lines.iter().all(|(e, _)| !*e));
        assert!(root.join("mods").join("optiscaler.dll").is_file());
        assert!(root.join("mods").join("optiscaler").join("libxess_fg.dll").is_file());
        assert!(root.join("mods").join("mfg").join("winmm.dll").is_file());
        assert!(root.join("mods").join("mfg").join("RTXMFG-XeSS").join("libxess_fg.dll").is_file());
        assert!(!root.join("mods").join("mfg").join("RTXMFG-XeSS").join("libxess.dll").exists());
        assert!(root.join("bin").join("RTXMFG-Universal.json").is_file());
        // No proxy DLL beside the game exe.
        assert!(!root.join("bin").join("winmm.dll").exists());
        assert!(!root.join("bin").join("dxgi.dll").exists());
        // Turkish patch, saves, shader cache, exe untouched.
        assert_eq!(sha_file(&root.join("mods").join("winmm.dll")), patch_before);
        assert_eq!(fs::read(root.join("data").join("S").join("saves").join("a.sav")).unwrap(), b"SAVE");
        assert_eq!(fs::read(root.join("cache").join("c.bin")).unwrap(), b"SHADER");
        assert_eq!(fs::read(root.join("bin").join("larp-tr.exe")).unwrap(), b"EXE");
        // The loader only sees top-level mods: nothing but optiscaler.dll was added there.
        let mut loadable: Vec<String> = fs::read_dir(root.join("mods"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| mods::is_loadable(n))
            .collect();
        loadable.sort();
        assert_eq!(loadable, vec!["optiscaler.dll".to_string(), "winmm.dll".to_string()]);
        // Ini written with the profile and no author paths.
        let ini = fs::read_to_string(root.join("mods").join("OptiScaler.ini")).unwrap();
        assert_eq!(crate::conflicts::ini_value(&ini, "FrameGen", "FGOutput").as_deref(), Some("XeFG"));
        assert_eq!(crate::conflicts::ini_value(&ini, "XeFG", "InterpolationCount").as_deref(), Some("5"));
        assert!(!ini.contains("F:\\"));
        let st = status(&p, false, true);
        assert!(st.installed && st.healthy(), "{st:?}");
        assert!(st.blockers.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn uninstall_restores_originals_and_ini_values() {
        let (root, p) = project("uninstall");
        let old_opti = pe("OptiScaler OLD", 4096, 9);
        fs::write(root.join("mods").join("optiscaler.dll"), &old_opti).unwrap();
        let user_ini = INI.replace("FGOutput=auto", "FGOutput=nofg");
        fs::write(root.join("mods").join("OptiScaler.ini"), &user_ini).unwrap();
        fs::write(root.join("bin").join("RTX40MFG-UI.ini"), b"ToggleKey=65\r\n").unwrap();
        run_apply(&p, &payload("0.9.5"), "20261210-000002").unwrap();
        // Replaced file is in the backup, the user's settings file stayed.
        assert!(root.join("mods").join("xemfg").join("backup").join("20261210-000002").join("mods").join("optiscaler.dll").is_file());
        assert_eq!(fs::read(root.join("bin").join("RTX40MFG-UI.ini")).unwrap(), b"ToggleKey=65\r\n");
        let ini = fs::read_to_string(root.join("mods").join("OptiScaler.ini")).unwrap();
        assert_eq!(crate::conflicts::ini_value(&ini, "FrameGen", "FGOutput").as_deref(), Some("XeFG"));

        let rep = uninstall(&p, "larp-tr.exe");
        assert!(rep.ok, "{:?}", rep.lines);
        assert_eq!(fs::read(root.join("mods").join("optiscaler.dll")).unwrap(), old_opti);
        assert_eq!(fs::read_to_string(root.join("mods").join("OptiScaler.ini")).unwrap(), user_ini);
        assert!(!root.join("mods").join("optiscaler").join("libxess.dll").exists());
        assert!(!root.join("mods").join("mfg").join("winmm.dll").exists());
        assert!(!root.join("bin").join("RTXMFG-Universal.json").exists());
        assert_eq!(fs::read(root.join("bin").join("RTX40MFG-UI.ini")).unwrap(), b"ToggleKey=65\r\n");
        assert_eq!(fs::read(root.join("mods").join("winmm.dll")).unwrap(), b"TURKISH-PATCH");
        assert!(load_manifest(&p).is_none());
        assert!(!status(&p, false, false).installed);
        // Nothing was deleted: the removed files are kept.
        assert!(root.join("mods").join("patch-backup").read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with("-xemfg-removed")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn identical_optiscaler_from_the_other_card_is_left_alone() {
        let (root, p) = project("same");
        let pl = payload("0.9.5");
        fs::write(root.join("mods").join("optiscaler.dll"), pl.get("dxgi.dll").unwrap()).unwrap();
        run_apply(&p, &pl, "20261210-000003").unwrap();
        let m = load_manifest(&p).unwrap();
        let e = m.entries.iter().find(|e| e.rel == "mods\\optiscaler.dll").unwrap();
        assert_eq!(e.action, Action::Same);
        uninstall(&p, "larp-tr.exe");
        assert_eq!(fs::read(root.join("mods").join("optiscaler.dll")).unwrap(), *pl.get("dxgi.dll").unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn update_keeps_the_pre_install_original() {
        let (root, p) = project("update");
        let old_opti = pe("OptiScaler OLD", 4096, 9);
        fs::write(root.join("mods").join("optiscaler.dll"), &old_opti).unwrap();
        run_apply(&p, &payload("0.9.5"), "20261210-000004").unwrap();
        run_apply(&p, &payload("0.9.6"), "20261210-000005").unwrap();
        let got = fs::read(root.join("mods").join("optiscaler.dll")).unwrap();
        assert!(contains_text(&got, "0.9.6"));
        let rep = uninstall(&p, "larp-tr.exe");
        assert!(rep.ok, "{:?}", rep.lines);
        assert_eq!(fs::read(root.join("mods").join("optiscaler.dll")).unwrap(), old_opti);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_changed_after_install_is_left_on_uninstall() {
        let (root, p) = project("modified");
        run_apply(&p, &payload("0.9.5"), "20261210-000006").unwrap();
        fs::write(root.join("mods").join("optiscaler.dll"), b"USER-BUILD").unwrap();
        let st = status(&p, false, false);
        assert_eq!(st.modified, vec!["mods\\optiscaler.dll".to_string()]);
        let rep = uninstall(&p, "larp-tr.exe");
        assert!(rep.ok);
        assert_eq!(fs::read(root.join("mods").join("optiscaler.dll")).unwrap(), b"USER-BUILD");
        assert!(!root.join("mods").join("mfg").join("winmm.dll").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn second_copies_block_the_install_and_change_nothing() {
        let (root, p) = project("blockers");
        fs::write(root.join("bin").join("dxgi.dll"), pe("OptiScaler proxy", 4096, 7)).unwrap();
        assert!(run_apply(&p, &payload("x"), "s1").is_err());
        fs::remove_file(root.join("bin").join("dxgi.dll")).unwrap();
        fs::write(root.join("bin").join("winmm.dll"), pe("some unlocker", 6 * 1024 * 1024, 7)).unwrap();
        assert!(run_apply(&p, &payload("x"), "s2").is_err());
        assert!(!status(&p, false, false).blockers.is_empty());
        assert!(!root.join("mods").join("optiscaler.dll").exists());
        assert!(!root.join("mods").join("mfg").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_existing_bin_mfg_unlocker_is_updated_in_place() {
        let (root, p) = project("binmfg");
        fs::create_dir_all(root.join("bin").join("mfg")).unwrap();
        let old = pe("MFG Unlocker old", 5 * 1024 * 1024, 8);
        fs::write(root.join("bin").join("mfg").join("MFGUnlocker.dll"), &old).unwrap();
        run_apply(&p, &payload("x"), "s3").unwrap();
        assert!(!root.join("mods").join("mfg").join("winmm.dll").exists());
        assert!(contains_text(&fs::read(root.join("bin").join("mfg").join("MFGUnlocker.dll")).unwrap(), "1.7.3"));
        uninstall(&p, "larp-tr.exe");
        assert_eq!(fs::read(root.join("bin").join("mfg").join("MFGUnlocker.dll")).unwrap(), old);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn latest_is_told_by_digest_then_tag() {
        let rel = |sha: Option<&str>, tag: &str| Release {
            tag: tag.into(),
            asset: "bin.7z".into(),
            url: String::new(),
            api_url: String::new(),
            size: 1,
            sha256: sha.map(String::from),
            published: String::new(),
        };
        let mut st = XeStatus { installed: true, tag: Some("XeMFG".into()), archive_sha: Some("aa".into()), ..Default::default() };
        assert_eq!(is_latest(&st, Some(&rel(Some("aa"), "XeMFG"))), Some(true));
        assert_eq!(is_latest(&st, Some(&rel(Some("bb"), "XeMFG"))), Some(false));
        st.archive_sha = None;
        assert_eq!(is_latest(&st, Some(&rel(None, "XeMFG"))), Some(true));
        assert_eq!(is_latest(&XeStatus::default(), Some(&rel(None, "XeMFG"))), None);
        assert_eq!(is_latest(&st, None), None);
    }

    fn snapshot(root: &Path) -> std::collections::BTreeMap<String, String> {
        fn walk(dir: &Path, root: &Path, out: &mut std::collections::BTreeMap<String, String>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                if rel.starts_with("mods\\xemfg") {
                    continue;
                }
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    out.insert(rel, sha_file(&path).unwrap_or_default());
                }
            }
        }
        let mut m = std::collections::BTreeMap::new();
        walk(root, root, &mut m);
        m
    }

    /// Dry run on a COPY of a real project (XEMFG_DRYRUN_ROOT) with the archive already on disk
    /// (XEMFG_ARCHIVE): install, status, uninstall, and the folder is compared before and after.
    #[test]
    #[ignore]
    fn dry_run_on_a_copy_of_a_real_project() {
        let root = PathBuf::from(std::env::var("XEMFG_DRYRUN_ROOT").expect("XEMFG_DRYRUN_ROOT"));
        let archive = PathBuf::from(std::env::var("XEMFG_ARCHIVE").expect("XEMFG_ARCHIVE"));
        let p = paths(&root);
        let before = snapshot(&root);
        let pl = extract(&archive).expect("extract");
        pl.validate().expect("validate");
        let mut rep = InstallReport { ok: true, ..Default::default() };
        apply(&p, &pl, "XeMFG", "637c369b978e0e64d8710764ad9f09d1efed363f385f332969b68bd7cd2d55fa", "dry1", &mut rep).expect("apply");
        for (e, l) in &rep.lines {
            println!("INSTALL {} {l}", if *e { "ERR" } else { "ok " });
        }
        let st = status(&p, false, true);
        println!("STATUS installed={} healthy={} missing={:?} modified={:?} blockers={:?}", st.installed, st.healthy(), st.missing, st.modified, st.blockers);
        let m = load_manifest(&p).unwrap();
        for e in &m.entries {
            println!("ENTRY {:?} {}", e.action, e.rel);
        }
        println!("INI {} changes, created={}", m.ini_changes.len(), m.ini_created);
        // Second apply = no-op update.
        let mut rep2 = InstallReport { ok: true, ..Default::default() };
        apply(&p, &pl, "XeMFG", "637c369b978e0e64d8710764ad9f09d1efed363f385f332969b68bd7cd2d55fa", "dry2", &mut rep2).expect("re-apply");
        println!("REAPPLY changes={}", load_manifest(&p).unwrap().ini_changes.len());
        let u = uninstall(&p, "larp-tr.exe");
        for (e, l) in &u.lines {
            println!("UNINSTALL {} {l}", if *e { "ERR" } else { "ok " });
        }
        assert!(u.ok);
        let after = snapshot(&root);
        let mut diffs = 0;
        for (k, v) in &before {
            if after.get(k) != Some(v) {
                diffs += 1;
                println!("DIFF changed/missing: {k}");
            }
        }
        for k in after.keys() {
            if !before.contains_key(k) {
                diffs += 1;
                println!("DIFF new file left: {k}");
            }
        }
        println!("DIFFS={diffs}");
    }

    /// Network: the real release (run with --ignored). Checks the digest, the download route
    /// through api.github.com, the extraction of the BCJ2 archive and a full install/uninstall.
    #[test]
    #[ignore]
    fn live_release_installs_and_uninstalls() {
        let rel = fetch_latest("").expect("release");
        println!("{} {} {:?} reviewed={}", rel.tag, rel.asset, rel.sha256, rel.reviewed());
        assert!(rel.reviewed());
        let (root, p) = project("live");
        let mut rep = InstallReport { ok: true, ..Default::default() };
        let dest = root.join("dl.7z");
        // Second route first (api.github.com), then the normal one.
        let api = Release { url: String::new(), ..rel.clone() };
        let h = [("Accept", "application/octet-stream".to_string())];
        match try_download(&api.api_url, &h, &rel, &dest) {
            Ok(s) => println!("api route ok {s}"),
            Err(DlErr::Net(m)) | Err(DlErr::Bad(m)) => println!("api route failed: {m}"),
        }
        let _ = fs::remove_file(&dest);
        let sha = download(&rel, &dest, "", &mut rep).expect("download");
        assert_eq!(Some(sha.as_str()), rel.sha256.as_deref());
        let pl = extract(&dest).expect("extract");
        pl.validate().expect("validate");
        let mut rep2 = InstallReport { ok: true, ..Default::default() };
        apply(&p, &pl, &rel.tag, &sha, "live1", &mut rep2).expect("apply");
        assert!(status(&p, false, true).healthy());
        let u = uninstall(&p, "larp-tr.exe");
        assert!(u.ok, "{:?}", u.lines);
        let _ = fs::remove_dir_all(&root);
    }
}
