//! larp game versions (v1.10.0): official larpcity/larp releases side by side with the live source
//! build, one of them active at a time.
//!
//! Layout (under the larp folder, next to `bin\`):
//! ```text
//! <Larp>\versions\state.json                 which slot is active + what was deployed
//! <Larp>\versions\releases\<tag>\larp.exe     release exe (from the Windows UPDATE zip)
//! <Larp>\versions\releases\<tag>\shader-replace\...   that release's replacement shaders
//! <Larp>\versions\releases\<tag>\BUILD.txt, version.json
//! <Larp>\versions\source\larp.exe             last source-built exe (kept while a release is active)
//! <Larp>\versions\source\shader-replace\...   its replacement shaders
//! ```
//!
//! Switching only ever writes `bin\<game exe>` (same name, atomic swap), `bin\shader-replace\`
//! and `versions\`. It never reads, moves or deletes `data\` (settings, saves), `mods\`
//! (Turkish patch winmm.dll / siriusceviri.com.bin, OptiScaler, trainer), `cache\`,
//! `bin\winmm.dll`, other `bin\` runtime folders or the launcher config. Before `bin\<exe>` is
//! replaced it is copied into the build archive (SHA-256 de-duplicated) and, when it is not a
//! stored release, into the source slot, so a switch is always reversible.

use crate::archive::{self, deploy_exe_atomic, sha256_file};
use crate::config::PathConfig;
use crate::github::{GhAsset, GhRelease};
use crate::i18n::tr;
use crate::tf;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REPO: &str = "larpcity/larp";
pub const SOURCE: &str = "source";
const DOWNLOAD_PREFIX: &str = "https://github.com/larpcity/larp/releases/download/";
const MAX_ZIP: u64 = 400 * 1024 * 1024;
const SHADERS: &str = "shader-replace";

// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

pub fn store_dir(p: &PathConfig) -> PathBuf {
    p.larp_path().join("versions")
}
fn releases_dir(p: &PathConfig) -> PathBuf {
    store_dir(p).join("releases")
}
pub fn source_dir(p: &PathConfig) -> PathBuf {
    store_dir(p).join(SOURCE)
}
pub fn state_path(p: &PathConfig) -> PathBuf {
    store_dir(p).join("state.json")
}
/// `bin\shader-replace` (or the configured folder); None when shader sync is switched off ("0").
fn shaders_dir(p: &PathConfig) -> Option<PathBuf> {
    if p.shader_replace_dir.trim() == "0" {
        None
    } else {
        Some(p.resolved_shader_replace_dir())
    }
}

/// Folder-safe tag (`v1.2.4`, `v1.2.5-rc.1`); anything else is refused.
pub fn safe_tag(tag: &str) -> Option<String> {
    let t = tag.trim();
    let ok = !t.is_empty()
        && t.len() <= 64
        && !t.starts_with('.')
        && t != SOURCE
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then(|| t.to_string())
}

