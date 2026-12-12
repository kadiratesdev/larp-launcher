use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::config::LauncherConfig;
use chrono::Local;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum GameEvent {
    Started {
        pid: u32,
        log_path: PathBuf,
        preload_only: bool,
    },
    LogLine(String),
    InputReady,
    Exited {
        exit_code: Option<i32>,
        elapsed_secs: f32,
        preload_only: bool,
    },
    Error(String),
}

#[derive(Debug, Clone, Default)]
pub struct DiskStats {
    pub cache_bytes: u64,
    pub pipelines_bytes: u64,
    pub data_bytes: u64,
    pub archive_bytes: u64,
    pub repo_target_bytes: u64,
    /// %LOCALAPPDATA%\NVIDIA\DXCache (driver shader cache, keyed by exe name); 0 when absent.
    pub nv_dxcache_bytes: u64,
}

fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Launch `<larp_dir>\bin\<active_exe_name>` directly without any `.cmd` or `.ps1` wrapper.
pub fn spawn_game(
    config: LauncherConfig,
    preload_only: bool,
    tx: Sender<GameEvent>,
    stop_flag: Arc<AtomicBool>,
    detach: bool,
) {
    thread::spawn(move || {
        let exe = config.paths.active_exe_path();
        if !exe.is_file() {
            let _ = tx.send(GameEvent::Error(tf!("Aktif çalıştırılabilir bulunamadı: {0}\nÖnce 'Derleme & Güncelle' sekmesinden derleyin veya Larp dizinini kontrol edin.", exe.display())));
            return;
        }

        let game_exe = config.paths.game_exe_path();
        if !game_exe.is_file() {
            let _ = tx.send(GameEvent::Error(tf!("Oyun yürütülebilir dosyası bulunamadı: {0}\nLütfen Parametreler -> Dizinler bölümünden oyun klasörünü seçin.", game_exe.display())));
            return;
        }

        // v1.11.0: copy data\*\saves to <Larp>\save-backups\ first (originals only read).
        if !preload_only && config.extras.save_backup_on_launch {
            let line = match crate::saves::backup_now(&config.paths, "", config.extras.save_backup_keep) {
                Ok(o) => format!("[launcher] {}", crate::ui::extras_ui::backup_outcome_text(&o)),
                Err(e) => format!("[launcher] {}", tf!("Kayıt yedeği alınamadı (oyun yine de başlatılıyor): {0}", e)),
            };
            let _ = tx.send(GameEvent::LogLine(line));
        }

        let larp_dir = config.paths.larp_path();
        let cache_dir = config.paths.resolved_cache_dir();
        let data_dir = config.paths.resolved_data_dir();
        let logs_dir = config.paths.logs_dir();

        for dir in [&cache_dir, &data_dir, &logs_dir] {
            if let Err(e) = fs::create_dir_all(dir) {
                let _ = tx.send(GameEvent::Error(tf!("Klasör oluşturulamadı ({0}): {1}", dir.display(), e)));
                return;
            }
        }
        if !config.paths.pipeline_cache_dir.trim().is_empty() {
            let _ = fs::create_dir_all(config.paths.pipeline_cache_dir.trim());
        }

        let log_path = if preload_only {
            logs_dir.join("preload.log")
        } else {
            config.paths.resolved_log_file()
        };

        let log_file = match File::create(&log_path) {
            Ok(f) => Arc::new(Mutex::new(f)),
            Err(e) => {
                let _ = tx.send(GameEvent::Error(tf!("Log dosyası açılamadı ({0}): {1}", log_path.display(), e)));
                return;
            }
        };

        if config.edition.is_neo() {
            let classic_pipelines = if config.larp_ws.paths.pipeline_cache_dir.trim().is_empty() {
                config.larp_ws.paths.resolved_cache_dir().join("pipelines")
            } else {
                PathBuf::from(config.larp_ws.paths.pipeline_cache_dir.trim())
            };
            match crate::edition::link_neo_pipelines(&cache_dir, &classic_pipelines) {
                Ok(Some(msg)) => {
                    let _ = tx.send(GameEvent::LogLine(msg));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = tx.send(GameEvent::LogLine(e));
                }
            }
        }

        if config.edition.is_neo() && config.paths.shader_replace_dir.trim() != "0" {
            let dest = config.paths.resolved_shader_replace_dir();
            let classic = config.larp_ws.paths.resolved_shader_replace_dir();
            let sources = crate::edition::neo_shader_candidates(&config.paths.source_path(), &classic);
            match crate::edition::seed_neo_shader_replace(&dest, &sources) {
                Ok(Some(msg)) => {
                    let _ = tx.send(GameEvent::LogLine(msg));
                }
                Ok(None) if !crate::edition::shader_replace_ready(&dest) => {
                    let _ = tx.send(GameEvent::Error(tr(
                        "LarpCity Neo derlenmiş shader-replace olmadan açılmaz. LarpNeo\\bin\\shader-replace boş, kopyalanacak hazır klasör de yok.",
                    ).to_string()));
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = tx.send(GameEvent::Error(e));
                    return;
                }
            }
        }

        if config.launch.truekeys {
            let line = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::truekeys::status(&config.paths))) {
                Ok(st) if st.installed => tr("TrueKeys kurulu; oyun TrueKeys (klavye/mouse) ile açılacak."),
                Ok(st) if st.disabled => tr("TrueKeys devre dışı (mods\\disabled\\truekeys); oyun TrueKeys'siz açılacak. Etkinleştirmek için Modlar > TrueKeys."),
                Ok(st) if st.no_game_dir => tr("TrueKeys: oyun klasörü yok; oyun TrueKeys'siz açılacak."),
                Ok(st) if st.foreign => tr("TrueKeys: oyun klasöründeki DLL tanınan bir TrueKeys değil; dokunulmadı, oyun normal açılacak."),
                Ok(_) => tr("TrueKeys kurulu değil; oyun TrueKeys'siz açılacak. Kurmak için Modlar > TrueKeys > Kur."),
                Err(_) => tr("TrueKeys durumu okunamadı; oyun yine de başlatılıyor."),
            };
            let _ = tx.send(GameEvent::LogLine(line.to_string()));
        }

        let env_map = config.build_env_map(preload_only);
        let cli_args = config.build_cli_args(preload_only);

        let header = format!(
            "=== Larp-Launcher Başlatma [{}] ===\nExe: {}\nGame: {}\nConsole: {:?} | FPS: {} | Budget: {} | Preload: {}\nArgs: {:?}\n=============================================\n",
            Local::now().format("%d.%m.%Y %H:%M:%S"),
            exe.display(),
            game_exe.display(),
            config.launch.console_mode,
            config.launch.frame_rate,
            config.launch.stream_budget,
            preload_only,
            cli_args
        );
        if let Ok(mut f) = log_file.lock() {
            let _ = f.write_all(header.as_bytes());
        }
        for line in header.lines() {
            let _ = tx.send(GameEvent::LogLine(line.to_string()));
        }

        let mut cmd = hidden_command(&exe);
        cmd.current_dir(&larp_dir);

        // Clean inherited LARP_* environment switches so launcher config is the sole source of truth
        for (k, _) in std::env::vars() {
            if k.starts_with("LARP_") {
                cmd.env_remove(&k);
            }
        }
        for (k, v) in &env_map {
            cmd.env(k, v);
        }

        cmd.args(&cli_args);
        if detach {
            // The launcher window is about to close (watcher takes over): the game writes straight to the
            // log file instead of a pipe that would break when the launcher exits.
            let open = || fs::OpenOptions::new().append(true).open(&log_path);
            match (open(), open()) {
                (Ok(o), Ok(e)) => {
                    cmd.stdout(Stdio::from(o)).stderr(Stdio::from(e));
                }
                _ => {
                    let _ = tx.send(GameEvent::Error(tf!("Log dosyası açılamadı ({0})", log_path.display())));
                    return;
                }
            }
        } else {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(GameEvent::Error(tf!("Oyun başlatılamadı ({0}): {1}", exe.display(), e)));
                return;
            }
        };

        let pid = child.id();
        let started = Instant::now();
        let _ = tx.send(GameEvent::Started {
            pid,
            log_path: log_path.clone(),
            preload_only,
        });

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let tx_out = tx.clone();
        let file_out = Arc::clone(&log_file);
        let h_out = thread::spawn(move || {
            if let Some(pipe) = stdout {
                let reader = BufReader::new(pipe);
                for line in reader.lines().map_while(Result::ok) {
                    if let Ok(mut f) = file_out.lock() {
                        let _ = writeln!(f, "{line}");
                    }
                    if line.contains("pipelines: every queued one is made") {
                        let _ = tx_out.send(GameEvent::InputReady);
                    }
                    let _ = tx_out.send(GameEvent::LogLine(line));
                }
            }
        });

        let tx_err = tx.clone();
        let file_err = Arc::clone(&log_file);
        let h_err = thread::spawn(move || {
            if let Some(pipe) = stderr {
                let reader = BufReader::new(pipe);
                for line in reader.lines().map_while(Result::ok) {
                    if let Ok(mut f) = file_err.lock() {
                        let _ = writeln!(f, "{line}");
                    }
                    if line.contains("pipelines: every queued one is made") {
                        let _ = tx_err.send(GameEvent::InputReady);
                    }
                    let _ = tx_err.send(GameEvent::LogLine(line));
                }
            }
        });

        let exit_code = loop {
            if stop_flag.load(Ordering::Relaxed) {
                let _ = child.kill();
                let status = child.wait().ok();
                break status.and_then(|s| s.code());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => thread::sleep(Duration::from_millis(if detach { 1500 } else { 120 })),
                Err(_) => break None,
            }
        };

        let _ = h_out.join();
        let _ = h_err.join();

        let elapsed = started.elapsed().as_secs_f32();
        let footer = format!(
            "=== {} ===",
            tf!("Oyun kapandı | Çıkış kodu: {0} | Süre: {1} sn", format!("{:?}", exit_code), format!("{:.1}", elapsed))
        );
        if let Ok(mut f) = log_file.lock() {
            let _ = writeln!(f, "{footer}");
        }
        let _ = tx.send(GameEvent::LogLine(footer));
        let _ = tx.send(GameEvent::Exited {
            exit_code,
            elapsed_secs: elapsed,
            preload_only,
        });
    });
}

