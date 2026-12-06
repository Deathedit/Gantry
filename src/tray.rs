//! Gantry's tray icon, shown while the window is closed for a running game.
//! Linux: a StatusNotifierItem (KDE, most wlroots / niri bars, GNOME with the
//! AppIndicator extension). Windows: a notification-area icon.
//!
//! The icon only sends [`Event`]s; main.rs waits for them while the window
//! is closed, then opens it again.

use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Open the window again.
    Show,
    /// Quit Gantry (the game keeps running).
    Quit,
}

const TOOLTIP: &str = "Gantry: larp is running";

/// The icon is in the tray while this lives.
pub struct Tray {
    #[cfg(target_os = "linux")]
    handle: ksni::blocking::Handle<linux::GantryTray>,
    #[cfg(windows)]
    _item: tray_item::TrayItem,
}

impl Tray {
    /// Puts the icon in the tray. Fails when there is no tray to put it in.
    #[cfg(target_os = "linux")]
    pub fn new(events: Sender<Event>) -> anyhow::Result<Self> {
        use ksni::blocking::TrayMethods as _;
        let handle = linux::GantryTray {
            events,
            icon: linux::icon(),
        }
        .spawn()
        .map_err(|e| anyhow::anyhow!("no system tray: {e}"))?;
        Ok(Self { handle })
    }

    #[cfg(windows)]
    pub fn new(events: Sender<Event>) -> anyhow::Result<Self> {
        use anyhow::Context as _;
        // The exe's own icon: build.rs embeds it with the resource id 1.
        let icon = tray_item::IconSource::Resource("#1");
        let mut item = tray_item::TrayItem::new(TOOLTIP, icon).context("adding the tray icon")?;
        for (label, event) in [("Show Gantry", Event::Show), ("Quit Gantry", Event::Quit)] {
            let events = events.clone();
            item.add_menu_item(label, move || {
                let _ = events.send(event);
            })
            .context("adding the tray menu")?;
        }
        Ok(Self { _item: item })
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub fn new(_events: Sender<Event>) -> anyhow::Result<Self> {
        anyhow::bail!("no tray support on this platform")
    }
}

#[cfg(target_os = "linux")]
impl Drop for Tray {
    fn drop(&mut self) {
        self.handle.shutdown().wait();
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::mpsc::Sender;

    use super::{Event, TOOLTIP};

    pub struct GantryTray {
        pub events: Sender<Event>,
        pub icon: Vec<ksni::Icon>,
    }

    impl GantryTray {
        fn send(&self, event: Event) {
            let _ = self.events.send(event);
        }
    }

    impl ksni::Tray for GantryTray {
        fn id(&self) -> String {
            "gantry".into()
        }

        fn title(&self) -> String {
            "Gantry".into()
        }

        /// The desktop entry's icon when it is installed; the pixmap otherwise.
        fn icon_name(&self) -> String {
            "gantry".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icon.clone()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: TOOLTIP.into(),
                ..Default::default()
            }
        }

        /// A left click opens the window.
        fn activate(&mut self, _x: i32, _y: i32) {
            self.send(Event::Show);
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::StandardItem;
            vec![
                StandardItem {
                    label: "Show Gantry".into(),
                    activate: Box::new(|tray: &mut Self| tray.send(Event::Show)),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Quit Gantry".into(),
                    activate: Box::new(|tray: &mut Self| tray.send(Event::Quit)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    /// The app icon as ARGB32 (network byte order), as the spec wants.
    pub fn icon() -> Vec<ksni::Icon> {
        let png = include_bytes!("../assets/icon/gantry-256.png");
        let Ok(rgba) = eframe::icon_data::from_png_bytes(png) else {
            return Vec::new();
        };
        let data = rgba
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, a]| [a, r, g, b])
            .collect();
        vec![ksni::Icon {
            width: rgba.width as i32,
            height: rgba.height as i32,
            data,
        }]
    }
}
