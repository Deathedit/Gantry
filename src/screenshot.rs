//! `--features screenshot`: with `GANTRY_SCREENSHOT=/path/out.png`, saves the
//! window a few seconds after start (time for the update check), then quits.
//! `GANTRY_SCREENSHOT_VIEW=settings` shows the settings page instead;
//! `GANTRY_SCREENSHOT_VIEW=play` presses Play once at start (for the tray: the
//! window closes, and the shot is taken once it has come back).

use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Shot {
    path: PathBuf,
    start: Instant,
    requested: bool,
    pub settings: bool,
    /// Press Play on the first frame.
    pub play: bool,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("GANTRY_SCREENSHOT")?.into();
        Some(Self {
            path,
            start: Instant::now(),
            requested: false,
            settings: std::env::var("GANTRY_SCREENSHOT_VIEW").is_ok_and(|v| v == "settings"),
            play: std::env::var("GANTRY_SCREENSHOT_VIEW").is_ok_and(|v| v == "play"),
        })
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(200));
        if self.requested || self.start.elapsed() < Duration::from_secs(4) {
            return;
        }
        self.requested = true;
        let path = self.path.clone();
        let ctx2 = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |image| {
                if let Err(e) = save(&path, &image) {
                    eprintln!("gantry: screenshot: {e}");
                }
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx2.request_repaint();
            }),
        ));
    }
}

fn save(path: &std::path::Path, image: &egui::ColorImage) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let [w, h] = image.resolution();
    let mut encoder = png::Encoder::new(file, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}
