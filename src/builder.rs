use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::archive::{
    ArchivedBuild, archive_and_deploy_new_build, load_manifest, sync_shader_replace,
};
use crate::config::{BuildConfig, BuildProfile, PathConfig, ToolchainMode};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct ToolchainReport {
    pub git_version: Option<String>,
    pub cargo_version: Option<String>,
    pub rustc_version: Option<String>,
    pub rustup_toolchains: Vec<String>,
    pub dxc_path: Option<PathBuf>,
    pub vs_build_tools_found: bool,
}

impl ToolchainReport {
    pub fn is_ready(&self) -> bool {
        self.git_version.is_some()
            && self.cargo_version.is_some()
            && self.dxc_path.is_some()
            && self.vs_build_tools_found
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildPhase {
    Idle,
    Cloning,
    Fetching,
    Testing,
    Compiling,
    Archiving,
    SyncingShaders,
    Done,
    Cancelled,
    Failed,
}

impl BuildPhase {
    pub fn label(&self) -> &'static str {
        match self {
            BuildPhase::Idle => tr("Hazır"),
            BuildPhase::Cloning => tr("Repo klonlanıyor..."),
            BuildPhase::Fetching => tr("Güncel commitler çekiliyor..."),
            BuildPhase::Testing => tr("Testler çalıştırılıyor..."),
            BuildPhase::Compiling => tr("Cargo derleme (larp.exe + shaderlar)..."),
            BuildPhase::Archiving => tr("Eski sürüm arşivleniyor ve yeni sürüm kuruluyor..."),
            BuildPhase::SyncingShaders => tr("Replacement shaderlar senkronize ediliyor..."),
            BuildPhase::Done => tr("Derleme ve kurulum tamamlandı!"),
            BuildPhase::Cancelled => tr("Derleme iptal edildi."),
            BuildPhase::Failed => tr("Derleme başarısız oldu."),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BuildOutcome {
    pub archived_entry: ArchivedBuild,
    pub shaders_copied: usize,
    pub shaders_skipped: usize,
    pub elapsed_secs: f32,
    /// Set when a larp release was the active version: the build went to the source slot
    /// (`versions\source\`) and bin\ was not touched.
    pub kept_for_release: Option<String>,
}

#[derive(Debug, Clone)]
pub enum BuildEvent {
    Phase(BuildPhase),
    Log(String),
    Progress { fraction: f32, detail: String },
    Finished(Result<BuildOutcome, String>),
}

fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_capture(program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String> {
    let mut cmd = hidden_command(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = cmd.output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

/// v1.11.0 startup migration of the source copy: if `origin` still points at the old
/// `gamingwithhomie/larp`, `git remote set-url origin` to `larpcity/larp`. Only the URL changes;
/// the checkout, branches and local state stay. Returns `(old, new)` when it changed something.
pub fn migrate_origin_remote(source_dir: &Path) -> Option<(String, String)> {
    if !source_dir.join(".git").exists() {
        return None;
    }
    let old = run_capture("git", &["remote", "get-url", "origin"], Some(source_dir))?;
    let new = crate::config::migrated_repo_ref(&old)?;
    run_capture("git", &["remote", "set-url", "origin", &new], Some(source_dir))?;
    Some((old, new))
}

pub fn detect_dxc_path(override_path: &str) -> Option<PathBuf> {
    if !override_path.trim().is_empty() {
        let p = PathBuf::from(override_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(env_dxc) = std::env::var("DXC") {
        let p = PathBuf::from(env_dxc.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    // Check newest Windows 10/11 SDK x64 dxc.exe (same search order as apps/larp/build.rs)
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(rd) = std::fs::read_dir(kits) {
        let mut found: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path().join("x64").join("dxc.exe"))
            .filter(|p| p.is_file())
            .collect();
        found.sort();
        if let Some(newest) = found.pop() {
            return Some(newest);
        }
    }
    if let Some(where_out) = run_capture("where.exe", &["dxc.exe"], None) {
        if let Some(first) = where_out.lines().next() {
            let p = PathBuf::from(first.trim());
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn detect_toolchain(dxc_override: &str) -> ToolchainReport {
    let git_version = run_capture("git", &["--version"], None);
    let cargo_version = run_capture("cargo", &["--version"], None);
    let rustc_version = run_capture("rustc", &["--version"], None);
    let rustup_toolchains = run_capture("rustup", &["toolchain", "list"], None)
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default();
    let dxc_path = detect_dxc_path(dxc_override);
    let vs_build_tools_found = Path::new(r"C:\Program Files\Microsoft Visual Studio").exists()
        || Path::new(r"C:\Program Files (x86)\Microsoft Visual Studio").exists()
        || run_capture("where.exe", &["link.exe"], None).is_some();

    ToolchainReport {
        git_version,
        cargo_version,
        rustc_version,
        rustup_toolchains,
        dxc_path,
        vs_build_tools_found,
    }
}

pub fn read_local_repo_head(source_dir: &Path) -> Option<(String, String, String)> {
    if !source_dir.join(".git").exists() {
        return None;
    }
    let sha = run_capture("git", &["rev-parse", "HEAD"], Some(source_dir))?;
    let msg = run_capture("git", &["log", "-1", "--format=%s"], Some(source_dir))
        .unwrap_or_default();
    let date = run_capture("git", &["log", "-1", "--format=%ci"], Some(source_dir))
        .unwrap_or_default();
    Some((sha, msg, date))
}

fn run_streaming_command(
    mut cmd: Command,
    tx: &Sender<BuildEvent>,
    cancel: &Arc<AtomicBool>,
    progress_base: f32,
    progress_span: f32,
) -> Result<(), String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| tf!("Komut başlatılamadı: {0}", e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let tx_out = tx.clone();
    let out_handle = thread::spawn(move || {
        if let Some(pipe) = stdout {
            let reader = BufReader::new(pipe);
            for line in reader.lines().map_while(Result::ok) {
                let _ = tx_out.send(BuildEvent::Log(line));
            }
        }
    });

    let tx_err = tx.clone();
    let err_handle = thread::spawn(move || {
        let mut compiled_crates = 0usize;
        if let Some(pipe) = stderr {
            let reader = BufReader::new(pipe);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.starts_with("Compiling ") {
                    compiled_crates += 1;
                    let approx = (compiled_crates as f32 / 80.0).min(0.92);
                    let _ = tx_err.send(BuildEvent::Progress {
                        fraction: progress_base + progress_span * approx,
                        detail: trimmed.to_string(),
                    });
                } else if trimmed.starts_with("Finished ") {
                    let _ = tx_err.send(BuildEvent::Progress {
                        fraction: progress_base + progress_span,
                        detail: trimmed.to_string(),
                    });
                }
                let _ = tx_err.send(BuildEvent::Log(line));
            }
        }
    });

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err("__CANCELLED__".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = out_handle.join();
                let _ = err_handle.join();
                if status.success() {
                    return Ok(());
                }
                return Err(tf!("Komut hata koduyla sonlandı: {0}", format!("{:?}", status.code())));
            }
            Ok(None) => thread::sleep(std::time::Duration::from_millis(80)),
            Err(e) => {
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(tf!("Süreç izleme hatası: {0}", e));
            }
        }
    }
}

/// Spawn the full Clone/Pull -> Build -> Archive -> Deploy -> Shader-Sync pipeline in a background thread.
pub fn spawn_build_pipeline(
    paths: PathConfig,
    build: BuildConfig,
    tx: Sender<BuildEvent>,
    cancel: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let started = Instant::now();
        let res = execute_pipeline(&paths, &build, &tx, &cancel, started);
        match res {
            Ok(outcome) => {
                let _ = tx.send(BuildEvent::Phase(BuildPhase::Done));
                let _ = tx.send(BuildEvent::Progress {
                    fraction: 1.0,
                    detail: tf!("Hazır! ({0}) {1} sn", outcome.archived_entry.short_sha, format!("{:.1}", outcome.elapsed_secs)),
                });
                let _ = tx.send(BuildEvent::Finished(Ok(outcome)));
            }
            Err(e) if e == "__CANCELLED__" => {
                let _ = tx.send(BuildEvent::Phase(BuildPhase::Cancelled));
                let _ = tx.send(BuildEvent::Log(tr("[İPTAL] Derleme kullanıcı tarafından durduruldu.").to_string()));
                let _ = tx.send(BuildEvent::Finished(Err(tr("Derleme iptal edildi.").to_string())));
            }
            Err(e) => {
                let _ = tx.send(BuildEvent::Phase(BuildPhase::Failed));
                let _ = tx.send(BuildEvent::Log(tf!("[HATA] {0}", e)));
                let _ = tx.send(BuildEvent::Finished(Err(e)));
            }
        }
    });
}

fn execute_pipeline(
    paths: &PathConfig,
    build: &BuildConfig,
    tx: &Sender<BuildEvent>,
    cancel: &Arc<AtomicBool>,
    started: Instant,
) -> Result<BuildOutcome, String> {
    let source_dir = paths.source_path();
    let repo_url = build.repo_url.trim();
    let branch = if build.branch.trim().is_empty() {
        "main"
    } else {
        build.branch.trim()
    };
    let pr_num = build.pr_number.trim();

    // 1. Clone or Fetch+Reset
    if !source_dir.join(".git").exists() {
        let _ = tx.send(BuildEvent::Phase(BuildPhase::Cloning));
        let _ = tx.send(BuildEvent::Progress {
            fraction: 0.05,
            detail: tf!("Klonlanıyor: {0} ({1})", repo_url, branch),
        });
        let _ = tx.send(BuildEvent::Log(format!(
            "> git clone --branch {branch} {repo_url} {}",
            source_dir.display()
        )));
        if let Some(parent) = source_dir.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| tf!("Kaynak üst klasörü oluşturulamadı: {0}", e))?;
        }
        let mut cmd = hidden_command("git");
        cmd.args([
            "clone",
            "--branch",
            branch,
            repo_url,
            &source_dir.to_string_lossy(),
        ]);
        run_streaming_command(cmd, tx, cancel, 0.05, 0.15)?;
    } else {
        let _ = tx.send(BuildEvent::Phase(BuildPhase::Fetching));
        let _ = tx.send(BuildEvent::Progress {
            fraction: 0.08,
            detail: tr("Upstream değişiklikleri çekiliyor...").to_string(),
        });
        // Ensure remote origin URL matches config
        let _ = run_capture("git", &["remote", "set-url", "origin", repo_url], Some(&source_dir));

        if !pr_num.is_empty() {
            let refspec = format!("pull/{pr_num}/head:pr-{pr_num}");
            let _ = tx.send(BuildEvent::Log(format!("> git fetch --force origin {refspec}")));
            let mut fetch_cmd = hidden_command("git");
            fetch_cmd
                .current_dir(&source_dir)
                .args(["fetch", "--force", "origin", &refspec]);
            run_streaming_command(fetch_cmd, tx, cancel, 0.08, 0.07)?;

            let pr_branch = format!("pr-{pr_num}");
            let _ = tx.send(BuildEvent::Log(format!("> git checkout --force {pr_branch}")));
            let mut co_cmd = hidden_command("git");
            co_cmd
                .current_dir(&source_dir)
                .args(["checkout", "--force", &pr_branch]);
            run_streaming_command(co_cmd, tx, cancel, 0.15, 0.05)?;
        } else {
            let _ = tx.send(BuildEvent::Log(format!("> git fetch origin {branch}")));
            let mut fetch_cmd = hidden_command("git");
            fetch_cmd
                .current_dir(&source_dir)
                .args(["fetch", "origin", branch]);
            run_streaming_command(fetch_cmd, tx, cancel, 0.08, 0.07)?;

            let target_ref = format!("origin/{branch}");
            let _ = tx.send(BuildEvent::Log(format!(
                "> git checkout -B {branch} {target_ref}"
            )));
            let mut co_cmd = hidden_command("git");
            co_cmd
                .current_dir(&source_dir)
                .args(["checkout", "-B", branch, &target_ref]);
            run_streaming_command(co_cmd, tx, cancel, 0.15, 0.05)?;
        }
    }

    // If freshly cloned and PR number was specified, also fetch & checkout that PR!
    if !pr_num.is_empty() {
        let current_branch = run_capture("git", &["rev-parse", "--abbrev-ref", "HEAD"], Some(&source_dir))
            .unwrap_or_default();
        let expected_pr = format!("pr-{pr_num}");
        if current_branch != expected_pr {
            let refspec = format!("pull/{pr_num}/head:{expected_pr}");
            let mut fetch_cmd = hidden_command("git");
            fetch_cmd
                .current_dir(&source_dir)
                .args(["fetch", "--force", "origin", &refspec]);
            run_streaming_command(fetch_cmd, tx, cancel, 0.15, 0.03)?;
            let mut co_cmd = hidden_command("git");
            co_cmd
                .current_dir(&source_dir)
                .args(["checkout", "--force", &expected_pr]);
            run_streaming_command(co_cmd, tx, cancel, 0.18, 0.02)?;
        }
    }

    let (commit_sha, commit_message, commit_date) =
        read_local_repo_head(&source_dir).unwrap_or_default();
    let short_sha = &commit_sha[..7.min(commit_sha.len())];
    let _ = tx.send(BuildEvent::Log(format!(
        "[GIT] {}", tf!("Aktif commit: {0} — {1}", short_sha, commit_message)
    )));

    // 2. Optional workspace tests
    if build.run_tests_before_build {
        let _ = tx.send(BuildEvent::Phase(BuildPhase::Testing));
        let _ = tx.send(BuildEvent::Progress {
            fraction: 0.22,
            detail: tr("cargo test --workspace çalışıyor...").to_string(),
        });
        let mut test_cmd = build_cargo_command(&source_dir, build);
        test_cmd.args(["test", "--workspace"]);
        let _ = tx.send(BuildEvent::Log("> cargo test --workspace".to_string()));
        run_streaming_command(test_cmd, tx, cancel, 0.22, 0.13)?;
    }

    // 3. Cargo Build
    let _ = tx.send(BuildEvent::Phase(BuildPhase::Compiling));
    let mut cargo_args: Vec<String> = vec!["build".to_string()];
    match build.profile {
        BuildProfile::Release => cargo_args.push("--release".to_string()),
        BuildProfile::Diag => {
            cargo_args.push("--profile".to_string());
            cargo_args.push("diag".to_string());
        }
        BuildProfile::Tracy => {
            cargo_args.push("--profile".to_string());
            cargo_args.push("tracy".to_string());
        }
    }
    cargo_args.push("-p".to_string());
    cargo_args.push("larp".to_string());

    let mut features: Vec<&str> = Vec::new();
    if build.profile == BuildProfile::Diag || build.feature_diagnostics {
        features.push("diagnostics");
    }
    if build.profile == BuildProfile::Tracy {
        features.push("tracy");
    }
    if build.feature_aftermath {
        features.push("aftermath");
    }
    if !features.is_empty() {
        cargo_args.push("--features".to_string());
        cargo_args.push(features.join(","));
    }

    let _ = tx.send(BuildEvent::Log(format!(
        "> cargo {}",
        cargo_args.join(" ")
    )));
    let _ = tx.send(BuildEvent::Progress {
        fraction: 0.35,
        detail: tr("Rust crate'leri ve HLSL replacement shader'lar derleniyor...").to_string(),
    });

    let mut cargo_cmd = build_cargo_command(&source_dir, build);
    cargo_cmd.args(&cargo_args);
    run_streaming_command(cargo_cmd, tx, cancel, 0.35, 0.53)?;

    // 4. Locate compiled binary
    let compiled_exe = source_dir
        .join("target")
        .join(build.profile.cargo_target_subdir())
        .join("larp.exe");
    if !compiled_exe.is_file() {
        return Err(tf!("Derlenen larp.exe bulunamadı: {0}", compiled_exe.display()));
    }

    // 5. Archive previous active binary + deploy with FIXED filename!
    let _ = tx.send(BuildEvent::Phase(BuildPhase::Archiving));
    let _ = tx.send(BuildEvent::Progress {
        fraction: 0.90,
        detail: tf!("Arşivleniyor ve {0} olarak kuruluyor (pipeline cache korunuyor)...", paths.active_exe_name),
    });

    let archive_dir = paths.resolved_archive_dir();
    let active_exe = paths.active_exe_path();
    let mut manifest = load_manifest(&archive_dir);
    let display_branch = if !pr_num.is_empty() {
        format!("PR #{pr_num}")
    } else {
        branch.to_string()
    };

    // An activated larp release is never overwritten by the source builder: the build is kept in
    // the source slot until the user switches back to "Kaynak derlemesi".
    let release_active = crate::larp_versions::current(paths)
        .active_release()
        .map(str::to_string);
    let archived_entry = archive_and_deploy_new_build(
        &compiled_exe,
        &archive_dir,
        &active_exe,
        &commit_sha,
        &display_branch,
        &commit_message,
        &commit_date,
        build.profile.short_name(),
        &mut manifest,
        release_active.is_none(),
    )?;
    if let Some(tag) = &release_active {
        let src_shaders = source_dir.join("target").join("shader-replace");
        let shaders = (build.sync_shader_replace && paths.shader_replace_dir.trim() != "0" && src_shaders.is_dir())
            .then_some(src_shaders.as_path());
        let (c, s) = crate::larp_versions::store_source_build(paths, &compiled_exe, shaders, &commit_sha)?;
        let _ = tx.send(BuildEvent::Log(format!(
            "[VERSIONS] {}",
            tf!("Aktif sürüm {0} olduğu için derleme oyuna kurulmadı; kaynak derlemesi olarak saklandı ({1}). Shader: {2} yeni / {3} güncel.", tag, crate::larp_versions::source_dir(paths).display(), c, s)
        )));
        return Ok(BuildOutcome {
            archived_entry,
            shaders_copied: c,
            shaders_skipped: s,
            elapsed_secs: started.elapsed().as_secs_f32(),
            kept_for_release: release_active,
        });
    }

    let _ = tx.send(BuildEvent::Log(format!(
        "[DEPLOY] {} -> {} ({})",
        compiled_exe.display(),
        active_exe.display(),
        tf!("arşiv: {0}", archived_entry.archive_filename)
    )));

    // v1.11.1: remember the commit of the source build now in bin\ (update-alert comparison).
    crate::larp_versions::record_deployed_source(paths, &archived_entry.sha256, &commit_sha);

    // 6. Optional replacement shader sync
    let mut shaders_copied = 0usize;
    let mut shaders_skipped = 0usize;
    if build.sync_shader_replace {
        let src_shaders = source_dir.join("target").join("shader-replace");
        let dst_shaders = paths.resolved_shader_replace_dir();
        if src_shaders.is_dir() && paths.shader_replace_dir.trim() != "0" {
            let _ = tx.send(BuildEvent::Phase(BuildPhase::SyncingShaders));
            let _ = tx.send(BuildEvent::Progress {
                fraction: 0.96,
                detail: tr("Replacement shaderlar senkronize ediliyor...").to_string(),
            });
            let (c, s) = sync_shader_replace(&src_shaders, &dst_shaders)?;
            shaders_copied = c;
            shaders_skipped = s;
            let _ = tx.send(BuildEvent::Log(format!(
                "[SHADERS] {} -> {}",
                tf!("{0} güncellendi, {1} değişmedi", c, s),
                dst_shaders.display()
            )));
        }
    }

    Ok(BuildOutcome {
        archived_entry,
        shaders_copied,
        shaders_skipped,
        elapsed_secs: started.elapsed().as_secs_f32(),
        kept_for_release: None,
    })
}

fn build_cargo_command(source_dir: &Path, build: &BuildConfig) -> Command {
    let mut cmd = hidden_command("cargo");
    cmd.current_dir(source_dir);
    cmd.env("CARGO_TERM_COLOR", "never");

    match &build.toolchain {
        ToolchainMode::Auto => {
            cmd.env_remove("RUSTUP_TOOLCHAIN");
        }
        ToolchainMode::Stable => {
            cmd.env("RUSTUP_TOOLCHAIN", "stable");
        }
        ToolchainMode::Custom(tc) => {
            if !tc.trim().is_empty() {
                cmd.env("RUSTUP_TOOLCHAIN", tc.trim());
            }
        }
    }

    if !build.dxc_path.trim().is_empty() {
        cmd.env("DXC", build.dxc_path.trim());
    }
    if !build.dxc_jobs.trim().is_empty() {
        cmd.env("LARP_DXC_JOBS", build.dxc_jobs.trim());
    }
    cmd
}

#[cfg(test)]
mod origin_migration_tests {
    use super::*;

    /// Needs git on PATH (skipped otherwise). Only `origin`'s URL changes; HEAD and files stay.
    #[test]
    fn origin_remote_set_url_only() {
        if run_capture("git", &["--version"], None).is_none() {
            eprintln!("git missing, skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("larp-origin-mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = format!("https://github.com/{}/larp.git", "gamingwithhomie");
        assert!(run_capture("git", &["init", "-q"], Some(&dir)).is_some());
        std::fs::write(dir.join("local.txt"), "keep").unwrap();
        assert!(run_capture("git", &["remote", "add", "origin", &old], Some(&dir)).is_some());
        let (was, now) = migrate_origin_remote(&dir).expect("migrated");
        assert_eq!(was, old);
        assert_eq!(now, "https://github.com/larpcity/larp.git");
        assert_eq!(run_capture("git", &["remote", "get-url", "origin"], Some(&dir)).as_deref(), Some(now.as_str()));
        assert_eq!(std::fs::read_to_string(dir.join("local.txt")).unwrap(), "keep");
        // Second run: nothing to do. A fork URL is never touched.
        assert!(migrate_origin_remote(&dir).is_none());
        run_capture("git", &["remote", "set-url", "origin", "https://github.com/me/larp.git"], Some(&dir));
        assert!(migrate_origin_remote(&dir).is_none());
        assert!(migrate_origin_remote(&dir.join("nope")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
