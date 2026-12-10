//! Larp-Ayran: offer to bring the LarpCity saves and a shader / pipeline cache over.
//!
//! * Saves are copied. The originals are only read. Nothing in Ayran is overwritten: the copy refuses when
//!   Ayran's saves folder holds any file. File count and total size are compared afterwards.
//! * Shader / pipeline cache (cache\shaders, cache\pipelines) is copied too, never linked (a junction would
//!   make two builds write into one cache). How larp keys that cache (larp-full: larp-gpu shader_cache.rs and
//!   pipeline/blobs.rs): a shader entry is named by a hash of the translator's sources and settings plus the
//!   container, and a pipeline blob lives in blobs-windows-v1-<adapter>-<driver>-<mode> and is named by a hash
//!   of the translated code. The exe name and path are not in the key. So a cache only helps a build whose
//!   translator is the same. That is checked here without starting the game: how many of Ayran's own shader
//!   entries (same relative path) exist in the source. At least half = same build (compatible); fewer =
//!   incompatible (nothing would hit, so no button, only a notice); Ayran's cache too small to tell = unknown.
//! * Using a cache while Ayran's own is not empty: Ayran's cache\shaders and cache\pipelines are MOVED (never
//!   deleted) to cache-backup\<stamp>\ next to the cache folder, after the new cache was copied into a staging
//!   folder and verified. A failure rolls back.
//! * The NVIDIA driver cache (%LOCALAPPDATA%\NVIDIA\DXCache) belongs to the driver and is not touched.

use crate::config::{LauncherConfig, PathConfig};
use crate::i18n::tr;
use crate::tf;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

pub const CACHE_PARTS: [&str; 2] = ["shaders", "pipelines"];
/// Fewer shader entries than this in Ayran's cache: too little to judge the source by.
const MIN_KEYS: usize = 20;
/// Share of Ayran's shader entries that must exist in the source for it to count as the same build.
const COMPAT_RATIO: f64 = 0.5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderStat {
    pub files: usize,
    pub bytes: u64,
}

impl FolderStat {
    pub fn is_empty(&self) -> bool {
        self.files == 0
    }
}

fn walk_each(dir: &Path, rel: &str, f: &mut dyn FnMut(&str, &Path, u64)) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let rel2 = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk_each(&e.path(), &rel2, f);
        } else if ft.is_file() {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            f(&rel2, &e.path(), len);
        }
    }
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf, u64)>) {
    walk_each(dir, rel, &mut |r, p, len| out.push((r.to_string(), p.to_path_buf(), len)));
}

fn stat_of(dirs: &[PathBuf]) -> (FolderStat, Vec<(String, PathBuf, u64)>) {
    let mut files = Vec::new();
    for d in dirs {
        let base = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        walk(d, &base, &mut files);
    }
    let st = FolderStat { files: files.len(), bytes: files.iter().map(|f| f.2).sum() };
    (st, files)
}

/// Every data\<title>\saves folder under the data dir.
fn saves_roots(p: &PathConfig) -> Vec<PathBuf> {
    crate::saves::save_dirs(p).into_iter().map(|(_, d)| d).collect()
}

pub fn saves_stat(p: &PathConfig) -> FolderStat {
    stat_of(&saves_roots(p)).0
}

fn cache_parts_of(cache_dir: &Path) -> Vec<PathBuf> {
    CACHE_PARTS.iter().map(|s| cache_dir.join(s)).collect()
}

/// cache\shaders + cache\pipelines only (dstorage / images are not counted).
pub fn cache_stat(p: &PathConfig) -> FolderStat {
    stat_of(&cache_parts_of(&p.resolved_cache_dir())).0
}

/// What the source's shader entries say about the build that wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compat {
    /// Same translator: most of Ayran's own shader entries are in the source.
    Compatible { hits: usize, total: usize },
    /// A different translator: Ayran would not hit these entries.
    Incompatible { hits: usize, total: usize },
    /// Ayran's own cache is too small to compare.
    Unknown,
}

