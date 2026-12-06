//! The sunset scene behind Play and "Get larp": a gradient sky, a striped
//! sun, the sea's reflection lines and palm silhouettes, painted with egui
//! shapes and small generated textures (no image files).

use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
use egui::{
    Color32, ColorImage, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureOptions, pos2, vec2,
};

use crate::theme::{GOLD, GROUND, ORANGE, PINK, hex, mix};

/// The textures, made once per window (each window has its own context).
pub struct Art {
    sky: TextureHandle,
    sea: TextureHandle,
    sun: TextureHandle,
    /// Pink → orange, left to right: Play, Install, progress.
    sunset: TextureHandle,
    /// Pink → orange → gold: the Settings heading's bar.
    sunset_gold: TextureHandle,
}

/// Where things go in a scene, as fractions of its rect.
pub struct Scene {
    /// The horizon, from the top.
    pub horizon: f32,
    /// The sun's centre, and its diameter in points.
    pub sun: (f32, f32, f32),
    pub palms: Vec<Palm>,
}

pub struct Palm {
    /// The trunk's foot: x as a fraction of the width, y of the height.
    pub foot: (f32, f32),
    /// Height in points.
    pub height: f32,
    /// Leaning right (the left palm) or left.
    pub mirrored: bool,
}

impl Art {
    pub fn new(ctx: &egui::Context) -> Self {
        let sky = vertical(&[
            (0.0, hex(0x1A1140)),
            (0.42, hex(0x4A1A6B)),
            (0.72, hex(0xB92A7E)),
            (0.89, hex(0xFF5A6E)),
            (1.0, ORANGE),
        ]);
        let sea = vertical(&[(0.0, hex(0x2A0F3E)), (1.0, hex(0x160C2C))]);
        let opts = TextureOptions::LINEAR;
        Self {
            sky: ctx.load_texture("sunset-sky", sky, opts),
            sea: ctx.load_texture("sunset-sea", sea, opts),
            sun: ctx.load_texture("sunset-sun", sun_image(512), opts),
            sunset: ctx.load_texture("sunset-h", horizontal(&[PINK, ORANGE]), opts),
            sunset_gold: ctx.load_texture("sunset-h3", horizontal(&[PINK, ORANGE, GOLD]), opts),
        }
    }

    /// The whole scene in `rect`, with rounded corners.
    pub fn paint_scene(&self, painter: &Painter, rect: Rect, radius: u8, scene: &Scene) {
        let horizon = rect.top() + rect.height() * scene.horizon;
        let r = radius;
        let sky = Rect::from_min_max(rect.min, pos2(rect.right(), horizon));
        let sea = Rect::from_min_max(pos2(rect.left(), horizon), rect.max);
        let top = CornerRadius {
            nw: r,
            ne: r,
            sw: 0,
            se: 0,
        };
        let bottom = CornerRadius {
            nw: 0,
            ne: 0,
            sw: r,
            se: r,
        };
        painter.add(textured(sky, top, &self.sky, Color32::WHITE));

        let (sx, sy, d) = scene.sun;
        let sun = Rect::from_center_size(
            pos2(
                rect.left() + rect.width() * sx,
                rect.top() + rect.height() * sy,
            ),
            vec2(d, d),
        );
        // The sun sets: only its part above the horizon shows.
        let shown = Rect::from_min_max(sun.min, pos2(sun.right(), sun.bottom().min(horizon)));
        if shown.height() > 0.0 {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, shown.height() / d));
            painter.image(self.sun.id(), shown, uv, Color32::WHITE);
        }

        painter.add(textured(sea, bottom, &self.sea, Color32::WHITE));
        // The sun's reflection: thin pink lines across the water.
        let line = Color32::from_rgba_unmultiplied(0xFF, 0x5A, 0x8C, 56);
        let mut y = horizon + 2.0;
        while y < rect.bottom() - f32::from(radius) {
            painter.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(2.0, line),
            );
            y += 13.0;
        }

        for palm in &scene.palms {
            let foot = pos2(
                rect.left() + rect.width() * palm.foot.0,
                rect.top() + rect.height() * palm.foot.1,
            );
            paint_palm(painter, foot, palm.height, palm.mirrored);
        }
    }

    /// The pink → orange gradient in a rounded rect, tinted by `tint`
    /// (white: as is; grey: dimmed).
    pub fn sunset_rect(&self, rect: Rect, radius: u8, tint: Color32) -> Shape {
        textured(rect, CornerRadius::same(radius), &self.sunset, tint)
    }

    /// The Settings heading's bar: the gold-ended gradient cut into stripes.
    pub fn paint_stripes(&self, painter: &Painter, rect: Rect) {
        // The design: a pill-shaped bar (radius half its height) shown
        // through 18-wide dashes 6 apart, so only the outer ends are round.
        let (dash, gap) = (18.0, 6.0);
        let cap = rect.height() / 2.0;
        let mut x = rect.left();
        while x < rect.right() {
            let end = (x + dash).min(rect.right());
            if end - x < 1.0 {
                break;
            }
            let part = Rect::from_min_max(pos2(x, rect.top()), pos2(end, rect.bottom()));
            let uv = Rect::from_min_max(
                pos2((x - rect.left()) / rect.width(), 0.0),
                pos2((end - rect.left()) / rect.width(), 1.0),
            );
            let round = |r: f32| r.min(part.width()).round() as u8;
            let left = if x == rect.left() { round(cap) } else { 0 };
            let right = if end == rect.right() { round(cap) } else { 0 };
            let radius = CornerRadius {
                nw: left,
                sw: left,
                ne: right,
                se: right,
            };
            painter.add(
                RectShape::filled(part, radius, Color32::WHITE)
                    .with_texture(self.sunset_gold.id(), uv),
            );
            x += dash + gap;
        }
    }
}

