//! One-click installer for the Windows build prerequisites (Git, MSVC C++ Build Tools,
//! Windows SDK/DXC, Rust). Prefers `winget`; falls back to direct installers.
//! Nothing here ever uninstalls anything.

use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use crate::builder::ToolchainReport;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const VS_WORKLOAD_ARGS: &str =
    "--quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended";
const SDK_COMPONENT: &str = "Microsoft.VisualStudio.Component.Windows11SDK.26100";
const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ToolId {
    Git,
    Msvc,
    Dxc,
    Rust,
    CMake,
    Ninja,
}

impl ToolId {
    pub const ALL: [ToolId; 4] = [ToolId::Git, ToolId::Msvc, ToolId::Dxc, ToolId::Rust];
    pub const NEO: [ToolId; 6] = [ToolId::Git, ToolId::Msvc, ToolId::Dxc, ToolId::Rust, ToolId::CMake, ToolId::Ninja];

    pub fn for_edition(edition: crate::edition::GameEdition) -> &'static [ToolId] {
        if edition.is_neo() { &Self::NEO } else { &Self::ALL }
    }

    pub fn label(self) -> &'static str {
        match self {
            ToolId::Git => "Git",
            ToolId::Msvc => tr("MSVC C++ Build Tools"),
            ToolId::Dxc => tr("Windows SDK (DXC)"),
            ToolId::Rust => tr("Rust (rustup + toolchain)"),
            ToolId::CMake => "CMake 3.28+",
            ToolId::Ninja => "Ninja",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            ToolId::Git => tr("larp kaynağını klonlamak ve güncellemek için"),
            ToolId::Msvc => tr("Rust'ın MSVC hedefi için derleyici ve link.exe"),
            ToolId::Dxc => tr("Shader'ları derleyen dxc.exe (Windows 10/11 SDK)"),
            ToolId::Rust => tr("cargo ile derleme; repo'nun sabitlediği toolchain kurulur"),
            ToolId::CMake => tr("Neo'yu CMake ile yapılandırmak için"),
            ToolId::Ninja => tr("CMake'in Ninja üretecini çalıştırmak için"),
        }
    }

    fn winget_id(self) -> &'static str {
        match self {
            ToolId::Git => "Git.Git",
            ToolId::Msvc => "Microsoft.VisualStudio.2022.BuildTools",
            ToolId::Dxc => "Microsoft.WindowsSDK.10.0.26100",
            ToolId::Rust => "Rustlang.Rustup",
            ToolId::CMake => "Kitware.CMake",
            ToolId::Ninja => "Ninja-build.Ninja",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepState {
    Waiting,
    Running,
    Done,
    Failed(String),
}

#[derive(Clone, Default, Debug)]
pub struct ExtraDetect {
    pub winget: Option<String>,
    pub rustup: Option<String>,
    pub msvc: Option<String>,
    pub pinned: Option<String>,
    pub pinned_source: String,
    pub pinned_installed: bool,
}

/// (installed, detail line)
pub fn tool_status(id: ToolId, rep: &ToolchainReport, extra: &ExtraDetect) -> (bool, String) {
    match id {
        ToolId::Git => match &rep.git_version {
            Some(v) => (true, v.clone()),
            None => (false, tr("bulunamadı").into()),
        },
        ToolId::Msvc => match &extra.msvc {
            Some(p) => (true, p.clone()),
            None => (false, tr("C++ derleyici/link.exe bulunamadı").into()),
        },
        ToolId::Dxc => match &rep.dxc_path {
            Some(p) => (true, p.display().to_string()),
            None => (false, tr("dxc.exe bulunamadı").into()),
        },
        ToolId::Rust => {
            let have = rep.cargo_version.is_some() && extra.rustup.is_some();
            let tc_ok = extra.pinned.is_none() || extra.pinned_installed;
            let mut d = rep.rustc_version.clone().unwrap_or_else(|| tr("cargo yok").into());
            if let Some(p) = &extra.pinned {
                d.push_str(&tf!("  •  hedef toolchain {0} ({1}): {2}", p, extra.pinned_source, if extra.pinned_installed { tr("kurulu") } else { tr("yok") }));
            }
            (have && tc_ok, d)
        }
        ToolId::CMake => match &rep.cmake_version {
            Some(v) => (true, v.clone()),
            None => (false, tr("cmake bulunamadı").into()),
        },
        ToolId::Ninja => match &rep.ninja_version {
            Some(v) => (true, v.clone()),
            None => (false, tr("ninja bulunamadı").into()),
        },
    }
}

pub enum InstallEvent {
    State(ToolId, StepState),
    Log(String),
    Path(String),
    Finished,
}

pub struct InstallItem {
    pub id: ToolId,
    pub force: bool,
}

pub struct InstallerState {
    pub states: HashMap<ToolId, StepState>,
    pub force_all: bool,
    pub log: Vec<String>,
    pub running: bool,
    pub extra: Option<ExtraDetect>,
    pub total: usize,
    pub done: usize,
    rx: Option<Receiver<InstallEvent>>,
    detect_rx: Option<Receiver<ExtraDetect>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct PollOutcome {
    pub finished: bool,
    pub path: Option<String>,
}

impl InstallerState {
    pub fn new() -> Self {
        Self {
            states: HashMap::new(),
            force_all: false,
            log: Vec::new(),
            running: false,
            extra: None,
            total: 0,
            done: 0,
            rx: None,
            detect_rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn start_detect(&mut self, source_dir: PathBuf, slug: String, branch: String, custom: Option<String>) {
        let (tx, rx) = mpsc::channel();
        self.detect_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(detect_extra(&source_dir, &slug, &branch, custom));
        });
    }

    pub fn start_install(&mut self, items: Vec<InstallItem>) {
        if self.running || items.is_empty() {
            return;
        }
        let extra = self.extra.clone().unwrap_or_default();
        self.states.clear();
        for it in &items {
            self.states.insert(it.id, StepState::Waiting);
        }
        self.total = items.len();
        self.done = 0;
        self.running = true;
        self.cancel.store(false, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let cancel = self.cancel.clone();
        thread::spawn(move || run_install(items, extra, tx, cancel));
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> PollOutcome {
        let mut out = PollOutcome::default();
        if let Some(rx) = &self.detect_rx {
            if let Ok(e) = rx.try_recv() {
                self.extra = Some(e);
                self.detect_rx = None;
            }
        }
        let mut events = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                InstallEvent::State(id, st) => {
                    if matches!(st, StepState::Done | StepState::Failed(_)) {
                        self.done += 1;
                    }
                    self.states.insert(id, st);
                }
                InstallEvent::Log(l) => {
                    self.log.push(l);
                    if self.log.len() > 800 {
                        let drop = self.log.len() - 800;
                        self.log.drain(..drop);
                    }
                }
                InstallEvent::Path(p) => out.path = Some(p),
                InstallEvent::Finished => {
                    self.running = false;
                    self.rx = None;
                    out.finished = true;
                }
            }
        }
        out
    }
}

// ───────────────────────── detection ─────────────────────────

#[allow(unused_mut)]
fn hidden(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c
}

fn capture(program: &str, args: &[&str]) -> Option<String> {
    let out = hidden(program).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s.lines().next().unwrap_or("").to_string()) }
}

