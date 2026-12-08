//! v1.11.1: is the active source build ahead of (or equal to) the newest larp release?
//!
//! The release's `Commit:` (from its BUILD.txt, stored in `version.json`, or the release API's
//! `target_commitish` when that is a full SHA) is compared with the commit the active source build
//! was built from (the launcher's build archive). First the local source copy is asked with
//! `git merge-base --is-ancestor` (no network); otherwise GitHub's compare API
//! (`/repos/larpcity/larp/compare/<release>...<source>`), whose answer is cached on disk
//! (`versions\compare-cache.json`). Unknown → the release alert is not shown.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::PathConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Relation {
    /// The source build was built from the release commit itself.
    Identical,
    /// The release commit is an ancestor of the source build: the source build contains the release.
    SourceAhead,
    /// The source build is an ancestor of the release commit: the release is newer.
    SourceBehind,
    /// Neither contains the other (e.g. a branch that did not go into the release, or a rewrite).
    Diverged,
}

impl Relation {
    /// May the release be recommended to a source-build user?
    pub fn release_is_newer(self) -> bool {
        matches!(self, Relation::SourceBehind)
    }
}

/// `git merge-base --is-ancestor` results → relation. `None` when either side is unknown.
pub fn relation_from_ancestry(release_in_source: Option<bool>, source_in_release: Option<bool>) -> Option<Relation> {
    match (release_in_source?, source_in_release?) {
        (true, true) => Some(Relation::Identical),
        (true, false) => Some(Relation::SourceAhead),
        (false, true) => Some(Relation::SourceBehind),
        (false, false) => Some(Relation::Diverged),
    }
}

/// GitHub compare `base...head` status with base = release, head = source build.
pub fn relation_from_compare_status(status: &str) -> Option<Relation> {
    match status.trim() {
        "identical" => Some(Relation::Identical),
        "ahead" => Some(Relation::SourceAhead),
        "behind" => Some(Relation::SourceBehind),
        "diverged" => Some(Relation::Diverged),
        _ => None,
    }
}

