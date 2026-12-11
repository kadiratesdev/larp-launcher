//! Game watcher ("Larp bekçisi") and the GUI-less play path.
//!
//! A merely minimised egui/wgpu window keeps its GPU resources (~110 MB VRAM). So when the game starts
//! the launcher hands over to a tiny console process of the same exe ("--watch <pid>") that never
//! creates a window or touches the GPU, and exits. The watcher waits on the game process handle (no
//! polling) and, when the game ends, starts the launcher again with the same project.
//!
//! "--play" does the same without ever opening the GUI: it starts the game from the saved config and
//! then becomes the watcher.

use crate::config::LauncherConfig;
use crate::edition::GameEdition;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const WATCHER_MUTEX: &str = "Local\\LarpLauncherWatcher";
pub const GUI_MUTEX: &str = "Local\\LarpLauncherGui";

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    Gui,
    /// Wait for the game process, then (optionally) reopen the launcher.
    Watch { pid: u32, relaunch: bool },
    /// Start the game without a GUI, then watch it.
    Play { reopen: bool },
}

/// What the launcher is told when it is reopened after the game ended.
#[derive(Debug, Clone, PartialEq)]
pub struct GameExit {
    pub code: Option<i32>,
    pub elapsed_secs: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cli {
    pub mode: Mode,
    pub project: Option<GameEdition>,
    pub exited: Option<GameExit>,
    /// Unix seconds when the game was launched (0 = unknown).
    pub launched_unix: u64,
    pub log: Option<PathBuf>,
}

impl Default for Cli {
    fn default() -> Self {
        Cli { mode: Mode::Gui, project: None, exited: None, launched_unix: 0, log: None }
    }
}

pub fn project_id(e: GameEdition) -> &'static str {
    match e {
        GameEdition::Larp => "larp",
        GameEdition::Neo => "neo",
        GameEdition::Ayran => "ayran",
    }
}

