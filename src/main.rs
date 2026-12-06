//! Gantry: a launcher and updater for larp on Linux / Proton.

mod app;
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
            .with_min_inner_size([920.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Gantry",
        options,
        Box::new(|cc| Ok(Box::new(app::GantryApp::new(cc, paths)))),
    )
}
