//! Runtime dependency detector & automatic installer for Larp
//! (NVIDIA Streamline FG, Universal MFG Unlocker, D3D12 Agility SDK & VC++, DLSS, FSR).
//!
//! Safety guarantees:
//! * Uses selective HTTP `Range` extraction on official GitHub release zips so e.g.
//!   NVIDIA Streamline installs in ~5.5 MB instead of downloading the entire 276 MB SDK.
//! * Verifies CRC-32 for every extracted ZIP entry and SHA-256 against `SHA256SUMS.txt`
//!   for MFG Unlocker when available.
//! * Writes atomically via `<file>.larp-tmp` + rename.
//! * MFG Unlocker installs into `<larp_dir>\bin\mfg\winmm.dll` and NEVER touches
//!   `<larp_dir>\bin\winmm.dll` (where the Sirius Çeviri Turkish patch lives).

use crate::config::LauncherConfig;
use crate::github;
use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub const STREAMLINE_REPO: &str = "NVIDIA-RTX/Streamline";
pub const MFG_UNLOCKER_REPO: &str = "dashdogy/MFG-Unlocker";
pub const LARP_RUNTIME_REPO: &str = "larpcity/larp";

/// Core Streamline DLLs required by `LARP_FG_BACKEND=streamline` / MFG Unlocker.
pub const STREAMLINE_REQUIRED_DLLS: [&str; 6] = [
    "sl.interposer.dll",
    "sl.common.dll",
    "sl.dlss_g.dll",
    "sl.reflex.dll",
    "sl.pcl.dll",
    "nvngx_dlssg.dll",
];

const STREAMLINE_OPTIONAL_LICENSES: [&str; 4] = [
    "license.txt",
    "nis.license.txt",
    "nvngx_dlss.license.txt",
    "reflex.license.txt",
];

pub const CORE_D3D12_FILES: [&str; 2] = ["D3D12Core.dll", "d3d12SDKLayers.dll"];
pub const CORE_VC_FILES: [&str; 3] = ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

pub const DLSS_REQUIRED_FILES: [&str; 2] = ["nvngx_dlss.dll", "nvngx_dlssg.dll"];
const DLSS_ALL_FILES: [&str; 3] = ["nvngx_dlss.dll", "nvngx_dlssg.dll", "nvngx_dlssd.dll"];

