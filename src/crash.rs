//! Crash helper (v1.11.0).
//!
//! Where larp writes things (from larpcity/larp's source):
//! * `crates/larp-loader/src/crash.rs`: panics, unhandled exceptions and host GPU
//!   failures are appended to `data\<title>\crashes.log` (`log_crashes_to(temp.with_file_name("crashes.log"))`
//!   in `apps/larp/src/run.rs`).
//! * `apps/larp/src/ziplogs.rs` (`larp zip-logs`): `logs\*.log` and `bin\logs\*.log`,
//!   `options.ini`, `controls.ini`, `data\*\crashes.log`, `data\*\settings.ini`.
//! * The launcher itself tees the game's console output to `logs\play-mfg.log`.
//!
//! The report zip never contains anything from a `saves` folder.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::config::{LauncherConfig, PathConfig};

/// Abnormal exit? A stop the user asked for is never a crash.
pub fn is_abnormal(exit_code: Option<i32>, stopped_by_user: bool, crash_log_written: bool) -> bool {
    if stopped_by_user {
        return false;
    }
    match exit_code {
        None => true,
        Some(0) => crash_log_written,
        Some(_) => true,
    }
}

/// Human description of a Windows exit code / NTSTATUS / HRESULT.
pub fn describe_code(code: Option<i32>) -> String {
    let Some(c) = code else {
        return crate::i18n::tr("çıkış kodu yok (süreç sonlandırıldı)").to_string();
    };
    let u = c as u32;
    let name = match u {
        0 => "OK",
        1 => "genel hata (1)",
        101 => "Rust panic (101)",
        0xC000_0005 => "EXCEPTION_ACCESS_VIOLATION",
        0xC000_001D => "EXCEPTION_ILLEGAL_INSTRUCTION",
        0xC000_0094 => "EXCEPTION_INT_DIVIDE_BY_ZERO",
        0xC000_00FD => "EXCEPTION_STACK_OVERFLOW",
        0xC000_0409 => "STATUS_STACK_BUFFER_OVERRUN (fail-fast)",
        0xC000_0374 => "STATUS_HEAP_CORRUPTION",
        0xC000_0135 => "STATUS_DLL_NOT_FOUND",
        0xC000_0139 => "STATUS_ENTRYPOINT_NOT_FOUND",
        0xC000_0142 => "STATUS_DLL_INIT_FAILED",
        0xC000_013A => "STATUS_CONTROL_C_EXIT",
        0x8000_0003 => "EXCEPTION_BREAKPOINT",
        0x887A_0005 => "DXGI_ERROR_DEVICE_REMOVED (GPU sürücüsü / VRAM)",
        0x887A_0006 => "DXGI_ERROR_DEVICE_HUNG",
        0x887A_0007 => "DXGI_ERROR_DEVICE_RESET",
        0xE06D_7363 => "C++ exception",
        _ => "",
    };
    if name.is_empty() {
        format!("{c} (0x{u:08X})")
    } else {
        format!("0x{u:08X} {name}")
    }
}

/// `data\<title>\crashes.log` files.
pub fn crash_logs(p: &PathConfig) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(p.resolved_data_dir()) {
        for e in rd.flatten() {
            let f = e.path().join("crashes.log");
            if f.is_file() {
                out.push(f);
            }
        }
    }
    out.sort();
    out
}

/// A crashes.log modified at or after `since`.
pub fn crash_log_since(p: &PathConfig, since: SystemTime) -> Option<PathBuf> {
    crash_logs(p).into_iter().find(|f| {
        fs::metadata(f).and_then(|m| m.modified()).map(|t| t >= since).unwrap_or(false)
    })
}

