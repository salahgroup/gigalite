fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo:rerun-if-changed=packaging/icone.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|o| o == "windows") && cfg!(windows) {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("packaging/icone.ico").set("ProductName", "GigaLite").set("FileDescription", "GigaLite");
        if let Err(e) = r.compile() {
            println!("cargo:warning=icône non intégrée : {e}");
        }
    }
}