pub const FSR_REQUIRED_FILES: [&str; 3] = [
    "amd_fidelityfx_loader_dx12.dll",
    "amd_fidelityfx_upscaler_dx12.dll",
    "amd_fidelityfx_framegeneration_dx12.dll",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuntimeDep {
    Streamline,
    MfgUnlocker,
    CoreRuntime,
    Dlss,
    Fsr,
}

impl RuntimeDep {
    pub const ALL: [RuntimeDep; 5] = [
        RuntimeDep::Streamline,
        RuntimeDep::MfgUnlocker,
        RuntimeDep::CoreRuntime,
        RuntimeDep::Dlss,
        RuntimeDep::Fsr,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RuntimeDep::Streamline => tr("NVIDIA Streamline (DLSS-G / Reflex)"),
            RuntimeDep::MfgUnlocker => tr("MFG Unlocker (mods\\mfg\\winmm.dll)"),
            RuntimeDep::CoreRuntime => tr("D3D12 Agility SDK ve VC++ Runtime"),
            RuntimeDep::Dlss => tr("NVIDIA DLSS DLL'leri"),
            RuntimeDep::Fsr => tr("AMD FidelityFX FSR DLL'leri"),
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            RuntimeDep::Streamline => "Streamline",
            RuntimeDep::MfgUnlocker => "MFG Unlocker",
            RuntimeDep::CoreRuntime => "D3D12 Agility",
            RuntimeDep::Dlss => "DLSS",
            RuntimeDep::Fsr => "FSR",
        }
    }

    pub fn source_repo(self) -> &'static str {
        match self {
            RuntimeDep::Streamline => STREAMLINE_REPO,
            RuntimeDep::MfgUnlocker => MFG_UNLOCKER_REPO,
            RuntimeDep::CoreRuntime | RuntimeDep::Dlss | RuntimeDep::Fsr => LARP_RUNTIME_REPO,
        }
    }

    pub fn approx_size(self) -> &'static str {
        match self {
            RuntimeDep::Streamline => "~6 MB",
            RuntimeDep::MfgUnlocker => "~5 MB",
            RuntimeDep::CoreRuntime => "~5 MB",
            RuntimeDep::Dlss => "~55 MB",
            RuntimeDep::Fsr => "~54 MB",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            RuntimeDep::Streamline => {
                tr("Streamline FG backend ve MFG Unlocker için gerekli (sl.interposer, sl.dlss_g, nvngx_dlssg)")
            }
            RuntimeDep::MfgUnlocker => {
                tr("RTX kartlarda 2x–6x Multi-Frame Generation açar (mods\\mfg\\winmm.dll, Türkçe yamaya dokunmaz)")
            }
            RuntimeDep::CoreRuntime => {
                tr("Larp D3D12 Enhanced Barriers çalışma zamanı (bin\\D3D12\\D3D12Core.dll ve VC++ DLL'leri)")
            }
            RuntimeDep::Dlss => tr("NVIDIA DLSS yükseltme ve Frame Generation modelleri (bin\\dlss\\)"),
            RuntimeDep::Fsr => tr("AMD FSR yükseltme ve Frame Generation kitaplıkları (bin\\fsr\\)"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DepCheck {
    pub dep: RuntimeDep,
    pub installed: bool,
    pub required_by_config: bool,
    pub missing_files: Vec<String>,
    pub target_dir: PathBuf,
}

/// Check if an external MFG Unlocker DLL is already present in any path Larp searches.
pub fn find_mfg_unlocker_dll(config: &LauncherConfig) -> Option<PathBuf> {
    let custom = config.launch.mfg_unlocker_dll.trim();
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    let bin = config.paths.bin_dir();
    let root = config.paths.larp_path();
    let candidates = [
        bin.join("mfg").join("winmm.dll"),
        bin.join("mfg").join("MFGUnlocker.dll"),
        root.join("mfg").join("winmm.dll"),
        root.join("mfg").join("MFGUnlocker.dll"),
    ];
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| crate::mods::mods_mfg_dll(&config.paths))
}

pub fn streamline_required(config: &LauncherConfig) -> bool {
    let backend = config.launch.fg_backend.trim();
    if backend.eq_ignore_ascii_case("streamline") {
        return true;
    }
    // Upstream Larp picks Streamline automatically when MFG Unlocker is enabled and backend is unset/auto.
    !config.edition.is_neo() && config.launch.mfg_unlocker && !backend.eq_ignore_ascii_case("ngx")
}

pub fn check_dep(dep: RuntimeDep, config: &LauncherConfig) -> DepCheck {
    let bin = config.paths.bin_dir();
    match dep {
        RuntimeDep::Streamline => {
            let sl_dir = config.paths.resolved_streamline_dir();
            let dlss_dir = config.paths.resolved_dlss_dir();
            let mut missing = Vec::new();
            for dll in STREAMLINE_REQUIRED_DLLS {
                let present = sl_dir.join(dll).is_file()
                    || (dll == "nvngx_dlssg.dll" && dlss_dir.join(dll).is_file());
                if !present {
                    missing.push(dll.to_string());
                }
            }
            DepCheck {
                dep,
                installed: missing.is_empty(),
                required_by_config: streamline_required(config),
                missing_files: missing,
                target_dir: sl_dir,
            }
        }
        RuntimeDep::MfgUnlocker => {
            let found = find_mfg_unlocker_dll(config);
            let target_dir = crate::mods::mfg_install_dir(&config.paths);
            let missing = if found.is_some() {
                Vec::new()
            } else {
                vec!["mfg\\winmm.dll".to_string()]
            };
            DepCheck {
                dep,
                installed: found.is_some(),
                required_by_config: config.launch.mfg_unlocker && !config.edition.is_neo(),
                missing_files: missing,
                target_dir,
            }
        }
        RuntimeDep::CoreRuntime => {
            let d3d_dir = bin.join("D3D12");
            let mut missing = Vec::new();
            if !config.launch.disable_agility && !d3d_dir.join("D3D12Core.dll").is_file() {
                missing.push("D3D12\\D3D12Core.dll".to_string());
            }
            for vc in CORE_VC_FILES {
                if !bin.join(vc).is_file() {
                    missing.push(vc.to_string());
                }
            }
            // Agility SDK is essential whenever LARP_AGILITY != 0
            let required = !config.launch.disable_agility && !d3d_dir.join("D3D12Core.dll").is_file();
            DepCheck {
                dep,
                installed: missing.is_empty(),
                required_by_config: required,
                missing_files: missing,
                target_dir: d3d_dir,
            }
        }
        RuntimeDep::Dlss => {
            let dlss_dir = config.paths.resolved_dlss_dir();
            let mut missing = Vec::new();
            for dll in DLSS_REQUIRED_FILES {
                if !dlss_dir.join(dll).is_file() {
                    missing.push(dll.to_string());
                }
            }
            let up = config.launch.upscaler.trim();
            let fg = config.launch.frame_generator.trim();
            let required = config.edition.is_neo()
                || up.eq_ignore_ascii_case("dlss")
                || fg.eq_ignore_ascii_case("dlss");
            DepCheck {
                dep,
                installed: missing.is_empty(),
                required_by_config: required,
                missing_files: missing,
                target_dir: dlss_dir,
            }
        }
        RuntimeDep::Fsr => {
            let fsr_dir = config.paths.resolved_fsr_dir();
            let mut missing = Vec::new();
            for dll in FSR_REQUIRED_FILES {
                if !fsr_dir.join(dll).is_file() {
                    missing.push(dll.to_string());
                }
            }
            let up = config.launch.upscaler.trim();
            let fg = config.launch.frame_generator.trim();
            let required = !config.edition.is_neo()
                && (up.eq_ignore_ascii_case("fsr") || fg.eq_ignore_ascii_case("fsr"));
            DepCheck {
                dep,
                installed: missing.is_empty(),
                required_by_config: required,
                missing_files: missing,
                target_dir: fsr_dir,
            }
        }
    }
}

pub fn detect_all(config: &LauncherConfig) -> Vec<DepCheck> {
    RuntimeDep::ALL
        .into_iter()
        .map(|d| check_dep(d, config))
        .collect()
}

/// Returns only runtime components that are actively required by the user's current
/// launch settings and missing on disk.
pub fn required_missing(config: &LauncherConfig) -> Vec<DepCheck> {
    detect_all(config)
        .into_iter()
        .filter(|c| c.required_by_config && !c.installed)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Selective HTTP Range ZIP parser & extractor (avoids downloading 276 MB when only 5 MB needed)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ZipCdEntry {
    name: String,
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    let b: [u8; 8] = buf.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(b))
}

/// Parse ZIP End-of-Central-Directory (including ZIP64 if present) from the trailing bytes of a ZIP.
/// Returns `(cd_offset, cd_size)`.
fn parse_eocd(tail: &[u8]) -> Result<(u64, u64), String> {
    let sig = b"PK\x05\x06";
    let eocd_pos = tail
        .windows(4)
        .rposition(|w| w == sig)
        .ok_or_else(|| tr("ZIP son dizin başlığı bulunamadı.").to_string())?;
    let cd_size = read_u32_le(tail, eocd_pos + 12)
        .ok_or_else(|| tr("ZIP EOCD okunamadı.").to_string())? as u64;
    let cd_offset = read_u32_le(tail, eocd_pos + 16)
        .ok_or_else(|| tr("ZIP EOCD okunamadı.").to_string())? as u64;

    if cd_size != 0xFFFF_FFFF && cd_offset != 0xFFFF_FFFF {
        return Ok((cd_offset, cd_size));
    }

    // ZIP64 EOCD record fallback
    let z64_sig = b"PK\x06\x06";
    let z64_pos = tail[..eocd_pos]
        .windows(4)
        .rposition(|w| w == z64_sig)
        .ok_or_else(|| tr("ZIP64 başlığı bulunamadı.").to_string())?;
    let z64_size = read_u64_le(tail, z64_pos + 40)
        .ok_or_else(|| tr("ZIP64 boyutu okunamadı.").to_string())?;
    let z64_offset = read_u64_le(tail, z64_pos + 48)
        .ok_or_else(|| tr("ZIP64 konumu okunamadı.").to_string())?;
    Ok((z64_offset, z64_size))
}

/// Parse all Central Directory entries from `cd`.
fn parse_central_directory(cd: &[u8]) -> Vec<ZipCdEntry> {
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 46 <= cd.len() && &cd[pos..pos + 4] == b"PK\x01\x02" {
        let method = read_u16_le(cd, pos + 10).unwrap_or(0);
        let crc32 = read_u32_le(cd, pos + 16).unwrap_or(0);
        let mut comp_size = read_u32_le(cd, pos + 20).unwrap_or(0) as u64;
        let mut uncomp_size = read_u32_le(cd, pos + 24).unwrap_or(0) as u64;
        let nlen = read_u16_le(cd, pos + 28).unwrap_or(0) as usize;
        let elen = read_u16_le(cd, pos + 30).unwrap_or(0) as usize;
        let clen = read_u16_le(cd, pos + 32).unwrap_or(0) as usize;
        let mut local_offset = read_u32_le(cd, pos + 42).unwrap_or(0) as u64;

        let name_end = pos + 46 + nlen;
        let extra_end = name_end + elen;
        let next_pos = extra_end + clen;
        if next_pos > cd.len() {
            break;
        }
        let name = String::from_utf8_lossy(&cd[pos + 46..name_end]).to_string();

        // Parse ZIP64 extra field (header ID 0x0001) if any field is 0xFFFF_FFFF
        if comp_size == 0xFFFF_FFFF || uncomp_size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            let extra = &cd[name_end..extra_end];
            let mut ep = 0usize;
            while ep + 4 <= extra.len() {
                let hid = read_u16_le(extra, ep).unwrap_or(0);
                let hsz = read_u16_le(extra, ep + 2).unwrap_or(0) as usize;
                if hid == 0x0001 && ep + 4 + hsz <= extra.len() {
                    let mut fp = ep + 4;
                    if uncomp_size == 0xFFFF_FFFF && fp + 8 <= ep + 4 + hsz {
                        uncomp_size = read_u64_le(extra, fp).unwrap_or(uncomp_size);
                        fp += 8;
                    }
                    if comp_size == 0xFFFF_FFFF && fp + 8 <= ep + 4 + hsz {
                        comp_size = read_u64_le(extra, fp).unwrap_or(comp_size);
                        fp += 8;
                    }
                    if local_offset == 0xFFFF_FFFF && fp + 8 <= ep + 4 + hsz {
                        local_offset = read_u64_le(extra, fp).unwrap_or(local_offset);
                    }
                    break;
                }
                ep += 4 + hsz;
            }
        }

        entries.push(ZipCdEntry {
            name,
            method,
            crc32,
            comp_size,
            uncomp_size,
            local_offset,
        });
        pos = next_pos;
    }
    entries
}

