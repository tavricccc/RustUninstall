fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "RustUninstall")
        .set("FileDescription", "RustUninstall — Minimalist Windows Uninstaller")
        .compile()
        .expect("embed the app icon");
}