fn judge(total: usize, hits: usize) -> Compat {
    if total < MIN_KEYS {
        Compat::Unknown
    } else if (hits as f64) / (total as f64) >= COMPAT_RATIO {
        Compat::Compatible { hits, total }
    } else {
        Compat::Incompatible { hits, total }
    }
}

#[derive(Clone, Debug)]
pub struct SourceSpec {
    pub label: String,
    pub larp_dir: PathBuf,
    pub cache_dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct CacheSource {
    pub label: String,
    pub larp_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub stat: FolderStat,
    pub compat: Compat,
    /// Whether the source has a pipeline folder of the same adapter and driver as Ayran's (None: Ayran has none yet).
    pub blob_folder_match: Option<bool>,
}

fn blob_folder(rel: &str) -> Option<String> {
    let mut it = rel.split('/');
    it.next()?;
    let f = it.next()?;
    it.next()?;
    let f = f.to_ascii_lowercase();
    if f.starts_with("blobs-windows-") { Some(f) } else { None }
}

struct TargetScan {
    stat: FolderStat,
    keys: HashSet<String>,
    folders: HashSet<String>,
}

fn scan_target(cache_dir: &Path) -> TargetScan {
    let mut t = TargetScan { stat: FolderStat::default(), keys: HashSet::new(), folders: HashSet::new() };
    for part in CACHE_PARTS {
        walk_each(&cache_dir.join(part), part, &mut |rel, _, len| {
            t.stat.files += 1;
            t.stat.bytes += len;
            if part == "shaders" {
                t.keys.insert(rel.to_ascii_lowercase());
            } else if let Some(f) = blob_folder(rel) {
                t.folders.insert(f);
            }
        });
    }
    t
}

fn scan_source(spec: &SourceSpec, target: &TargetScan) -> CacheSource {
    let mut stat = FolderStat::default();
    let mut hits = 0usize;
    let mut folders: HashSet<String> = HashSet::new();
    for part in CACHE_PARTS {
        walk_each(&spec.cache_dir.join(part), part, &mut |rel, _, len| {
            stat.files += 1;
            stat.bytes += len;
            if part == "shaders" {
                if target.keys.contains(&rel.to_ascii_lowercase()) {
                    hits += 1;
                }
            } else if let Some(f) = blob_folder(rel) {
                folders.insert(f);
            }
        });
    }
    CacheSource {
        label: spec.label.clone(),
        larp_dir: spec.larp_dir.clone(),
        cache_dir: spec.cache_dir.clone(),
        stat,
        compat: judge(target.keys.len(), hits),
        blob_folder_match: if target.folders.is_empty() { None } else { Some(target.folders.iter().any(|f| folders.contains(f))) },
    }
}

#[derive(Clone, Debug, Default)]
pub struct Offer {
    pub saves_target: FolderStat,
    pub saves_source: FolderStat,
    pub cache_target: FolderStat,
    pub sources: Vec<CacheSource>,
    /// The LarpCity folder (where saves come from).
    pub source_dir: PathBuf,
}

impl Offer {
    pub fn offer_saves(&self) -> bool {
        self.saves_target.is_empty() && !self.saves_source.is_empty()
    }

    /// A source is worth offering when it holds something and (Ayran's cache is empty, or it is the same
    /// build and larger than Ayran's). A source of another build is never offered.
    pub fn offerable(&self, i: usize) -> bool {
        let Some(s) = self.sources.get(i) else { return false };
        if s.stat.is_empty() {
            return false;
        }
        match s.compat {
            Compat::Incompatible { .. } => false,
            Compat::Compatible { .. } => self.cache_target.is_empty() || s.stat.bytes > self.cache_target.bytes,
            Compat::Unknown => self.cache_target.is_empty(),
        }
    }

    pub fn choices(&self) -> Vec<usize> {
        (0..self.sources.len()).filter(|&i| self.offerable(i)).collect()
    }

    pub fn offer_cache(&self) -> bool {
        !self.choices().is_empty()
    }

    /// Same build first, then the largest.
    pub fn best(&self) -> Option<usize> {
        self.choices()
            .into_iter()
            .max_by_key(|&i| (matches!(self.sources[i].compat, Compat::Compatible { .. }), self.sources[i].stat.bytes))
    }