pub fn parse_pinned_channel(text: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("channel") {
            let v = rest.trim_start().strip_prefix('=')?.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn detect_extra(source_dir: &Path, slug: &str, branch: &str, custom: Option<String>) -> ExtraDetect {
    let winget = capture("winget", &["--version"]);
    let rustup = capture("rustup", &["--version"]).or_else(|| {
        let p = cargo_bin("rustup.exe");
        if p.is_file() { capture(&p.to_string_lossy(), &["--version"]) } else { None }
    });

    let msvc = detect_msvc();

    let mut pinned = None;
    let mut pinned_source = String::new();
    for f in ["rust-toolchain.toml", "rust-toolchain"] {
        if let Ok(t) = std::fs::read_to_string(source_dir.join(f)) {
            if let Some(c) = parse_pinned_channel(&t) {
                pinned = Some(c);
                pinned_source = tr("yerel repo").into();
                break;
            }
        }
    }
    if pinned.is_none() && !slug.trim().is_empty() {
        let url = format!(
            "https://raw.githubusercontent.com/{}/{}/rust-toolchain.toml",
            slug.trim(),
            if branch.trim().is_empty() { "main" } else { branch.trim() }
        );
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(6)).build();
        if let Ok(resp) = agent.get(&url).set("User-Agent", "Larp-Launcher").call() {
            if let Ok(t) = resp.into_string() {
                if let Some(c) = parse_pinned_channel(&t) {
                    pinned = Some(c);
                    pinned_source = "GitHub".into();
                }
            }
        }
    }
    if pinned.is_none() {
        if let Some(c) = custom.filter(|c| !c.trim().is_empty()) {
            pinned = Some(c.trim().to_string());
            pinned_source = "ayarlar".into();
        }
    }

    let pinned_installed = match (&pinned, &rustup) {
        (Some(p), Some(_)) => rustup_command(None)
            .args(["toolchain", "list"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| l.trim().starts_with(p.as_str()))
            })
            .unwrap_or(false),
        _ => false,
    };

    ExtraDetect { winget, rustup, msvc, pinned, pinned_source, pinned_installed }
}

