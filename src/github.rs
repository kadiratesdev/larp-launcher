use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RemoteCommit {
    pub sha: String,
    pub short_sha: String,
    pub message: String,
    pub author: String,
    pub date_display: String,
    pub html_url: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RepoRemoteStatus {
    pub branch: String,
    pub latest_commits: Vec<RemoteCommit>,
    pub latest_release_tag: Option<String>,
    pub latest_release_name: Option<String>,
    pub latest_release_date: Option<String>,
    pub branches: Vec<String>,
    pub checked_at: String,
    pub latest_release_url: Option<String>,
}

#[derive(Deserialize)]
struct GhCommitItem {
    sha: String,
    html_url: Option<String>,
    commit: GhCommitDetail,
}

#[derive(Deserialize)]
struct GhCommitDetail {
    message: String,
    author: GhCommitAuthor,
}

#[derive(Deserialize)]
struct GhCommitAuthor {
    name: String,
    date: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct GhRelease {
    pub tag_name: String,
    pub name: Option<String>,
    pub published_at: Option<String>,
    pub html_url: Option<String>,
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    /// Tag target: a full commit SHA for recent larpcity releases, a branch name for older ones.
    #[serde(default)]
    pub target_commitish: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    /// `sha256:<hex>` as published by GitHub (newer releases).
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Deserialize)]
struct GhBranch {
    name: String,
}

pub fn format_iso_to_local(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso)
        .map(|dt| {
            let local: DateTime<Local> = dt.into();
            local.format("%d.%m.%Y %H:%M").to_string()
        })
        .unwrap_or_else(|_| iso.to_string())
}


// ---------------------------------------------------------------------------
// HTTP client with persistent ETag cache, optional auth and rate-limit back-off
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum GhError {
    /// Rate limit exhausted; do not retry until this unix time (seconds).
    RateLimited(i64),
    /// Offline mode (capture/test launches) and nothing cached.
    Offline,
    Other(String),
}

impl GhError {
    pub fn message(&self) -> String {
        match self {
            GhError::RateLimited(reset) => {
                let when = DateTime::from_timestamp(*reset, 0)
                    .map(|d| d.with_timezone(&Local).format("%H:%M").to_string())
                    .unwrap_or_default();
                tf!("GitHub limiti doldu, {0}'de yeniden denenecek", when)
            }
            GhError::Offline => tr("Çevrimdışı mod").to_string(),
            GhError::Other(s) => s.clone(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct CacheEntry {
    etag: String,
    body: String,
    fetched_at: i64,
}

#[derive(Serialize, Deserialize, Default)]
struct DiskCache {
    entries: HashMap<String, CacheEntry>,
    blocked_until: i64,
}

static OFFLINE: AtomicBool = AtomicBool::new(false);
static CACHE: Mutex<Option<DiskCache>> = Mutex::new(None);
static GH_TOKEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Capture/test launches must never touch the network.
pub fn set_offline(v: bool) {
    OFFLINE.store(v, Ordering::Relaxed);
}

pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

fn cache_path() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Larp-Launcher").join("github-cache.json")
}

fn body_is_json(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body).is_ok()
}

fn with_cache<R>(f: impl FnOnce(&mut DiskCache) -> R) -> R {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let mut loaded = std::fs::read_to_string(cache_path())
            .ok()
            .and_then(|s| serde_json::from_str::<DiskCache>(&s).ok())
            .unwrap_or_default();
        // Drop entries that were saved with an ETag but an empty/unparsable body
        // (see api_get: ureq 2 treats 304 as Ok with no body).
        loaded.entries.retain(|_, e| body_is_json(&e.body));
        *g = Some(loaded);
    }
    let c = g.as_mut().unwrap();
    let r = f(c);
    if !OFFLINE.load(Ordering::Relaxed) {
        if let Some(parent) = cache_path().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&*c) {
            let _ = std::fs::write(cache_path(), json);
        }
    }
    r
}

/// Seconds until an auto-retry is allowed (0 = not blocked).
pub fn blocked_until() -> i64 {
    with_cache(|c| c.blocked_until)
}