/// Extract compressed data bytes from a slice starting at the entry's local file header (`PK\x03\x04`),
/// decompress (`Stored` or `Deflate`), verify CRC-32 + uncompressed size, and write atomically to `dest`.
fn extract_local_entry_to_file(
    raw_chunk: &[u8],
    entry: &ZipCdEntry,
    dest: &Path,
) -> Result<u64, String> {
    if raw_chunk.len() < 30 || &raw_chunk[..4] != b"PK\x03\x04" {
        return Err(tf!("ZIP yerel başlığı geçersiz: {0}", entry.name));
    }
    let nlen = read_u16_le(raw_chunk, 26).unwrap_or(0) as usize;
    let elen = read_u16_le(raw_chunk, 28).unwrap_or(0) as usize;
    let data_start = 30 + nlen + elen;
    let data_end = data_start + entry.comp_size as usize;
    let comp_slice = raw_chunk
        .get(data_start..data_end)
        .ok_or_else(|| tf!("ZIP veri aralığı eksik: {0}", entry.name))?;

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", parent.display(), e))?;
    }

    let tmp = temp_file_path(dest);
    let write_res = (|| -> Result<u64, String> {
        let mut out = File::create(&tmp)
            .map_err(|e| tf!("Dosya oluşturulamadı ({0}): {1}", dest.display(), e))?;
        let mut hasher = crc32fast::Hasher::new();
        let mut written = 0u64;

        match entry.method {
            0 => {
                out.write_all(comp_slice)
                    .map_err(|e| tf!("Yazma hatası: {0}", e))?;
                hasher.update(comp_slice);
                written = comp_slice.len() as u64;
            }
            8 => {
                let mut dec = DeflateDecoder::new(comp_slice);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    let n = dec
                        .read(&mut buf)
                        .map_err(|e| tf!("Deflate açma hatası ({0}): {1}", entry.name, e))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])
                        .map_err(|e| tf!("Yazma hatası: {0}", e))?;
                    hasher.update(&buf[..n]);
                    written += n as u64;
                }
            }
            other => {
                return Err(tf!(
                    "Desteklenmeyen ZIP sıkıştırma yöntemi ({0}): {1}",
                    other,
                    entry.name
                ));
            }
        }
        out.sync_all().map_err(|e| tf!("Yazma hatası: {0}", e))?;
        drop(out);

        if written != entry.uncomp_size {
            return Err(tf!(
                "Boyut uyuşmazlığı ({0}): beklenen {1}, alınan {2}",
                entry.name,
                entry.uncomp_size,
                written
            ));
        }
        let got_crc = hasher.finalize();
        if entry.crc32 != 0 && got_crc != entry.crc32 {
            return Err(tf!("CRC-32 doğrulama hatası: {0}", entry.name));
        }
        atomic_replace(&tmp, dest)?;
        Ok(written)
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_res
}

