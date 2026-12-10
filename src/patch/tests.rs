use super::*;

fn scratch(name: &str) -> PathBuf {
    let base = std::env::var_os("LARP_PATCH_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("t-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

struct Env {
    root: PathBuf,
}

fn env(name: &str) -> Env {
    crate::i18n::set_lang(crate::i18n::Lang::Tr);
    let root = scratch(name);
    Env { root }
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