/// A rounded rect filled with `texture` (which is multiplied by `tint`).
fn textured(rect: Rect, radius: CornerRadius, texture: &TextureHandle, tint: Color32) -> Shape {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    Shape::Rect(RectShape::filled(rect, radius, tint).with_texture(texture.id(), uv))
}

/// A darkening from transparent to the ground colour: `fade` gives the
/// alpha (0..1) at fractions of the way from `from` to `to`.
pub fn scrim(rect: Rect, vertical: bool, fade: &[(f32, f32)]) -> Shape {
    let mut mesh = Mesh::default();
    let color = |a: f32| {
        Color32::from_rgba_unmultiplied(GROUND.r(), GROUND.g(), GROUND.b(), (a * 255.0) as u8)
    };
    for (i, &(t, a)) in fade.iter().enumerate() {
        let (p0, p1) = if vertical {
            let y = rect.top() + rect.height() * t;
            (pos2(rect.left(), y), pos2(rect.right(), y))
        } else {
            let x = rect.left() + rect.width() * t;
            (pos2(x, rect.top()), pos2(x, rect.bottom()))
        };
        mesh.colored_vertex(p0, color(a));
        mesh.colored_vertex(p1, color(a));
        if i > 0 {
            let n = (i * 2) as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    Shape::mesh(mesh)
}

/// Colours at stops (0..1), as a 1×256 image, top to bottom.
fn vertical(stops: &[(f32, Color32)]) -> ColorImage {
    let n = 256;
    let pixels = (0..n)
        .map(|i| at_stops(stops, i as f32 / (n - 1) as f32))
        .collect();
    ColorImage::new([1, n], pixels)
}

/// Evenly spaced colours as a 256×1 image, left to right.
fn horizontal(colors: &[Color32]) -> ColorImage {
    let stops: Vec<(f32, Color32)> = colors
        .iter()
        .enumerate()
        .map(|(i, c)| (i as f32 / (colors.len() - 1) as f32, *c))
        .collect();
    let n = 256;
    let pixels = (0..n)
        .map(|i| at_stops(&stops, i as f32 / (n - 1) as f32))
        .collect();
    ColorImage::new([n, 1], pixels)
}

fn at_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let next = stops
        .iter()
        .position(|(s, _)| *s >= t)
        .unwrap_or(stops.len() - 1);
    if next == 0 {
        return stops[0].1;
    }
    let (s0, c0) = stops[next - 1];
    let (s1, c1) = stops[next];
    mix(c0, c1, (t - s0) / (s1 - s0).max(f32::EPSILON))
}

/// The retro sun: gold at the top to pink at the bottom, with transparent
/// bands across its lower half.
fn sun_image(n: usize) -> ColorImage {
    let stops = [(0.0, hex(0xFFE27A)), (0.45, hex(0xFFB347)), (1.0, PINK)];
    let bands = [(0.52, 0.56), (0.64, 0.69), (0.75, 0.81), (0.86, 0.93)];
    let r = n as f32 / 2.0;
    let mut pixels = Vec::with_capacity(n * n);
    for y in 0..n {
        let t = (y as f32 + 0.5) / n as f32;
        let color = at_stops(&stops, t);
        // How far into the nearest band, in pixels (negative: outside it).
        let band = bands
            .iter()
            .map(|&(a, b)| ((t - a).min(b - t)) * n as f32)
            .fold(f32::NEG_INFINITY, f32::max);
        let band_alpha = (band + 0.5).clamp(0.0, 1.0);
        for x in 0..n {
            let dx = x as f32 + 0.5 - r;
            let dy = y as f32 + 0.5 - r;
            let edge = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let a = edge * (1.0 - band_alpha);
            pixels.push(Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                (a * 255.0) as u8,
            ));
        }
    }
    ColorImage::new([n, n], pixels)
}

