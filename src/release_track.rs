//! Release-only projects (v1.15.0): a project that is never built from source. The launcher asks the
//! project's release host for its latest release, downloads the Windows package and installs it.
//!
//! The provider is generic: GitHub (api.github.com) and Forgejo / Gitea (/api/v1) both return a
//! release as `tag_name, assets[].name / size / browser_download_url`, so one `GhRelease` model
//! serves both. Nothing here ever sends a token to a host other than github.com: the Forgejo path
//! is anonymous (public repositories only) and the GitHub path reuses the launcher's existing client.

use crate::github::{GhAsset, GhRelease};
use crate::i18n::tr;
use crate::tf;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

/// The user's own fork, published on GTAHub (Forgejo).
pub const AYRAN_BASE_URL: &str = "https://git.gtahub.st";
pub const AYRAN_REPO: &str = "kadiratesdev/larp-ayran";
/// Largest package accepted (compressed).
pub const MAX_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;
const MAX_SIDECAR: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[serde(alias = "git_hub")]
    GitHub,
    /// Forgejo, Gitea and Codeberg share one API.
    #[default]
    Forgejo,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Provider::GitHub => "GitHub",
            Provider::Forgejo => "Forgejo / Gitea",
        }
    }
}

/// Where a release-only project gets its releases from, and which one is installed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrackConfig {
    pub provider: Provider,
    /// Host root, `https://git.gtahub.st` or `https://github.com`.
    pub base_url: String,
    /// `owner/name`.
    pub repo: String,
    pub include_prerelease: bool,
    pub installed_tag: String,
    pub installed_name: String,
    pub installed_asset: String,
    pub installed_asset_sha256: String,
    /// How the package hash was checked: `api`, the checksum file name, or empty when the release gave none.
    pub installed_sha_source: String,
    pub installed_exe_sha256: String,
    pub installed_at: String,
    pub last_checked_tag: String,
    pub last_checked_at: String,
}

