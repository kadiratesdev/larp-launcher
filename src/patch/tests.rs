use super::*;
use std::time::Duration;

const NOEXE: &str = "larp-patch-test-none.exe";

fn scratch(name: &str) -> PathBuf {
    let base = std::env::var_os("LARP_PATCH_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("t-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let f = File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, b) in entries {
        z.start_file(*n, opts).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

struct Env {
    root: PathBuf,
    bin: PathBuf,
    state: PathBuf,
}

fn env(name: &str) -> Env {
    crate::i18n::set_lang(crate::i18n::Lang::Tr);
    let root = scratch(name);
    let bin = root.join("bin");
    let state = root.join("state");
    fs::create_dir_all(bin.join("mfg")).unwrap();
    fs::create_dir_all(&state).unwrap();
    Env { root, bin, state }
}

fn fake_zip(e: &Env) -> (PathBuf, Vec<u8>, Vec<u8>) {
    let dll = bytes(1, 4096);
    let bin = bytes(2, 70_000);
    let z = e.root.join("patch.zip");
    make_zip(&z, &[("BENIOKU.txt", b"readme"), ("winmm.dll", &dll), ("siriusceviri.com.bin", &bin)]);
    (z, dll, bin)
}

fn leftovers(bin: &Path) -> Vec<String> {
    fs::read_dir(bin)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".larp-tmp"))
        .collect()
}

