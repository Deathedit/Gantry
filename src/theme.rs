//! Colours and egui style, from the Gantry design (dark ground, one lime accent).

use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
use egui::{Color32, CornerRadius, FontFamily, Stroke, Vec2, style::WidgetVisuals};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const GROUND: Color32 = hex(0x0F1012);
pub const SURFACE: Color32 = hex(0x17181B);
pub const RAISED: Color32 = hex(0x2C2F35);
pub const DIVIDER: Color32 = hex(0x23252A);
pub const TEXT: Color32 = hex(0xECEDEE);
pub const BODY: Color32 = hex(0xC9CBD0);
pub const MUTED: Color32 = hex(0x9A9DA4);
pub const ACCENT: Color32 = hex(0xC8F031);
pub const ON_ACCENT: Color32 = hex(0x0F1012);
pub const WARN: Color32 = hex(0xF2B84B);

pub const CARD_RADIUS: u8 = 16;

// The design's typefaces, bundled (SIL Open Font License, see assets/fonts):
// Inter for text, Space Grotesk for headings, JetBrains Mono for versions,
// paths and status values. One variable font file each; every weight the
// design uses is a face of its own, set through its `wght` axis, so plain
// `FontId`s (painter text) get the right weight too.
static INTER: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
static GROTESK: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk.ttf");
static MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");

const DISPLAY: &str = "display";
const SEMIBOLD: &str = "semibold";

/// Space Grotesk Bold: the wordmark, headings, the Play label.
pub fn display() -> FontFamily {
    FontFamily::Name(DISPLAY.into())
}

/// Inter SemiBold: button labels and small headings.
pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

fn fonts() -> FontDefinitions {
    let face = |bytes: &'static [u8], weight: f32| {
        Arc::new(FontData::from_static(bytes).tweak(FontTweak {
            coords: VariationCoords::new([("wght", weight)]),
            ..Default::default()
        }))
    };
    // egui's own fonts stay at the end of each family for glyphs ours lack.
    let mut defs = FontDefinitions::default();
    let fallback = |defs: &FontDefinitions, family: &FontFamily| {
        defs.families.get(family).cloned().unwrap_or_default()
    };
    let prop_fallback = fallback(&defs, &FontFamily::Proportional);
    let mono_fallback = fallback(&defs, &FontFamily::Monospace);

    defs.font_data
        .insert("inter-400".into(), face(INTER, 400.0));
    defs.font_data
        .insert("inter-600".into(), face(INTER, 600.0));
    defs.font_data
        .insert("grotesk-700".into(), face(GROTESK, 700.0));
    defs.font_data.insert("mono-400".into(), face(MONO, 400.0));

    let chain = |first: &[&str], rest: &[String]| {
        first
            .iter()
            .map(|s| (*s).to_owned())
            .chain(rest.iter().cloned())
            .collect::<Vec<_>>()
    };
    defs.families.insert(
        FontFamily::Proportional,
        chain(&["inter-400"], &prop_fallback),
    );
    defs.families
        .insert(FontFamily::Monospace, chain(&["mono-400"], &mono_fallback));
    defs.families
        .insert(semibold(), chain(&["inter-600"], &prop_fallback));
    defs.families.insert(
        display(),
        chain(&["grotesk-700", "inter-600"], &prop_fallback),
    );
    defs
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, apply);
}

fn apply(style: &mut egui::Style) {
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(12.0, 8.0);
    s.button_padding = Vec2::new(16.0, 8.0);
    s.interact_size.y = 36.0;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = GROUND;
    v.window_fill = SURFACE;
    v.extreme_bg_color = GROUND;
    v.faint_bg_color = SURFACE;
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, RAISED);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, ON_ACCENT);

    let widget = |bg: Color32, outline: Color32, fg: Color32| WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: bg,
        bg_stroke: Stroke::new(1.0, outline),
        corner_radius: CornerRadius::same(12),
        fg_stroke: Stroke::new(1.0, fg),
        expansion: 0.0,
    };
    let w = &mut v.widgets;
    w.noninteractive = widget(GROUND, DIVIDER, TEXT);
    w.inactive = widget(SURFACE, RAISED, TEXT);
    w.hovered = widget(hex(0x202227), hex(0x3A3D44), TEXT);
    w.active = widget(RAISED, hex(0x3A3D44), TEXT);
    w.open = widget(RAISED, hex(0x3A3D44), TEXT);
}
