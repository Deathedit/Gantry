//! Windows: embeds the app icon and version info in gantry.exe, so Explorer
//! and the taskbar show the gantry mark. Nothing to do on other targets.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/gantry.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon/gantry.ico")
        .set("FileDescription", "Gantry: launcher and updater for larp")
        .set("ProductName", "Gantry");
    if let Err(e) = res.compile() {
        panic!("embedding the Windows icon: {e}");
    }
}
