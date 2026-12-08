//! Update alerts (v1.11.0): new larpcity/larp releases and new `main` commits.
//!
//! Pure decision functions; the data comes from the existing (ETag-cached, rate-limit aware)
//! GitHub calls: the versions page's release list and the source builder's remote status.

use crate::github::{GhRelease, RemoteCommit};
use crate::larp_versions::{self as lv, Active};

#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseAlert {
    pub tag: String,
    pub name: String,
    pub published: String,
    pub changelog: Vec<String>,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitAlert {
    pub head_sha: String,
    /// Commits on main the active build does not have (`more` = at least this many).
    pub count: usize,
    pub more: bool,
    pub lines: Vec<String>,
}

/// First meaningful lines of a release body (markdown noise trimmed).
pub fn changelog_lines(body: &str, max: usize) -> Vec<String> {
    body.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("```") && !l.starts_with("<!--") && !l.starts_with("---"))
        .map(|l| l.trim_start_matches(['#', '>', ' ']).replace("**", ""))
        .filter(|l| !l.is_empty())
        .map(|l| if l.chars().count() > 160 { format!("{}…", l.chars().take(159).collect::<String>()) } else { l })
        .take(max)
        .collect()
}

/// Newest stable Windows (NVIDIA) release the user does not run yet, unless dismissed.
pub fn release_alert(releases: &[GhRelease], installed_tags: &[String], active: &Active, dismissed: &str) -> Option<ReleaseAlert> {
    let newest = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease && lv::pick_windows_asset(&r.assets).is_some())
        .max_by(|a, b| {
            if crate::updater::is_newer(&a.tag_name, &b.tag_name) {
                std::cmp::Ordering::Greater
            } else if crate::updater::is_newer(&b.tag_name, &a.tag_name) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })?;
    let tag = newest.tag_name.trim();
    if tag.is_empty() || tag.eq_ignore_ascii_case(dismissed.trim()) {
        return None;
    }
    if let Active::Release(t) = active {
        if t.eq_ignore_ascii_case(tag) || crate::updater::is_newer(t, tag) {
            return None;
        }
    }
    // Something newer (or the same) already installed: no alert.
    if installed_tags.iter().any(|t| t.eq_ignore_ascii_case(tag) || crate::updater::is_newer(t, tag)) && !matches!(active, Active::Source | Active::None) {
        return None;
    }
    Some(ReleaseAlert {
        tag: tag.to_string(),
        name: newest.name.clone().unwrap_or_default(),
        published: newest.published_at.clone().unwrap_or_default().chars().take(10).collect(),
        changelog: changelog_lines(newest.body.as_deref().unwrap_or(""), 6),
        installed: installed_tags.iter().any(|t| t.eq_ignore_ascii_case(tag)),
    })
}

/// New main commits over the active source build. Only when the source build is active
/// (a release user gets the release alert instead) and not dismissed for this head.
pub fn commit_alert(commits: &[RemoteCommit], ahead: Option<usize>, active: &Active, dismissed_head: &str) -> Option<CommitAlert> {
    if matches!(active, Active::Release(_)) {
        return None;
    }
    let n = ahead?;
    let head = commits.first()?;
    if n == 0 || head.sha.eq_ignore_ascii_case(dismissed_head.trim()) {
        return None;
    }
    let lines = commits
        .iter()
        .take(n.min(8))
        .map(|c| format!("{}  {}", c.short_sha, c.message.lines().next().unwrap_or("").trim()))
        .collect();
    Some(CommitAlert { head_sha: head.sha.clone(), count: n, more: n >= commits.len(), lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::GhAsset;

    fn rel(tag: &str, pre: bool, body: &str) -> GhRelease {
        let n = tag.trim_start_matches('v');
        GhRelease {
            tag_name: tag.into(),
            name: Some(format!("larp {tag}")),
            published_at: Some("2026-12-01T10:00:00Z".into()),
            html_url: None,
            body: Some(body.into()),
            assets: vec![GhAsset {
                name: format!("larp-{n}-windows-x86_64-UPDATE.zip"),
                browser_download_url: format!("https://github.com/larpcity/larp/releases/download/{tag}/x.zip"),
                size: 1,
                digest: None,
            }],
            draft: false,
            prerelease: pre,
        }
    }

    fn commit(sha: &str, msg: &str) -> RemoteCommit {
        RemoteCommit {
            sha: sha.into(),
            short_sha: sha[..7].into(),
            message: msg.into(),
            author: "a".into(),
            date_display: String::new(),
            html_url: String::new(),
        }
    }

    #[test]
    fn parses_changelog() {
        let body = "## What's new\n\n> - **Faster** loads\n---\n```\ncode\n```\n<!-- c -->\n- Fix B\n";
        assert_eq!(changelog_lines(body, 10), vec!["What's new", "- Faster loads", "code", "- Fix B"]);
        assert_eq!(changelog_lines(body, 2).len(), 2);
    }

    #[test]
    fn release_alert_rules() {
        let list = vec![rel("v1.2.4", false, "- a"), rel("v1.2.5", false, "## Notes\n- new thing"), rel("v1.3.0-rc.1", true, "")];
        let a = release_alert(&list, &[], &Active::Release("v1.2.4".into()), "").unwrap();
        assert_eq!(a.tag, "v1.2.5");
        assert_eq!(a.changelog, vec!["Notes", "- new thing"]);
        assert_eq!(a.published, "2026-12-01");
        // Already on it / dismissed / newer installed and active.
        assert!(release_alert(&list, &[], &Active::Release("v1.2.5".into()), "").is_none());
        assert!(release_alert(&list, &[], &Active::Release("v1.2.4".into()), "v1.2.5").is_none());
        assert!(release_alert(&list, &["v1.2.5".into()], &Active::Release("v1.2.4".into()), "").is_none());
        // Source build user still hears about it, marked installed if it is.
        let s = release_alert(&list, &["v1.2.5".into()], &Active::Source, "").unwrap();
        assert!(s.installed);
        // AMD-only / prerelease-only releases never alert.
        let mut amd = rel("v9.0.0", false, "");
        amd.assets[0].name = "larp-9.0.0-windows-amd-UPDATE.zip".into();
        assert!(release_alert(&[amd], &[], &Active::Source, "").is_none());
        assert!(release_alert(&[], &[], &Active::Source, "").is_none());
    }

    #[test]
    fn commit_alert_rules() {
        let commits = vec![
            commit("ccccccc1111", "run: c\n\nbody"),
            commit("bbbbbbb2222", "fix: b"),
            commit("aaaaaaa3333", "feat: a"),
        ];
        let a = commit_alert(&commits, Some(2), &Active::Source, "").unwrap();
        assert_eq!(a.count, 2);
        assert!(!a.more);
        assert_eq!(a.lines, vec!["ccccccc  run: c", "bbbbbbb  fix: b"]);
        assert!(commit_alert(&commits, Some(3), &Active::Source, "").unwrap().more);
        assert!(commit_alert(&commits, Some(0), &Active::Source, "").is_none());
        assert!(commit_alert(&commits, None, &Active::Source, "").is_none());
        assert!(commit_alert(&commits, Some(2), &Active::Source, "ccccccc1111").is_none());
        assert!(commit_alert(&commits, Some(2), &Active::Release("v1.2.4".into()), "").is_none());
    }
}
