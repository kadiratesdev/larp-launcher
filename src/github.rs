use chrono::{DateTime, Local};
use serde::Deserialize;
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

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
}

#[derive(Deserialize)]
struct GhBranch {
    name: String,
}

fn format_iso_to_local(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso)
        .map(|dt| {
            let local: DateTime<Local> = dt.into();
            local.format("%d.%m.%Y %H:%M").to_string()
        })
        .unwrap_or_else(|_| iso.to_string())
}

pub fn fetch_repo_status(repo_slug: &str, branch: &str) -> Result<RepoRemoteStatus, String> {
    let slug = repo_slug.trim().trim_matches('/');
    let branch_name = if branch.trim().is_empty() {
        "main"
    } else {
        branch.trim()
    };

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .user_agent("Larp-Launcher/0.1 (Windows)")
        .build();

    // 1. Fetch latest 15 commits for selected branch
    let commits_url = format!(
        "https://api.github.com/repos/{slug}/commits?sha={branch_name}&per_page=15"
    );
    let raw_commits: Vec<GhCommitItem> = agent
        .get(&commits_url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub commit listesi alınamadı: {e}"))?
        .into_json()
        .map_err(|e| format!("GitHub commit JSON çözümlenemedi: {e}"))?;

    let latest_commits: Vec<RemoteCommit> = raw_commits
        .into_iter()
        .map(|c| {
            let first_line = c
                .commit
                .message
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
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

    // 2. Fetch latest release (non-fatal)
    let release_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let (latest_release_tag, latest_release_name, latest_release_date) = match agent
        .get(&release_url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .ok()
        .and_then(|r| r.into_json::<GhRelease>().ok())
    {
        Some(rel) => (
            Some(rel.tag_name),
            rel.name,
            rel.published_at.map(|d| format_iso_to_local(&d)),
        ),
        None => (None, None, None),
    };

    // 3. Fetch branches (non-fatal)
    let branches_url = format!("https://api.github.com/repos/{slug}/branches?per_page=50");
    let mut branches: Vec<String> = agent
        .get(&branches_url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .ok()
        .and_then(|r| r.into_json::<Vec<GhBranch>>().ok())
        .map(|list| list.into_iter().map(|b| b.name).collect())
        .unwrap_or_else(|| vec!["main".to_string(), "amd-test".to_string()]);

    // Put primary branches first
    let priority = ["main", "amd-test", "linux-test"];
    branches.sort_by(|a, b| {
        let pa = priority.iter().position(|p| p == a).unwrap_or(99);
        let pb = priority.iter().position(|p| p == b).unwrap_or(99);
        pa.cmp(&pb).then_with(|| a.cmp(b))
    });

    Ok(RepoRemoteStatus {
        branch: branch_name.to_string(),
        latest_commits,
        latest_release_tag,
        latest_release_name,
        latest_release_date,
        branches,
        checked_at: Local::now().format("%H:%M:%S").to_string(),
    })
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
