//! Gantry: a launcher and updater for larp on Linux / Proton and Windows.

// A GUI app on Windows: no console window behind it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod art;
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
mod tray;
mod update;
mod version;

use std::cell::RefCell;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::pump_events::EventLoopExtPumpEvents as _;
use winit::platform::run_on_demand::EventLoopExtRunOnDemand as _;
use winit::window::WindowId;

fn main() -> eframe::Result {
    // ureq is built without a TLS crypto provider; this is the one it uses.
    #[allow(deprecated)] // ring: no post-quantum key exchange, which GitHub does not need.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let Some(paths) = config::Paths::resolve() else {
        eprintln!("gantry: could not find the home directory");
        std::process::exit(1);
    };

    let (tray_tx, tray_rx) = mpsc::channel();
    let mut paths = Some(paths);
    let mut kept: Option<app::GantryApp> = None;

    // The window closes into the tray while the game runs (hiding a window is
    // not possible on Wayland), and opens again from the tray or when the game
    // ends. The event loop outlives the windows; the app state is kept here,
    // out of the closed window.
    let mut event_loop = EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    loop {
        let back = RefCell::new(None);
        let mut window = eframe::create_native(
            "Gantry",
            options(),
            Box::new(|cc| {
                let app = match kept.take() {
                    Some(mut app) => {
                        app.reopen(cc);
                        app
                    }
                    None => {
                        let paths = paths.take().expect("paths are used once");
                        app::GantryApp::new(cc, paths, tray_tx.clone())
                    }
                };
                Ok(Box::new(Window {
                    app: Some(app),
                    back: &back,
                }))
            }),
            &event_loop,
        );
        event_loop.run_app_on_demand(&mut window)?;
        // Drops the app's window. On Wayland it only goes away on the event
        // loop's next pass, so give it one.
        drop(window);
        event_loop.pump_app_events(Some(Duration::ZERO), &mut Idle);

        let Some(mut app) = back.into_inner() else {
            return Ok(());
        };
        if !app.in_tray() {
            // Closed by the person: quit (a running game keeps running).
            return Ok(());
        }
        while app.game_running() {
            // Keep answering the display server while there is no window.
            event_loop.pump_app_events(Some(Duration::ZERO), &mut Idle);
            match tray_rx.recv_timeout(Duration::from_millis(250)) {
                Ok(tray::Event::Show) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(tray::Event::Quit) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        kept = Some(app);
    }
}

fn options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gantry")
            .with_app_id("gantry")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([920.0, 620.0])
            .with_icon(icon()),
        ..Default::default()
    }
}

/// The app inside one open window: eframe drops it when the window closes,
/// which hands the app back to `main` instead.
struct Window<'a> {
    app: Option<app::GantryApp>,
    back: &'a RefCell<Option<app::GantryApp>>,
}

impl eframe::App for Window<'_> {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(app) = &mut self.app {
            eframe::App::ui(app, ui, frame);
        }
    }
}

/// The event loop's handler while there is no window: nothing to do.
struct Idle;

impl ApplicationHandler<eframe::UserEvent> for Idle {
    fn resumed(&mut self, _: &ActiveEventLoop) {}
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

impl Drop for Window<'_> {
    fn drop(&mut self) {
        *self.back.borrow_mut() = self.app.take();
    }
}

/// The window icon (X11 and Windows; on Wayland the desktop entry's icon is used).
fn icon() -> std::sync::Arc<egui::IconData> {
    let png = include_bytes!("../assets/icon/gantry-256.png");
    std::sync::Arc::new(eframe::icon_data::from_png_bytes(png).unwrap_or_default())
}