#[test]
fn fresh_install_copies_only_the_two_payload_files() {
    let e = env("fresh");
    let (z, dll, bin) = fake_zip(&e);
    let out = install(&Source::Zip(z), &e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert_eq!(sha_file(&e.bin.join(PATCH_DLL)).unwrap(), sha(&dll));
    assert_eq!(sha_file(&e.bin.join(PATCH_BIN)).unwrap(), sha(&bin));
    assert!(!e.bin.join("BENIOKU.txt").exists());
    assert!(leftovers(&e.bin).is_empty());
    assert!(!e.bin.join(BACKUP_DIR).exists(), "nothing to back up on a fresh install");
    assert_eq!(load_state(&e.state).installed.len(), 2);
    // unknown package => warning, but accepted
    assert!(out.lines.iter().any(|l| l.level == Level::Warn));
    assert_eq!(scan(&e.bin).kind(), Kind::Custom);
}

#[test]
fn reinstall_with_same_hash_does_nothing() {
    let e = env("idem");
    let (z, _, _) = fake_zip(&e);
    let src = Source::Zip(z);
    assert!(install(&src, &e.bin, &e.state, NOEXE).changed);
    let m1 = fs::metadata(e.bin.join(PATCH_BIN)).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let out = install(&src, &e.bin, &e.state, NOEXE);
    assert!(out.ok && !out.changed, "{:?}", out.lines);
    let m2 = fs::metadata(e.bin.join(PATCH_BIN)).unwrap().modified().unwrap();
    assert_eq!(m1, m2);
    assert!(!e.bin.join(BACKUP_DIR).exists());
}

#[test]
fn mfg_in_place_is_backed_up_then_restored_on_remove() {
    let e = env("mfg");
    let mfg = bytes(9, 6 * 1024 * 1024);
    fs::write(e.bin.join("winmm.dll"), &mfg).unwrap();
    fs::write(e.bin.join("mfg").join("winmm.dll"), &mfg).unwrap();
    let (z, dll, _) = fake_zip(&e);
    let src = Source::Zip(z);

    let out = install(&src, &e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert!(out.lines.iter().any(|l| l.level == Level::Warn && l.text.contains("MFG")), "{:?}", out.lines);
    assert_eq!(sha_file(&e.bin.join(PATCH_DLL)).unwrap(), sha(&dll));
    // backup exists and is the MFG copy
    let ts = fs::read_dir(e.bin.join(BACKUP_DIR)).unwrap().flatten().next().unwrap().path();
    assert_eq!(sha_file(&ts.join("winmm.dll")).unwrap(), sha(&mfg));
    // bin\mfg untouched
    assert_eq!(sha_file(&e.bin.join("mfg").join("winmm.dll")).unwrap(), sha(&mfg));

    let out = remove(&e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert_eq!(sha_file(&e.bin.join("winmm.dll")).unwrap(), sha(&mfg), "MFG dll restored");
    assert!(!e.bin.join(PATCH_BIN).exists());
    assert_eq!(sha_file(&e.bin.join("mfg").join("winmm.dll")).unwrap(), sha(&mfg));
    assert!(load_state(&e.state).installed.is_empty());
    assert!(leftovers(&e.bin).is_empty());
}

#[test]
fn remove_keeps_unknown_files() {
    let e = env("unknown");
    fs::write(e.bin.join("winmm.dll"), bytes(5, 3000)).unwrap();
    fs::write(e.bin.join("siriusceviri.com.bin"), bytes(6, 3000)).unwrap();
    let out = remove(&e.bin, &e.state, NOEXE);
    assert!(out.ok && !out.changed, "{:?}", out.lines);
    assert!(e.bin.join("winmm.dll").exists() && e.bin.join("siriusceviri.com.bin").exists());
}

#[test]
fn missing_payload_file_writes_nothing() {
    let e = env("missing");
    let z = e.root.join("bad.zip");
    make_zip(&z, &[("BENIOKU.txt", b"x"), ("winmm.dll", &bytes(1, 100))]);
    let out = install(&Source::Zip(z), &e.bin, &e.state, NOEXE);
    assert!(!out.ok);
    assert!(!e.bin.join(PATCH_DLL).exists() && !e.bin.join(PATCH_BIN).exists());
}

#[test]
fn zip_entries_in_subfolders_are_found_and_traversal_names_are_never_used() {
    let e = env("subdir");
    let z = e.root.join("nested.zip");
    make_zip(&z, &[("pack/winmm.dll", &bytes(1, 100)), ("pack/siriusceviri.com.bin", &bytes(2, 100)), ("../evil.txt", b"x")]);
    let out = install(&Source::Zip(z), &e.bin, &e.state, NOEXE);
    assert!(out.ok, "{:?}", out.lines);
    assert!(!e.root.join("evil.txt").exists());
    assert!(e.bin.join(PATCH_DLL).exists());
}

#[test]
fn big_unknown_dll_is_rejected_as_a_patch_source() {
    let e = env("bigdll");
    let z = e.root.join("mfg.zip");
    make_zip(&z, &[("winmm.dll", &bytes(1, 6 * 1024 * 1024)), ("siriusceviri.com.bin", &bytes(2, 100))]);
    assert!(inspect(&Source::Zip(z)).is_err());
}

#[test]
fn folder_and_loose_file_sources_work() {
    let e = env("loose");
    let d = e.root.join("pick");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("winmm.dll"), bytes(1, 100)).unwrap();
    fs::write(d.join("siriusceviri.com.bin"), bytes(2, 100)).unwrap();
    let s = Source::from_picked(&[d.clone()]).unwrap();
    assert!(matches!(s, Source::Dir(_)));
    assert!(install(&s, &e.bin, &e.state, NOEXE).ok);

    // one loose file: the sibling is found next to it
    let s = Source::from_picked(&[d.join("winmm.dll")]).unwrap();
    assert!(matches!(s, Source::Files { .. }));
    let s2 = Source::from_picked(&[d.join("winmm.dll"), d.join("siriusceviri.com.bin")]).unwrap();
    assert!(matches!(s2, Source::Files { .. }));
    assert!(Source::from_picked(&[d.join("nope.txt")]).is_err());
    assert!(Source::from_picked(&[]).is_err());
}

#[test]
fn find_zip_prefers_exact_name() {
    let e = env("findzip");
    assert!(find_zip(&e.root).is_none());
    fs::write(e.root.join("GTA6_Turkce_Yama_PC_SiriusCeviri_2026-12-01.zip"), b"x").unwrap();
    assert!(find_zip(&e.root).is_some());
    fs::write(e.root.join(OFFICIAL_ZIP_NAME), b"x").unwrap();
    assert_eq!(file_name_of(&find_zip(&e.root).unwrap()), OFFICIAL_ZIP_NAME);
}

#[test]
fn verify_uses_log_mtime_against_last_launch() {
    let e = env("verify");
    let (z, _, _) = fake_zip(&e);
    install(&Source::Zip(z), &e.bin, &e.state, NOEXE);
    // no log yet
    let v = verify(&e.bin, &e.state, "victory.exe");
    assert!(v.lines.iter().any(|l| l.text.contains("tr_yama.log")));
    // launch recorded, log older than the launch => not loaded
    fs::write(e.bin.join(LOG_NAME), b"old").unwrap();
    std::thread::sleep(Duration::from_millis(2300));
    record_launch(&e.state);
    let v = verify(&e.bin, &e.state, "victory.exe");
    assert!(!v.ok, "{:?}", v.lines);
    // log rewritten after the launch => loaded
    std::thread::sleep(Duration::from_millis(2300));
    fs::write(e.bin.join(LOG_NAME), b"new").unwrap();
    let v = verify(&e.bin, &e.state, "victory.exe");
    assert!(v.lines.iter().any(|l| l.level == Level::Ok && l.text.contains("yüklendi")), "{:?}", v.lines);
    // wrong host name is flagged
    assert!(!verify(&e.bin, &e.state, "").ok);
}

/// Needs the official zip: `LARP_PATCH_TEST_ZIP=<path> cargo test official -- --nocapture`.
#[test]
fn official_zip_end_to_end() {
    let Some(zip_path) = std::env::var_os("LARP_PATCH_TEST_ZIP").map(PathBuf::from) else {
        eprintln!("LARP_PATCH_TEST_ZIP not set, skipping");
        return;
    };
    let e = env("official");
    let src = Source::Zip(zip_path);
    let p = inspect(&src).unwrap();
    assert!(p.official(), "payload hashes should match the known package");
    assert_eq!(p.dll_sha, KNOWN_DLL_SHA);
    assert_eq!(p.bin_sha, KNOWN_BIN_SHA);

    // 1. fresh
    let out = install(&src, &e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert!(!out.lines.iter().any(|l| l.level == Level::Warn));
    assert_eq!(scan(&e.bin).kind(), Kind::Official);
    assert!(!e.bin.join("BENIOKU.txt").exists());
    // 2. idempotent
    let out = install(&src, &e.bin, &e.state, NOEXE);
    assert!(out.ok && !out.changed, "{:?}", out.lines);
    // 3. MFG in place
    let mfg = bytes(7, 15 * 1024 * 1024);
    fs::remove_file(e.bin.join(PATCH_DLL)).unwrap();
    fs::write(e.bin.join(PATCH_DLL), &mfg).unwrap();
    fs::write(e.bin.join("mfg").join("winmm.dll"), &mfg).unwrap();
    assert_eq!(scan(&e.bin).kind(), Kind::MfgInPlace);
    let out = install(&src, &e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert!(out.lines.iter().any(|l| l.level == Level::Warn && l.text.contains("MFG")));
    assert_eq!(scan(&e.bin).kind(), Kind::Official);
    // 4. remove restores MFG, deletes the data file
    let out = remove(&e.bin, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert_eq!(sha_file(&e.bin.join(PATCH_DLL)).unwrap(), sha(&mfg));
    assert!(!e.bin.join(PATCH_BIN).exists());
    assert_eq!(sha_file(&e.bin.join("mfg").join("winmm.dll")).unwrap(), sha(&mfg));
    // 5. remove with nothing of ours left is a no-op
    let out = remove(&e.bin, &e.state, NOEXE);
    assert!(out.ok, "{:?}", out.lines);
    assert_eq!(sha_file(&e.bin.join(PATCH_DLL)).unwrap(), sha(&mfg), "foreign dll must survive");
}

#[test]
fn detect_source_fix_from_main_src() {
    // Comments mention menu_choices first; the real call order is what matters.
    let with_fix = r#"
            // DLL: `menu_choices` below queries NVIDIA's API, and `nvapi64.dll`
            // `DllMain`, so `LARP_HOST_NAME` (see `host_name::apply`) has to
            let host = execute.then(host_name::apply);
            let (stream_budget, card_budget) = run::menu_choices(&exe, stream_budget, card_budget);
    "#;
    assert_eq!(fix_in_main_src(with_fix), Some(true));

    let old = r#"
            let (stream_budget, card_budget) = run::menu_choices(&exe, stream_budget, card_budget);
            let host = execute.then(host_name::apply);
    "#;
    assert_eq!(fix_in_main_src(old), Some(false));
    assert_eq!(fix_in_main_src("fn main() {}"), None);

    let e = env("srcfix");
    assert_eq!(detect_source_fix(&e.root), SourceFix::Unknown);
    let main = e.root.join("apps").join("larp").join("src");
    fs::create_dir_all(&main).unwrap();
    fs::write(main.join("main.rs"), old).unwrap();
    assert_eq!(detect_source_fix(&e.root), SourceFix::Missing);
    fs::write(main.join("main.rs"), with_fix).unwrap();
    assert_eq!(detect_source_fix(&e.root), SourceFix::Present);
}

#[test]
fn detect_source_fix_against_env_source() {
    let Some(p) = std::env::var_os("LARP_PATCH_TEST_SOURCE").map(PathBuf::from) else {
        eprintln!("LARP_PATCH_TEST_SOURCE not set, skipping");
        return;
    };
    let r = detect_source_fix(&p);
    eprintln!("detect_source_fix({}) = {:?}", p.display(), r);
}

#[test]
fn pick_and_install_auto_installs_and_sets_host_name() {
    let e = env("auto_install");
    let (z, dll, bin) = fake_zip(&e);
    let mut ui = PatchUi::new();
    ui.pick_and_install(Source::Zip(z), e.bin.clone(), NOEXE.to_string());

    let mut cfg = crate::config::LauncherConfig::default();
    cfg.launch.host_name = String::new();

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut res = PatchPollResult::default();
    while ui.busy && std::time::Instant::now() < deadline {
        let step = ui.poll(&mut cfg);
        res.config_changed |= step.config_changed;
        if step.toast.is_some() {
            res.toast = step.toast;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(!ui.busy, "auto-install should finish quickly");
    assert_eq!(sha_file(&e.bin.join(PATCH_DLL)).unwrap(), sha(&dll));
    assert_eq!(sha_file(&e.bin.join(PATCH_BIN)).unwrap(), sha(&bin));
    assert_eq!(cfg.launch.host_name, "victory.exe");
    assert!(res.config_changed);
    assert!(res.toast.as_ref().is_some_and(|(_, is_err)| !*is_err));
}

#[test]
fn fresh_install_into_a_new_mods_folder_leaves_bin_alone() {
    let e = env("mods");
    let (z, dll, data) = fake_zip(&e);
    let mods = e.root.join("mods");
    assert!(!mods.exists());
    assert!(scan(&mods).bin_dir_ok, "a not-yet-created mods\\ beside bin\\ is a valid target");
    let out = install(&Source::Zip(z), &mods, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert_eq!(sha_file(&mods.join(PATCH_DLL)).unwrap(), sha(&dll));
    assert_eq!(sha_file(&mods.join(PATCH_BIN)).unwrap(), sha(&data));
    assert!(!e.bin.join(PATCH_DLL).exists() && !e.bin.join(PATCH_BIN).exists());
    assert!(out.lines.iter().any(|l| l.text.starts_with("mods\\winmm.dll")), "{:?}", out.lines);
    let out = remove(&mods, &e.state, NOEXE);
    assert!(out.ok && out.changed, "{:?}", out.lines);
    assert!(!mods.join(PATCH_DLL).exists());
}