const PALM_INK: Color32 = hex(0x14081F);

/// The design's palm, in a 200×320 box: a trunk (a cubic curve) and five
/// fronds, each the lens between two quadratic curves.
const TRUNK: [(f32, f32); 4] = [(96.0, 320.0), (92.0, 250.0), (84.0, 190.0), (104.0, 118.0)];
const FRONDS: [[(f32, f32); 5]; 5] = [
    [
        (104.0, 118.0),
        (58.0, 82.0),
        (6.0, 104.0),
        (60.0, 92.0),
        (104.0, 124.0),
    ],
    [
        (104.0, 118.0),
        (70.0, 60.0),
        (28.0, 44.0),
        (76.0, 66.0),
        (106.0, 122.0),
    ],
    [
        (104.0, 118.0),
        (128.0, 52.0),
        (176.0, 40.0),
        (130.0, 70.0),
        (108.0, 122.0),
    ],
    [
        (104.0, 118.0),
        (156.0, 84.0),
        (198.0, 108.0),
        (150.0, 96.0),
        (106.0, 126.0),
    ],
    [
        (104.0, 118.0),
        (108.0, 70.0),
        (96.0, 20.0),
        (118.0, 66.0),
        (110.0, 120.0),
    ],
];

fn paint_palm(painter: &Painter, foot: Pos2, height: f32, mirrored: bool) {
    let s = height / 320.0;
    // The box's (96, 320) is the foot.
    let at = |(x, y): (f32, f32)| {
        let x = if mirrored { 200.0 - x } else { x };
        let fx = if mirrored { 104.0 } else { 96.0 };
        pos2(foot.x + (x - fx) * s, foot.y + (y - 320.0) * s)
    };
    let trunk: Vec<Pos2> = (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            let [p0, p1, p2, p3] = TRUNK.map(at);
            let u = 1.0 - t;
            (p0.to_vec2() * u * u * u
                + p1.to_vec2() * 3.0 * u * u * t
                + p2.to_vec2() * 3.0 * u * t * t
                + p3.to_vec2() * t * t * t)
                .to_pos2()
        })
        .collect();
    painter.add(Shape::line(trunk, Stroke::new(9.0 * s, PALM_INK)));

    for frond in FRONDS {
        let [start, c1, tip, c2, back] = frond.map(at);
        let quad = |a: Pos2, c: Pos2, b: Pos2, t: f32| {
            let u = 1.0 - t;
            (a.to_vec2() * u * u + c.to_vec2() * 2.0 * u * t + b.to_vec2() * t * t).to_pos2()
        };
        let mut mesh = Mesh::default();
        let steps = 16;
        let mut edges = (Vec::new(), Vec::new());
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            // Both edges from the stem to the tip.
            let upper = quad(start, c1, tip, t);
            let lower = quad(back, c2, tip, t);
            edges.0.push(upper);
            edges.1.push(lower);
            mesh.vertices.push(Vertex {
                pos: upper,
                uv: WHITE_UV,
                color: PALM_INK,
            });
            mesh.vertices.push(Vertex {
                pos: lower,
                uv: WHITE_UV,
                color: PALM_INK,
            });
            if i > 0 {
                let n = (i * 2) as u32;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n + 1, n);
            }
        }
        painter.add(Shape::mesh(mesh));
        // The mesh has hard edges; these strokes smooth them.
        let edge = Stroke::new((1.4 * s).max(1.0), PALM_INK);
        painter.add(Shape::line(edges.0, edge));
        painter.add(Shape::line(edges.1, edge));
    }
}