    pub fn incompatible(&self) -> Vec<&CacheSource> {
        self.sources.iter().filter(|s| !s.stat.is_empty() && matches!(s.compat, Compat::Incompatible { .. })).collect()
    }
}

/// Folders that may hold a cache: LarpCity, Neo, local builds (X:\LarpLocal\Larp) and folders picked by hand.
/// Ayran's own cache is never a source.
pub fn candidate_specs(larpcity: &PathConfig, neo: &PathConfig, target: &PathConfig, extras: &[PathBuf]) -> Vec<SourceSpec> {
    let own = target.resolved_cache_dir();
    let mut out: Vec<SourceSpec> = Vec::new();
    let mut add = |label: String, larp_dir: PathBuf, cache_dir: PathBuf| {
        if !cache_dir.is_dir() || inside(&cache_dir, &own) || inside(&own, &cache_dir) || out.iter().any(|s| same_dir(&s.cache_dir, &cache_dir)) {
            return;
        }
        out.push(SourceSpec { label, larp_dir, cache_dir });
    };
    add("LarpCity".to_string(), larpcity.larp_path(), larpcity.resolved_cache_dir());
    add("Neo".to_string(), neo.larp_path(), neo.resolved_cache_dir());
    if cfg!(windows) {
        for c in b'A'..=b'Z' {
            let d = PathBuf::from(format!("{}:\\LarpLocal\\Larp", c as char));
            add(tf!("Yerel build ({0})", d.display()), d.clone(), d.join("cache"));
        }
    }
    for e in extras {
        let cache = if e.join("shaders").is_dir() || e.join("pipelines").is_dir() { e.clone() } else { e.join("cache") };
        add(tf!("Seçilen klasör ({0})", e.display()), e.clone(), cache);
    }
    out
}

/// The whole scan (blocking: it walks the cache folders). Run it on a thread.
pub fn build_offer(saves_source: &PathConfig, target: &PathConfig, specs: Vec<SourceSpec>) -> Offer {
    let t = scan_target(&target.resolved_cache_dir());
    let sources = specs.iter().map(|s| scan_source(s, &t)).collect();
    Offer {
        saves_target: saves_stat(target),
        saves_source: saves_stat(saves_source),
        cache_target: t.stat,
        sources,
        source_dir: saves_source.larp_path(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct CopyReport {
    pub ok: bool,
    pub copied_files: usize,
    pub copied_bytes: u64,
    pub message: String,
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    norm(a) == norm(b)
}

/// Whether a is b or lies inside b.
fn inside(a: &Path, b: &Path) -> bool {
    let (a, b) = (norm(a), norm(b));
    a == b || a.starts_with(&format!("{b}\\"))
}

/// Copy files from src_roots into dst_roots (saves). Refuses when the destination already holds files.
fn copy_roots(src_roots: &[PathBuf], dst_roots: &[PathBuf], what: &str) -> CopyReport {
    let mut rep = CopyReport::default();
    let (src_stat, _files) = stat_of(src_roots);
    if src_stat.is_empty() {
        rep.message = tf!("LarpCity'de {0} yok; kopyalanacak bir şey yok.", what);
        return rep;
    }
    let (dst_stat, _) = stat_of(dst_roots);
    if !dst_stat.is_empty() {
        rep.message = tf!("Larp-Ayran {0} klasörü boş değil ({1} dosya); üzerine yazılmadı.", what, dst_stat.files);
        return rep;
    }
    if src_roots.len() != dst_roots.len() {
        rep.message = tr("Klasörler eşleşmedi; kopyalanmadı.").to_string();
        return rep;
    }
    for (s, d) in src_roots.iter().zip(dst_roots) {
        if same_dir(s, d) {
            rep.message = tr("Kaynak ve hedef klasör aynı; kopyalanmadı.").to_string();
            return rep;
        }
    }
    for (root_src, root_dst) in src_roots.iter().zip(dst_roots) {
        let mut one = Vec::new();
        walk(root_src, "", &mut one);
        for (rel, path, size) in one {
            let dst = if rel.is_empty() { root_dst.clone() } else { rel.split('/').fold(root_dst.clone(), |acc, c| acc.join(c)) };
            if dst.exists() {
                continue; // never overwrite
            }
            if let Some(parent) = dst.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    rep.message = tf!("{0} oluşturulamadı: {1}", parent.display(), e);
                    return rep;
                }
            }
            match fs::copy(&path, &dst) {
                Ok(n) if n == size => {
                    rep.copied_files += 1;
                    rep.copied_bytes += n;
                }
                Ok(_) => {
                    rep.message = tf!("{0} eksik kopyalandı.", rel);
                    return rep;
                }
                Err(e) => {
                    rep.message = tf!("{0} kopyalanamadı: {1}", rel, e);
                    return rep;
                }
            }
        }
    }
    let (after, _) = stat_of(dst_roots);
    if after.files == src_stat.files && after.bytes == src_stat.bytes {
        rep.ok = true;
        rep.message = tf!(
            "{0}: {1} dosya, {2} kopyalandı ve doğrulandı. LarpCity'deki asıllara dokunulmadı.",
            what,
            after.files,
            crate::saves::human_bytes(after.bytes)
        );
    } else {
        rep.message = tf!(
            "{0}: doğrulama tutmadı (kaynak {1} dosya / {2} bayt, hedef {3} dosya / {4} bayt).",
            what,
            src_stat.files,
            src_stat.bytes,
            after.files,
            after.bytes
        );
    }
    rep
}

pub fn import_saves(source: &PathConfig, target: &PathConfig) -> CopyReport {
    let src = crate::saves::save_dirs(source);
    let dst_data = target.resolved_data_dir();
    let mut src_roots = Vec::new();
    let mut dst_roots = Vec::new();
    for (title, dir) in src {
        src_roots.push(dir);
        dst_roots.push(dst_data.join(&title).join("saves"));
    }
    copy_roots(&src_roots, &dst_roots, tr("kayıtlar"))
}

/// The cache files to copy: shaders and pipelines, without the lock file and temporary leftovers.
fn collect_for_copy(cache_dir: &Path) -> Vec<(String, PathBuf, u64)> {
    let mut v = Vec::new();
    for part in CACHE_PARTS {
        walk_each(&cache_dir.join(part), part, &mut |rel, p, len| {
            let name = rel.rsplit('/').next().unwrap_or("");
            if name.eq_ignore_ascii_case("pack.lock") || name.contains(".tmp") {
                return;
            }
            v.push((rel.to_string(), p.to_path_buf(), len));
        });
    }
    v
}

fn failed(stage: &Path, mut rep: CopyReport, message: String) -> CopyReport {
    let _ = fs::remove_dir_all(stage); // our own staging folder
    rep.ok = false;
    rep.message = message;
    rep
}

/// Where Ayran's replaced cache goes: cache-backup next to the cache folder.
pub fn backup_base(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().map(|p| p.join("cache-backup")).unwrap_or_else(|| cache_dir.join("cache-backup"))
}

/// Copy source_cache\shaders and \pipelines into Ayran's cache. A non-empty Ayran cache is only replaced when
/// replace is set, and then it is moved (not deleted) to cache-backup\<stamp>. The source is only read.
pub fn import_cache(source_cache: &Path, target: &PathConfig, replace: bool) -> CopyReport {
    let mut rep = CopyReport::default();
    let tc = target.resolved_cache_dir();
    if inside(source_cache, &tc) || inside(&tc, source_cache) {
        rep.message = tr("Kaynak ve hedef klasör aynı; kopyalanmadı.").to_string();
        return rep;
    }
    let files = collect_for_copy(source_cache);
    if files.is_empty() {
        rep.message = tf!("{0} içinde kopyalanacak shader / pipeline dosyası yok.", source_cache.display());
        return rep;
    }
    let (dst_stat, _) = stat_of(&cache_parts_of(&tc));
    if !dst_stat.is_empty() && !replace {
        rep.message = tf!("Larp-Ayran shader / pipeline önbelleği boş değil ({0} dosya); üzerine yazılmadı.", dst_stat.files);
        return rep;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let stage = tc.join(format!(".import-{stamp}"));
    if stage.exists() {
        rep.message = tf!("{0} zaten var; kopyalanmadı.", stage.display());
        return rep;
    }
    let want_files = files.len();
    let want_bytes: u64 = files.iter().map(|f| f.2).sum();
    for (rel, path, size) in &files {
        let dst = rel.split('/').fold(stage.clone(), |a, c| a.join(c));
        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                let m = tf!("{0} oluşturulamadı: {1}", parent.display(), e);
                return failed(&stage, rep, m);
            }
        }
        match fs::copy(path, &dst) {
            Ok(n) if n == *size => {
                rep.copied_files += 1;
                rep.copied_bytes += n;
            }
            Ok(_) => {
                let m = tf!("{0} eksik kopyalandı; önbellek değiştirilmedi.", rel);
                return failed(&stage, rep, m);
            }
            Err(e) => {
                let m = tf!("{0} kopyalanamadı: {1}; önbellek değiştirilmedi.", rel, e);
                return failed(&stage, rep, m);
            }
        }
    }
    let (got, _) = stat_of(&cache_parts_of(&stage));
    if got.files != want_files || got.bytes != want_bytes {
        let m = tf!(
            "Doğrulama tutmadı (kaynak {0} dosya / {1} bayt, kopya {2} dosya / {3} bayt); önbellek değiştirilmedi.",
            want_files,
            want_bytes,
            got.files,
            got.bytes
        );
        return failed(&stage, rep, m);
    }
    // Swap: only the parts the source has. Ayran's old part is moved to the backup, never deleted.
    let parts: Vec<&str> = CACHE_PARTS.iter().copied().filter(|p| stage.join(p).is_dir()).collect();
    let backup = backup_base(&tc).join(&stamp);
    let mut moved: Vec<&str> = Vec::new();
    for &p in &parts {
        let live = tc.join(p);
        if !live.exists() {
            continue;
        }
        if stat_of(&[live.clone()]).0.is_empty() {
            let _ = fs::remove_dir_all(&live); // folders only, no file inside
            continue;
        }
        let res = fs::create_dir_all(&backup).and_then(|_| fs::rename(&live, backup.join(p)));
        match res {
            Ok(()) => moved.push(p),
            Err(e) => {
                for m in &moved {
                    let _ = fs::rename(backup.join(m), tc.join(m));
                }
                let msg = tf!("{0} yedeğe taşınamadı: {1}; önbellek değiştirilmedi.", live.display(), e);
                return failed(&stage, rep, msg);
            }
        }
    }
    let mut placed: Vec<&str> = Vec::new();
    for &p in &parts {
        match fs::rename(stage.join(p), tc.join(p)) {
            Ok(()) => placed.push(p),
            Err(e) => {
                for q in &placed {
                    let _ = fs::rename(tc.join(q), stage.join(q));
                }
                for m in &moved {
                    let _ = fs::rename(backup.join(m), tc.join(m));
                }
                let msg = tf!("{0} yerine konamadı: {1}; eski önbellek geri alındı.", p, e);
                return failed(&stage, rep, msg);
            }
        }
    }
    let _ = fs::remove_dir(&stage);
    rep.ok = true;
    rep.message = if moved.is_empty() {
        tf!(
            "{0} dosya, {1} kopyalandı ve doğrulandı ({2}). Kaynaktaki asıllara dokunulmadı.",
            want_files,
            crate::saves::human_bytes(want_bytes),
            source_cache.display()
        )
    } else {
        tf!(
            "{0} dosya, {1} kopyalandı ve doğrulandı ({2}). Larp-Ayran'ın önceki önbelleği silinmedi, {3} klasörüne taşındı. Kaynaktaki asıllara dokunulmadı.",
            want_files,
            crate::saves::human_bytes(want_bytes),
            source_cache.display(),
            backup.display()
        )
    };
    rep
}

// ---------------------------------------------------------------------------------------------
// Background jobs + UI state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Saves,
    Cache,
}