fn temp_file_path(dest: &Path) -> PathBuf {
    let mut n = dest.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    n.push(".larp-tmp");
    dest.with_file_name(n)
}

fn atomic_replace(tmp: &Path, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(tmp, dest)
        .map_err(|e| tf!("Dosya yerine konamadı ({0}): {1}", dest.display(), e))
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .user_agent("Larp-Launcher/1.5 (Windows)")
        .build()
}

fn fetch_range_bytes(
    agent: &ureq::Agent,
    url: &str,
    start: u64,
    end: u64,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Vec<u8>, String> {
    let range_hdr = format!("bytes={start}-{end}");
    let resp = agent
        .get(url)
        .set("Range", &range_hdr)
        .call()
        .map_err(|e| tf!("İndirme hatası: {0}", e))?;
    if resp.status() != 206 && resp.status() != 200 {
        return Err(tf!("Beklenmeyen HTTP yanıtı: {0}", resp.status()));
    }
    let expected = (end - start + 1) as usize;
    let mut out = Vec::with_capacity(expected.min(32 * 1024 * 1024));
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("__CANCELLED__".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| tf!("Ağ okuma hatası: {0}", e))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        on_bytes(n as u64);
    }
    Ok(out)
}

/// Probe remote URL for `Content-Range` total size and resolved redirect URL.
fn probe_remote_zip(agent: &ureq::Agent, url: &str) -> Result<(String, u64), String> {
    let resp = agent
        .get(url)
        .set("Range", "bytes=0-0")
        .call()
        .map_err(|e| tf!("Uzak arşiv sorgulanamadı: {0}", e))?;
    let final_url = resp.get_url().to_string();
    if resp.status() != 206 {
        return Err("NO_RANGE".to_string());
    }
    let cr = resp
        .header("Content-Range")
        .ok_or_else(|| "NO_RANGE".to_string())?;
    let total: u64 = cr
        .rsplit('/')
        .next()
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| "NO_RANGE".to_string())?;
    Ok((final_url, total))
}

/// Extract specific target files from a remote ZIP URL using HTTP Range requests.
/// `targets` maps normalized lowercase zip entry paths (or basenames via `matcher`) -> destination `PathBuf`.
fn extract_selective_from_remote_zip<F>(
    url: &str,
    matcher: F,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    progress_base: f32,
    progress_span: f32,
) -> Result<usize, String>
where
    F: Fn(&str) -> Option<PathBuf>,
{
    let agent = http_agent();
    let (final_url, total) = match probe_remote_zip(&agent, url) {
        Ok(pair) => pair,
        Err(e) if e == "NO_RANGE" => {
            return extract_via_full_download(&agent, url, matcher, tx, cancel, progress_base, progress_span);
        }
        Err(e) => return Err(e),
    };

    // Fetch last 256 KB to locate EOCD + Central Directory
    let tail_len = total.min(262_144);
    let tail_start = total - tail_len;
    let tail = fetch_range_bytes(&agent, &final_url, tail_start, total - 1, cancel, &mut |_| {})?;
    let (cd_offset, cd_size) = parse_eocd(&tail)?;

    let cd_bytes = if cd_offset >= tail_start && (cd_offset - tail_start + cd_size) <= tail.len() as u64 {
        let rel = (cd_offset - tail_start) as usize;
        tail[rel..rel + cd_size as usize].to_vec()
    } else {
        fetch_range_bytes(
            &agent,
            &final_url,
            cd_offset,
            cd_offset + cd_size - 1,
            cancel,
            &mut |_| {},
        )?
    };

    let all_entries = parse_central_directory(&cd_bytes);
    let mut plan: Vec<(ZipCdEntry, PathBuf)> = Vec::new();
    for entry in all_entries {
        if entry.name.ends_with('/') {
            continue;
        }
        let norm = entry.name.replace('\\', "/");
        if let Some(dest) = matcher(&norm) {
            plan.push((entry, dest));
        }
    }

    if plan.is_empty() {
        return Err(tr("Uzak arşiv içinde beklenen dosyalar bulunamadı.").to_string());
    }

    let total_comp: u64 = plan.iter().map(|(e, _)| e.comp_size.max(1)).sum();
    let mut done_comp = 0u64;

    for (entry, dest) in &plan {
        if cancel.load(Ordering::Relaxed) {
            return Err("__CANCELLED__".to_string());
        }
        let file_label = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&entry.name)
            .to_string();
        let _ = tx.send(DepsEvent::Log(tf!(
            "İndiriliyor: {0} ({1} MB)",
            file_label,
            format!("{:.1}", entry.comp_size as f64 / 1_048_576.0)
        )));

        // Local header (30 + filename + generous extra slack up to 2048 bytes) + compressed payload
        let max_end = (entry.local_offset + 30 + entry.name.len() as u64 + 2048 + entry.comp_size)
            .min(total - 1);
        let mut entry_bytes = 0u64;
        let chunk = fetch_range_bytes(
            &agent,
            &final_url,
            entry.local_offset,
            max_end,
            cancel,
            &mut |n| {
                entry_bytes += n;
                let frac = ((done_comp + entry_bytes.min(entry.comp_size)) as f32
                    / total_comp.max(1) as f32)
                    .clamp(0.0, 1.0);
                let _ = tx.send(DepsEvent::Progress {
                    fraction: progress_base + progress_span * frac,
                    detail: tf!(
                        "{0} ({1} / {2} MB)",
                        file_label,
                        format!("{:.1}", entry_bytes.min(entry.comp_size) as f64 / 1_048_576.0),
                        format!("{:.1}", entry.comp_size as f64 / 1_048_576.0)
                    ),
                });
            },
        )?;

        extract_local_entry_to_file(&chunk, entry, dest)?;
        done_comp += entry.comp_size;
        let _ = tx.send(DepsEvent::Log(tf!("Kuruldu: {0}", dest.display())));
    }

    Ok(plan.len())
}