impl Default for TrackConfig {
    fn default() -> Self {
        Self {
            provider: Provider::Forgejo,
            base_url: AYRAN_BASE_URL.to_string(),
            repo: AYRAN_REPO.to_string(),
            include_prerelease: false,
            installed_tag: String::new(),
            installed_name: String::new(),
            installed_asset: String::new(),
            installed_asset_sha256: String::new(),
            installed_sha_source: String::new(),
            installed_exe_sha256: String::new(),
            installed_at: String::new(),
            last_checked_tag: String::new(),
            last_checked_at: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FetchError {
    /// The repository exists but has no published release yet.
    NoRelease,
    Other(String),
}

impl FetchError {
    pub fn message(&self) -> String {
        match self {
            FetchError::NoRelease => tr("Bu depoda henüz yayınlanmış bir sürüm yok.").to_string(),
            FetchError::Other(s) => s.clone(),
        }
    }
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.len() <= 100
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    ok(a) && ok(b)
}

impl TrackConfig {
    fn host(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }

    /// Reject anything that is not an https host or a plain `owner/name`.
    pub fn validate(&self) -> Result<(), String> {
        let host = self.host();
        let rest = host.strip_prefix("https://").unwrap_or("");
        let bad_host = rest.is_empty()
            || rest.contains(['/', '@', '\\', ' ', '?', '#'])
            || !rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        if bad_host {
            return Err(tr("Sürüm adresi https:// ile başlayan bir sunucu olmalı.").to_string());
        }
        if !valid_repo(self.repo.trim()) {
            return Err(tr("Depo adı sahip/depo biçiminde olmalı.").to_string());
        }
        if self.provider == Provider::GitHub && host != "https://github.com" {
            return Err(tr("GitHub sağlayıcısı için sunucu https://github.com olmalı.").to_string());
        }
        Ok(())
    }

    pub fn repo(&self) -> String {
        self.repo.trim().to_string()
    }

    /// Web page of the repository.
    pub fn web_url(&self) -> String {
        format!("{}/{}", self.host(), self.repo())
    }

    pub fn releases_page_url(&self) -> String {
        format!("{}/releases", self.web_url())
    }

    fn api_base(&self) -> String {
        match self.provider {
            Provider::GitHub => "https://api.github.com".to_string(),
            Provider::Forgejo => format!("{}/api/v1", self.host()),
        }
    }

    /// Download URLs the launcher accepts: the repository's own release attachments only.
    pub fn is_trusted_download(&self, url: &str) -> bool {
        if url.contains("..") || url.contains('\\') {
            return false;
        }
        let mut prefixes = vec![format!("{}/releases/download/", self.web_url())];
        if self.provider == Provider::Forgejo {
            prefixes.push(format!("{}/attachments/", self.host()));
        }
        prefixes.iter().any(|p| {
            url.strip_prefix(p.as_str())
                .is_some_and(|tail| !tail.is_empty() && !tail.contains("://"))
        })
    }

    pub fn record_check(&mut self, tag: &str) {
        self.last_checked_tag = tag.to_string();
        self.last_checked_at = chrono::Local::now().format("%d.%m.%Y %H:%M").to_string();
    }
}

fn agent(total_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(total_secs))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build()
}

fn get_json(url: &str) -> Result<String, FetchError> {
    match agent(20).get(url).set("Accept", "application/json").call() {
        Ok(resp) => resp.into_string().map_err(|e| FetchError::Other(e.to_string())),
        Err(ureq::Error::Status(404, _)) => Err(FetchError::NoRelease),
        Err(ureq::Error::Status(code, _)) => Err(FetchError::Other(format!("HTTP {code}"))),
        Err(e) => Err(FetchError::Other(tf!("Sürüm sunucusuna bağlanılamadı: {0}", e))),
    }
}

/// Latest published (non-draft) release. Stable only unless `include_prerelease`.
pub fn fetch_latest(tc: &TrackConfig, github_token: &str) -> Result<GhRelease, FetchError> {
    tc.validate().map_err(FetchError::Other)?;
    let repo = tc.repo();
    match tc.provider {
        Provider::GitHub => {
            if tc.include_prerelease {
                let list = crate::github::fetch_releases_page(&repo, github_token, 1, 0)
                    .map_err(|e| FetchError::Other(e.message()))?;
                list.into_iter().find(|r| !r.draft).ok_or(FetchError::NoRelease)
            } else {
                crate::github::fetch_latest_release(&repo, github_token, 0).map_err(|e| FetchError::Other(e.message()))
            }
        }
        Provider::Forgejo => {
            if tc.include_prerelease {
                let url = format!("{}/repos/{repo}/releases?limit=10", tc.api_base());
                let list: Vec<GhRelease> = serde_json::from_str(&get_json(&url)?)
                    .map_err(|e| FetchError::Other(e.to_string()))?;
                list.into_iter().find(|r| !r.draft).ok_or(FetchError::NoRelease)
            } else {
                let url = format!("{}/repos/{repo}/releases/latest", tc.api_base());
                let rel: GhRelease =
                    serde_json::from_str(&get_json(&url)?).map_err(|e| FetchError::Other(e.to_string()))?;
                if rel.draft { Err(FetchError::NoRelease) } else { Ok(rel) }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Assets and checksums
// ---------------------------------------------------------------------------------------------

fn asset_score(name: &str, repo_name: &str) -> Option<i32> {
    let n = name.to_ascii_lowercase();
    if !n.ends_with(".zip") {
        return None;
    }
    if ["linux", "macos", "darwin", "proton", "amd", "source", "src"].iter().any(|k| n.contains(k)) {
        return None;
    }
    let mut s = 0;
    if n.contains("windows") || n.contains("win64") || n.contains("win-x64") {
        s += 4;
    }
    if !repo_name.is_empty() && n.contains(&repo_name.to_ascii_lowercase()) {
        s += 2;
    }
    if n.contains("full") {
        s += 1;
    }
    Some(s)
}

/// The Windows package of a release: a `.zip` that is not for Linux / macOS / AMD / source.
pub fn pick_asset<'a>(assets: &'a [GhAsset], repo: &str) -> Option<&'a GhAsset> {
    let repo_name = repo.rsplit('/').next().unwrap_or("");
    assets
        .iter()
        .filter_map(|a| asset_score(&a.name, repo_name).map(|s| (s, a)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, a)| a)
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// `sha256:<hex>` as GitHub publishes it on newer assets.
pub fn digest_hex(a: &GhAsset) -> Option<String> {
    let hex = a.digest.as_deref()?.trim().strip_prefix("sha256:")?.to_ascii_lowercase();
    is_hex64(&hex).then_some(hex)
}

/// Is `name` a checksum file that may describe `asset`?
pub fn is_checksum_asset(name: &str, asset: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let a = asset.to_ascii_lowercase();
    if n == a {
        return false;
    }
    n.starts_with(&format!("{a}.sha256"))
        || (n.contains("sha256") && (n.ends_with(".txt") || n.ends_with(".sha256") || n.ends_with(".sum") || !n.contains('.')))
        || n.starts_with("checksums")
}

/// Pull the hash of `asset_name` out of a checksum file (`<hex>  <name>` lines, or one bare hash).
pub fn parse_sha_text(text: &str, asset_name: &str) -> Option<String> {
    let want = asset_name.trim().to_ascii_lowercase();
    let mut bare = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(first) = it.next() else { continue };
        let first = first.trim_matches(|c| c == '(' || c == ')').to_ascii_lowercase();
        let rest: String = it.collect::<Vec<_>>().join(" ");
        if is_hex64(&first) {
            let file = rest.trim().trim_start_matches('*').trim_start_matches("./");
            let file = file.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
            if file.is_empty() {
                bare.push(first);
            } else if file == want {
                return Some(first);
            }
        } else if let Some(tail) = line.rsplit('=').next() {
            // BSD style: SHA256 (name) = <hex>
            let hex = tail.trim().to_ascii_lowercase();
            if is_hex64(&hex) && line.to_ascii_lowercase().contains(&want) {
                return Some(hex);
            }
        }
    }
    if bare.len() == 1 { bare.pop() } else { None }
}

/// Expected SHA-256 of the package and where it came from (`api` or the checksum file's name).
/// `None` when the release publishes nothing to check against.
pub fn expected_sha(tc: &TrackConfig, rel: &GhRelease, asset: &GhAsset) -> Option<(String, String)> {
    if let Some(h) = digest_hex(asset) {
        return Some((h, "api".to_string()));
    }
    for side in rel.assets.iter().filter(|a| is_checksum_asset(&a.name, &asset.name)) {
        if !tc.is_trusted_download(&side.browser_download_url) || (side.size > 0 && side.size > MAX_SIDECAR) {
            continue;
        }
        let Ok(resp) = agent(30).get(&side.browser_download_url).call() else { continue };
        let mut text = String::new();
        if resp.into_reader().take(MAX_SIDECAR).read_to_string(&mut text).is_err() {
            continue;
        }
        if let Some(h) = parse_sha_text(&text, &asset.name) {
            return Some((h, side.name.clone()));
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------------------------

/// Download `asset` to `dest`, hashing as it streams. Returns the SHA-256. A size or hash mismatch deletes the file.
pub fn download(
    tc: &TrackConfig,
    asset: &GhAsset,
    dest: &Path,
    expected: Option<&str>,
    progress: &dyn Fn(u64, u64),
) -> Result<String, String> {
    if !tc.is_trusted_download(&asset.browser_download_url) {
        return Err(tf!("İndirme adresi {0} sürümlerinin dışında; indirilmedi.", tc.repo()));
    }
    if asset.size > MAX_PACKAGE {
        return Err(tr("Paket çok büyük; indirilmedi.").to_string());
    }
    let resp = agent(3600)
        .get(&asset.browser_download_url)
        .call()
        .map_err(|e| tf!("Paket indirilemedi: {0}", e))?;
    let mut reader = resp.into_reader().take(MAX_PACKAGE + 1);
    let mut out = File::create(dest).map_err(|e| tf!("Geçici dosya yazılamadı: {0}", e))?;
    let mut h = <sha2::Sha256 as sha2::Digest>::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = std::fs::remove_file(dest);
                return Err(tf!("İndirme yarıda kesildi: {0}", e));
            }
        };
        if n == 0 {
            break;
        }
        total += n as u64;
        sha2::Digest::update(&mut h, &buf[..n]);
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = std::fs::remove_file(dest);
            return Err(tf!("Geçici dosya yazılamadı: {0}", e));
        }
        progress(total, asset.size);
    }
    drop(out);
    let got = hex::encode(sha2::Digest::finalize(h));
    let bad_size = total > MAX_PACKAGE || (asset.size > 0 && total != asset.size);
    let bad_hash = expected.is_some_and(|want| !want.eq_ignore_ascii_case(&got));
    if bad_size || bad_hash || total == 0 {
        let _ = std::fs::remove_file(dest);
        return Err(tr("Paketin SHA-256 / boyut doğrulaması başarısız; dosya silindi, hiçbir şey kurulmadı.").to_string());
    }
    Ok(got)
}

// ---------------------------------------------------------------------------------------------
// Version comparison
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    NotInstalled,
    UpToDate,
    /// The release is newer than the installed tag.
    Newer,
    /// The tags differ and cannot be ordered (or the release is older).
    Different,
}

pub fn relation(installed: &str, latest: &str) -> Relation {
    let (i, l) = (installed.trim(), latest.trim());
    if i.is_empty() {
        return Relation::NotInstalled;
    }
    if i.eq_ignore_ascii_case(l) {
        return Relation::UpToDate;
    }
    if crate::updater::is_newer(l, i) {
        Relation::Newer
    } else {
        Relation::Different
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!("https://git.gtahub.st/kadiratesdev/larp-ayran/releases/download/v1.0.0/{name}"),
            size: 10,
            digest: None,
        }
    }

    #[test]
    fn forgejo_and_github_share_one_release_model() {
        let forgejo = r#"{"id":1,"tag_name":"v1.0.0","name":"Larp-Ayran v1.0.0","draft":false,"prerelease":false,
          "published_at":"2026-12-10T19:22:54Z","html_url":"https://x/y","body":"notes","target_commitish":"main",
          "assets":[{"id":3,"name":"larp-ayran-v1.0.0-windows.zip","size":5,"download_count":0,"uuid":"u",
          "browser_download_url":"https://git.gtahub.st/kadiratesdev/larp-ayran/releases/download/v1.0.0/larp-ayran-v1.0.0-windows.zip"}]}"#;
        let r: GhRelease = serde_json::from_str(forgejo).unwrap();
        assert_eq!(r.tag_name, "v1.0.0");
        assert_eq!(r.assets.len(), 1);
        let github = r#"{"tag_name":"v2","assets":[{"name":"a.zip","size":1,"browser_download_url":"https://github.com/o/r/releases/download/v2/a.zip","digest":"sha256:0000000000000000000000000000000000000000000000000000000000000000"}]}"#;
        let g: GhRelease = serde_json::from_str(github).unwrap();
        assert!(digest_hex(&g.assets[0]).is_some());
        assert!(digest_hex(&r.assets[0]).is_none());
    }