pub fn release_dir(p: &PathConfig, tag: &str) -> Option<PathBuf> {
    safe_tag(tag).map(|t| releases_dir(p).join(t))
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct State {
    /// "source" (or empty) = source build, otherwise a release tag.
    #[serde(default)]
    pub active: String,
    /// What was put in `bin\<exe>` by the last switch (to notice a hand-replaced exe).
    #[serde(default)]
    pub deployed_sha256: String,
    #[serde(default)]
    pub deployed_size: u64,
    #[serde(default)]
    pub deployed_exe: String,
    #[serde(default)]
    pub switched_at: String,
}

impl State {
    pub fn active_release(&self) -> Option<&str> {
        let a = self.active.trim();
        (!a.is_empty() && a != SOURCE).then_some(a)
    }
}

pub fn load_state(p: &PathConfig) -> State {
    fs::read_to_string(state_path(p))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(p: &PathConfig, st: &State) -> Result<(), String> {
    fs::create_dir_all(store_dir(p)).map_err(|e| tf!("Sürüm klasörü oluşturulamadı: {0}", e))?;
    let tmp = state_path(p).with_extension("json.tmp");
    let json = serde_json::to_string_pretty(st).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(|e| tf!("Sürüm durumu kaydedilemedi: {0}", e))?;
    fs::rename(&tmp, state_path(p)).map_err(|e| tf!("Sürüm durumu kaydedilemedi: {0}", e))
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct VersionMeta {
    pub tag: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub asset: String,
    #[serde(default)]
    pub asset_sha256: String,
    pub exe_sha256: String,
    #[serde(default)]
    pub exe_size: u64,
    #[serde(default)]
    pub shader_files: usize,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub installed_at: String,
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub meta: VersionMeta,
    #[allow(dead_code)]
    pub dir: PathBuf,
}

pub fn installed_releases(p: &PathConfig) -> Vec<Installed> {
    let mut v: Vec<Installed> = fs::read_dir(releases_dir(p))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let dir = e.path();
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.ends_with(".partial") || !dir.join("larp.exe").is_file() {
                        return None;
                    }
                    let meta = fs::read_to_string(dir.join("version.json"))
                        .ok()
                        .and_then(|s| serde_json::from_str::<VersionMeta>(&s).ok())?;
                    Some(Installed { meta, dir })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| cmp_tags(&b.meta.tag, &a.meta.tag));
    v
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct SourceMeta {
    #[serde(default)]
    pub exe_sha256: String,
    #[serde(default)]
    pub exe_size: u64,
    #[serde(default)]
    pub has_shaders: bool,
    #[serde(default)]
    pub saved_at: String,
    /// Where it came from: "bin" (kept when switching away) or "build" (built while a release was active).
    #[serde(default)]
    pub origin: String,
    /// v1.11.1: commit this source build was built from (empty when unknown).
    #[serde(default)]
    pub commit: String,
}

pub fn source_meta(p: &PathConfig) -> Option<SourceMeta> {
    let d = source_dir(p);
    if !d.join("larp.exe").is_file() {
        return None;
    }
    fs::read_to_string(d.join("source.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .or_else(|| Some(SourceMeta::default()))
}

fn cmp_tags(a: &str, b: &str) -> std::cmp::Ordering {
    use crate::updater::is_newer;
    if is_newer(a, b) {
        std::cmp::Ordering::Greater
    } else if is_newer(b, a) {
        std::cmp::Ordering::Less
    } else {
        a.cmp(b)
    }
}

fn now_str() -> String {
    chrono::Local::now().format("%d.%m.%Y %H:%M").to_string()
}

// ---------------------------------------------------------------------------------------------
// Release assets
// ---------------------------------------------------------------------------------------------

fn is_windows_nvidia(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".zip")
        && n.contains("windows")
        && !n.contains("amd")
        && !n.contains("linux")
        && !n.contains("proton")
}

/// The Windows (NVIDIA) package of a release: the UPDATE zip (bin\larp.exe + bin\shader-replace),
/// or the FULL zip when there is no UPDATE zip. AMD / Linux packages are never picked.
pub fn pick_windows_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let ok = |a: &&GhAsset, kind: &str| {
        is_windows_nvidia(&a.name) && a.name.to_ascii_lowercase().ends_with(kind)
    };
    assets
        .iter()
        .find(|a| ok(a, "-update.zip"))
        .or_else(|| assets.iter().find(|a| ok(a, "-full.zip")))
}

pub fn is_official_url(url: &str) -> bool {
    url.starts_with(DOWNLOAD_PREFIX) && !url.contains("..") && !url[DOWNLOAD_PREFIX.len()..].contains("://")
}

fn digest_hex(a: &GhAsset) -> Option<String> {
    let d = a.digest.as_deref()?.trim();
    let hex = d.strip_prefix("sha256:")?.to_ascii_lowercase();
    (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit())).then_some(hex)
}

// ---------------------------------------------------------------------------------------------
// Zip contents: only bin\larp.exe, bin\shader-replace\** and BUILD.txt are ever used.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum ZipPick {
    Exe,
    Shader(PathBuf),
    BuildTxt,
}

/// Map a zip entry to what we take from it. Entries are `Larp/bin/larp.exe`,
/// `Larp/bin/shader-replace/<x>`, `Larp/BUILD.txt` (or without the `Larp/` root). Everything
/// else (data\, cache\, mods\, scripts, README, bin\dlss ...) is ignored, and unsafe names are refused.
pub fn zip_pick(name: &str) -> Option<ZipPick> {
    let norm = name.replace('\\', "/");
    if norm.starts_with('/') || norm.contains(':') {
        return None;
    }
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.iter().any(|c| *c == ".." || *c == ".") || parts.is_empty() {
        return None;
    }
    let rest: &[&str] = if parts.len() > 1 && !parts[0].eq_ignore_ascii_case("bin") && !parts[0].eq_ignore_ascii_case("BUILD.txt") {
        &parts[1..]
    } else {
        &parts[..]
    };
    match rest {
        [f] if f.eq_ignore_ascii_case("BUILD.txt") => Some(ZipPick::BuildTxt),
        [b, f] if b.eq_ignore_ascii_case("bin") && f.eq_ignore_ascii_case("larp.exe") => Some(ZipPick::Exe),
        [b, s, tail @ ..] if b.eq_ignore_ascii_case("bin") && s.eq_ignore_ascii_case(SHADERS) && !tail.is_empty() => {
            Some(ZipPick::Shader(tail.iter().collect()))
        }
        _ => None,
    }
}

/// `larp.exe SHA-256: <hex>` and `Commit: <sha>` lines of BUILD.txt.
pub fn parse_build_txt(txt: &str) -> (Option<String>, Option<String>) {
    let mut sha = None;
    let mut commit = None;
    for l in txt.lines() {
        let l = l.trim();
        if let Some(v) = l.strip_prefix("larp.exe SHA-256:") {
            sha = Some(v.trim().to_ascii_lowercase());
        } else if let Some(v) = l.strip_prefix("Commit:") {
            commit = Some(v.trim().to_string());
        }
    }
    (sha, commit)
}

/// Extract the verified zip into `dest` (a fresh folder). Returns (exe sha, exe size, shader files, commit).
pub fn extract_release_zip(zip_path: &Path, dest: &Path) -> Result<(String, u64, usize, String), String> {
    let f = File::open(zip_path).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    fs::create_dir_all(dest).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", dest.display(), e))?;
    let mut have_exe = false;
    let mut shaders = 0usize;
    let mut build_txt = String::new();
    for i in 0..ar.len() {
        let mut entry = ar.by_index(i).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
        if entry.is_dir() {
            continue;
        }
        let Some(pick) = zip_pick(entry.name()) else { continue };
        let target = match &pick {
            ZipPick::Exe => dest.join("larp.exe"),
            ZipPick::Shader(rel) => dest.join(SHADERS).join(rel),
            ZipPick::BuildTxt => dest.join("BUILD.txt"),
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", parent.display(), e))?;
        }
        let mut out = File::create(&target).map_err(|e| tf!("Yazma hatası: {0}", e))?;
        io::copy(&mut entry, &mut out).map_err(|e| tf!("Yazma hatası: {0}", e))?;
        drop(out);
        match pick {
            ZipPick::Exe => have_exe = true,
            ZipPick::Shader(_) => shaders += 1,
            ZipPick::BuildTxt => build_txt = fs::read_to_string(&target).unwrap_or_default(),
        }
    }
    if !have_exe {
        return Err(tr("Paketin içinde bin\\larp.exe yok; kurulmadı.").to_string());
    }
    let (sha, size) = sha256_file(&dest.join("larp.exe"))?;
    let (want, commit) = parse_build_txt(&build_txt);
    if let Some(want) = want {
        if !want.eq_ignore_ascii_case(&sha) {
            return Err(tr("larp.exe, paketteki BUILD.txt'de yazan SHA-256 ile uyuşmuyor; kurulmadı.").to_string());
        }
    }
    Ok((sha, size, shaders, commit.unwrap_or_default()))
}

// ---------------------------------------------------------------------------------------------
// Download + install (never touches bin\)
// ---------------------------------------------------------------------------------------------

fn download(asset: &GhAsset, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<String, String> {
    if !is_official_url(&asset.browser_download_url) {
        return Err(tr("İndirme adresi resmî larpcity/larp sürümlerinde değil; indirilmedi.").to_string());
    }
    let want = digest_hex(asset)
        .ok_or_else(|| tr("GitHub bu paket için SHA-256 vermedi; doğrulanamayan paket kurulmadı.").to_string())?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(1800))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let resp = agent
        .get(&asset.browser_download_url)
        .call()
        .map_err(|e| tf!("Paket indirilemedi: {0}", e))?;
    let mut reader = resp.into_reader().take(MAX_ZIP + 1);
    let mut out = File::create(dest).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    let mut h = <sha2::Sha256 as sha2::Digest>::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| tf!("İndirme yarıda kesildi: {0}", e))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        sha2::Digest::update(&mut h, &buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
        progress(total, asset.size);
    }
    drop(out);
    let got = hex::encode(sha2::Digest::finalize(h));
    if total > MAX_ZIP || (asset.size > 0 && total != asset.size) || got != want {
        let _ = fs::remove_file(dest);
        return Err(tr("Paketin SHA-256 / boyut doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string());
    }
    Ok(got)
}

/// Put an already verified zip into `versions\releases\<tag>\` (staged in `<tag>.partial`).
pub fn install_from_zip(p: &PathConfig, rel: &GhRelease, asset: &GhAsset, zip_path: &Path, asset_sha: &str) -> Result<VersionMeta, String> {
    let dir = release_dir(p, &rel.tag_name).ok_or_else(|| tr("Geçersiz sürüm etiketi.").to_string())?;
    if dir.join("larp.exe").is_file() {
        return Err(tf!("{0} zaten kurulu.", rel.tag_name));
    }
    let partial = dir.with_extension("partial");
    let _ = fs::remove_dir_all(&partial);
    let res = extract_release_zip(zip_path, &partial);
    let (exe_sha, exe_size, shader_files, commit) = match res {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            return Err(e);
        }
    };
    let meta = VersionMeta {
        tag: rel.tag_name.clone(),
        name: rel.name.clone().unwrap_or_default(),
        prerelease: rel.prerelease,
        asset: asset.name.clone(),
        asset_sha256: asset_sha.to_string(),
        exe_sha256: exe_sha,
        exe_size,
        shader_files,
        commit,
        installed_at: now_str(),
    };
    let json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    fs::write(partial.join("version.json"), json).map_err(|e| tf!("Yazma hatası: {0}", e))?;
    if dir.exists() {
        // a broken earlier attempt without larp.exe: keep it aside, never delete blindly
        let aside = dir.with_extension(format!("broken-{}", chrono::Local::now().format("%Y%m%d%H%M%S")));
        fs::rename(&dir, &aside).map_err(|e| tf!("Klasör taşınamadı: {0}", e))?;
    }
    fs::rename(&partial, &dir).map_err(|e| tf!("Sürüm klasörü hazırlanamadı: {0}", e))?;
    Ok(meta)
}

pub fn download_and_install(p: &PathConfig, rel: &GhRelease, progress: &dyn Fn(u64, u64)) -> Result<VersionMeta, String> {
    let asset = pick_windows_asset(&rel.assets)
        .ok_or_else(|| tf!("{0} için Windows (NVIDIA) paketi yok.", rel.tag_name))?
        .clone();
    let dl_dir = store_dir(p).join("downloads");
    fs::create_dir_all(&dl_dir).map_err(|e| tf!("Sürüm klasörü oluşturulamadı: {0}", e))?;
    let zip_path = dl_dir.join(format!("{}.zip.part", safe_tag(&rel.tag_name).unwrap_or_default()));
    let sha = download(&asset, &zip_path, progress)?;
    let r = install_from_zip(p, rel, &asset, &zip_path, &sha);
    let _ = fs::remove_file(&zip_path);
    r
}

/// Delete a stored release (re-downloadable). The active one is refused.
pub fn remove_release(p: &PathConfig, tag: &str) -> Result<(), String> {
    let dir = release_dir(p, tag).ok_or_else(|| tr("Geçersiz sürüm etiketi.").to_string())?;
    if current(p).active_release() == Some(tag) {
        return Err(tr("Aktif sürüm silinemez. Önce başka bir sürüme ya da kaynak derlemesine geçin.").to_string());
    }
    if !dir.is_dir() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).map_err(|e| tf!("Sürüm silinemedi: {0}", e))
}

