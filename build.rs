// Embeds the program icon (and version info) into open-logic.exe on Windows, so Explorer, the
// taskbar and the installer's shortcuts show it. Other systems take the icon from the .desktop
// file (Linux) or the app bundle (macOS).
fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/open-logic.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let mut res = winresource::WindowsResource::new();
        res.set_icon(&format!("{dir}/packaging/windows/open-logic.ico"));
        res.set("ProductName", "Open Logic");
        res.set("FileDescription", "Open Logic");
        // It is passed on as an include folder, and GNU windres fails if that contains a space.
        std::env::set_var("CARGO_MANIFEST_DIR", ".");
        if let Err(e) = res.compile() {
            panic!("Cannot embed the Windows icon: {e}");
        }
    }
}
