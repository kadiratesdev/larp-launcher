//! OptiScaler as a one-click mod on the Modlar page (v1.8.0).
//!
//! Source: the official GitHub releases of optiscaler/OptiScaler (GPL-3.0). The release asset is
//! a `.7z` (BCJ2 + LZMA2); its SHA-256 comes from GitHub's `digest` field and is checked before
//! anything is extracted.
//!
//! Layout (chosen so nothing collides with the Turkish patch `mods\winmm.dll` or MFG Unlocker
//! `winmm.dll`, and so larp's own mods loader picks OptiScaler up):
//! * active   = `<larp>\mods\optiscaler.dll`  (OptiScaler 0.9 recognises its own name
//!   "optiscaler.dll"/"optiscaler.asi" as a working mode; larp loads top-level `.dll`/`.asi` in
//!   `mods\` at start, before the D3D12 device and before NGX is loaded),
//! * its libraries (FSR/XeSS/Fakenvapi/Nukem FG/D3D12_Optiscaler) = `<larp>\mods\optiscaler\`
//!   (a sub-folder, so larp does not load them as separate mods),
//! * its ini = `<larp>\mods\OptiScaler.ini` (OptiScaler reads the ini next to its own DLL), with
//!   `OptiDllPath=..\mods\optiscaler` (relative paths are resolved against the exe folder `bin\`),
//! * disabled = `<larp>\mods\disabled\optiscaler*.dll`.
//! Nothing is deleted: "Kaldır" moves the DLL to `mods\disabled\`, an update moves the old DLL
//! and the old libraries folder there first, and an existing ini is kept.

use crate::i18n::tr;
use crate::mods::{self, InstallReport};
use crate::tf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const REPO: &str = "optiscaler/OptiScaler";
pub const PAGE: &str = "https://github.com/optiscaler/OptiScaler";
/// Name the DLL gets in `mods\`. OptiScaler treats this name as its "OptiScaler.dll" mode.
pub const DLL: &str = "optiscaler.dll";
/// Name of the DLL inside the release archive.
const ARCHIVE_DLL: &str = "OptiScaler.dll";
pub const LIBS_DIR: &str = "optiscaler";
pub const INI: &str = "OptiScaler.ini";
const STATE_FILE: &str = "optiscaler.json";
const MIN_ARCHIVE: u64 = 5 * 1024 * 1024;
const MAX_ARCHIVE: u64 = 400 * 1024 * 1024;

/// Files from the archive that go into `mods\optiscaler\` (DX12 on Windows). Vulkan and DX11-only
/// libraries, the setup scripts and the readme are not extracted.
const LIB_FILES: &[&str] = &[
    "amd_fidelityfx_dx12.dll",
    "amd_fidelityfx_upscaler_dx12.dll",
    "amd_fidelityfx_framegeneration_dx12.dll",
    "libxess.dll",
    "libxess_fg.dll",
    "libxell.dll",
    "fakenvapi.dll",
    "fakenvapi.ini",
    "dlssg_to_fsr3_amd_is_better.dll",
    "D3D12_Optiscaler/D3D12Core.dll",
    "Licenses/DirectX_LICENSE.txt",
    "Licenses/FidelityFX_v1_LICENSE.md",
    "Licenses/FidelityFX_v2_LICENSE.md",
    "Licenses/XeSS_LICENSE.txt",
];

/// DLL names OptiScaler can be renamed to as a proxy next to the game exe. A file with one of
/// these names in `bin\` that is OptiScaler itself means a second copy.
const PROXY_NAMES: &[&str] =
    &["dxgi.dll", "winmm.dll", "version.dll", "dbghelp.dll", "d3d12.dll", "wininet.dll", "winhttp.dll", "nvngx.dll", "_nvngx.dll"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub asset: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 from GitHub's asset `digest`, if GitHub gave one.
    pub sha256: Option<String>,
}

/// The newest stable release that has an `Optiscaler_*.7z` asset.
pub fn fetch_latest(token: &str) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = crate::github::api_get(&url, token, 300).map_err(|e| e.message())?;
    parse_release(&body)
}

