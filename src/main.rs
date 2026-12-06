//! Gantry: a launcher and updater for larp on Linux / Proton and Windows.

// A GUI app on Windows: no console window behind it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod build;
mod config;
mod envfile;
mod icons;
mod larp;
mod proton;
mod release;
#[cfg(feature = "screenshot")]
mod screenshot;
mod setup;
mod theme;
mod update;
mod version;

fn main() -> eframe::Result {
    // ureq is built without a TLS crypto provider; this is the one it uses.
    #[allow(deprecated)] // ring: no post-quantum key exchange, which GitHub does not need.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let Some(paths) = config::Paths::resolve() else {
        eprintln!("gantry: could not find the home directory");
        std::process::exit(1);
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gantry")
            .with_app_id("gantry")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([920.0, 620.0])
            .with_icon(icon()),
        ..Default::default()
    };

    eframe::run_native(
        "Gantry",
        options,
        Box::new(|cc| Ok(Box::new(app::GantryApp::new(cc, paths)))),
    )
}

/// The window icon (X11 and Windows; on Wayland the desktop entry's icon is used).
fn icon() -> std::sync::Arc<egui::IconData> {
    let png = include_bytes!("../assets/icon/gantry-256.png");
    std::sync::Arc::new(eframe::icon_data::from_png_bytes(png).unwrap_or_default())
}