#[derive(Default)]
pub struct ImportUi {
    pub offer: Offer,
    pub busy: bool,
    pub log: Vec<(bool, String)>,
    /// Folders picked by hand as cache sources.
    pub extra_sources: Vec<PathBuf>,
    /// Index into offer.sources.
    pub selected: Option<usize>,
    scanned_at: Option<std::time::Instant>,
    scanned_key: String,
    scan_rx: Option<Receiver<Offer>>,
    rx: Option<Receiver<(What, CopyReport)>>,
}

/// The LarpCity paths as stored (the live paths when LarpCity is the active project).
pub fn larpcity_paths(cfg: &LauncherConfig) -> PathConfig {
    if cfg.edition == crate::edition::GameEdition::Larp {
        cfg.paths.clone()
    } else {
        cfg.larp_ws.paths.clone()
    }
}

fn neo_paths(cfg: &LauncherConfig) -> PathConfig {
    if cfg.edition == crate::edition::GameEdition::Neo {
        cfg.paths.clone()
    } else {
        cfg.neo_ws.paths.clone()
    }
}

impl ImportUi {
    pub fn scanning(&self) -> bool {
        self.scan_rx.is_some()
    }

    /// Scan again soon (after a copy, or on the button).
    pub fn rescan(&mut self) {
        self.scanned_at = None;
        self.scanned_key.clear();
    }

