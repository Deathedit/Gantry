//! Colours, fonts and egui style, from the "Vice sunset" design: a night
//! indigo ground, a sunset of pink, orange and gold, palm teal for "all good".

use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
use egui::{Color32, CornerRadius, FontFamily, Stroke, Vec2, style::WidgetVisuals};

pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const GROUND: Color32 = hex(0x0D0B1A);
pub const SURFACE: Color32 = hex(0x171329);
/// Card outlines.
pub const RAISED: Color32 = hex(0x2C2448);
pub const DIVIDER: Color32 = hex(0x241D3D);
/// Secondary buttons: fill and outline.
pub const BUTTON: Color32 = hex(0x241D3D);
pub const BUTTON_EDGE: Color32 = hex(0x3A3060);
pub const TEXT: Color32 = hex(0xF7F1FF);
pub const BODY: Color32 = hex(0xCFC6E6);
pub const MUTED: Color32 = hex(0x9A90B8);

/// The sunset: the Play button and the accents run pink → orange.
pub const PINK: Color32 = hex(0xFF3D8B);
pub const ORANGE: Color32 = hex(0xFF9A3C);
pub const GOLD: Color32 = hex(0xFFD25A);
/// Links and pink text on the ground (pink itself is too dark for small text).
pub const LINK: Color32 = hex(0xFF6FAE);
/// "All good": status dots, "Up to date".
pub const OK: Color32 = hex(0x2FE3C4);
pub const WARN: Color32 = hex(0xFFB547);
/// Text on the sunset gradient.
pub const ON_SUNSET: Color32 = hex(0x1A0B1F);

pub const CARD_RADIUS: u8 = 22;

// The design's typefaces, bundled (SIL Open Font License, see assets/fonts):
// Anton for headings and the Play label, Inter for text, JetBrains Mono for
// versions, paths and status values. Inter is a variable font: every weight
// the design uses is a face of its own, set through its `wght` axis, so plain
// `FontId`s (painter text) get the right weight too.
static ANTON: &[u8] = include_bytes!("../assets/fonts/Anton.ttf");
static INTER: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
static MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");

const DISPLAY: &str = "display";
const SEMIBOLD: &str = "semibold";
const BOLD: &str = "bold";

/// Anton: the wordmark, headings, the Play label. Write its text in capitals.
pub fn display() -> FontFamily {
    FontFamily::Name(DISPLAY.into())
}

/// Inter SemiBold: button labels.
pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Inter Bold: card titles and small capitals.
pub fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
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
        .insert("anton".into(), Arc::new(FontData::from_static(ANTON)));
    defs.font_data
        .insert("inter-400".into(), face(INTER, 400.0));
    defs.font_data
        .insert("inter-600".into(), face(INTER, 600.0));
    defs.font_data
        .insert("inter-700".into(), face(INTER, 700.0));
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
    defs.families
        .insert(bold(), chain(&["inter-700"], &prop_fallback));
    defs.families
        .insert(display(), chain(&["anton", "inter-700"], &prop_fallback));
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
    s.button_padding = Vec2::new(18.0, 10.0);
    s.interact_size.y = 44.0;
    s.icon_width = 18.0;
    s.icon_width_inner = 10.0;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = GROUND;
    v.window_fill = SURFACE;
    v.extreme_bg_color = GROUND;
    v.faint_bg_color = SURFACE;
    v.hyperlink_color = LINK;
    v.window_stroke = Stroke::new(1.0, RAISED);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(12);
    v.selection.bg_fill = PINK;
    v.selection.stroke = Stroke::new(1.0, TEXT);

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
    w.inactive = widget(BUTTON, BUTTON_EDGE, TEXT);
    w.hovered = widget(hex(0x2F2650), hex(0x4C3F7A), TEXT);
    w.active = widget(hex(0x3A3060), hex(0x5A4B8C), TEXT);
    w.open = widget(hex(0x3A3060), hex(0x5A4B8C), TEXT);
}

/// `a` → `b` at `t` (0..1), in sRGB: what CSS gradients do.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        ch(a.r(), b.r()),
        ch(a.g(), b.g()),
        ch(a.b(), b.b()),
        ch(a.a(), b.a()),
    )
}