    #[test]
    fn track_config_loads_from_old_or_partial_json() {
        let t: TrackConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(t.repo, AYRAN_REPO);
        assert_eq!(t.provider, Provider::Forgejo);
        let t: TrackConfig = serde_json::from_str(r#"{"provider":"git_hub","base_url":"https://github.com","repo":"a/b","unknown":1}"#).unwrap();
        assert_eq!(t.provider, Provider::GitHub);
        assert!(t.validate().is_ok());
    }

    #[test]
    fn validate_refuses_odd_hosts_and_repos() {
        let mut t = TrackConfig::default();
        assert!(t.validate().is_ok());
        t.base_url = "http://git.gtahub.st".into();
        assert!(t.validate().is_err());
        t.base_url = "https://evil.example/x@y".into();
        assert!(t.validate().is_err());
        t.base_url = AYRAN_BASE_URL.into();
        t.repo = "a/b/c".into();
        assert!(t.validate().is_err());
        t.repo = "../x".into();
        assert!(t.validate().is_err());
        t.repo = AYRAN_REPO.into();
        t.provider = Provider::GitHub;
        assert!(t.validate().is_err());
    }

    #[test]
    fn only_the_repos_own_attachments_are_trusted() {
        let t = TrackConfig::default();
        assert!(t.is_trusted_download("https://git.gtahub.st/kadiratesdev/larp-ayran/releases/download/v1.0.0/a.zip"));
        assert!(t.is_trusted_download("https://git.gtahub.st/attachments/0b1c"));
        assert!(!t.is_trusted_download("https://git.gtahub.st/other/repo/releases/download/v1/a.zip"));
        assert!(!t.is_trusted_download("https://evil.example/kadiratesdev/larp-ayran/releases/download/v1/a.zip"));
        assert!(!t.is_trusted_download("https://git.gtahub.st/kadiratesdev/larp-ayran/releases/download/../../x"));
        assert!(!t.is_trusted_download("https://git.gtahub.st/kadiratesdev/larp-ayran/releases/download/v1/https://evil"));
    }

    #[test]
    fn picks_the_windows_zip_and_not_other_platforms() {
        let list = vec![
            asset("larp-ayran-v1.0.0-linux.zip"),
            asset("SHA256SUMS-v1.0.0.txt"),
            asset("larp-ayran-v1.0.0-windows.zip"),
            asset("larp-ayran-v1.0.0-src.zip"),
        ];
        assert_eq!(pick_asset(&list, AYRAN_REPO).unwrap().name, "larp-ayran-v1.0.0-windows.zip");
        assert!(pick_asset(&[asset("notes.txt")], AYRAN_REPO).is_none());
        assert_eq!(pick_asset(&[asset("Ayran.zip")], AYRAN_REPO).unwrap().name, "Ayran.zip");
    }

    #[test]
    fn checksum_files_are_recognised_and_parsed() {
        assert!(is_checksum_asset("SHA256SUMS-v1.0.0.txt", "larp-ayran-v1.0.0-windows.zip"));
        assert!(is_checksum_asset("larp-ayran-v1.0.0-windows.zip.sha256", "larp-ayran-v1.0.0-windows.zip"));
        assert!(!is_checksum_asset("larp-ayran-v1.0.0-windows.zip", "larp-ayran-v1.0.0-windows.zip"));
        assert!(!is_checksum_asset("notes.txt", "a.zip"));
        let h = "a".repeat(64);
        let g = "b".repeat(64);
        let text = format!("{h}  larp-ayran-v1.0.0-windows.zip\r\n{g} *other.zip\r\n");
        assert_eq!(parse_sha_text(&text, "larp-ayran-v1.0.0-windows.zip"), Some(h.clone()));
        assert_eq!(parse_sha_text(&text, "other.zip"), Some(g));
        assert_eq!(parse_sha_text(&text, "missing.zip"), None);
        assert_eq!(parse_sha_text(&format!("{h}\n"), "whatever.zip"), Some(h.clone()));
        assert_eq!(parse_sha_text(&format!("SHA256 (x.zip) = {h}\n"), "x.zip"), Some(h));
    }

    #[test]
    fn relation_orders_tags() {
        assert_eq!(relation("", "v1.0.0"), Relation::NotInstalled);
        assert_eq!(relation("v1.0.0", "V1.0.0"), Relation::UpToDate);
        assert_eq!(relation("v1.0.0", "v1.1.0"), Relation::Newer);
        assert_eq!(relation("v1.2.0", "v1.1.0"), Relation::Different);
    }

    /// Network check against the real Forgejo repository; runs only with LARP_LIVE_TESTS=1.
    #[test]
    fn live_forgejo_latest_if_enabled() {
        if std::env::var("LARP_LIVE_TESTS").ok().as_deref() != Some("1") {
            return;
        }
        let rel = fetch_latest(&TrackConfig::default(), "").expect("latest release");
        eprintln!("live: tag={} assets={}", rel.tag_name, rel.assets.len());
        assert!(!rel.tag_name.is_empty());
    }
}