/// Fallback when a host doesn't support HTTP Range requests: download full zip to temp & extract.
fn extract_via_full_download<F>(
    agent: &ureq::Agent,
    url: &str,
    matcher: F,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    progress_base: f32,
    progress_span: f32,
) -> Result<usize, String>
where
    F: Fn(&str) -> Option<PathBuf>,
{
    let tmp_zip = std::env::temp_dir().join(format!("larp_dep_{}.zip", std::process::id()));
    let _ = fs::remove_file(&tmp_zip);
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| tf!("İndirme hatası: {0}", e))?;
    let total = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut out = File::create(&tmp_zip).map_err(|e| tf!("Geçici dosya açılamadı: {0}", e))?;
    let mut buf = [0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(&tmp_zip);
            return Err("__CANCELLED__".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| tf!("Ağ okuma hatası: {0}", e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| tf!("Yazma hatası: {0}", e))?;
        got += n as u64;
        if total > 0 {
            let frac = (got as f32 / total as f32).clamp(0.0, 1.0);
            let _ = tx.send(DepsEvent::Progress {
                fraction: progress_base + progress_span * frac * 0.85,
                detail: tf!(
                    "İndiriliyor ({0} / {1} MB)",
                    format!("{:.1}", got as f64 / 1_048_576.0),
                    format!("{:.1}", total as f64 / 1_048_576.0)
                ),
            });
        }
    }
    drop(out);

    let f = File::open(&tmp_zip).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let mut count = 0usize;
    for i in 0..ar.len() {
        let mut entry = ar.by_index(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if entry.is_dir() {
            continue;
        }
        let norm = entry.name().replace('\\', "/");
        if let Some(dest) = matcher(&norm) {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", parent.display(), e))?;
            }
            let tmp = temp_file_path(&dest);
            let mut dst_f = File::create(&tmp).map_err(|e| tf!("Yazma hatası: {0}", e))?;
            io::copy(&mut entry, &mut dst_f).map_err(|e| tf!("Yazma hatası: {0}", e))?;
            dst_f.sync_all().map_err(|e| tf!("Yazma hatası: {0}", e))?;
            drop(dst_f);
            atomic_replace(&tmp, &dest)?;
            let _ = tx.send(DepsEvent::Log(tf!("Kuruldu: {0}", dest.display())));
            count += 1;
        }
    }
    let _ = fs::remove_file(&tmp_zip);
    if count == 0 {
        return Err(tr("Arşiv içinde beklenen dosyalar bulunamadı.").to_string());
    }
    Ok(count)
}

// ---------------------------------------------------------------------------------------------
// Individual Dependency Installers
// ---------------------------------------------------------------------------------------------

fn latest_release_cached(repo: &str, token: &str) -> Result<github::GhRelease, String> {
    github::fetch_latest_release(repo, token, 0).map_err(|e| e.message())
}

fn install_streamline(
    config: &LauncherConfig,
    token: &str,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    base: f32,
    span: f32,
) -> Result<(), String> {
    let _ = tx.send(DepsEvent::Log(tf!(
        "NVIDIA Streamline son sürümü sorgulanıyor ({0})...",
        STREAMLINE_REPO
    )));
    let rel = latest_release_cached(STREAMLINE_REPO, token)?;
    let asset = rel
        .assets
        .iter()
        .find(|a| {
            let low = a.name.to_ascii_lowercase();
            low.starts_with("streamline-sdk-")
                && low.ends_with(".zip")
                && !low.contains("aarch64")
                && !low.contains("arm64")
        })
        .ok_or_else(|| tr("NVIDIA Streamline x64 zip paketi bulunamadı.").to_string())?;

    let _ = tx.send(DepsEvent::Log(tf!(
        "Streamline {0} bulundu — yalnızca gerekli 6 DLL çekiliyor...",
        rel.tag_name
    )));

    let target_dir = config.paths.resolved_streamline_dir();
    fs::create_dir_all(&target_dir)
        .map_err(|e| tf!("Streamline klasörü oluşturulamadı: {0}", e))?;

    let count = extract_selective_from_remote_zip(
        &asset.browser_download_url,
        |entry_path| {
            let low = entry_path.to_ascii_lowercase();
            // Match exact bin/x64/<dll> or root license.txt
            if let Some(rest) = low.strip_prefix("bin/x64/") {
                if !rest.contains('/') {
                    let orig_name = entry_path.rsplit('/').next().unwrap_or(rest);
                    if STREAMLINE_REQUIRED_DLLS
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(rest))
                        || STREAMLINE_OPTIONAL_LICENSES
                            .iter()
                            .any(|l| l.eq_ignore_ascii_case(rest))
                    {
                        return Some(target_dir.join(orig_name));
                    }
                }
            } else if low == "license.txt" {
                return Some(target_dir.join("license.txt"));
            }
            None
        },
        tx,
        cancel,
        base,
        span,
    )?;

    if count < STREAMLINE_REQUIRED_DLLS.len() {
        return Err(tr("Streamline kurulumu eksik tamamlandı; bazı DLL'ler bulunamadı.").to_string());
    }
    Ok(())
}

fn parse_sha256sums(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(hash), Some(name)) = (parts.next(), parts.next()) {
            if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
                map.insert(
                    name.trim_start_matches('*').to_ascii_lowercase(),
                    hash.to_ascii_lowercase(),
                );
            }
        }
    }
    map
}