/// Token lookup order: GITHUB_TOKEN / GH_TOKEN env, settings field, `gh auth token`.
fn resolve_token(cfg_token: &str) -> Option<String> {
    for var in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    let t = cfg_token.trim();
    if !t.is_empty() {
        return Some(t.to_string());
    }
    GH_TOKEN
        .get_or_init(|| {
            let mut cmd = std::process::Command::new("gh");
            cmd.args(["auth", "token"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let out = cmd.output().ok()?;
            if !out.status.success() {
                return None;
            }
            let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (!tok.is_empty()).then_some(tok)
        })
        .clone()
}

/// GET a GitHub API URL. Returns the body (fresh, 304-cached, or served from cache when younger
/// than `max_age_secs`).
///
/// ureq 2.x returns HTTP 304 as `Ok(Response)` with an empty body (only status >= 400 becomes
/// `Err::Status`). The cache must never be overwritten with that empty body, or the next parse
/// fails with "EOF while parsing a value at line 1 column 0".
pub fn api_get(url: &str, cfg_token: &str, max_age_secs: i64) -> Result<String, GhError> {
    api_get_inner(url, cfg_token, max_age_secs, true)
}

fn api_get_inner(
    url: &str,
    cfg_token: &str,
    max_age_secs: i64,
    use_etag: bool,
) -> Result<String, GhError> {
    let now = now_ts();
    let (cached, blocked) = with_cache(|c| {
        if c.entries.get(url).is_some_and(|e| !body_is_json(&e.body)) {
            c.entries.remove(url);
        }
        (c.entries.get(url).cloned(), c.blocked_until)
    });
    if OFFLINE.load(Ordering::Relaxed) {
        return cached
            .filter(|e| body_is_json(&e.body))
            .map(|e| e.body)
            .ok_or(GhError::Offline);
    }
    if let Some(ref e) = cached {
        if max_age_secs > 0 && now - e.fetched_at < max_age_secs && body_is_json(&e.body) {
            return Ok(e.body.clone());
        }
    }
    if blocked > now {
        return match cached {
            Some(e) if body_is_json(&e.body) => Ok(e.body),
            _ => Err(GhError::RateLimited(blocked)),
        };
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("Larp-Launcher/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .build();
    let mut req = agent
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28");
    if let Some(tok) = resolve_token(cfg_token) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    let send_etag = use_etag
        && cached
            .as_ref()
            .is_some_and(|e| !e.etag.is_empty() && body_is_json(&e.body));
    if send_etag {
        if let Some(ref e) = cached {
            req = req.set("If-None-Match", &e.etag);
        }
    }

    match req.call() {
        Ok(resp) if resp.status() == 304 => finish_not_modified(url, cfg_token, cached, now, use_etag),
        Err(ureq::Error::Status(304, _)) => finish_not_modified(url, cfg_token, cached, now, use_etag),
        Ok(resp) => {
            let status = resp.status();
            if !(200..300).contains(&status) {
                return Err(GhError::Other(format!("HTTP {status}")));
            }
            let etag = resp.header("ETag").unwrap_or("").to_string();
            let body = resp
                .into_string()
                .map_err(|e| GhError::Other(e.to_string()))?;
            if !body_is_json(&body) {
                if use_etag {
                    with_cache(|c| {
                        c.entries.remove(url);
                    });
                    return api_get_inner(url, cfg_token, 0, false);
                }
                return Err(GhError::Other("empty GitHub response".into()));
            }
            with_cache(|c| {
                c.entries.insert(
                    url.to_string(),
                    CacheEntry { etag, body: body.clone(), fetched_at: now },
                );
                c.blocked_until = 0;
            });
            Ok(body)
        }
        Err(ureq::Error::Status(code, resp)) if code == 403 || code == 429 => {
            let remaining = resp.header("X-RateLimit-Remaining").and_then(|v| v.parse::<i64>().ok());
            let reset = resp.header("X-RateLimit-Reset").and_then(|v| v.parse::<i64>().ok());
            let retry_after = resp.header("Retry-After").and_then(|v| v.parse::<i64>().ok());
            if remaining == Some(0) || code == 429 || retry_after.is_some() {
                let until = reset
                    .or(retry_after.map(|s| now + s))
                    .unwrap_or(now + 15 * 60)
                    .max(now + 60);
                with_cache(|c| c.blocked_until = until);
                match cached {
                    Some(e) if body_is_json(&e.body) => Ok(e.body),
                    _ => Err(GhError::RateLimited(until)),
                }
            } else {
                Err(GhError::Other(format!("HTTP {code}")))
            }
        }
        Err(e) => Err(GhError::Other(e.to_string())),
    }
}

fn finish_not_modified(
    url: &str,
    cfg_token: &str,
    cached: Option<CacheEntry>,
    now: i64,
    use_etag: bool,
) -> Result<String, GhError> {
    if let Some(mut e) = cached.filter(|e| body_is_json(&e.body)) {
        e.fetched_at = now;
        let body = e.body.clone();
        with_cache(|c| {
            c.entries.insert(url.to_string(), e);
        });
        return Ok(body);
    }
    with_cache(|c| {
        c.entries.remove(url);
    });
    if use_etag {
        return api_get_inner(url, cfg_token, 0, false);
    }
    Err(GhError::Other("304 without a usable cache".into()))
}

pub fn fetch_latest_release(slug: &str, cfg_token: &str, max_age_secs: i64) -> Result<GhRelease, GhError> {
    let slug = slug.trim().trim_matches('/');
    let body = api_get(
        &format!("https://api.github.com/repos/{slug}/releases/latest"),
        cfg_token,
        max_age_secs,
    )?;
    serde_json::from_str(&body).map_err(|e| GhError::Other(e.to_string()))
}

/// Releases page (newest first). `page` is 1-based. Served through the shared ETag/auth/back-off
/// client, so reopening the tab costs no API quota while the cache is fresh.
pub const RELEASES_PER_PAGE: usize = 20;

pub fn fetch_releases_page(
    slug: &str,
    cfg_token: &str,
    page: u32,
    max_age_secs: i64,
) -> Result<Vec<GhRelease>, GhError> {
    let slug = slug.trim().trim_matches('/');
    let url = format!(
        "https://api.github.com/repos/{slug}/releases?per_page={RELEASES_PER_PAGE}&page={page}"
    );
    let body = api_get(&url, cfg_token, max_age_secs)?;
    serde_json::from_str(&body).map_err(|e| GhError::Other(e.to_string()))
}

/// Branch list. Fetched only when the branch picker is opened, and at most once a day
/// (the cache is served for 24 h).
pub fn fetch_branches(slug: &str, cfg_token: &str, force: bool) -> Result<Vec<String>, GhError> {
    let slug = slug.trim().trim_matches('/');
    let url = format!("https://api.github.com/repos/{slug}/branches?per_page=50");
    let body = api_get(&url, cfg_token, if force { 0 } else { 24 * 3600 })?;
    let list: Vec<GhBranch> = serde_json::from_str(&body).map_err(|e| GhError::Other(e.to_string()))?;
    let mut branches: Vec<String> = list.into_iter().map(|b| b.name).collect();
    let priority = ["main", "amd-test", "linux-test"];
    branches.sort_by(|a, b| {
        let pa = priority.iter().position(|p| p == a).unwrap_or(99);
        let pb = priority.iter().position(|p| p == b).unwrap_or(99);
        pa.cmp(&pb).then_with(|| a.cmp(b))
    });
    Ok(branches)
}

/// Commits + latest release (2 calls). `max_age_secs` > 0 serves fresh-enough cache without
/// touching the network.
pub fn fetch_repo_status(
    repo_slug: &str,
    branch: &str,
    cfg_token: &str,
    max_age_secs: i64,
) -> Result<RepoRemoteStatus, GhError> {
    let slug = repo_slug.trim().trim_matches('/');
    let branch_name = if branch.trim().is_empty() { "main" } else { branch.trim() };

    let commits_url = format!("https://api.github.com/repos/{slug}/commits?sha={branch_name}&per_page=15");
    let body = api_get(&commits_url, cfg_token, max_age_secs)?;
    let raw_commits: Vec<GhCommitItem> = serde_json::from_str(&body)
        .map_err(|e| GhError::Other(tf!("GitHub commit JSON çözümlenemedi: {0}", e)))?;

    let latest_commits: Vec<RemoteCommit> = raw_commits
        .into_iter()
        .map(|c| {
            let first_line = c.commit.message.lines().next().unwrap_or("").trim().to_string();
            let short_sha = c.sha[..7.min(c.sha.len())].to_string();
            RemoteCommit {
                sha: c.sha,
                short_sha,
                message: first_line,
                author: c.commit.author.name,
                date_display: format_iso_to_local(&c.commit.author.date),
                html_url: c.html_url.unwrap_or_default(),
            }
        })
        .collect();

    // Latest release (non-fatal, but a rate limit on it is surfaced by the commits call anyway)
    let rel = fetch_latest_release(slug, cfg_token, max_age_secs).ok();
    let (tag, name, date, url) = match rel {
        Some(r) => (
            Some(r.tag_name),
            r.name,
            r.published_at.map(|d| format_iso_to_local(&d)),
            r.html_url,
        ),
        None => (None, None, None, None),
    };

    // Branch list comes from the cache only (fetched lazily by the picker).
    let branches = cached_branches(slug).unwrap_or_else(|| vec!["main".to_string(), "amd-test".to_string()]);

    Ok(RepoRemoteStatus {
        branch: branch_name.to_string(),
        latest_commits,
        latest_release_tag: tag,
        latest_release_name: name,
        latest_release_date: date,
        branches,
        checked_at: Local::now().format("%H:%M:%S").to_string(),
        latest_release_url: url,
    })
}

fn cached_branches(slug: &str) -> Option<Vec<String>> {
    let url = format!("https://api.github.com/repos/{slug}/branches?per_page=50");
    let body = with_cache(|c| c.entries.get(&url).map(|e| e.body.clone()))?;
    let list: Vec<GhBranch> = serde_json::from_str(&body).ok()?;
    Some(list.into_iter().map(|b| b.name).collect())
}

/// Returns `Some(n)` commits ahead if `active_sha` is found in the recent commit list,
/// `Some(commits.len())` if `active_sha` is a valid git SHA older than the window,
/// or `None` if `active_sha` is empty/unknown.
pub fn count_commits_ahead(commits: &[RemoteCommit], active_sha: &str) -> Option<usize> {
    let active = active_sha.trim();
    if active.is_empty() || commits.is_empty() {
        return None;
    }
    if let Some(pos) = commits
        .iter()
        .position(|c| c.sha.eq_ignore_ascii_case(active) || c.short_sha.eq_ignore_ascii_case(active))
    {
        Some(pos)
    } else {
        Some(commits.len())
    }
}