    pub fn add_source(&mut self, dir: PathBuf) {
        if !self.extra_sources.iter().any(|e| same_dir(e, &dir)) {
            self.extra_sources.push(dir);
        }
        self.rescan();
    }

    fn pick_default(&mut self) {
        let ok = self.selected.is_some_and(|i| self.offer.offerable(i));
        if !ok {
            self.selected = self.offer.best();
        }
    }

    /// Folder scan on a background thread (the caches hold hundreds of thousands of files): at most when the
    /// project changes, on request, or every five minutes.
    pub fn refresh(&mut self, cfg: &LauncherConfig) {
        if let Some(rx) = self.scan_rx.take() {
            match rx.try_recv() {
                Ok(o) => {
                    self.offer = o;
                    self.pick_default();
                }
                Err(TryRecvError::Empty) => {
                    self.scan_rx = Some(rx);
                    return;
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }
        if self.busy {
            return;
        }
        let key = format!("{:?}|{}|{}", cfg.edition, cfg.paths.larp_dir, self.extra_sources.len());
        let due = self.scanned_key != key || self.scanned_at.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(300));
        if !due {
            return;
        }
        self.scanned_at = Some(std::time::Instant::now());
        self.scanned_key = key;
        let (city, neo, target) = (larpcity_paths(cfg), neo_paths(cfg), cfg.paths.clone());
        let extras = self.extra_sources.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.scan_rx = Some(rx);
        std::thread::spawn(move || {
            let specs = candidate_specs(&city, &neo, &target, &extras);
            let _ = tx.send(build_offer(&city, &target, specs));
        });
    }

    pub fn poll(&mut self) -> Option<(String, bool)> {
        let rx = self.rx.as_ref()?;
        let (_, rep) = rx.try_recv().ok()?;
        self.busy = false;
        self.rx = None;
        self.rescan();
        self.log.push((!rep.ok, rep.message.clone()));
        Some((rep.message, !rep.ok))
    }
}

/// Called from the confirm dialog only. source / replace are for What::Cache.
pub fn start_import(app: &mut crate::app::LarpLauncherApp, what: What, source: Option<PathBuf>, replace: bool) {
    if app.import_ui.busy {
        return;
    }
    if !app.config.edition.is_ayran() {
        return;
    }
    if app.is_game_running() {
        app.push_toast(tr("Oyun çalışıyor; önce kapatın."), true);
        return;
    }
    let city = larpcity_paths(&app.config);
    let dst = app.config.paths.clone();
    if what == What::Saves && same_dir(&city.larp_path(), &dst.larp_path()) {
        app.push_toast(tr("Kaynak ve hedef klasör aynı; kopyalanmadı."), true);
        return;
    }
    if what == What::Cache && source.is_none() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.import_ui.busy = true;
    app.import_ui.rx = Some(rx);
    std::thread::spawn(move || {
        let rep = match what {
            What::Saves => import_saves(&city, &dst),
            What::Cache => import_cache(&source.unwrap_or_default(), &dst, replace),
        };
        let _ = tx.send((what, rep));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &Path) -> PathConfig {
        let mut p = PathConfig::default();
        p.larp_dir = root.to_string_lossy().to_string();
        p.data_dir = String::new();
        p.cache_dir = String::new();
        p
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("larp-import-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    fn shaders(cache: &Path, prefix: &str, n: usize) {
        for i in 0..n {
            put(cache, &format!("shaders/{:02x}/{prefix}{i:04}", i % 256), b"xx");
        }
    }

    fn spec(label: &str, root: &Path) -> SourceSpec {
        SourceSpec { label: label.to_string(), larp_dir: root.to_path_buf(), cache_dir: root.join("cache") }
    }

    #[test]
    fn empty_ayran_gets_copies_and_source_is_untouched() {
        let base = tmp("saves");
        let src = base.join("city");
        let dst = base.join("ayran");
        let s = src.join("data/7952987A/saves/u/slot");
        fs::create_dir_all(&s).unwrap();
        fs::write(s.join("a.sav"), b"hello").unwrap();
        fs::write(s.join("b.sav"), b"world!").unwrap();
        fs::create_dir_all(dst.join("data/7952987A/saves/u")).unwrap();
        let (sp, dp) = (paths(&src), paths(&dst));
        let o = build_offer(&sp, &dp, vec![]);
        assert!(o.offer_saves());
        let r = import_saves(&sp, &dp);
        assert!(r.ok, "{}", r.message);
        assert_eq!(r.copied_files, 2);
        assert_eq!(fs::read(s.join("a.sav")).unwrap(), b"hello");
        let r2 = import_saves(&sp, &dp);
        assert!(!r2.ok);
        assert!(!build_offer(&sp, &dp, vec![]).offer_saves());
    }

    #[test]
    fn cache_counts_only_shaders_and_pipelines_and_empty_target_is_filled() {
        let base = tmp("cache");
        let src = base.join("city");
        let dst = base.join("ayran");
        put(&src, "cache/shaders/x/y", b"123");
        put(&src, "cache/dstorage/big", b"123456");
        put(&dst, "cache/dstorage/own", b"1");
        let (sp, dp) = (paths(&src), paths(&dst));
        let o = build_offer(&sp, &dp, vec![spec("Kaynak", &src)]);
        assert!(o.cache_target.is_empty(), "dstorage in the target does not count");
        assert_eq!(o.sources[0].stat.files, 1, "dstorage in the source does not count");
        assert!(o.offer_cache());
        let r = import_cache(&src.join("cache"), &dp, false);
        assert!(r.ok, "{}", r.message);
        assert!(dst.join("cache/shaders/x/y").is_file());
        assert!(!dst.join("cache/dstorage/big").exists());
        assert!(dst.join("cache/dstorage/own").is_file());
        assert!(!dst.join("cache-backup").exists(), "nothing to back up");
    }

    #[test]
    fn same_translator_is_compatible_another_is_not() {
        let base = tmp("compat");
        let (ayran, good, bad, small) = (base.join("ayran"), base.join("good"), base.join("bad"), base.join("small"));
        shaders(&ayran.join("cache"), "aa", 25);
        shaders(&good.join("cache"), "aa", 25);
        shaders(&good.join("cache"), "cc", 40);
        shaders(&bad.join("cache"), "bb", 100);
        let dp = paths(&ayran);
        let o = build_offer(&paths(&bad), &dp, vec![spec("good", &good), spec("bad", &bad)]);
        assert!(matches!(o.sources[0].compat, Compat::Compatible { hits: 25, total: 25 }), "{:?}", o.sources[0].compat);
        assert!(matches!(o.sources[1].compat, Compat::Incompatible { hits: 0, total: 25 }));
        assert_eq!(o.choices(), vec![0], "only the same build is offered");
        assert_eq!(o.best(), Some(0));
        assert_eq!(o.incompatible().len(), 1);
        // Ayran's own cache too small to judge by
        let tiny = base.join("tiny");
        shaders(&tiny.join("cache"), "aa", 3);
        shaders(&small.join("cache"), "aa", 3);
        let o2 = build_offer(&paths(&bad), &paths(&tiny), vec![spec("small", &small)]);
        assert_eq!(o2.sources[0].compat, Compat::Unknown);
        assert!(!o2.offer_cache(), "unknown build is not offered over a non-empty cache");
    }

    #[test]
    fn smaller_same_build_is_not_offered_over_a_bigger_cache() {
        let base = tmp("bigger");
        let (ayran, same) = (base.join("ayran"), base.join("same"));
        shaders(&ayran.join("cache"), "aa", 30);
        put(&ayran.join("cache"), "pipelines/blobs-windows-v1-x/pack-0000.bin", &[1u8; 5000]);
        shaders(&same.join("cache"), "aa", 30);
        let o = build_offer(&paths(&same), &paths(&ayran), vec![spec("same", &same)]);
        assert!(matches!(o.sources[0].compat, Compat::Compatible { .. }));
        assert!(!o.offer_cache());
    }

    #[test]
    fn replacing_moves_the_old_cache_to_a_backup_and_leaves_the_source_alone() {
        let base = tmp("replace");
        let (ayran, src) = (base.join("ayran"), base.join("src"));
        shaders(&ayran.join("cache"), "aa", 25);
        put(&ayran.join("cache"), "pipelines/blobs-windows-v1-x/pack-0000.bin", b"old-pack");
        put(&ayran.join("cache"), "dstorage/own", b"1");
        shaders(&src.join("cache"), "aa", 25);
        shaders(&src.join("cache"), "dd", 10);
        put(&src.join("cache"), "pipelines/blobs-windows-v1-x/pack-0000.bin", b"new-pack-bigger");
        put(&src.join("cache"), "pipelines/blobs-windows-v1-x/pack.lock", b"");
        let dp = paths(&ayran);
        let r = import_cache(&src.join("cache"), &dp, false);
        assert!(!r.ok, "a non-empty cache is not replaced without the flag");
        assert_eq!(fs::read(ayran.join("cache/pipelines/blobs-windows-v1-x/pack-0000.bin")).unwrap(), b"old-pack");
        let r = import_cache(&src.join("cache"), &dp, true);
        assert!(r.ok, "{}", r.message);
        assert_eq!(fs::read(ayran.join("cache/pipelines/blobs-windows-v1-x/pack-0000.bin")).unwrap(), b"new-pack-bigger");
        assert!(!ayran.join("cache/pipelines/blobs-windows-v1-x/pack.lock").exists(), "the lock file is not copied");
        assert_eq!(stat_of(&[ayran.join("cache/shaders")]).0.files, 35);
        let stamps: Vec<_> = fs::read_dir(ayran.join("cache-backup")).unwrap().flatten().collect();
        assert_eq!(stamps.len(), 1);
        let b = stamps[0].path();
        assert_eq!(stat_of(&[b.join("shaders")]).0.files, 25);
        assert_eq!(fs::read(b.join("pipelines/blobs-windows-v1-x/pack-0000.bin")).unwrap(), b"old-pack");
        assert!(ayran.join("cache/dstorage/own").is_file());
        assert!(fs::read_dir(ayran.join("cache")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".import-")));
        assert_eq!(stat_of(&[src.join("cache/shaders")]).0.files, 35, "source untouched");
        assert!(src.join("cache/pipelines/blobs-windows-v1-x/pack.lock").is_file());
    }

    #[test]
    fn a_cache_inside_the_target_is_refused() {
        let base = tmp("same");
        let ayran = base.join("ayran");
        shaders(&ayran.join("cache"), "aa", 3);
        let dp = paths(&ayran);
        let r = import_cache(&ayran.join("cache"), &dp, true);
        assert!(!r.ok);
        assert_eq!(stat_of(&[ayran.join("cache/shaders")]).0.files, 3);
    }
}