/// Run a non-interactive `larp.exe` utility subcommand (`nv-profile`, `zip-logs`, `config`).
pub fn run_larp_utility(
    exe_path: &Path,
    larp_dir: &Path,
    env_map: &std::collections::BTreeMap<String, String>,
    args: &[&str],
) -> Result<String, String> {
    if !exe_path.is_file() {
        return Err(tf!("Çalıştırılabilir bulunamadı: {0}", exe_path.display()));
    }
    let mut cmd = hidden_command(exe_path);
    cmd.current_dir(larp_dir);
    for (k, _) in std::env::vars() {
        if k.starts_with("LARP_") {
            cmd.env_remove(&k);
        }
    }
    for (k, v) in env_map {
        cmd.env(k, v);
    }
    cmd.args(args);
    let out = cmd
        .output()
        .map_err(|e| tf!("Komut çalıştırılamadı: {0}", e))?;
    let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&err);
    }
    if out.status.success() {
        Ok(combined.trim().to_string())
    } else {
        Err(tf!("Çıkış kodu {0}:\n{1}", format!("{:?}", out.status.code()), combined.trim()))
    }
}

/// Launch elevated UAC prompt to apply `larp.exe nv-profile --mb <mb>` (requires Admin on Windows).
pub fn apply_nv_profile_elevated(exe_path: &Path, mb: u32) -> Result<(), String> {
    if !exe_path.is_file() {
        return Err(tf!("Çalıştırılabilir bulunamadı: {0}", exe_path.display()));
    }
    let exe_str = exe_path.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "Start-Process -Verb RunAs -Wait -FilePath '{exe_str}' -ArgumentList 'nv-profile','--mb','{mb}'"
    );
    let status = hidden_command("powershell")
        .args(["-NoProfile", "-Command", &ps_script])
        .status()
        .map_err(|e| tf!("Yönetici izni başlatılamadı: {0}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err(tr("NVIDIA profili uygulanamadı veya UAC iptal edildi.").to_string())
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    stack.push(p);
                } else {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

pub fn compute_disk_stats(config: &LauncherConfig) -> DiskStats {
    let cache_dir = config.paths.resolved_cache_dir();
    let pipelines_dir = if config.paths.pipeline_cache_dir.trim().is_empty() {
        cache_dir.join("pipelines")
    } else {
        PathBuf::from(config.paths.pipeline_cache_dir.trim())
    };
    DiskStats {
        cache_bytes: dir_size_bytes(&cache_dir),
        pipelines_bytes: dir_size_bytes(&pipelines_dir),
        data_bytes: dir_size_bytes(&config.paths.resolved_data_dir()),
        archive_bytes: dir_size_bytes(&config.paths.resolved_archive_dir()),
        repo_target_bytes: dir_size_bytes(&config.paths.source_path().join("target")),
        nv_dxcache_bytes: crate::shader_cache::nv_dxcache_dir().map(|d| dir_size_bytes(&d)).unwrap_or(0),
    }
}