/// Last `n` lines of a text file (reads at most the final 256 KB).
pub fn tail_lines(path: &Path, n: usize) -> Vec<String> {
    let Ok(mut f) = fs::File::open(path) else { return Vec::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(256 * 1024);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(n);
    lines[from..].iter().map(|s| s.trim_end().to_string()).collect()
}

/// First error-looking lines in a log tail (panic / error / exception / failed).
pub fn error_lines(lines: &[String]) -> Vec<String> {
    const KEYS: [&str; 8] = ["panic", "error", "exception", "failed", "fatal", "device lost", "0xc0", "0x887a"];
    lines
        .iter()
        .filter(|l| {
            let low = l.to_ascii_lowercase();
            KEYS.iter().any(|k| low.contains(k))
        })
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct CrashInfo {
    pub exit_code: Option<i32>,
    pub code_text: String,
    pub elapsed_secs: f64,
    pub log_path: PathBuf,
    pub log_tail: Vec<String>,
    pub crash_log: Option<PathBuf>,
    pub crash_tail: Vec<String>,
    pub errors: Vec<String>,
}

pub fn collect(p: &PathConfig, exit_code: Option<i32>, elapsed_secs: f64, started: SystemTime, launcher_lines: &[String]) -> CrashInfo {
    let log_path = p.resolved_log_file();
    let mut log_tail = tail_lines(&log_path, 40);
    if log_tail.is_empty() {
        let from = launcher_lines.len().saturating_sub(40);
        log_tail = launcher_lines[from..].to_vec();
    }
    let crash_log = crash_log_since(p, started);
    let crash_tail = crash_log.as_deref().map(|f| tail_lines(f, 40)).unwrap_or_default();
    let mut errors = error_lines(&crash_tail);
    errors.extend(error_lines(&log_tail));
    errors.dedup();
    errors.truncate(12);
    CrashInfo {
        exit_code,
        code_text: describe_code(exit_code),
        elapsed_secs,
        log_path,
        log_tail,
        crash_log,
        crash_tail,
        errors,
    }
}

// ---------------------------------------------------------------------------------------------
// Report zip
// ---------------------------------------------------------------------------------------------

/// Replace `C:\Users\<name>` with `C:\Users\<user>`.
pub fn sanitize_text(input: &str, user: Option<&str>) -> String {
    let mut out = input.to_owned();
    if let Some(user) = user.filter(|u| u.len() >= 2) {
        for pre in ["C:\\Users\\", "c:\\users\\", "C:/Users/", "C:\\\\Users\\\\"] {
            out = out.replace(&format!("{pre}{user}"), &format!("{pre}<user>"));
        }
    }
    out
}

fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    ["token", "secret", "password", "passwd", "apikey", "api_key", "auth", "cookie"].iter().any(|s| k.contains(s))
}

fn mask_value(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            // custom env entries look like {"key": "X_TOKEN", "value": "..."}
            let env_secret = map.get("key").and_then(|k| k.as_str()).is_some_and(secret_key);
            for (k, val) in map.iter_mut() {
                if (secret_key(k) || (env_secret && k == "value")) && val.as_str().is_some_and(|s| !s.is_empty()) {
                    *val = Value::String("<gizli>".into());
                } else {
                    mask_value(val);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(mask_value),
        _ => {}
    }
}

/// Launcher config as JSON with tokens / secrets masked.
pub fn sanitized_config(cfg: &LauncherConfig) -> String {
    let mut v = serde_json::to_value(cfg).unwrap_or_default();
    mask_value(&mut v);
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn in_saves(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("saves"))
}

fn read_capped(path: &Path, cap: u64) -> Option<Vec<u8>> {
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > cap {
        f.seek(SeekFrom::Start(len - cap)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// GPU and driver (nvidia-smi, else WMI through PowerShell). Best effort.
pub fn gpu_info() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let run = |prog: &str, args: &[&str]| -> Option<String> {
            let out = std::process::Command::new(prog).args(args).creation_flags(0x0800_0000).output().ok()?;
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (out.status.success() && !s.is_empty()).then_some(s)
        };
        if let Some(s) = run("nvidia-smi", &["--query-gpu=name,driver_version,memory.total", "--format=csv,noheader"]) {
            return format!("nvidia-smi: {s}");
        }
        if let Some(s) = run(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + ' | ' + $_.DriverVersion }"],
        ) {
            return format!("WMI: {s}");
        }
    }
    "GPU bilgisi alınamadı".to_string()
}

pub struct ReportInput {
    pub config: LauncherConfig,
    pub launcher_version: String,
    pub active_version: String,
    pub exe_sha256: String,
    pub crash: Option<CrashInfo>,
    pub launcher_lines: Vec<String>,
    pub mods_list: Vec<String>,
    pub gpu: String,
}

/// Entries of the report: (zip name, bytes). Saves are never included.
pub fn report_entries(input: &ReportInput) -> Vec<(String, Vec<u8>)> {
    let p = &input.config.paths;
    let user = std::env::var("USERNAME").ok();
    let user = user.as_deref();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let add_file = |name: String, path: &Path, out: &mut Vec<(String, Vec<u8>)>| {
        if in_saves(path) || !path.is_file() {
            return;
        }
        if let Some(bytes) = read_capped(path, 4 * 1024 * 1024) {
            let text = String::from_utf8_lossy(&bytes);
            out.push((name, sanitize_text(&text, user).into_bytes()));
        }
    };
    for (dir, prefix) in [(p.logs_dir(), "logs"), (p.bin_dir().join("logs"), "bin-logs")] {
        if let Ok(rd) = fs::read_dir(&dir) {
            let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            files.sort();
            for f in files {
                let ext = f.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                if ext == "log" || ext == "txt" {
                    let name = format!("{prefix}/{}", f.file_name().unwrap_or_default().to_string_lossy());
                    add_file(name, &f, &mut out);
                }
            }
        }
    }
    if let Ok(rd) = fs::read_dir(p.resolved_data_dir()) {
        for e in rd.flatten() {
            let title = e.file_name().to_string_lossy().to_string();
            for f in ["crashes.log", "settings.ini"] {
                add_file(format!("data/{title}/{f}"), &e.path().join(f), &mut out);
            }
        }
    }
    for f in ["options.ini", "controls.ini"] {
        add_file(f.to_string(), &p.larp_path().join(f), &mut out);
    }
    add_file("bin/BUILD.txt".into(), &p.bin_dir().join("BUILD.txt"), &mut out);
    add_file("versions/state.json".into(), &crate::larp_versions::state_path(p), &mut out);

    let mut info = String::new();
    info.push_str(&format!("Larp-Launcher {}\n", input.launcher_version));
    info.push_str(&format!("Rapor: {}\n", chrono::Local::now().to_rfc3339()));
    info.push_str(&format!("Aktif sürüm: {}\n", input.active_version));
    info.push_str(&format!("Oyun exe: bin\\{} sha256={}\n", p.active_exe_name, input.exe_sha256));
    info.push_str(&format!("OS: {} {}\n", std::env::consts::OS, std::env::consts::ARCH));
    info.push_str(&format!("GPU: {}\n", input.gpu));
    if let Some(c) = &input.crash {
        info.push_str(&format!("\nSon çıkış: {} ({:.1} sn)\n", c.code_text, c.elapsed_secs));
        if let Some(cl) = &c.crash_log {
            info.push_str(&format!("crashes.log: {}\n", cl.display()));
        }
        if !c.errors.is_empty() {
            info.push_str("\nHata satırları:\n");
            for l in &c.errors {
                info.push_str(&format!("  {l}\n"));
            }
        }
    }
    out.push(("version-info.txt".into(), sanitize_text(&info, user).into_bytes()));
    out.push(("launcher-config.json".into(), sanitize_text(&sanitized_config(&input.config), user).into_bytes()));
    out.push(("mods.txt".into(), input.mods_list.join("\n").into_bytes()));
    if !input.launcher_lines.is_empty() {
        let from = input.launcher_lines.len().saturating_sub(2000);
        let text = input.launcher_lines[from..].join("\n");
        out.push(("launcher-game-output.txt".into(), sanitize_text(&text, user).into_bytes()));
    }
    out
}

/// Writes `<Larp>\logs\larp-launcher-rapor-<stamp>.zip`.
pub fn write_report(input: &ReportInput) -> Result<PathBuf, String> {
    let entries = report_entries(input);
    let dir = input.config.paths.logs_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = dir.join(format!("larp-launcher-rapor-{stamp}.zip"));
    let file = fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abnormal_exit_detection() {
        assert!(!is_abnormal(Some(0), false, false));
        assert!(is_abnormal(Some(0), false, true), "clean code but crashes.log written");
        assert!(is_abnormal(Some(1), false, false));
        assert!(is_abnormal(Some(0xC000_0005u32 as i32), false, false));
        assert!(is_abnormal(None, false, false));
        assert!(!is_abnormal(Some(1), true, true), "user stop is never a crash");
    }

    #[test]
    fn describes_codes() {
        assert!(describe_code(Some(0xC000_0005u32 as i32)).contains("ACCESS_VIOLATION"));
        assert!(describe_code(Some(0x887A_0005u32 as i32)).contains("DEVICE_REMOVED"));
        assert_eq!(describe_code(Some(42)), "42 (0x0000002A)");
        assert!(describe_code(Some(101)).contains("panic"));
    }

    #[test]
    fn report_masks_secrets_and_skips_saves() {
        let root = std::env::temp_dir().join(format!("larp-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let title = root.join("data").join("7952987A");
        fs::create_dir_all(title.join("saves")).unwrap();
        fs::write(title.join("saves").join("slot.sav"), "SECRET-SAVE").unwrap();
        fs::write(title.join("crashes.log"), "larp: panic on thread main: boom\n").unwrap();
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::write(root.join("logs").join("play-mfg.log"), "line1\nERROR: device lost\n").unwrap();

        let mut cfg = LauncherConfig::default();
        cfg.paths.larp_dir = root.to_string_lossy().to_string();
        cfg.paths.data_dir = String::new();
        cfg.github_token = "ghp_supersecret".into();
        cfg.launch.custom_env.push(crate::config::CustomEnvVar { key: "MY_API_TOKEN".into(), value: "abc123".into(), enabled: true });
        let crash = collect(&cfg.paths, Some(0xC000_0005u32 as i32), 3.0, std::time::UNIX_EPOCH, &[]);
        assert!(crash.crash_log.is_some());
        assert!(crash.errors.iter().any(|l| l.contains("panic")));
        assert_eq!(crash.log_tail.last().map(String::as_str), Some("ERROR: device lost"));
        let input = ReportInput {
            config: cfg,
            launcher_version: "1.11.0".into(),
            active_version: "test".into(),
            exe_sha256: String::new(),
            crash: Some(crash),
            launcher_lines: vec![],
            mods_list: vec!["a.asi (açık)".into()],
            gpu: "test".into(),
        };
        let entries = report_entries(&input);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"logs/play-mfg.log"));
        assert!(names.contains(&"data/7952987A/crashes.log"));
        assert!(names.contains(&"launcher-config.json"));
        assert!(!names.iter().any(|n| n.contains("saves")));
        for (_, b) in &entries {
            let s = String::from_utf8_lossy(b);
            assert!(!s.contains("SECRET-SAVE"));
            assert!(!s.contains("ghp_supersecret"));
            assert!(!s.contains("abc123"));
        }
        let zip = write_report(&input).unwrap();
        assert!(zip.is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sanitizes_user_paths() {
        assert_eq!(sanitize_text("C:\\Users\\atesa\\AppData", Some("atesa")), "C:\\Users\\<user>\\AppData");
    }
}