fn install_mfg_unlocker(
    config: &LauncherConfig,
    token: &str,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    base: f32,
    span: f32,
) -> Result<(), String> {
    let _ = tx.send(DepsEvent::Log(tf!(
        "MFG Unlocker son sürümü sorgulanıyor ({0})...",
        MFG_UNLOCKER_REPO
    )));
    let rel = latest_release_cached(MFG_UNLOCKER_REPO, token)?;
    let asset = rel
        .assets
        .iter()
        .find(|a| {
            let low = a.name.to_ascii_lowercase();
            low.contains("mfgunlocker") && low.ends_with(".zip")
        })
        .ok_or_else(|| tr("MFG Unlocker zip paketi bulunamadı.").to_string())?;

    // Fetch optional SHA256SUMS.txt to verify MFGUnlocker.dll integrity
    let expected_dll_sha = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .and_then(|a| http_agent().get(&a.browser_download_url).call().ok())
        .and_then(|r| r.into_string().ok())
        .and_then(|s| parse_sha256sums(&s).remove("mfgunlocker.dll"));

    // New installs go to mods\mfg\ (passed to larp via LARP_MFG_UNLOCKER_DLL); an existing
    // bin\mfg\ install is updated in place so there is never a second copy.
    let target_dir = crate::mods::mfg_install_dir(&config.paths);
    let shown = target_dir
        .strip_prefix(config.paths.larp_path())
        .unwrap_or(&target_dir)
        .join("winmm.dll")
        .display()
        .to_string();
    let _ = tx.send(DepsEvent::Log(tf!("MFG Unlocker {0} indiriliyor -> {1}...", rel.tag_name, shown)));
    fs::create_dir_all(&target_dir)
        .map_err(|e| tf!("{0} klasörü oluşturulamadı: {1}", target_dir.display(), e))?;
    let dest = target_dir.join("winmm.dll");

    extract_selective_from_remote_zip(
        &asset.browser_download_url,
        |entry_path| {
            let file_name = entry_path.rsplit('/').next().unwrap_or(entry_path);
            if file_name.eq_ignore_ascii_case("MFGUnlocker.dll") {
                Some(dest.clone())
            } else {
                None
            }
        },
        tx,
        cancel,
        base,
        span,
    )?;

    // Verify SHA-256 against release SHA256SUMS.txt if available
    if let Some(want_sha) = expected_dll_sha {
        let mut f = File::open(&dest).map_err(|e| tf!("MFG DLL doğrulanamadı: {0}", e))?;
        let mut h = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(|e| tf!("Okuma hatası: {0}", e))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let got = hex::encode(h.finalize());
        if got != want_sha {
            let _ = fs::remove_file(&dest);
            return Err(tr("MFG Unlocker SHA-256 doğrulaması başarısız oldu; dosya silindi.").to_string());
        }
        let _ = tx.send(DepsEvent::Log(tr("MFG Unlocker SHA-256 doğrulandı.").to_string()));
    }

    Ok(())
}

fn find_larp_full_zip_url(config: &LauncherConfig, token: &str) -> Result<(String, String), String> {
    let primary_slug = if config.build.repo_slug.trim().is_empty() {
        LARP_RUNTIME_REPO
    } else {
        config.build.repo_slug.trim()
    };
    let rel = latest_release_cached(primary_slug, token)
        .or_else(|_| latest_release_cached(LARP_RUNTIME_REPO, token))?;
    let asset = rel
        .assets
        .iter()
        .find(|a| {
            let low = a.name.to_ascii_lowercase();
            low.contains("windows") && low.contains("full") && low.ends_with(".zip")
        })
        .ok_or_else(|| tr("Larp FULL release zip paketi bulunamadı.").to_string())?;
    Ok((rel.tag_name, asset.browser_download_url.clone()))
}

fn install_core_runtime(
    config: &LauncherConfig,
    token: &str,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    base: f32,
    span: f32,
) -> Result<(), String> {
    let _ = tx.send(DepsEvent::Log(
        tr("D3D12 Agility SDK ve VC++ Runtime son Larp paketinden alınıyor...").to_string(),
    ));
    let (tag, url) = find_larp_full_zip_url(config, token)?;
    let _ = tx.send(DepsEvent::Log(tf!(
        "Larp {0} FULL paketi bulundu — yalnızca D3D12 ve VC++ DLL'leri çekiliyor...",
        tag
    )));

    let bin = config.paths.bin_dir();
    let d3d = bin.join("D3D12");

    extract_selective_from_remote_zip(
        &url,
        |entry_path| {
            let low = entry_path.to_ascii_lowercase();
            let fname = entry_path.rsplit('/').next().unwrap_or(entry_path);
            if low.contains("/bin/d3d12/") || low.starts_with("bin/d3d12/") {
                if CORE_D3D12_FILES.iter().any(|f| f.eq_ignore_ascii_case(fname)) {
                    return Some(d3d.join(fname));
                }
            }
            if low.contains("/bin/") || low.starts_with("bin/") {
                if CORE_VC_FILES.iter().any(|f| f.eq_ignore_ascii_case(fname)) {
                    return Some(bin.join(fname));
                }
            }
            None
        },
        tx,
        cancel,
        base,
        span,
    )?;
    Ok(())
}

fn install_dlss(
    config: &LauncherConfig,
    token: &str,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    base: f32,
    span: f32,
) -> Result<(), String> {
    let _ = tx.send(DepsEvent::Log(
        tr("NVIDIA DLSS DLL'leri son Larp paketinden alınıyor...").to_string(),
    ));
    let (tag, url) = find_larp_full_zip_url(config, token)?;
    let _ = tx.send(DepsEvent::Log(tf!(
        "Larp {0} FULL paketi bulundu — DLSS DLL'leri çekiliyor...",
        tag
    )));

    let dlss_dir = config.paths.resolved_dlss_dir();
    fs::create_dir_all(&dlss_dir)
        .map_err(|e| tf!("bin\\dlss klasörü oluşturulamadı: {0}", e))?;

    extract_selective_from_remote_zip(
        &url,
        |entry_path| {
            let low = entry_path.to_ascii_lowercase();
            let fname = entry_path.rsplit('/').next().unwrap_or(entry_path);
            if (low.contains("/bin/dlss/") || low.starts_with("bin/dlss/"))
                && DLSS_ALL_FILES.iter().any(|f| f.eq_ignore_ascii_case(fname))
            {
                return Some(dlss_dir.join(fname));
            }
            None
        },
        tx,
        cancel,
        base,
        span,
    )?;
    Ok(())
}