// ---------------------------------------------------------------------------------------------
// What is in bin\ right now
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Active {
    /// No game exe in bin\.
    None,
    /// The source build (or any exe that is not a stored release).
    Source,
    Release(String),
}

impl Active {
    pub fn active_release(&self) -> Option<&str> {
        match self {
            Active::Release(t) => Some(t),
            _ => None,
        }
    }
}

/// Decide by the SHA-256 of `bin\<exe>` (state.json is only a hint).
pub fn current(p: &PathConfig) -> Active {
    let exe = p.active_exe_path();
    if !exe.is_file() {
        return Active::None;
    }
    let sha = match sha256_file(&exe) {
        Ok((s, _)) => s,
        Err(_) => return Active::Source,
    };
    for r in installed_releases(p) {
        if r.meta.exe_sha256.eq_ignore_ascii_case(&sha) {
            return Active::Release(r.meta.tag);
        }
    }
    Active::Source
}

/// bin\<exe> differs from what the last switch deployed (replaced by hand / by another tool).
pub fn deployed_changed(p: &PathConfig) -> bool {
    let st = load_state(p);
    if st.active_release().is_none() || st.deployed_size == 0 {
        return false;
    }
    let exe = p.active_exe_path();
    match fs::metadata(&exe) {
        Ok(m) => m.len() != st.deployed_size || !st.deployed_exe.eq_ignore_ascii_case(&p.active_exe_name),
        Err(_) => true,
    }
}

