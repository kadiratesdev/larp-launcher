fn main() {
    println!("cargo:rerun-if-changed=assets/icon/larp-launcher.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/larp-launcher.ico");
        res.compile().expect("failed to embed Windows icon");
    }
}