/// Parse the command line (without the program name). Unknown arguments are ignored.
pub fn parse_args(args: &[String]) -> Cli {
    let mut cli = Cli::default();
    let mut watch_pid: Option<u32> = None;
    let mut play = false;
    let mut no_relaunch = false;
    let mut reopen = false;
    let mut exit_code: Option<Option<i32>> = None;
    let mut elapsed = 0.0f64;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(|s| s.as_str());
        match a {
            "--watch" => {
                if let Some(p) = next.and_then(|v| v.parse::<u32>().ok()).filter(|p| *p > 0) {
                    watch_pid = Some(p);
                    i += 1;
                }
            }
            "--play" => play = true,
            "--no-relaunch" => no_relaunch = true,
            "--reopen" => reopen = true,
            "--project" => {
                if let Some(v) = next {
                    cli.project = GameEdition::parse(v);
                    i += 1;
                }
            }
            "--launched" => {
                if let Some(v) = next.and_then(|v| v.parse::<u64>().ok()) {
                    cli.launched_unix = v;
                    i += 1;
                }
            }
            "--log" => {
                if let Some(v) = next {
                    cli.log = Some(PathBuf::from(v));
                    i += 1;
                }
            }
            "--game-exited" => {
                if let Some(v) = next {
                    exit_code = Some(v.parse::<i32>().ok());
                    i += 1;
                }
            }
            "--elapsed" => {
                if let Some(v) = next.and_then(|v| v.parse::<f64>().ok()) {
                    elapsed = v;
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(pid) = watch_pid {
        cli.mode = Mode::Watch { pid, relaunch: !no_relaunch };
    } else if play {
        cli.mode = Mode::Play { reopen };
    }
    if matches!(cli.mode, Mode::Gui) {
        if let Some(code) = exit_code {
            cli.exited = Some(GameExit { code, elapsed_secs: elapsed });
        }
    }
    cli
}

/// Arguments for the watcher the GUI starts.
pub fn watch_args(pid: u32, project: GameEdition, launched_unix: u64, log: Option<&std::path::Path>) -> Vec<String> {
    let mut v = vec!["--watch".to_string(), pid.to_string(), "--project".to_string(), project_id(project).to_string(), "--launched".to_string(), launched_unix.to_string()];
    if let Some(l) = log {
        v.push("--log".to_string());
        v.push(l.to_string_lossy().to_string());
    }
    v
}

/// Arguments for the launcher the watcher reopens.
pub fn reopen_args(project: Option<GameEdition>, code: Option<i32>, elapsed_secs: f64, launched_unix: u64) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(p) = project {
        v.push("--project".to_string());
        v.push(project_id(p).to_string());
    }
    v.push("--game-exited".to_string());
    v.push(code.map(|c| c.to_string()).unwrap_or_else(|| "none".to_string()));
    v.push("--elapsed".to_string());
    v.push(format!("{elapsed_secs:.0}"));
    v.push("--launched".to_string());
    v.push(launched_unix.to_string());
    v
}

/// Arguments of the desktop shortcut.
pub fn play_args(project: GameEdition) -> Vec<String> {
    vec!["--play".to_string(), "--project".to_string(), project_id(project).to_string()]
}

/// Should the GUI hand over to the watcher for this launch?
pub fn detach_allowed(close_option: bool, preload_only: bool, busy: bool, discord_in_process: bool, watcher_exists: bool) -> bool {
    close_option && !preload_only && !busy && !discord_in_process && !watcher_exists
}

static STARTUP: OnceLock<Cli> = OnceLock::new();

pub fn set_startup(c: Cli) {
    let _ = STARTUP.set(c);
}

pub fn startup() -> Cli {
    STARTUP.get().cloned().unwrap_or_default()
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Win32 plumbing
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
        pub fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        pub fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
        pub fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
        pub fn CloseHandle(h: Handle) -> i32;
        pub fn GetLastError() -> u32;
        pub fn AllocConsole() -> i32;
        pub fn SetConsoleTitleW(t: *const u16) -> i32;
        pub fn SetConsoleOutputCP(cp: u32) -> i32;
        pub fn GetConsoleWindow() -> Handle;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn ShowWindow(h: Handle, cmd: i32) -> i32;
    }

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

/// Create the named mutex. False when another process already owns it. The handle is kept open for the
/// life of the process on purpose.
#[cfg(windows)]
fn claim(name: &str) -> bool {
    let w = sys::wide(name);
    unsafe {
        let h = sys::CreateMutexW(std::ptr::null(), 0, w.as_ptr());
        if h.is_null() {
            return true;
        }
        if sys::GetLastError() == 183 {
            sys::CloseHandle(h);
            return false;
        }
        true
    }
}

#[cfg(windows)]
fn exists(name: &str) -> bool {
    let w = sys::wide(name);
    unsafe {
        let h = sys::OpenMutexW(0x0010_0000, 0, w.as_ptr());
        if h.is_null() {
            false
        } else {
            sys::CloseHandle(h);
            true
        }
    }
}

#[cfg(not(windows))]
fn claim(_name: &str) -> bool {
    true
}

#[cfg(not(windows))]
fn exists(_name: &str) -> bool {
    false
}

/// A watcher process is already running (only one at a time).
pub fn watcher_running() -> bool {
    exists(WATCHER_MUTEX)
}

/// Mark this process as an open launcher window (the watcher does not open a second one).
pub fn claim_gui() {
    let _ = claim(GUI_MUTEX);
}

fn gui_open() -> bool {
    exists(GUI_MUTEX)
}

/// Wait for the process to end. Returns its exit code; None when it could not be opened (already gone).
#[cfg(windows)]
fn wait_for_exit(pid: u32) -> Option<i32> {
    unsafe {
        let h = sys::OpenProcess(0x0010_0000 | 0x1000, 0, pid);
        if h.is_null() {
            return None;
        }
        sys::WaitForSingleObject(h, 0xFFFF_FFFF);
        let mut code: u32 = 0;
        let ok = sys::GetExitCodeProcess(h, &mut code);
        sys::CloseHandle(h);
        if ok != 0 { Some(code as i32) } else { None }
    }
}

#[cfg(not(windows))]
fn wait_for_exit(_pid: u32) -> Option<i32> {
    None
}

#[cfg(windows)]
fn console_open(title: &str, minimised: bool) {
    unsafe {
        sys::AllocConsole();
        sys::SetConsoleOutputCP(65001);
        let t = sys::wide(title);
        sys::SetConsoleTitleW(t.as_ptr());
    }
    if minimised {
        console_minimise();
    }
}

#[cfg(windows)]
fn console_minimise() {
    unsafe {
        let h = sys::GetConsoleWindow();
        if !h.is_null() {
            // SW_SHOWMINNOACTIVE
            sys::ShowWindow(h, 7);
        }
    }
}

#[cfg(not(windows))]
fn console_open(_title: &str, _minimised: bool) {}

#[cfg(not(windows))]
fn console_minimise() {}

fn say(line: &str) {
    #[cfg(windows)]
    {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            let _ = writeln!(f, "{line}");
            return;
        }
    }
    println!("{line}");
}

fn pause_secs(n: u64) {
    std::thread::sleep(std::time::Duration::from_secs(n));
}

#[cfg(windows)]
fn detached(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    cmd.creation_flags(0x0000_0008 | 0x0000_0200)
}

#[cfg(not(windows))]
fn detached(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

/// Start the watcher for a game the GUI just launched. The caller exits the GUI afterwards.
pub fn spawn_watcher(pid: u32, project: GameEdition, launched_unix: u64, log: Option<&std::path::Path>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(watch_args(pid, project, launched_unix, log))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detached(&mut cmd).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn relaunch_gui(project: Option<GameEdition>, code: Option<i32>, elapsed: f64, launched: u64) {
    // The launcher that started the watcher may still be closing; do not open a second window next to it.
    for _ in 0..10 {
        if !gui_open() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    if gui_open() {
        say("Launcher zaten açık, yeniden açılmadı.");
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(reopen_args(project, code, elapsed, launched))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Err(e) = detached(&mut cmd).spawn() {
        say(&format!("Launcher açılamadı: {e}"));
        pause_secs(10);
    }
}

fn append_footer(log: &Option<PathBuf>, code: Option<i32>, elapsed: u64) {
    let Some(path) = log else { return };
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = writeln!(f, "=== Oyun kapandı | Çıkış kodu: {code:?} | Süre: {elapsed} sn ===");
    }
}

/// Entry for "--watch <pid>": one small console, wait on the process, reopen the launcher.
pub fn run_watch(cli: &Cli) {
    let Mode::Watch { pid, relaunch } = cli.mode else { return };
    if !claim(WATCHER_MUTEX) {
        return;
    }
    console_open("Larp bekçisi", true);
    say("Oyun çalışıyor, kapanınca launcher geri açılacak. (Bu pencereyi kapatmayın; küçültülmüş kalabilir.)");
    watch_until_exit(pid, relaunch, cli.project, cli.launched_unix, &cli.log);
}

fn watch_until_exit(pid: u32, relaunch: bool, project: Option<GameEdition>, launched: u64, log: &Option<PathBuf>) {
    let code = wait_for_exit(pid);
    let elapsed = if launched > 0 { now_unix().saturating_sub(launched) } else { 0 };
    append_footer(log, code, elapsed);
    say("Oyun kapandı.");
    if relaunch {
        say("Launcher açılıyor...");
        relaunch_gui(project, code, elapsed as f64, launched);
    }
}

/// Entry for "--play": start the game from the saved config, then watch it.
pub fn run_play(cli: &Cli) {
    let Mode::Play { reopen } = cli.mode else { return };
    console_open("Larp bekçisi", false);
    say("Larp başlatılıyor...");
    if watcher_running() {
        say("Bir bekçi zaten çalışıyor (oyun açık olabilir). İkinci oyun başlatılmadı.");
        pause_secs(8);
        return;
    }
    let mut cfg = LauncherConfig::load_or_create();
    if let Some(p) = cli.project {
        if cfg.edition != p {
            cfg.activate(p);
        }
    }
    if crate::patch::process_running(&cfg.paths.active_exe_name) {
        say(&format!("{} zaten çalışıyor; ikinci kopya başlatılmadı.", cfg.paths.active_exe_name));
        pause_secs(8);
        return;
    }
    let facts = crate::conflicts::gather(&cfg);
    let hits = crate::conflicts::evaluate(&facts);
    if crate::conflicts::blocks(&hits) {
        say("Ayar çakışması var; oyun başlatılmadı. Launcher'ı açıp Ayarlar'daki uyarıyı giderin.");
        pause_secs(12);
        return;
    }
    if cfg.paths.active_exe_path().is_file() && cfg.paths.game_exe_path().is_file() {
        let missing = crate::deps::required_missing(&cfg);
        if !missing.is_empty() {
            say(&format!("Uyarı: {} çalışma kitaplığı eksik görünüyor; launcher'dan kurabilirsiniz.", missing.len()));
        }
    }
    if !claim(WATCHER_MUTEX) {
        return;
    }
    crate::patch::record_launch(&crate::patch::state_dir());
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let launched = now_unix();
    crate::runner::spawn_game(cfg.clone(), false, tx, stop, true);
    let (pid, log) = loop {
        match rx.recv() {
            Ok(crate::runner::GameEvent::Started { pid, log_path, .. }) => {
                break (pid, Some(log_path));
            }
            Ok(crate::runner::GameEvent::Error(e)) => {
                say(&e);
                pause_secs(15);
                return;
            }
            Ok(crate::runner::GameEvent::LogLine(l)) => {
                if l.starts_with("[launcher]") {
                    say(&l);
                }
            }
            Ok(_) => {}
            Err(_) => return,
        }
    };
    console_minimise();
    say("Oyun çalışıyor, kapanınca bu pencere kapanacak.");
    let project = Some(cfg.edition);
    watch_until_exit(pid, reopen, project, launched, &log);
}

// ---------------------------------------------------------------------------------------------
// Desktop shortcut
// ---------------------------------------------------------------------------------------------

/// Create "Larp Oyna" on the desktop: a .lnk that runs "Larp-Launcher.exe --play --project <id>".
/// Falls back to a .bat when the shortcut cannot be written.
pub fn create_desktop_shortcut(project: GameEdition) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let desktop = dirs::desktop_dir().ok_or_else(|| "Masaüstü klasörü bulunamadı.".to_string())?;
    let name = if project == GameEdition::Larp { "Larp Oyna".to_string() } else { format!("Larp Oyna - {}", project.label()) };
    let args = play_args(project).join(" ");
    let lnk = desktop.join(format!("{name}.lnk"));
    let q = |s: &str| s.replace('\'', "''");
    let dir = exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk}'); $s.TargetPath='{exe}'; $s.Arguments='{args}'; $s.WorkingDirectory='{dir}'; $s.IconLocation='{exe},0'; $s.Description='Larp: arayüz açmadan oyunu başlatır'; $s.Save()",
        lnk = q(&lnk.to_string_lossy()),
        exe = q(&exe.to_string_lossy()),
        args = q(&args),
        dir = q(&dir),
    );
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if cmd.status().map(|s| s.success()).unwrap_or(false) && lnk.is_file() {
        return Ok(lnk);
    }
    let bat = desktop.join(format!("{name}.bat"));
    let body = format!("@echo off\r\nstart \"\" \"{}\" {args}\r\n", exe.display());
    std::fs::write(&bat, body).map_err(|e| e.to_string())?;
    Ok(bat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn no_args_is_the_gui() {
        assert_eq!(parse_args(&[]), Cli::default());
        assert_eq!(parse_args(&a(&["--whatever", "x"])).mode, Mode::Gui);
    }

    #[test]
    fn watch_with_project_and_log() {
        let c = parse_args(&a(&["--watch", "4321", "--project", "ayran", "--launched", "1700000000", "--log", "C:\\x\\game.log"]));
        assert_eq!(c.mode, Mode::Watch { pid: 4321, relaunch: true });
        assert_eq!(c.project, Some(GameEdition::Ayran));
        assert_eq!(c.launched_unix, 1_700_000_000);
        assert_eq!(c.log, Some(PathBuf::from("C:\\x\\game.log")));
        let c = parse_args(&a(&["--watch", "7", "--no-relaunch"]));
        assert_eq!(c.mode, Mode::Watch { pid: 7, relaunch: false });
    }

    #[test]
    fn bad_pid_does_not_start_a_watcher() {
        assert_eq!(parse_args(&a(&["--watch", "abc"])).mode, Mode::Gui);
        assert_eq!(parse_args(&a(&["--watch", "0"])).mode, Mode::Gui);
        assert_eq!(parse_args(&a(&["--watch"])).mode, Mode::Gui);
    }

    #[test]
    fn play_modes() {
        let c = parse_args(&a(&["--play", "--project", "neo"]));
        assert_eq!(c.mode, Mode::Play { reopen: false });
        assert_eq!(c.project, Some(GameEdition::Neo));
        assert_eq!(parse_args(&a(&["--play", "--reopen"])).mode, Mode::Play { reopen: true });
        assert_eq!(parse_args(&a(&["--play", "--project", "nonsense"])).project, None);
    }

    #[test]
    fn game_exited_is_only_read_by_the_gui() {
        let c = parse_args(&a(&["--project", "larp", "--game-exited", "-1073741819", "--elapsed", "95", "--launched", "5"]));
        assert_eq!(c.mode, Mode::Gui);
        assert_eq!(c.exited, Some(GameExit { code: Some(-1_073_741_819), elapsed_secs: 95.0 }));
        let c = parse_args(&a(&["--game-exited", "none"]));
        assert_eq!(c.exited, Some(GameExit { code: None, elapsed_secs: 0.0 }));
    }

    #[test]
    fn built_arguments_parse_back() {
        let w = parse_args(&watch_args(99, GameEdition::Ayran, 123, Some(std::path::Path::new("C:\\l.log"))));
        assert_eq!(w.mode, Mode::Watch { pid: 99, relaunch: true });
        assert_eq!(w.project, Some(GameEdition::Ayran));
        assert_eq!(w.launched_unix, 123);
        let r = parse_args(&reopen_args(Some(GameEdition::Neo), Some(3), 41.6, 123));
        assert_eq!(r.mode, Mode::Gui);
        assert_eq!(r.project, Some(GameEdition::Neo));
        assert_eq!(r.exited, Some(GameExit { code: Some(3), elapsed_secs: 42.0 }));
        let p = parse_args(&play_args(GameEdition::Larp));
        assert_eq!(p.mode, Mode::Play { reopen: false });
        assert_eq!(p.project, Some(GameEdition::Larp));
    }

    #[test]
    fn detach_rules() {
        assert!(detach_allowed(true, false, false, false, false));
        assert!(!detach_allowed(false, false, false, false, false), "option off keeps the old behaviour");
        assert!(!detach_allowed(true, true, false, false, false), "preload keeps the GUI");
        assert!(!detach_allowed(true, false, true, false, false), "a build or install in progress keeps the GUI");
        assert!(!detach_allowed(true, false, false, true, false), "Discord presence needs the launcher process");
        assert!(!detach_allowed(true, false, false, false, true), "only one watcher");
    }

    #[test]
    fn play_never_passes_frame_generation() {
        // The headless path uses the same env builder as the GUI launch.
        let cfg = LauncherConfig::default();
        assert!(!cfg.build_env_map(false).contains_key(crate::config::NEVER_PASSED_ENV));
    }
}