fn detect_msvc() -> Option<String> {
    if let Some(pf) = std::env::var_os("ProgramFiles(x86)") {
        let vswhere = Path::new(&pf).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
        if vswhere.is_file() {
            if let Some(p) = capture(
                &vswhere.to_string_lossy(),
                &[
                    "-latest",
                    "-products",
                    "*",
                    "-requires",
                    "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                    "-property",
                    "installationPath",
                ],
            ) {
                return Some(p);
            }
        }
    }
    capture("where.exe", &["link.exe"])
}

fn cargo_bin(name: &str) -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".cargo").join("bin").join(name)
}

fn rustup_command(path_env: Option<&str>) -> Command {
    let local = cargo_bin("rustup.exe");
    let mut c = if local.is_file() { hidden(&local.to_string_lossy()) } else { hidden("rustup") };
    if let Some(p) = path_env {
        c.env("PATH", p);
    }
    c
}

// ───────────────────────── PATH refresh ─────────────────────────

fn reg_query_path(key: &str) -> Option<String> {
    let out = hidden("reg").args(["query", key, "/v", "Path"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    for line in text.lines() {
        let found = line
            .find("REG_EXPAND_SZ")
            .map(|i| i + "REG_EXPAND_SZ".len())
            .or_else(|| line.find("REG_SZ").map(|i| i + "REG_SZ".len()));
        if let Some(i) = found {
            return Some(expand_env(line[i..].trim()));
        }
    }
    None
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        if let Some(b) = after.find('%') {
            let name = &after[..b];
            match std::env::var(name) {
                Ok(v) if !name.is_empty() => out.push_str(&v),
                _ => {
                    out.push('%');
                    out.push_str(name);
                    out.push('%');
                }
            }
            rest = &after[b + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Machine PATH + User PATH from the registry, merged with the current process PATH.
pub fn refreshed_path() -> Option<String> {
    let machine = reg_query_path(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment");
    let user = reg_query_path(r"HKCU\Environment");
    if machine.is_none() && user.is_none() {
        return None;
    }
    let current = std::env::var("PATH").unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    for chunk in [machine.unwrap_or_default(), user.unwrap_or_default(), current] {
        for e in chunk.split(';') {
            let e = e.trim();
            if e.is_empty() {
                continue;
            }
            let k = e.trim_end_matches('\\').to_lowercase();
            if !seen.contains(&k) {
                seen.push(k);
                parts.push(e.to_string());
            }
        }
    }
    Some(parts.join(";"))
}

// ───────────────────────── installation ─────────────────────────

struct Ctx {
    tx: Sender<InstallEvent>,
    cancel: Arc<AtomicBool>,
    path_env: Option<String>,
    use_winget: bool,
    pinned: Option<String>,
    rustup_present: bool,
}

impl Ctx {
    fn log(&self, s: impl Into<String>) {
        let _ = self.tx.send(InstallEvent::Log(s.into()));
    }
    fn cmd(&self, program: &str) -> Command {
        let mut c = hidden(program);
        if let Some(p) = &self.path_env {
            c.env("PATH", p);
        }
        c
    }
}

fn run_install(items: Vec<InstallItem>, extra: ExtraDetect, tx: Sender<InstallEvent>, cancel: Arc<AtomicBool>) {
    let mut ctx = Ctx {
        tx: tx.clone(),
        cancel,
        path_env: None,
        use_winget: extra.winget.is_some(),
        pinned: extra.pinned.clone(),
        rustup_present: extra.rustup.is_some(),
    };
    ctx.log(if ctx.use_winget {
        tf!("winget bulundu ({0}). Kurulumlar winget ile yapılacak.", extra.winget.clone().unwrap_or_default())
    } else {
        tr("winget bulunamadı; resmi kurulum dosyaları doğrudan indirilecek.").to_string()
    });

    // Fixed, dependency-friendly order regardless of click order.
    let mut ordered: Vec<&InstallItem> = items.iter().collect();
    ordered.sort_by_key(|i| match i.id {
        ToolId::Git => 0,
        ToolId::Msvc => 1,
        ToolId::Dxc => 2,
        ToolId::Rust => 3,
        ToolId::CMake => 4,
        ToolId::Ninja => 5,
    });

    let mut cancelled = false;
    for it in ordered {
        if ctx.cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let _ = tx.send(InstallEvent::State(it.id, StepState::Running));
        ctx.log(format!("━━ {} ━━", it.id.label()));
        let res = match it.id {
            ToolId::Git => install_git(&ctx, it.force),
            ToolId::Msvc => install_msvc(&ctx, it.force),
            ToolId::Dxc => install_dxc(&ctx, it.force),
            ToolId::Rust => install_rust(&mut ctx, it.force),
            ToolId::CMake => install_cmake(&ctx, it.force),
            ToolId::Ninja => install_ninja(&ctx, it.force),
        };
        match res {
            Ok(()) => {
                ctx.log(tf!("✔ {0} tamam.", it.id.label()));
                let _ = tx.send(InstallEvent::State(it.id, StepState::Done));
            }
            Err(e) if e == "__CANCELLED__" => {
                ctx.log(tr("İptal edildi."));
                let _ = tx.send(InstallEvent::State(it.id, StepState::Failed(tr("iptal edildi").into())));
                cancelled = true;
                break;
            }
            Err(e) => {
                ctx.log(tf!("✖ {0} başarısız: {1}", it.id.label(), e));
                let _ = tx.send(InstallEvent::State(it.id, StepState::Failed(e)));
            }
        }
        if let Some(p) = refreshed_path() {
            ctx.path_env = Some(p.clone());
            let _ = tx.send(InstallEvent::Path(p));
        }
    }
    if cancelled {
        ctx.log(tr("Kurulum durduruldu."));
    }
    let _ = tx.send(InstallEvent::Finished);
}

fn winget_code_ok(code: i32) -> bool {
    matches!(code, 0 | 3010 | 1641 | -1978335189 | -1978335135)
}

fn winget_install(ctx: &Ctx, id: &str, force: bool, override_args: Option<&str>) -> Result<(), String> {
    let mut c = ctx.cmd("winget");
    c.args([
        "install",
        "--id",
        id,
        "-e",
        "--source",
        "winget",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--silent",
        "--disable-interactivity",
    ]);
    if force {
        c.arg("--force");
    }
    if let Some(o) = override_args {
        c.args(["--override", o]);
    }
    ctx.log(format!(
        "> winget install --id {id}{}{}",
        if force { " --force" } else { "" },
        override_args.map(|o| tf!(" --override \"{0}\"", o)).unwrap_or_default()
    ));
    let code = run_logged(ctx, c)?;
    if winget_code_ok(code) {
        if code == 3010 || code == 1641 {
            ctx.log(tr("Not: Kurulumun tamamlanması için yeniden başlatma gerekebilir."));
        }
        if code == -1978335189 || code == -1978335135 {
            ctx.log(tr("Not: paket zaten kurulu / güncel."));
        }
        Ok(())
    } else {
        Err(tf!("winget hata kodu {0} (0x{1})", code, format!("{:X}", code as u32)))
    }
}

fn install_git(ctx: &Ctx, force: bool) -> Result<(), String> {
    if ctx.use_winget {
        return winget_install(ctx, ToolId::Git.winget_id(), force, None);
    }
    ctx.log(tr("Git for Windows son sürüm bilgisi alınıyor…"));
    let resp = ureq::get("https://api.github.com/repos/git-for-windows/git/releases/latest")
        .set("User-Agent", "Larp-Launcher")
        .call()
        .map_err(|e| tf!("GitHub API hatası: {0}", e))?;
    let json: serde_json::Value = resp.into_json().map_err(|e| tf!("JSON okunamadı: {0}", e))?;
    let url = json["assets"]
        .as_array()
        .and_then(|a| {
            a.iter().find(|x| {
                let n = x["name"].as_str().unwrap_or("");
                n.starts_with("Git-") && n.ends_with("-64-bit.exe")
            })
        })
        .and_then(|x| x["browser_download_url"].as_str())
        .ok_or(tr("Git for Windows yükleyicisi bulunamadı"))?
        .to_string();
    let file = download(ctx, &url, "Git-installer.exe")?;
    run_elevated(ctx, &file, &["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES", "/NOCANCEL"])
}

fn install_msvc(ctx: &Ctx, force: bool) -> Result<(), String> {
    if ctx.use_winget {
        return winget_install(ctx, ToolId::Msvc.winget_id(), force, Some(VS_WORKLOAD_ARGS));
    }
    let file = download(ctx, "https://aka.ms/vs/17/release/vs_BuildTools.exe", "vs_BuildTools.exe")?;
    ctx.log(tr("Visual Studio Build Tools kuruluyor (birkaç GB, uzun sürebilir)…"));
    run_elevated(ctx, &file, &VS_WORKLOAD_ARGS.split(' ').collect::<Vec<_>>())
}

fn install_dxc(ctx: &Ctx, force: bool) -> Result<(), String> {
    if ctx.use_winget {
        return winget_install(ctx, ToolId::Dxc.winget_id(), force, None);
    }
    let file = download(ctx, "https://aka.ms/vs/17/release/vs_BuildTools.exe", "vs_BuildTools.exe")?;
    run_elevated(
        ctx,
        &file,
        &["--quiet", "--wait", "--norestart", "--nocache", "--add", SDK_COMPONENT],
    )
}

fn install_cmake(ctx: &Ctx, force: bool) -> Result<(), String> {
    if ctx.use_winget {
        return winget_install(ctx, ToolId::CMake.winget_id(), force, None);
    }
    let file = download(
        ctx,
        "https://github.com/Kitware/CMake/releases/download/v3.31.6/cmake-3.31.6-windows-x86_64.msi",
        "cmake-installer.msi",
    )?;
    let msiexec = PathBuf::from(r"C:\Windows\System32\msiexec.exe");
    run_elevated(ctx, &msiexec, &["/i", &file.to_string_lossy(), "/qn", "/norestart"])
}

fn install_ninja(ctx: &Ctx, force: bool) -> Result<(), String> {
    if ctx.use_winget {
        return winget_install(ctx, ToolId::Ninja.winget_id(), force, None);
    }
    let file = download(
        ctx,
        "https://github.com/ninja-build/ninja/releases/download/v1.12.1/ninja-win.zip",
        "ninja-win.zip",
    )?;
    let dest_dir = crate::builder::launcher_tools_dir();
    std::fs::create_dir_all(&dest_dir).map_err(|e| tf!("Araç klasörü oluşturulamadı: {0}", e))?;
    let f = std::fs::File::open(&file).map_err(|e| tf!("Zip açılamadı: {0}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| tf!("Zip okunamadı: {0}", e))?;
    let mut entry = ar.by_name("ninja.exe").map_err(|_| tr("Zip içinde ninja.exe yok").to_string())?;
    let dest = dest_dir.join("ninja.exe");
    let mut out = std::fs::File::create(&dest).map_err(|e| tf!("Yazma hatası: {0}", e))?;
    std::io::copy(&mut entry, &mut out).map_err(|e| tf!("Yazma hatası: {0}", e))?;
    ctx.log(tf!("ninja.exe kuruldu: {0}", dest.display()));
    Ok(())
}

fn install_rust(ctx: &mut Ctx, force: bool) -> Result<(), String> {
    if !ctx.rustup_present {
        if ctx.use_winget {
            winget_install(ctx, ToolId::Rust.winget_id(), force, None)?;
        } else {
            let file = download(ctx, "https://win.rustup.rs/x86_64", "rustup-init.exe")?;
            ctx.log("> rustup-init.exe -y --default-toolchain none --profile minimal");
            let mut c = ctx.cmd(&file.to_string_lossy());
            c.args(["-y", "--default-toolchain", "none", "--profile", "minimal"]);
            let code = run_logged(ctx, c)?;
            if code != 0 {
                return Err(tf!("rustup-init hata kodu {0}", code));
            }
        }
        // Make rustup reachable for the next commands even if PATH was not refreshed yet.
        if let Some(p) = refreshed_path() {
            ctx.path_env = Some(p.clone());
            let _ = ctx.tx.send(InstallEvent::Path(p));
        }
        ctx.rustup_present = true;
    } else if force {
        ctx.log("> rustup self update");
        let mut c = rustup_command(ctx.path_env.as_deref());
        c.args(["self", "update"]);
        match run_logged(ctx, c) {
            Ok(0) => {}
            Ok(code) => ctx.log(tf!("Not: rustup self update kod {0} döndü (devam ediliyor).", code)),
            Err(e) if e == "__CANCELLED__" => return Err(e),
            Err(e) => ctx.log(tf!("Not: rustup self update çalışmadı: {0}", e)),
        }
    }

    let tc = ctx.pinned.clone().unwrap_or_else(|| "stable".to_string());
    ctx.log(format!("> rustup toolchain install {tc} --profile minimal --target {WINDOWS_TARGET}{}", if force { " --force" } else { "" }));
    let mut c = rustup_command(ctx.path_env.as_deref());
    c.args(["toolchain", "install", &tc, "--profile", "minimal", "--target", WINDOWS_TARGET]);
    if force {
        c.arg("--force");
    }
    let code = run_logged(ctx, c)?;
    if code != 0 {
        return Err(tf!("rustup toolchain install hata kodu {0}", code));
    }

    // Ensure a default toolchain exists so plain `cargo` works.
    let has_default = rustup_command(ctx.path_env.as_deref())
        .arg("default")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !has_default {
        ctx.log(format!("> rustup default {tc}"));
        let mut c = rustup_command(ctx.path_env.as_deref());
        c.args(["default", &tc]);
        let code = run_logged(ctx, c)?;
        if code != 0 {
            return Err(tf!("rustup default hata kodu {0}", code));
        }
    }
    Ok(())
}

// ───────────────────────── process helpers ─────────────────────────

fn download(ctx: &Ctx, url: &str, name: &str) -> Result<PathBuf, String> {
    let dest = std::env::temp_dir().join(format!("larp-launcher-{name}"));
    ctx.log(tf!("İndiriliyor: {0}", url));
    let resp = ureq::get(url)
        .set("User-Agent", "Larp-Launcher")
        .call()
        .map_err(|e| tf!("İndirme hatası: {0}", e))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&dest).map_err(|e| tf!("Dosya oluşturulamadı: {0}", e))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut got: u64 = 0;
    let mut last_pct = 0u64;
    loop {
        if ctx.cancel.load(Ordering::Relaxed) {
            return Err("__CANCELLED__".into());
        }
        let n = reader.read(&mut buf).map_err(|e| tf!("İndirme kesildi: {0}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| tf!("Yazma hatası: {0}", e))?;
        got += n as u64;
        if total > 0 {
            let pct = got * 100 / total;
            if pct >= last_pct + 10 {
                last_pct = pct / 10 * 10;
                ctx.log(tf!("  %{0} ({1} MB)", pct, got / 1_048_576));
            }
        }
    }
    ctx.log(tf!("İndirildi: {0} ({1} MB)", dest.display(), got / 1_048_576));
    Ok(dest)
}

/// Runs an installer through PowerShell `Start-Process -Verb RunAs` (UAC prompt).
fn run_elevated(ctx: &Ctx, exe: &Path, args: &[&str]) -> Result<(), String> {
    let arglist = args
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "try {{ $p = Start-Process -FilePath '{}' -ArgumentList {} -Verb RunAs -Wait -PassThru; exit $p.ExitCode }} catch {{ Write-Output ('Yönetici izni verilmedi veya başlatılamadı: ' + $_.Exception.Message); exit 1223 }}",
        exe.display().to_string().replace('\'', "''"),
        arglist
    );
    ctx.log(tr("Yönetici izni (UAC) penceresi bekleniyor; kurulum arka planda ilerler…"));
    let mut c = ctx.cmd("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
    let code = run_logged(ctx, c)?;
    match code {
        0 | 3010 | 1641 => Ok(()),
        1223 => Err(tr("Yönetici izni (UAC) verilmedi").into()),
        c => Err(tf!("kurulum hata kodu {0}", c)),
    }
}

fn pump<R: Read + Send + 'static>(r: R, tx: Sender<InstallEvent>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut br = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match br.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let s = String::from_utf8_lossy(&buf).to_string();
                    let last = s.split('\r').map(|x| x.trim()).filter(|x| !x.is_empty()).last();
                    if let Some(l) = last {
                        let spinner = l.chars().count() == 1 && "-\\|/".contains(l);
                        if !spinner {
                            let _ = tx.send(InstallEvent::Log(l.to_string()));
                        }
                    }
                }
            }
        }
    })
}

fn run_logged(ctx: &Ctx, mut cmd: Command) -> Result<i32, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| tf!("Komut başlatılamadı: {0}", e))?;
    let h1 = child.stdout.take().map(|o| pump(o, ctx.tx.clone()));
    let h2 = child.stderr.take().map(|e| pump(e, ctx.tx.clone()));
    let result = loop {
        if ctx.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("__CANCELLED__".to_string());
        }
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st.code().unwrap_or(-1)),
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(e) => break Err(tf!("Süreç izleme hatası: {0}", e)),
        }
    };
    if let Some(h) = h1 {
        let _ = h.join();
    }
    if let Some(h) = h2 {
        let _ = h.join();
    }
    result
}