pub fn is_full_sha(s: &str) -> bool {
    let s = s.trim();
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_sha(s: &str) -> bool {
    let s = s.trim();
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn git(repo: &Path, args: &[&str]) -> Option<(bool, String)> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    Some((out.status.success(), String::from_utf8_lossy(&out.stdout).trim().to_string()))
}

/// Local source copy: resolve both to full SHAs that exist there, then two ancestry checks.
pub fn local_relation(repo: &Path, release: &str, source: &str) -> Option<Relation> {
    if !repo.join(".git").exists() || !is_sha(release) || !is_sha(source) {
        return None;
    }
    let resolve = |s: &str| -> Option<String> {
        let (ok, out) = git(repo, &["rev-parse", "--verify", "--quiet", &format!("{}^{{commit}}", s.trim())])?;
        (ok && is_full_sha(&out)).then_some(out)
    };
    let r = resolve(release)?;
    let s = resolve(source)?;
    let anc = |a: &str, b: &str| git(repo, &["merge-base", "--is-ancestor", a, b]).map(|(ok, _)| ok);
    relation_from_ancestry(anc(&r, &s), anc(&s, &r))
}

type Cache = BTreeMap<String, Relation>;

fn cache_path(p: &PathConfig) -> PathBuf {
    crate::larp_versions::store_dir(p).join("compare-cache.json")
}

fn key(release: &str, source: &str) -> String {
    format!("{}...{}", release.trim().to_ascii_lowercase(), source.trim().to_ascii_lowercase())
}

fn load_cache(p: &PathConfig) -> Cache {
    fs::read_to_string(cache_path(p)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_cache(p: &PathConfig, c: &Cache) {
    let path = cache_path(p);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, serde_json::to_string_pretty(c).unwrap_or_default());
}

/// GitHub compare (ETag-cached by the GitHub client too).
fn remote_relation(release: &str, source: &str, token: &str) -> Option<Relation> {
    let url = format!(
        "https://api.github.com/repos/{}/compare/{}...{}",
        crate::larp_versions::REPO,
        release.trim(),
        source.trim()
    );
    let body = crate::github::api_get(&url, token, 6 * 3600).ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    relation_from_compare_status(v.get("status")?.as_str()?)
}

/// Release commit of `tag`: installed release's BUILD.txt commit, else the release API's
/// `target_commitish` when it is a full SHA.
pub fn release_commit(tag: &str, installed: &[crate::larp_versions::Installed], releases: &[crate::github::GhRelease]) -> Option<String> {
    if let Some(i) = installed.iter().find(|i| i.meta.tag.eq_ignore_ascii_case(tag)) {
        if is_sha(&i.meta.commit) {
            return Some(i.meta.commit.trim().to_ascii_lowercase());
        }
    }
    releases
        .iter()
        .find(|r| r.tag_name.eq_ignore_ascii_case(tag))
        .and_then(|r| r.target_commitish.clone())
        .filter(|c| is_full_sha(c))
        .map(|c| c.to_ascii_lowercase())
}

/// Commit the active source build was built from (archive entry with the same exe SHA-256).
pub fn source_build_commit(active_sha256: Option<&str>, manifest: &crate::archive::ArchiveManifest) -> Option<String> {
    let sha = active_sha256?;
    manifest
        .entries
        .iter()
        .find(|e| e.sha256.eq_ignore_ascii_case(sha))
        .map(|e| e.commit_sha.trim().to_ascii_lowercase())
        .filter(|c| is_sha(c))
}

/// Background comparison keyed by (release commit, source commit).
#[derive(Default)]
pub struct CompareState {
    results: BTreeMap<String, Relation>,
    loaded: bool,
    pending: Option<(String, Receiver<Option<Relation>>)>,
    failed: BTreeMap<String, Instant>,
}

impl CompareState {
    /// Known relation for this pair; starts a background check when unknown.
    pub fn get(&mut self, p: &PathConfig, repo: &Path, release: &str, source: &str, token: &str) -> Option<Relation> {
        if !self.loaded {
            self.results = load_cache(p);
            self.loaded = true;
        }
        if let Some((k, rx)) = &self.pending {
            if let Ok(r) = rx.try_recv() {
                let k = k.clone();
                self.pending = None;
                match r {
                    Some(rel) => {
                        self.results.insert(k.clone(), rel);
                        save_cache(p, &self.results);
                    }
                    None => {
                        self.failed.insert(k, Instant::now());
                    }
                }
            }
        }
        let k = key(release, source);
        if let Some(r) = self.results.get(&k) {
            return Some(*r);
        }
        let recently_failed = self.failed.get(&k).is_some_and(|t| t.elapsed() < Duration::from_secs(600));
        if self.pending.is_none() && !recently_failed && is_sha(release) && is_sha(source) {
            let (tx, rx) = mpsc::channel();
            let (repo, release, source, token) = (repo.to_path_buf(), release.to_string(), source.to_string(), token.to_string());
            std::thread::spawn(move || {
                let r = local_relation(&repo, &release, &source).or_else(|| remote_relation(&release, &source, &token));
                let _ = tx.send(r);
            });
            self.pending = Some((k, rx));
        }
        None
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancestry_and_compare_status() {
        assert_eq!(relation_from_ancestry(Some(true), Some(true)), Some(Relation::Identical));
        assert_eq!(relation_from_ancestry(Some(true), Some(false)), Some(Relation::SourceAhead));
        assert_eq!(relation_from_ancestry(Some(false), Some(true)), Some(Relation::SourceBehind));
        assert_eq!(relation_from_ancestry(Some(false), Some(false)), Some(Relation::Diverged));
        assert_eq!(relation_from_ancestry(None, Some(true)), None);
        assert_eq!(relation_from_compare_status("ahead"), Some(Relation::SourceAhead));
        assert_eq!(relation_from_compare_status("behind"), Some(Relation::SourceBehind));
        assert_eq!(relation_from_compare_status("identical"), Some(Relation::Identical));
        assert_eq!(relation_from_compare_status("diverged"), Some(Relation::Diverged));
        assert_eq!(relation_from_compare_status(""), None);
        assert!(Relation::SourceBehind.release_is_newer());
        for r in [Relation::SourceAhead, Relation::Identical, Relation::Diverged] {
            assert!(!r.release_is_newer(), "{r:?}");
        }
    }

    fn g(repo: &Path, args: &[&str]) -> String {
        let (ok, out) = git(repo, args).expect("git");
        assert!(ok, "git {args:?}");
        out
    }

    /// Real git: linear history (ahead / identical / behind) and a side branch (diverged).
    #[test]
    fn local_git_history() {
        let repo = std::env::temp_dir().join(format!("larp-cmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&repo);
        fs::create_dir_all(&repo).unwrap();
        if git(&repo, &["init", "-q"]).is_none_or(|(ok, _)| !ok) {
            eprintln!("git missing, skipped");
            return;
        }
        g(&repo, &["config", "user.email", "t@t"]);
        g(&repo, &["config", "user.name", "t"]);
        let commit = |n: &str| {
            fs::write(repo.join("f.txt"), n).unwrap();
            g(&repo, &["add", "."]);
            g(&repo, &["commit", "-q", "-m", n]);
            g(&repo, &["rev-parse", "HEAD"])
        };
        let a = commit("a");
        let b = commit("b"); // "release"
        let c = commit("c"); // source ahead of b
        assert_eq!(local_relation(&repo, &b, &c), Some(Relation::SourceAhead));
        assert_eq!(local_relation(&repo, &b, &b), Some(Relation::Identical));
        assert_eq!(local_relation(&repo, &b, &a), Some(Relation::SourceBehind));
        g(&repo, &["checkout", "-q", "-b", "side", &a]);
        let d = commit("d");
        assert_eq!(local_relation(&repo, &b, &d), Some(Relation::Diverged));
        // short SHAs work; unknown commits / no repo → unknown
        assert_eq!(local_relation(&repo, &b[..7], &c[..7]), Some(Relation::SourceAhead));
        assert_eq!(local_relation(&repo, "1234567", &c), None);
        assert_eq!(local_relation(&repo.join("nope"), &b, &c), None);
        let _ = fs::remove_dir_all(&repo);
    }
}