pub fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| tf!("Sürüm bilgisi okunamadı: {0}", e))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
    if v.get("prerelease").and_then(|p| p.as_bool()) == Some(true) || tag.eq_ignore_ascii_case("nightly") {
        return Err(tr("En yeni OptiScaler sürümü ön sürüm (nightly); kurulmadı.").to_string());
    }
    let assets = v.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    for a in assets {
        let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let l = name.to_ascii_lowercase();
        if l.starts_with("optiscaler") && l.ends_with(".7z") {
            let url = a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
            if !is_official_url(&url) {
                return Err(tr("OptiScaler indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
            }
            let sha256 = a
                .get("digest")
                .and_then(|d| d.as_str())
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(|d| d.to_ascii_lowercase());
            return Ok(Release {
                tag,
                asset: name.to_string(),
                url,
                size: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                sha256,
            });
        }
    }
    Err(tf!("{0} sürümünde OptiScaler .7z dosyası yok.", tag))
}

/// Only `https://github.com/optiscaler/OptiScaler/releases/download/...`.
pub fn is_official_url(url: &str) -> bool {
    url.strip_prefix("https://github.com/")
        .and_then(|rest| rest.strip_prefix(REPO))
        .is_some_and(|rest| rest.starts_with("/releases/download/"))
}

// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

fn active_dll(p: &crate::config::PathConfig) -> PathBuf {
    mods::mods_dir(p).join(DLL)
}
pub fn libs_dir(p: &crate::config::PathConfig) -> PathBuf {
    mods::mods_dir(p).join(LIBS_DIR)
}
pub fn ini_path(p: &crate::config::PathConfig) -> PathBuf {
    mods::mods_dir(p).join(INI)
}

/// `OptiDllPath` value: where OptiScaler looks for its libraries, relative to the exe folder
/// (`bin\`). `<larp>\bin` -> `<larp>\mods\optiscaler` is `..\mods\optiscaler`.
pub fn opti_dll_path_value(p: &crate::config::PathConfig) -> String {
    let bin = p.bin_dir();
    let libs = libs_dir(p);
    match libs.strip_prefix(p.larp_path()) {
        Ok(rel) if bin.parent() == Some(p.larp_path().as_path()) => format!("..\\{}", rel.display()).replace('/', "\\"),
        _ => libs.display().to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Installed state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    tag: String,
    /// SHA-256 of the installed `mods\optiscaler.dll`.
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

/// Does the file look like OptiScaler (contains the ASCII or UTF-16 text "OptiScaler")?
pub fn looks_like_optiscaler(p: &Path) -> bool {
    let Ok(b) = fs::read(p) else { return false };
    if b.len() < 2 || &b[..2] != b"MZ" {
        return false;
    }
    let needle = b"OptiScaler";
    if b.windows(needle.len()).any(|w| w == needle) {
        return true;
    }
    let wide: Vec<u8> = needle.iter().flat_map(|c| [*c, 0]).collect();
    b.windows(wide.len()).any(|w| w == wide.as_slice())
}

/// Disabled copies: `mods\disabled\optiscaler.dll`, `optiscaler-<stamp>.dll`.
fn disabled_copies(p: &crate::config::PathConfig) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(mods::disabled_dir(p))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|q| {
                    q.is_file()
                        && q.file_name().is_some_and(|n| {
                            let n = n.to_string_lossy().to_ascii_lowercase();
                            n == DLL || (n.starts_with("optiscaler-") && n.ends_with(".dll"))
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn free_disabled_path(p: &crate::config::PathConfig, stem: &str, ext: &str) -> PathBuf {
    let dir = mods::disabled_dir(p);
    let first = if ext.is_empty() { dir.join(stem) } else { dir.join(format!("{stem}.{ext}")) };
    if !first.exists() {
        return first;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let name = |suffix: &str| {
        if ext.is_empty() { format!("{stem}-{stamp}{suffix}") } else { format!("{stem}-{stamp}{suffix}.{ext}") }
    };
    let mut cand = dir.join(name(""));
    let mut i = 1;
    while cand.exists() {
        cand = dir.join(name(&format!("-{i}")));
        i += 1;
    }
    cand
}

/// Other OptiScaler copies that would load as a proxy next to the game exe (`bin\dxgi.dll` ...).
pub fn other_copies(p: &crate::config::PathConfig) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [p.bin_dir(), p.larp_path()] {
        for n in PROXY_NAMES {
            let f = dir.join(n);
            if f.is_file() && looks_like_optiscaler(&f) && !out.contains(&f) {
                out.push(f);
            }
        }
    }
    // mods\optiscaler.asi would be a second copy loaded by the mods loader.
    let asi = mods::mods_dir(p).join("optiscaler.asi");
    if asi.is_file() {
        out.push(asi);
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptiStatus {
    pub active: bool,
    pub disabled: Vec<PathBuf>,
    pub libs_present: bool,
    pub ini_present: bool,
    pub sha: Option<String>,
    /// Tag recorded when the launcher installed this exact DLL.
    pub installed_tag: Option<String>,
    /// Other OptiScaler copies (proxy names in `bin\`, `optiscaler.asi`).
    pub others: Vec<PathBuf>,
    /// `LARP_NO_MODS` is on, so larp will not load `mods\`.
    pub no_mods: bool,
}

pub fn status(p: &crate::config::PathConfig, no_mods: bool) -> OptiStatus {
    let active = active_dll(p);
    let mut st = OptiStatus {
        active: active.is_file(),
        disabled: disabled_copies(p),
        libs_present: libs_dir(p).join("libxess.dll").is_file() || libs_dir(p).join("amd_fidelityfx_upscaler_dx12.dll").is_file(),
        ini_present: ini_path(p).is_file(),
        others: other_copies(p),
        no_mods,
        ..Default::default()
    };
    let file = if st.active { Some(active) } else { st.disabled.last().cloned() };
    st.sha = file.as_deref().and_then(sha_file_cached);
    let rec = load_state();
    if !rec.tag.is_empty() && st.sha.as_deref() == Some(rec.dll_sha256.as_str()) {
        st.installed_tag = Some(rec.tag);
    }
    st
}

/// Is the installed DLL from the newest release? `None` when it cannot be told.
pub fn is_latest(st: &OptiStatus, latest: Option<&Release>) -> Option<bool> {
    let latest = latest?;
    st.sha.as_deref()?;
    st.installed_tag.as_deref().map(|t| t == latest.tag)
}

// ---------------------------------------------------------------------------------------------
// Download + extract
// ---------------------------------------------------------------------------------------------

fn guard_game(exe_name: &str) -> Result<(), String> {
    if crate::patch::process_running(exe_name) {
        return Err(tf!("Oyun çalışıyor ({0}); önce kapatın.", exe_name));
    }
    Ok(())
}

fn download(rel: &Release, dest: &Path) -> Result<String, String> {
    if !is_official_url(&rel.url) {
        return Err(tr("OptiScaler indirme adresi resmî GitHub deposunda değil; indirilmedi.").to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(900))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let resp = agent.get(&rel.url).call().map_err(|e| tf!("OptiScaler indirilemedi: {0}", e))?;
    let mut reader = resp.into_reader().take(MAX_ARCHIVE + 1);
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
        out.write_all(&buf[..n]).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    }
    drop(out);
    if !(MIN_ARCHIVE..=MAX_ARCHIVE).contains(&total) || (rel.size > 0 && total != rel.size) {
        let _ = fs::remove_file(dest);
        return Err(tf!("İndirilen OptiScaler arşivi beklenen boyutta değil ({0} bayt, beklenen {1}).", total, rel.size));
    }
    let got = hex::encode(h.finalize());
    let mut magic = [0u8; 6];
    let is_7z = File::open(dest).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && &magic == b"7z\xBC\xAF\x27\x1C";
    if !is_7z {
        let _ = fs::remove_file(dest);
        return Err(tr("İndirilen dosya bir 7z arşivi değil.").to_string());
    }
    match rel.sha256.as_deref() {
        Some(want) if got != want => {
            let _ = fs::remove_file(dest);
            Err(tr("OptiScaler SHA-256 doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string())
        }
        None => {
            let _ = fs::remove_file(dest);
            Err(tr("GitHub bu dosya için SHA-256 vermedi; doğrulanamayan arşiv kurulmadı.").to_string())
        }
        Some(_) => Ok(got),
    }
}

struct Extracted {
    dll: Vec<u8>,
    ini: Vec<u8>,
    libs: Vec<(String, Vec<u8>)>,
}

/// Pull only the needed entries out of the verified 7z.
fn extract(archive: &Path) -> Result<Extracted, String> {
    let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
        .map_err(|e| tf!("7z arşivi açılamadı: {0}", e))?;
    let mut dll = None;
    let mut ini = None;
    let mut libs = Vec::new();
    let mut err: Option<String> = None;
    let res = reader.for_each_entries(|e, rd| {
        if e.is_directory() {
            io::copy(rd, &mut io::sink())?;
            return Ok(true);
        }
        let name = e.name().replace('\\', "/");
        let want_lib = LIB_FILES.iter().any(|f| f.eq_ignore_ascii_case(&name));
        if name.eq_ignore_ascii_case(ARCHIVE_DLL) || name.eq_ignore_ascii_case(INI) || want_lib {
            if e.size() > 512 * 1024 * 1024 {
                err = Some(tf!("Arşivdeki {0} beklenmedik boyutta.", name));
                return Ok(false);
            }
            let mut buf = Vec::with_capacity(e.size() as usize);
            rd.read_to_end(&mut buf)?;
            if name.eq_ignore_ascii_case(ARCHIVE_DLL) {
                dll = Some(buf);
            } else if name.eq_ignore_ascii_case(INI) {
                ini = Some(buf);
            } else {
                libs.push((name, buf));
            }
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
    let dll = dll.ok_or_else(|| tr("Arşivde OptiScaler.dll yok.").to_string())?;
    if dll.len() < 2 || &dll[..2] != b"MZ" {
        return Err(tr("Arşivdeki OptiScaler.dll bir Windows DLL'i değil.").to_string());
    }
    let ini = ini.ok_or_else(|| tr("Arşivde OptiScaler.ini yok.").to_string())?;
    if !libs.iter().any(|(n, _)| n.eq_ignore_ascii_case("amd_fidelityfx_upscaler_dx12.dll")) {
        return Err(tr("Arşivde amd_fidelityfx_upscaler_dx12.dll yok.").to_string());
    }
    Ok(Extracted { dll, ini, libs })
}

/// Set `key=value` inside `[section]` of an ini text, keeping every other line (comments too).
/// Adds the key at the end of the section, or the section at the end, when missing.
pub fn set_ini_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.split(nl).map(|s| s.to_string()).collect();
    let header = format!("[{}]", section.to_ascii_lowercase());
    let mut in_section = false;
    let mut section_end: Option<usize> = None;
    for i in 0..lines.len() {
        let t = lines[i].trim();
        if t.starts_with('[') && t.ends_with(']') {
            if in_section {
                section_end = Some(i);
                break;
            }
            in_section = t.to_ascii_lowercase() == header;
            continue;
        }
        if in_section && !t.starts_with(';') {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    lines[i] = format!("{key}={value}");
                    return lines.join(nl);
                }
            }
        }
    }
    if in_section {
        let at = section_end.unwrap_or(lines.len());
        // Insert before trailing blank lines of the section.
        let mut at = at;
        while at > 0 && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
        lines.insert(at, format!("{key}={value}"));
    } else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{section}]"));
        lines.push(format!("{key}={value}"));
    }
    lines.join(nl)
}

/// Launcher defaults for a fresh OptiScaler.ini: libraries from `mods\optiscaler\`, a log file
/// next to the DLL (`mods\OptiScaler.log`) so a test can be checked, no update check pop-up.
pub fn default_ini(archive_ini: &[u8], opti_dll_path: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(archive_ini).to_string();
    let t = set_ini_value(&text, "Libraries", "OptiDllPath", opti_dll_path);
    let t = set_ini_value(&t, "Log", "LogToFile", "true");
    let t = set_ini_value(&t, "Log", "LogLevel", "2");
    let t = set_ini_value(&t, "Hotfix", "CheckForUpdate", "false");
    t.into_bytes()
}

// ---------------------------------------------------------------------------------------------
// Install / update / remove / enable
// ---------------------------------------------------------------------------------------------

fn move_aside(p: &crate::config::PathConfig, from: &Path, stem: &str, ext: &str, rep: &mut InstallReport) -> Result<PathBuf, String> {
    let to = free_disabled_path(p, stem, ext);
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| tf!("{0} oluşturulamadı: {1}", d.display(), e))?;
    }
    fs::rename(from, &to).map_err(|e| tf!("{0} taşınamadı (oyun açık olabilir): {1}", from.display(), e))?;
    rep.lines.push((
        false,
        tf!(
            "{0} -> mods\\disabled\\{1} (silinmedi).",
            from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        ),
    ));
    Ok(to)
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(path)?;
    f.write_all(data)?;
    f.sync_all()
}

/// Download, verify, extract and place OptiScaler. Old active DLL / libraries are moved to
/// `mods\disabled\` first. An existing `mods\OptiScaler.ini` is kept as it is.
pub fn install(p: &crate::config::PathConfig, rel: &Release, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let others = other_copies(p);
    if !others.is_empty() {
        for o in &others {
            rep.lines.push((true, tf!("Başka bir OptiScaler kopyası var: {0}. İki kopya çakışır; kurulmadı.", o.display())));
        }
        rep.ok = false;
        return rep;
    }
    let mods_dir = mods::mods_dir(p);
    if let Err(e) = fs::create_dir_all(&mods_dir) {
        rep.lines.push((true, tf!("{0} oluşturulamadı: {1}", mods_dir.display(), e)));
        rep.ok = false;
        return rep;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let tmp_archive = mods_dir.join(format!("optiscaler-{stamp}.7z.larp-download"));
    rep.lines.push((false, tf!("OptiScaler {0} indiriliyor ({1})...", rel.tag, rel.asset)));
    match download(rel, &tmp_archive) {
        Ok(sha) => rep.lines.push((false, tf!("Arşiv SHA-256 doğrulandı ({0}…).", &sha[..12]))),
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    }
    let ex = extract(&tmp_archive);
    let _ = fs::remove_file(&tmp_archive);
    let ex = match ex {
        Ok(x) => x,
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }

    // Stage everything in a temp folder inside mods\, then swap.
    let stage = mods_dir.join(format!(".optiscaler-stage-{stamp}"));
    let staged_dll = stage.join(DLL);
    let staged_libs = stage.join(LIBS_DIR);
    let mut staged = write_new(&staged_dll, &ex.dll);
    for (name, data) in &ex.libs {
        if staged.is_ok() {
            staged = write_new(&staged_libs.join(name), data);
        }
    }
    if let Err(e) = staged {
        let _ = fs::remove_dir_all(&stage);
        rep.lines.push((true, tf!("Geçici klasöre yazılamadı: {0}", e)));
        rep.ok = false;
        return rep;
    }

    let target = active_dll(p);
    let new_sha = sha_file(&staged_dll).unwrap_or_default();
    let same_dll = target.is_file() && sha_file(&target).as_deref() == Some(new_sha.as_str());
    if same_dll {
        let _ = fs::remove_file(&staged_dll);
    } else {
        if target.is_file() {
            if let Err(e) = move_aside(p, &target, "optiscaler", "dll", &mut rep) {
                let _ = fs::remove_dir_all(&stage);
                rep.lines.push((true, e));
                rep.ok = false;
                return rep;
            }
        }
        if let Err(e) = fs::rename(&staged_dll, &target) {
            let _ = fs::remove_dir_all(&stage);
            rep.lines.push((true, tf!("{0} yerine konamadı: {1}", DLL, e)));
            rep.ok = false;
            return rep;
        }
    }

    // Libraries: replace the folder, moving the old one aside (never delete).
    let libs = libs_dir(p);
    if libs.exists() {
        if let Err(e) = move_aside(p, &libs, "optiscaler-libs", "", &mut rep) {
            let _ = fs::remove_dir_all(&stage);
            rep.lines.push((true, e));
            rep.ok = false;
            return rep;
        }
    }
    if let Err(e) = fs::rename(&staged_libs, &libs) {
        let _ = fs::remove_dir_all(&stage);
        rep.lines.push((true, tf!("mods\\optiscaler\\ yerine konamadı: {0}", e)));
        rep.ok = false;
        return rep;
    }
    let _ = fs::remove_dir_all(&stage);

    // Ini: keep an existing one (user settings), else write the launcher defaults.
    let ini = ini_path(p);
    if ini.is_file() {
        rep.lines.push((false, tr("mods\\OptiScaler.ini zaten var; ayarlarınız korundu, dokunulmadı.").to_string()));
    } else {
        let data = default_ini(&ex.ini, &opti_dll_path_value(p));
        match write_new(&ini, &data) {
            Ok(()) => rep.lines.push((
                false,
                tf!("mods\\OptiScaler.ini yazıldı (OptiDllPath={0}, dosyaya log açık).", opti_dll_path_value(p)),
            )),
            Err(e) => rep.lines.push((true, tf!("OptiScaler.ini yazılamadı: {0}", e))),
        }
    }

    save_state(&State { tag: rel.tag.clone(), dll_sha256: new_sha });
    rep.changed = true;
    rep.lines.push((
        false,
        tf!("OptiScaler {0} kuruldu: mods\\{1} + mods\\optiscaler\\. Menü oyunda Insert ile açılır.", rel.tag, DLL),
    ));
    rep
}

/// "Kaldır": move `mods\optiscaler.dll` to `mods\disabled\`. Libraries and ini stay. Nothing deleted.
pub fn disable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let active = active_dll(p);
    if !active.is_file() {
        rep.lines.push((false, tf!("mods\\{0} yok.", DLL)));
        return rep;
    }
    match move_aside(p, &active, "optiscaler", "dll", &mut rep) {
        Ok(_) => {
            rep.changed = true;
            rep.lines.push((false, tr("OptiScaler devre dışı: oyun onu artık yüklemez. Etkinleştir ile geri gelir.").to_string()));
        }
        Err(e) => {
            rep.lines.push((true, e));
            rep.ok = false;
        }
    }
    rep
}

/// Move the newest disabled copy back to `mods\optiscaler.dll` (only if none is active).
pub fn enable(p: &crate::config::PathConfig, exe_name: &str) -> InstallReport {
    let mut rep = InstallReport { ok: true, ..Default::default() };
    if let Err(e) = guard_game(exe_name) {
        rep.lines.push((true, e));
        rep.ok = false;
        return rep;
    }
    let active = active_dll(p);
    if active.exists() {
        rep.lines.push((true, tf!("mods\\{0} zaten var; üzerine yazılmadı.", DLL)));
        rep.ok = false;
        return rep;
    }
    let Some(from) = disabled_copies(p).pop() else {
        rep.lines.push((false, tr("Devre dışı OptiScaler yok.").to_string()));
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
pub struct OptiUi {
    pub latest: Option<Release>,
    pub latest_error: Option<String>,
    pub checking: bool,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    pub status: OptiStatus,
    last_check: Option<Instant>,
    checked_once: bool,
    status_at: Option<Instant>,
    status_job: crate::bgstatus::Pending<OptiStatus>,
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
}

impl OptiUi {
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
    pub fn poll(&mut self, p: &crate::config::PathConfig, no_mods: bool) -> Option<(String, bool)> {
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
            self.status_job.start(move || status(&pc, no_mods));
        }
        toast
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-opti-test-{tag}-{}", std::process::id()));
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
    fn release_json_gives_7z_digest() {
        let body = r#"{"tag_name":"v0.9.5","prerelease":false,"assets":[
          {"name":"Optiscaler_0.9.5-final.20261116.7z","browser_download_url":"https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/Optiscaler_0.9.5-final.20261116.7z","size":70418897,"digest":"sha256:77E3ED76BED04E1FB32BACB5A72799FF172F3DA22ED5231C0CF3E84FE6761662"}]}"#;
        let r = parse_release(body).unwrap();
        assert_eq!(r.tag, "v0.9.5");
        assert_eq!(r.size, 70418897);
        assert_eq!(r.sha256.as_deref(), Some("77e3ed76bed04e1fb32bacb5a72799ff172f3da22ed5231c0cf3e84fe6761662"));
    }

    #[test]
    fn nightly_and_unofficial_urls_are_refused() {
        let nightly = r#"{"tag_name":"nightly","prerelease":true,"assets":[{"name":"OptiScaler_x.7z","browser_download_url":"https://github.com/optiscaler/OptiScaler/releases/download/nightly/OptiScaler_x.7z","size":1}]}"#;
        assert!(parse_release(nightly).is_err());
        let evil = r#"{"tag_name":"v1","assets":[{"name":"Optiscaler_v1.7z","browser_download_url":"https://evil.example/Optiscaler_v1.7z","size":1}]}"#;
        assert!(parse_release(evil).is_err());
        assert!(is_official_url("https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/a.7z"));
        assert!(!is_official_url("https://github.com/optiscaler-fake/OptiScaler/releases/download/v0.9.5/a.7z"));
    }

    #[test]
    fn ini_value_is_set_inside_its_section_only() {
        let ini = "[Upscalers]\r\nOptiDllPath=wrong-section\r\n\r\n[Libraries]\r\n; comment\r\nOptiDllPath=auto\r\nXeSSPath=auto\r\n\r\n[Log]\r\nLogToFile=auto\r\n";
        let out = set_ini_value(ini, "Libraries", "OptiDllPath", "..\\mods\\optiscaler");
        assert!(out.contains("[Upscalers]\r\nOptiDllPath=wrong-section"));
        assert!(out.contains("; comment\r\nOptiDllPath=..\\mods\\optiscaler\r\nXeSSPath=auto"));
        let out2 = set_ini_value(&out, "Log", "LogLevel", "2");
        assert!(out2.contains("[Log]\r\nLogToFile=auto\r\nLogLevel=2"));
        let out3 = set_ini_value("a=1\n", "Hotfix", "CheckForUpdate", "false");
        assert!(out3.ends_with("[Hotfix]\nCheckForUpdate=false"));
    }

    #[test]
    fn opti_dll_path_is_relative_to_bin() {
        let root = tmp("rel");
        let p = paths(&root);
        assert_eq!(opti_dll_path_value(&p), "..\\mods\\optiscaler");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disable_moves_and_enable_restores_without_deleting() {
        let root = tmp("toggle");
        let p = paths(&root);
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods").join(DLL), b"MZopti").unwrap();
        fs::write(root.join("mods").join(INI), b"[Libraries]\n").unwrap();
        let r = disable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed, "{:?}", r.lines);
        assert!(!root.join("mods").join(DLL).exists());
        assert!(root.join("mods").join("disabled").join(DLL).is_file());
        assert!(root.join("mods").join(INI).is_file(), "ini stays");
        let st = status(&p, false);
        assert!(!st.active && st.disabled.len() == 1);
        let r = enable(&p, "no-such-game.exe");
        assert!(r.ok && r.changed);
        assert!(root.join("mods").join(DLL).is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn proxy_copy_in_bin_is_detected() {
        let root = tmp("proxy");
        let p = paths(&root);
        fs::write(root.join("bin").join("dxgi.dll"), b"MZ....OptiScaler....").unwrap();
        fs::write(root.join("bin").join("SDL3.dll"), b"MZOptiScaler").unwrap();
        let o = other_copies(&p);
        assert_eq!(o.len(), 1);
        assert!(o[0].ends_with("dxgi.dll"));
        let _ = fs::remove_dir_all(&root);
    }

    /// Real archive, when available on the build machine: extraction picks the DLL, ini and libs.
    #[test]
    fn extracts_needed_files_from_real_archive() {
        let a = Path::new("/workspace/launcher-mods-notes/opti/os095.7z");
        if !a.is_file() {
            return;
        }
        let ex = extract(a).unwrap();
        assert_eq!(&ex.dll[..2], b"MZ");
        assert_eq!(hex::encode(Sha256::digest(&ex.dll)), "e2300905b2b7e6e14c8c4b02c0c555c4582fafc92a2e36e117ce027b7e259d59");
        assert!(ex.libs.iter().any(|(n, _)| n == "libxess.dll"));
        assert!(!ex.libs.iter().any(|(n, _)| n.contains("_vk")));
        let ini = default_ini(&ex.ini, "..\\mods\\optiscaler");
        let s = String::from_utf8_lossy(&ini);
        assert!(s.contains("OptiDllPath=..\\mods\\optiscaler"));
        assert!(s.contains("LogToFile=true"));
        assert!(s.contains("CheckForUpdate=false"));
    }
}