// ---------------------------------------------------------------------------------------------
// Folder helpers
// ---------------------------------------------------------------------------------------------

fn copy_dir(src: &Path, dst: &Path) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|e| tf!("Klasör oluşturulamadı ({0}): {1}", dst.display(), e))?;
    let mut n = 0;
    for e in fs::read_dir(src).map_err(|e| tf!("Klasör okunamadı ({0}): {1}", src.display(), e))?.flatten() {
        let s = e.path();
        let d = dst.join(e.file_name());
        let ft = e.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            n += copy_dir(&s, &d)?;
        } else if ft.is_file() {
            fs::copy(&s, &d).map_err(|e| tf!("Kopyalanamadı ({0}): {1}", s.display(), e))?;
            n += 1;
        }
    }
    Ok(n)
}

fn sibling(dir: &Path, suffix: &str) -> PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| SHADERS.into());
    dir.with_file_name(format!("{name}.{suffix}"))
}

/// Replace folder `dst` with an exact copy of `src` (or remove it when `src` is None), staged so a
/// failure leaves the old folder in place. Returns the old folder (renamed aside) for the caller to
/// drop once everything else succeeded.
fn replace_dir_staged(src: Option<&Path>, dst: &Path) -> Result<Option<PathBuf>, String> {
    let staging = sibling(dst, "larp_staging");
    let old = sibling(dst, "larp_old");
    let _ = fs::remove_dir_all(&staging);
    if let Some(s) = src.filter(|s| s.is_dir()) {
        if let Err(e) = copy_dir(s, &staging) {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    }
    let mut moved_old = None;
    if dst.exists() {
        if old.exists() {
            // leftover of an interrupted switch: keep it, with a unique name
            let keep = sibling(dst, &format!("larp_old-{}", chrono::Local::now().format("%Y%m%d%H%M%S")));
            let _ = fs::rename(&old, keep);
        }
        fs::rename(dst, &old).map_err(|e| {
            let _ = fs::remove_dir_all(&staging);
            tf!("shader-replace klasörü değiştirilemedi: {0}", e)
        })?;
        moved_old = Some(old.clone());
    }
    if staging.exists() {
        if let Err(e) = fs::rename(&staging, dst) {
            if let Some(o) = &moved_old {
                let _ = fs::rename(o, dst);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(tf!("shader-replace klasörü değiştirilemedi: {0}", e));
        }
    }
    Ok(moved_old)
}

fn undo_dir(dst: &Path, old: Option<PathBuf>) {
    if let Some(o) = old {
        let _ = fs::remove_dir_all(dst);
        let _ = fs::rename(o, dst);
    }
}

fn write_source_meta(p: &PathConfig, m: &SourceMeta) {
    if let Ok(j) = serde_json::to_string_pretty(m) {
        let _ = fs::write(source_dir(p).join("source.json"), j);
    }
}

/// Keep the exe now in bin\ (and its shaders) as the source slot. The previous source slot exe
/// is never lost: every exe also goes to the build archive before it is replaced.
fn stash_bin_as_source(p: &PathConfig, log: &mut Vec<String>) -> Result<(), String> {
    let exe = p.active_exe_path();
    let dir = source_dir(p);
    fs::create_dir_all(&dir).map_err(|e| tf!("Sürüm klasörü oluşturulamadı: {0}", e))?;
    let mut meta = SourceMeta { origin: "bin".into(), saved_at: now_str(), ..Default::default() };
    if exe.is_file() {
        let tmp = dir.join("larp.exe.tmp");
        fs::copy(&exe, &tmp).map_err(|e| tf!("Kaynak derlemesi saklanamadı: {0}", e))?;
        fs::rename(&tmp, dir.join("larp.exe")).map_err(|e| tf!("Kaynak derlemesi saklanamadı: {0}", e))?;
        let (sha, size) = sha256_file(&dir.join("larp.exe"))?;
        meta.exe_sha256 = sha;
        meta.exe_size = size;
    }
    if let Some(sd) = shaders_dir(p) {
        let target = dir.join(SHADERS);
        let old = replace_dir_staged(sd.is_dir().then_some(sd.as_path()), &target)?;
        if let Some(o) = old {
            let _ = fs::remove_dir_all(o);
        }
        meta.has_shaders = target.is_dir();
    }
    write_source_meta(p, &meta);
    log.push(tf!("Kaynak derlemesi saklandı: {0}", dir.display()));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Switch
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Source,
    Release(String),
}

/// Make `target` the active version: `bin\<exe>` (same name) + `bin\shader-replace`.
/// The caller must make sure the game is not running.
pub fn activate(p: &PathConfig, target: &Target) -> Result<Vec<String>, String> {
    let mut log = Vec::new();
    let exe_path = p.active_exe_path();
    let (src_dir, label) = match target {
        Target::Source => {
            if source_meta(p).is_none() {
                return Err(tr("Saklanmış bir kaynak derlemesi yok. Derleme sayfasından derleyin; derlenen sürüm buraya kaydedilir.").to_string());
            }
            (source_dir(p), tr("Kaynak derlemesi").to_string())
        }
        Target::Release(tag) => {
            let d = release_dir(p, tag).ok_or_else(|| tr("Geçersiz sürüm etiketi.").to_string())?;
            if !d.join("larp.exe").is_file() {
                return Err(tf!("{0} kurulu değil; önce indirin.", tag));
            }
            (d, tag.clone())
        }
    };

    let now = current(p);
    let same = match (&now, target) {
        (Active::Release(a), Target::Release(b)) => a == b,
        (Active::Source, Target::Source) => true,
        _ => false,
    };
    if same {
        log.push(tf!("{0} zaten aktif.", label));
        record_state(p, target)?;
        return Ok(log);
    }

    // 1. Nothing in bin\ is lost: archive copy (SHA-256 de-duplicated) ...
    let archive_dir = p.resolved_archive_dir();
    let mut manifest = archive::load_manifest(&archive_dir);
    archive::ensure_active_is_archived(&archive_dir, &exe_path, &mut manifest)?;
    // ... and when bin\ holds the source build (not a stored release), keep it as the source slot.
    if now == Active::Source {
        // v1.11.1: carry the source build's commit into the source slot.
        let known = {
            let (sha, _) = sha256_file(&exe_path).unwrap_or_default();
            let m = archive::load_manifest(&archive_dir);
            deployed_source_commit(p, Some(&sha)).or_else(|| crate::commit_compare::source_build_commit(Some(&sha), &m))
        };
        stash_bin_as_source(p, &mut log)?;
        if let (Some(c), Some(mut m)) = (known, source_meta(p)) {
            m.commit = c;
            write_source_meta(p, &m);
        }
    }

    // 2. Shaders first (staged), then the exe (atomic, same name). Roll back shaders on failure.
    let shaders = shaders_dir(p);
    let old_shaders = match &shaders {
        Some(sd) => {
            let from = src_dir.join(SHADERS);
            Some(replace_dir_staged(from.is_dir().then_some(from.as_path()), sd)?)
        }
        None => None,
    };
    if let Err(e) = deploy_exe_atomic(&src_dir.join("larp.exe"), &exe_path) {
        if let (Some(sd), Some(old)) = (&shaders, old_shaders) {
            undo_dir(sd, old);
        }
        return Err(e);
    }
    if let Some(Some(old)) = old_shaders {
        let _ = fs::remove_dir_all(old);
    }
    record_state(p, target)?;
    if matches!(target, Target::Source) {
        if let Some(m) = source_meta(p) {
            record_deployed_source(p, &m.exe_sha256, &m.commit);
        }
    }
    log.push(tf!("{0} etkinleştirildi: {1}", label, exe_path.display()));
    Ok(log)
}

fn record_state(p: &PathConfig, target: &Target) -> Result<(), String> {
    let exe = p.active_exe_path();
    let (sha, size) = sha256_file(&exe).unwrap_or_default();
    save_state(
        p,
        &State {
            active: match target {
                Target::Source => SOURCE.to_string(),
                Target::Release(t) => t.clone(),
            },
            deployed_sha256: sha,
            deployed_size: size,
            deployed_exe: p.active_exe_name.trim().to_string(),
            switched_at: now_str(),
        },
    )
}

/// v1.11.1: remember which commit the exe now in bin\ (a source build) was built from, so the
/// update alert can compare it with releases. Stored in `versions\source\deployed.json`.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct DeployedSource {
    pub exe_sha256: String,
    pub commit: String,
}

fn deployed_source_path(p: &PathConfig) -> PathBuf {
    source_dir(p).join("deployed.json")
}

pub fn record_deployed_source(p: &PathConfig, exe_sha256: &str, commit: &str) {
    if exe_sha256.is_empty() || commit.trim().is_empty() {
        return;
    }
    let d = DeployedSource { exe_sha256: exe_sha256.to_ascii_lowercase(), commit: commit.trim().to_string() };
    let _ = fs::create_dir_all(source_dir(p));
    let _ = fs::write(deployed_source_path(p), serde_json::to_string_pretty(&d).unwrap_or_default());
}

pub fn deployed_source_commit(p: &PathConfig, active_sha256: Option<&str>) -> Option<String> {
    let active = active_sha256?.to_ascii_lowercase();
    let d: DeployedSource = serde_json::from_str(&fs::read_to_string(deployed_source_path(p)).ok()?).ok()?;
    (d.exe_sha256 == active && !d.commit.trim().is_empty()).then_some(d.commit.trim().to_ascii_lowercase())
}

/// A source build finished while a release is active: keep it in the source slot (bin\ is not
/// touched). Shaders are merged like the normal bin\shader-replace sync.
pub fn store_source_build(p: &PathConfig, compiled_exe: &Path, shaders: Option<&Path>, commit: &str) -> Result<(usize, usize), String> {
    let dir = source_dir(p);
    fs::create_dir_all(&dir).map_err(|e| tf!("Sürüm klasörü oluşturulamadı: {0}", e))?;
    let tmp = dir.join("larp.exe.tmp");
    fs::copy(compiled_exe, &tmp).map_err(|e| tf!("Kaynak derlemesi saklanamadı: {0}", e))?;
    fs::rename(&tmp, dir.join("larp.exe")).map_err(|e| tf!("Kaynak derlemesi saklanamadı: {0}", e))?;
    let (sha, size) = sha256_file(&dir.join("larp.exe"))?;
    let mut cs = (0, 0);
    if let Some(s) = shaders.filter(|s| s.is_dir()) {
        cs = archive::sync_shader_replace(s, &dir.join(SHADERS))?;
    }
    write_source_meta(
        p,
        &SourceMeta {
            exe_sha256: sha,
            exe_size: size,
            has_shaders: dir.join(SHADERS).is_dir(),
            saved_at: now_str(),
            origin: "build".into(),
            commit: commit.trim().to_string(),
        },
    );
    Ok(cs)
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> (PathBuf, PathConfig) {
        let d = std::env::temp_dir().join(format!("larp-ver-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        let mut p = PathConfig::default();
        p.larp_dir = d.to_string_lossy().to_string();
        p.active_exe_name = "larp-tr.exe".into();
        p.archive_dir = String::new();
        p.shader_replace_dir = String::new();
        p.data_dir = String::new();
        (d, p)
    }

    /// User data that a switch must never touch.
    fn seed_user_data(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let files = vec![
            (root.join("data/7952987A/saves/slot0.sav"), b"SAVE".to_vec()),
            (root.join("data/7952987A/settings.ini"), b"frame_generation = 2x\n".to_vec()),
            (root.join("mods/winmm.dll"), b"TR-PATCH".to_vec()),
            (root.join("mods/siriusceviri.com.bin"), b"TR-DATA".to_vec()),
            (root.join("mods/optiscaler.dll"), b"OPTI".to_vec()),
            (root.join("mods/OptiScaler.ini"), b"[FrameGen]\nEnabled=true\n".to_vec()),
            (root.join("cache/pipeline.bin"), b"PIPE".to_vec()),
            (root.join("bin/winmm.dll"), b"MFG".to_vec()),
            (root.join("bin/dlss/nvngx_dlss.dll"), b"DLSS".to_vec()),
            (root.join("controls.ini"), b"move_up = W\n".to_vec()),
        ];
        for (p, b) in &files {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b).unwrap();
        }
        files
    }

    fn assert_untouched(files: &[(PathBuf, Vec<u8>)]) {
        for (p, b) in files {
            assert_eq!(&fs::read(p).unwrap(), b, "{} changed", p.display());
        }
    }

    fn fake_release(p: &PathConfig, tag: &str, exe: &[u8], shader: &[u8]) {
        let d = release_dir(p, tag).unwrap();
        fs::create_dir_all(d.join(SHADERS)).unwrap();
        fs::write(d.join("larp.exe"), exe).unwrap();
        fs::write(d.join(SHADERS).join("a.compute.dxil"), shader).unwrap();
        let (sha, size) = sha256_file(&d.join("larp.exe")).unwrap();
        let meta = VersionMeta { tag: tag.into(), exe_sha256: sha, exe_size: size, shader_files: 1, ..Default::default() };
        fs::write(d.join("version.json"), serde_json::to_string(&meta).unwrap()).unwrap();
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (n, b) in entries {
            zw.start_file(*n, o).unwrap();
            zw.write_all(b).unwrap();
        }
        zw.finish().unwrap();
    }

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.into(),
            browser_download_url: format!("{DOWNLOAD_PREFIX}v1/{name}"),
            size: 1,
            digest: Some(format!("sha256:{}", "a".repeat(64))),
        }
    }

    #[test]
    fn picks_windows_nvidia_update_zip_only() {
        let a = vec![
            asset("larp-v1.2.1-linux-UPDATE.zip"),
            asset("larp-v1.2.1-windows-amd-UPDATE.zip"),
            asset("larp-v1.2.1-windows-FULL.zip"),
            asset("larp-v1.2.1-windows-UPDATE.zip"),
        ];
        assert_eq!(pick_windows_asset(&a).unwrap().name, "larp-v1.2.1-windows-UPDATE.zip");
        let old = vec![asset("larp-v1.1.4-linux-proton-UPDATE.zip"), asset("larp-v1.1.4-windows-nvidia-UPDATE.zip")];
        assert_eq!(pick_windows_asset(&old).unwrap().name, "larp-v1.1.4-windows-nvidia-UPDATE.zip");
        let full_only = vec![asset("larp-v1.1.1-windows-nvidia-FULL.zip")];
        assert_eq!(pick_windows_asset(&full_only).unwrap().name, "larp-v1.1.1-windows-nvidia-FULL.zip");
        let amd = vec![asset("larp-v1.2.4-amd-windows-amd-UPDATE.zip"), asset("sha256.txt")];
        assert!(pick_windows_asset(&amd).is_none());
        assert!(is_official_url("https://github.com/larpcity/larp/releases/download/v1.2.4/x.zip"));
        assert!(!is_official_url("https://github.com/evil/larp/releases/download/v1.2.4/x.zip"));
        assert_eq!(digest_hex(&a[0]).unwrap().len(), 64);
    }

    #[test]
    fn zip_pick_only_takes_exe_shaders_and_build_txt() {
        assert_eq!(zip_pick("Larp/bin/larp.exe"), Some(ZipPick::Exe));
        assert_eq!(zip_pick("bin/larp.exe"), Some(ZipPick::Exe));
        assert_eq!(zip_pick("Larp/bin/shader-replace/x/a.dxil"), Some(ZipPick::Shader(PathBuf::from("x").join("a.dxil"))));
        assert_eq!(zip_pick("Larp/BUILD.txt"), Some(ZipPick::BuildTxt));
        for n in [
            "Larp/data/7952987A/settings.ini", "Larp/mods/winmm.dll", "Larp/bin/winmm.dll", "Larp/cache/x",
            "Larp/bin/dlss/nvngx_dlss.dll", "Larp/bin/launch.ps1", "Larp/README.txt", "INSTALL-UPDATE.txt",
            "Larp/bin/../data/x", "../bin/larp.exe", "/bin/larp.exe", "C:/bin/larp.exe", "Larp/bin/shader-replace/",
            "Larp/controls.example.ini",
        ] {
            assert_eq!(zip_pick(n), None, "{n}");
        }
    }

    #[test]
    fn install_from_zip_takes_only_runtime_files_and_checks_build_sha() {
        let (root, p) = tmp("install");
        let user = seed_user_data(&root);
        let exe = b"RELEASE-EXE-124";
        let sha = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(exe));
        let zp = root.join("u.zip");
        let build = format!("Commit: 00af3db\nlarp.exe SHA-256: {}\n", sha.to_uppercase());
        make_zip(&zp, &[
            ("Larp/bin/larp.exe", exe),
            ("Larp/bin/shader-replace/a.compute.dxil", b"S1"),
            ("Larp/BUILD.txt", build.as_bytes()),
            ("Larp/data/7952987A/settings.ini", b"EVIL"),
            ("Larp/mods/winmm.dll", b"EVIL"),
            ("Larp/bin/winmm.dll", b"EVIL"),
            ("Larp/cache/pipeline.bin", b"EVIL"),
            ("Larp/../escape.txt", b"EVIL"),
        ]);
        let rel = GhRelease { tag_name: "v1.2.4".into(), name: None, published_at: None, html_url: None, body: None, assets: vec![], draft: false, prerelease: false, target_commitish: None };
        let m = install_from_zip(&p, &rel, &asset("larp-v1.2.4-windows-UPDATE.zip"), &zp, "z").unwrap();
        assert_eq!(m.exe_sha256, sha);
        assert_eq!(m.shader_files, 1);
        assert_eq!(m.commit, "00af3db");
        let d = release_dir(&p, "v1.2.4").unwrap();
        assert!(d.join("larp.exe").is_file() && d.join("shader-replace/a.compute.dxil").is_file());
        assert!(!d.join("data").exists() && !d.join("mods").exists() && !d.join("winmm.dll").exists());
        assert!(!root.join("escape.txt").exists());
        assert_untouched(&user);
        assert!(!p.active_exe_path().exists(), "install must not touch bin\\");
        // second install refused, wrong BUILD sha refused
        assert!(install_from_zip(&p, &rel, &asset("x-windows-UPDATE.zip"), &zp, "z").is_err());
        let bad = root.join("bad.zip");
        make_zip(&bad, &[("Larp/bin/larp.exe", b"OTHER"), ("Larp/BUILD.txt", build.as_bytes())]);
        let rel2 = GhRelease { tag_name: "v1.2.5".into(), ..rel.clone() };
        assert!(install_from_zip(&p, &rel2, &asset("x-windows-UPDATE.zip"), &bad, "z").is_err());
        assert!(!release_dir(&p, "v1.2.5").unwrap().exists());
        assert!(!release_dir(&p, "v1.2.5").unwrap().with_extension("partial").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn switching_release_and_back_to_source_is_lossless() {
        let (root, p) = tmp("switch");
        let user = seed_user_data(&root);
        // source build in bin\ with its own shaders
        fs::write(p.active_exe_path(), b"SOURCE-BUILD").unwrap();
        fs::create_dir_all(root.join("bin/shader-replace/sub")).unwrap();
        fs::write(root.join("bin/shader-replace/a.compute.dxil"), b"SRC-A").unwrap();
        fs::write(root.join("bin/shader-replace/sub/b.compute.dxil"), b"SRC-B").unwrap();
        fake_release(&p, "v1.2.4", b"REL-124", b"REL-A");
        fake_release(&p, "v1.2.3", b"REL-123", b"REL123-A");
        assert_eq!(current(&p), Active::Source);

        // -> v1.2.4
        activate(&p, &Target::Release("v1.2.4".into())).unwrap();
        assert_eq!(fs::read(p.active_exe_path()).unwrap(), b"REL-124");
        assert_eq!(fs::read(root.join("bin/shader-replace/a.compute.dxil")).unwrap(), b"REL-A");
        assert!(!root.join("bin/shader-replace/sub").exists());
        assert_eq!(current(&p), Active::Release("v1.2.4".into()));
        assert_eq!(load_state(&p).active, "v1.2.4");
        // only the configured exe name is used, never larp.exe
        assert!(!root.join("bin/larp.exe").exists());
        // source build kept (exe + shaders) and archived
        assert_eq!(fs::read(source_dir(&p).join("larp.exe")).unwrap(), b"SOURCE-BUILD");
        assert_eq!(fs::read(source_dir(&p).join("shader-replace/sub/b.compute.dxil")).unwrap(), b"SRC-B");
        let man = archive::load_manifest(&p.resolved_archive_dir());
        assert!(man.entries.iter().any(|e| fs::read(p.resolved_archive_dir().join(&e.archive_filename)).unwrap() == b"SOURCE-BUILD"));

        // -> v1.2.3 (release to release: the source slot stays the source build)
        activate(&p, &Target::Release("v1.2.3".into())).unwrap();
        assert_eq!(fs::read(p.active_exe_path()).unwrap(), b"REL-123");
        assert_eq!(fs::read(source_dir(&p).join("larp.exe")).unwrap(), b"SOURCE-BUILD");

        // -> source: exactly what was there before
        activate(&p, &Target::Source).unwrap();
        assert_eq!(fs::read(p.active_exe_path()).unwrap(), b"SOURCE-BUILD");
        assert_eq!(fs::read(root.join("bin/shader-replace/a.compute.dxil")).unwrap(), b"SRC-A");
        assert_eq!(fs::read(root.join("bin/shader-replace/sub/b.compute.dxil")).unwrap(), b"SRC-B");
        assert_eq!(current(&p), Active::Source);
        // releases are still stored
        assert_eq!(fs::read(release_dir(&p, "v1.2.4").unwrap().join("larp.exe")).unwrap(), b"REL-124");
        // no leftovers in bin\
        let names: Vec<String> = fs::read_dir(root.join("bin")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert!(!names.iter().any(|n| n.contains("larp_old") || n.contains("larp_staging")), "{names:?}");
        assert_untouched(&user);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hand_replaced_exe_is_kept_as_source_and_active_release_cannot_be_removed() {
        let (root, p) = tmp("hand");
        let user = seed_user_data(&root);
        fake_release(&p, "v1.2.4", b"REL-124", b"REL-A");
        fs::write(p.active_exe_path(), b"SOURCE-1").unwrap();
        activate(&p, &Target::Release("v1.2.4".into())).unwrap();
        assert!(remove_release(&p, "v1.2.4").is_err());
        // user drops another exe into bin\ by hand
        fs::write(p.active_exe_path(), b"HAND-PUT-EXE").unwrap();
        assert!(deployed_changed(&p));
        assert_eq!(current(&p), Active::Source);
        // switching again keeps the hand-put exe (source slot + archive)
        activate(&p, &Target::Release("v1.2.4".into())).unwrap();
        assert_eq!(fs::read(source_dir(&p).join("larp.exe")).unwrap(), b"HAND-PUT-EXE");
        let man = archive::load_manifest(&p.resolved_archive_dir());
        let kept: Vec<Vec<u8>> = man.entries.iter().map(|e| fs::read(p.resolved_archive_dir().join(&e.archive_filename)).unwrap()).collect();
        assert!(kept.contains(&b"SOURCE-1".to_vec()) && kept.contains(&b"HAND-PUT-EXE".to_vec()));
        // a build while a release is active goes to the source slot, bin\ untouched
        let built = root.join("built.exe");
        fs::write(&built, b"NEW-SOURCE-BUILD").unwrap();
        let sh = root.join("target-shaders");
        fs::create_dir_all(&sh).unwrap();
        fs::write(sh.join("n.compute.dxil"), b"NEW").unwrap();
        store_source_build(&p, &built, Some(&sh), "abc1234").unwrap();
        assert_eq!(fs::read(p.active_exe_path()).unwrap(), b"REL-124");
        activate(&p, &Target::Source).unwrap();
        assert_eq!(fs::read(p.active_exe_path()).unwrap(), b"NEW-SOURCE-BUILD");
        assert_eq!(fs::read(root.join("bin/shader-replace/n.compute.dxil")).unwrap(), b"NEW");
        // inactive release can be removed; it is not active any more
        remove_release(&p, "v1.2.4").unwrap();
        assert!(installed_releases(&p).is_empty());
        assert_untouched(&user);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_exe_swap_restores_shaders_and_missing_targets_are_refused() {
        let (root, p) = tmp("fail");
        fs::write(p.active_exe_path(), b"SRC").unwrap();
        fs::create_dir_all(root.join("bin/shader-replace")).unwrap();
        fs::write(root.join("bin/shader-replace/a.compute.dxil"), b"SRC-A").unwrap();
        assert!(activate(&p, &Target::Release("v9.9.9".into())).is_err());
        assert!(activate(&p, &Target::Release("../evil".into())).is_err());
        assert!(activate(&p, &Target::Source).is_err(), "no source slot yet");
        // exe swap failure (target exe path is a directory) -> shaders rolled back
        fake_release(&p, "v1.2.4", b"REL", b"REL-A");
        let mut p2 = p.clone();
        p2.active_exe_name = "locked.exe".into();
        fs::create_dir_all(root.join("bin/locked.exe.larp_staging/inner")).unwrap();
        assert!(activate(&p2, &Target::Release("v1.2.4".into())).is_err());
        assert_eq!(fs::read(root.join("bin/shader-replace/a.compute.dxil")).unwrap(), b"SRC-A");
        assert!(safe_tag("v1.2.5-rc.1").is_some() && safe_tag("..").is_none() && safe_tag("a/b").is_none() && safe_tag("source").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    /// Real upstream package check: `LARP_TEST_REAL_ZIP=<larp-v1.2.4-windows-UPDATE.zip>`.
    #[test]
    fn real_update_zip_if_given() {
        let Some(z) = std::env::var_os("LARP_TEST_REAL_ZIP") else { return };
        let dest = std::env::temp_dir().join(format!("larp-ver-real-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        let (sha, size, shaders, commit) = extract_release_zip(Path::new(&z), &dest).unwrap();
        eprintln!("REAL ZIP: exe sha {sha} size {size} shaders {shaders} commit {commit}");
        assert!(size > 1_000_000 && shaders > 100 && !commit.is_empty());
        let names: Vec<String> = fs::read_dir(&dest).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(sorted, vec!["BUILD.txt", "larp.exe", "shader-replace"]);
        let _ = fs::remove_dir_all(&dest);
    }

    /// Live check against GitHub: `LARP_TEST_LIVE=1` lists larpcity/larp releases and installs v1.2.4.
    #[test]
    fn live_list_and_install_if_enabled() {
        if std::env::var_os("LARP_TEST_LIVE").is_none() {
            return;
        }
        crate::github::set_offline(false);
        let list = crate::github::fetch_releases_page(REPO, "", 1, 0).unwrap();
        let rel = list.into_iter().find(|r| r.tag_name == "v1.2.4").expect("v1.2.4 on page 1");
        let a = pick_windows_asset(&rel.assets).unwrap();
        eprintln!("LIVE asset {} size {} digest {:?}", a.name, a.size, a.digest);
        let (root, p) = tmp("live");
        let user = seed_user_data(&root);
        let m = download_and_install(&p, &rel, &|_, _| {}).unwrap();
        eprintln!("LIVE installed {} exe {} shaders {}", m.tag, m.exe_sha256, m.shader_files);
        assert!(!store_dir(&p).join("downloads").join("v1.2.4.zip.part").exists());
        assert_untouched(&user);
        let _ = fs::remove_dir_all(&root);
    }
}
