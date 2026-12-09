fn main() {
    println!("cargo:rerun-if-changed=assets/icon/larp-launcher.ico");
    #[cfg(windows)]
    {
        let license = "src/save_editor/LICENSE-OpenRage.txt";
        println!("cargo:rerun-if-changed={license}");
        let license = format!("{}/{license}", env!("CARGO_MANIFEST_DIR")).replace('\\', "/");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/larp-launcher.ico");
        res.append_rc_content(&format!(r#"OPENRAGE_LICENSE RCDATA "{license}""#));
        res.compile().expect("failed to embed Windows resources");
    }
}