fn install_fsr(
    config: &LauncherConfig,
    token: &str,
    tx: &Sender<DepsEvent>,
    cancel: &AtomicBool,
    base: f32,
    span: f32,
) -> Result<(), String> {
    let _ = tx.send(DepsEvent::Log(
        tr("AMD FSR DLL'leri son Larp paketinden alınıyor...").to_string(),
    ));
    let (tag, url) = find_larp_full_zip_url(config, token)?;
    let _ = tx.send(DepsEvent::Log(tf!(
        "Larp {0} FULL paketi bulundu — FSR DLL'leri çekiliyor...",
        tag
    )));

    let fsr_dir = config.paths.resolved_fsr_dir();
    fs::create_dir_all(&fsr_dir)
        .map_err(|e| tf!("bin\\fsr klasörü oluşturulamadı: {0}", e))?;

    extract_selective_from_remote_zip(
        &url,
        |entry_path| {
            let low = entry_path.to_ascii_lowercase();
            let fname = entry_path.rsplit('/').next().unwrap_or(entry_path);
            if (low.contains("/bin/fsr/") || low.starts_with("bin/fsr/"))
                && FSR_REQUIRED_FILES.iter().any(|f| f.eq_ignore_ascii_case(fname))
            {
                return Some(fsr_dir.join(fname));
            }
            None
        },
        tx,
        cancel,
        base,
        span,
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// UI-facing Background Installer State & Launch Prompt
// ---------------------------------------------------------------------------------------------

pub enum DepsEvent {
    Progress { fraction: f32, detail: String },
    Log(String),
    Finished(Result<Vec<RuntimeDep>, String>),
}

#[derive(Clone, Debug)]
pub struct PendingLaunchPrompt {
    pub preload_only: bool,
    pub missing: Vec<DepCheck>,
}

#[derive(Default)]
pub struct DepsPollResult {
    pub finished: bool,
    pub auto_launch: Option<bool>,
    pub toast: Option<(String, bool)>,
}

pub struct DepsUi {
    pub running: bool,
    pub progress: f32,
    pub detail: String,
    pub log: Vec<String>,
    pub auto_launch_after: Option<bool>,
    pub launch_prompt: Option<PendingLaunchPrompt>,
    rx: Option<Receiver<DepsEvent>>,
    cancel: Arc<AtomicBool>,
}

impl Default for DepsUi {
    fn default() -> Self {
        Self::new()
    }
}

impl DepsUi {
    pub fn new() -> Self {
        Self {
            running: false,
            progress: 0.0,
            detail: String::new(),
            log: Vec::new(),
            auto_launch_after: None,
            launch_prompt: None,
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn start_install(
        &mut self,
        deps: Vec<RuntimeDep>,
        config: LauncherConfig,
        auto_launch_after: Option<bool>,
    ) {
        if self.running || deps.is_empty() {
            return;
        }
        self.running = true;
        self.progress = 0.02;
        self.detail = tr("Başlatılıyor...").to_string();
        self.log.clear();
        self.auto_launch_after = auto_launch_after;
        self.launch_prompt = None;
        self.cancel.store(false, Ordering::Relaxed);

        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let cancel = Arc::clone(&self.cancel);

        thread::spawn(move || {
            let token = config.github_token.clone();
            let total = deps.len().max(1) as f32;
            let mut installed = Vec::new();

            for (idx, dep) in deps.iter().copied().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(DepsEvent::Finished(Err("__CANCELLED__".to_string())));
                    return;
                }
                let base = idx as f32 / total;
                let span = 1.0 / total;
                let _ = tx.send(DepsEvent::Progress {
                    fraction: base.max(0.02),
                    detail: tf!("{0} hazırlanıyor...", dep.short_name()),
                });

                let step = match dep {
                    RuntimeDep::Streamline => {
                        install_streamline(&config, &token, &tx, &cancel, base, span)
                    }
                    RuntimeDep::MfgUnlocker => {
                        install_mfg_unlocker(&config, &token, &tx, &cancel, base, span)
                    }
                    RuntimeDep::CoreRuntime => {
                        install_core_runtime(&config, &token, &tx, &cancel, base, span)
                    }
                    RuntimeDep::Dlss => install_dlss(&config, &token, &tx, &cancel, base, span),
                    RuntimeDep::Fsr => install_fsr(&config, &token, &tx, &cancel, base, span),
                };

                match step {
                    Ok(()) => installed.push(dep),
                    Err(e) => {
                        let _ = tx.send(DepsEvent::Finished(Err(e)));
                        return;
                    }
                }
            }

            let _ = tx.send(DepsEvent::Progress {
                fraction: 1.0,
                detail: tr("Tamamlandı").to_string(),
            });
            let _ = tx.send(DepsEvent::Finished(Ok(installed)));
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> DepsPollResult {
        let mut out = DepsPollResult::default();
        let mut done = false;
        let mut events = Vec::new();
        if let Some(ref rx) = self.rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                DepsEvent::Progress { fraction, detail } => {
                    self.progress = fraction.clamp(0.0, 1.0);
                    self.detail = detail;
                }
                DepsEvent::Log(line) => {
                    self.log.push(line);
                    if self.log.len() > 200 {
                        let excess = self.log.len() - 200;
                        self.log.drain(0..excess);
                    }
                }
                DepsEvent::Finished(res) => {
                    done = true;
                    out.finished = true;
                    let launch_after = self.auto_launch_after.take();
                    match res {
                        Ok(list) => {
                            let names: Vec<&str> =
                                list.iter().map(|d| d.short_name()).collect();
                            let msg = if launch_after.is_some() {
                                tf!(
                                    "Kuruldu ({0}) — oyun başlatılıyor!",
                                    names.join(", ")
                                )
                            } else {
                                tf!("Bileşenler kuruldu: {0}", names.join(", "))
                            };
                            out.toast = Some((msg, false));
                            out.auto_launch = launch_after;
                        }
                        Err(e) if e == "__CANCELLED__" => {
                            self.log
                                .push(tr("Kurulum kullanıcı tarafından iptal edildi.").to_string());
                            out.toast = Some((
                                tr("Bileşen kurulumu iptal edildi.").to_string(),
                                false,
                            ));
                        }
                        Err(e) => {
                            self.log.push(tf!("[HATA] {0}", &e));
                            out.toast = Some((e, true));
                        }
                    }
                }
            }
        }
        if done {
            self.running = false;
            self.rx = None;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn tmp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("larp_deps_{tag}_{nanos}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn detect_flags_missing_streamline_and_mfg_and_ignores_tr_patch_winmm() {
        let root = tmp_dir("detect");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        // Turkish patch winmm.dll sits in bin\winmm.dll — must NOT satisfy MFG Unlocker!
        fs::write(bin.join("winmm.dll"), b"tr-patch-proxy").unwrap();

        let mut cfg = LauncherConfig::default();
        cfg.paths.larp_dir = root.to_string_lossy().to_string();
        cfg.paths.streamline_dir.clear();
        cfg.paths.dlss_dir.clear();
        cfg.paths.fsr_dir.clear();
        cfg.launch.mfg_unlocker = true;
        cfg.launch.fg_backend = "streamline".to_string();

        let missing = required_missing(&cfg);
        assert!(missing.iter().any(|c| c.dep == RuntimeDep::Streamline));
        assert!(missing.iter().any(|c| c.dep == RuntimeDep::MfgUnlocker));
        assert!(missing.iter().any(|c| c.dep == RuntimeDep::CoreRuntime));

        // Now populate streamline, mfg\winmm.dll, and D3D12Core.dll
        fs::create_dir_all(bin.join("streamline")).unwrap();
        for dll in STREAMLINE_REQUIRED_DLLS {
            fs::write(bin.join("streamline").join(dll), b"ok").unwrap();
        }
        fs::create_dir_all(bin.join("mfg")).unwrap();
        fs::write(bin.join("mfg").join("winmm.dll"), b"mfg-ok").unwrap();
        fs::create_dir_all(bin.join("D3D12")).unwrap();
        fs::write(bin.join("D3D12").join("D3D12Core.dll"), b"d3d12").unwrap();
        for vc in CORE_VC_FILES {
            fs::write(bin.join(vc), b"vc").unwrap();
        }

        let missing_after = required_missing(&cfg);
        assert!(
            missing_after.is_empty(),
            "expected no missing required deps, got {:?}",
            missing_after
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn central_dir_and_deflate_local_extraction_work_and_verify_crc() {
        let root = tmp_dir("zip_range");
        let zip_path = root.join("sample.zip");
        let payload_a = b"hello streamline interposer dll bytes".repeat(400);
        let payload_b = b"stored payload bytes 1234567890".repeat(200);

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let defl = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("bin/x64/sl.interposer.dll", defl).unwrap();
            zw.write_all(&payload_a).unwrap();

            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zw.start_file("license.txt", stored).unwrap();
            zw.write_all(&payload_b).unwrap();
            zw.finish().unwrap();
        }

        let raw = fs::read(&zip_path).unwrap();
        let (cd_off, cd_sz) = parse_eocd(&raw).unwrap();
        let entries = parse_central_directory(&raw[cd_off as usize..(cd_off + cd_sz) as usize]);
        assert_eq!(entries.len(), 2);

        for (entry, expected) in [(&entries[0], &payload_a), (&entries[1], &payload_b)] {
            let start = entry.local_offset as usize;
            let end = (start + 30 + entry.name.len() + 256 + entry.comp_size as usize).min(raw.len());
            let dest = root.join("out").join(entry.name.rsplit('/').next().unwrap());
            let n = extract_local_entry_to_file(&raw[start..end], entry, &dest).unwrap();
            assert_eq!(n, expected.len() as u64);
            assert_eq!(&fs::read(&dest).unwrap(), expected);
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_sha256sums_handles_release_format() {
        let txt = "004A22747FD00AA0EA906B5D9A6F2F7EF35578631B7F3849DA73CBA811CD1222  MFGUnlocker-v1.7.3.zip\nAE31D1D40AD47C017E7A61C94B40EE828475EBC544BF4A84711C70B7FA46DB7C  MFGUnlocker.dll\n";
        let m = parse_sha256sums(txt);
        assert_eq!(
            m.get("mfgunlocker.dll").map(String::as_str),
            Some("ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c")
        );
    }

    /// Live smoke test (opt-in via `LARP_DEPS_LIVE_TEST=1 cargo test live_deps -- --nocapture`)
    /// Downloads Streamline + MFG Unlocker + CoreRuntime into a temporary directory and verifies every DLL!
    #[test]
    fn live_deps_install_streamline_and_mfg() {
        if std::env::var("LARP_DEPS_LIVE_TEST").as_deref() != Ok("1") {
            return;
        }
        let root = tmp_dir("live");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        // Sentinel Turkish patch DLL that MUST remain untouched!
        fs::write(bin.join("winmm.dll"), b"turkish-patch-sentinel").unwrap();

        let mut cfg = LauncherConfig::default();
        cfg.paths.larp_dir = root.to_string_lossy().to_string();
        cfg.paths.streamline_dir.clear();
        cfg.paths.dlss_dir.clear();
        cfg.paths.fsr_dir.clear();
        cfg.launch.mfg_unlocker = true;
        cfg.launch.fg_backend = "streamline".to_string();

        let mut ui = DepsUi::new();
        ui.start_install(
            vec![RuntimeDep::Streamline, RuntimeDep::MfgUnlocker, RuntimeDep::CoreRuntime],
            cfg.clone(),
            Some(false),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        let mut final_res = DepsPollResult::default();
        while ui.running && std::time::Instant::now() < deadline {
            let step = ui.poll();
            if step.finished {
                final_res = step;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        for line in &ui.log {
            eprintln!("[LIVE-DEPS] {line}");
        }
        assert!(!ui.running, "install timed out");
        assert_eq!(final_res.auto_launch, Some(false), "toast={:?}", final_res.toast);
        assert!(required_missing(&cfg).is_empty(), "still missing: {:?}", required_missing(&cfg));
        // Turkish patch bin\winmm.dll MUST be completely untouched!
        assert_eq!(fs::read(bin.join("winmm.dll")).unwrap(), b"turkish-patch-sentinel");
        let _ = fs::remove_dir_all(&root);
    }
}
