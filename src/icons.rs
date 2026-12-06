//! Icons drawn as shapes: egui's bundled fonts have no ✔ ▶ ⚙ ↻ glyphs, so
//! text icons render as empty boxes.

use std::f32::consts::TAU;

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Check,
    Gear,
    Refresh,
    Close,
}

/// Draws `icon` to fill `rect` (a square works best).
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0;
    let stroke = Stroke::new((r * 0.2).max(1.6), color);
    match icon {
        Icon::Play => {
            let points = vec![
                pos2(c.x - r * 0.55, c.y - r * 0.8),
                pos2(c.x + r * 0.8, c.y),
                pos2(c.x - r * 0.55, c.y + r * 0.8),
            ];
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Check => {
            let points = vec![
                pos2(c.x - r * 0.75, c.y + r * 0.05),
                pos2(c.x - r * 0.2, c.y + r * 0.6),
                pos2(c.x + r * 0.8, c.y - r * 0.55),
            ];
            painter.add(Shape::line(points, stroke));
        }
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment([c + d * r * 0.55, c + d * r * 0.95], stroke);
            }
            painter.circle_stroke(c, r * 0.55, stroke);
            painter.circle_filled(c, r * 0.18, color);
        }
        Icon::Refresh => {
            // A 300° arc with an arrowhead at its end.
            let n = 24;
            let start = -TAU * 0.15;
            let sweep = TAU * 0.82;
            let radius = r * 0.7;
            let at = |t: f32| {
                let a = start + sweep * t;
                c + vec2(a.cos(), a.sin()) * radius
            };
            let points: Vec<Pos2> = (0..=n).map(|i| at(i as f32 / n as f32)).collect();
            painter.add(Shape::line(points, stroke));
            let end = at(1.0);
            let a = start + sweep;
            let tangent = vec2(-a.sin(), a.cos());
            let normal = vec2(a.cos(), a.sin());
            let size = r * 0.45;
            let head = vec![
                end + tangent * size,
                end + normal * size * 0.8,
                end - normal * size * 0.8,
            ];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        Icon::Close => {
            let d = r * 0.6;
            painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
            painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
        }
    }
}

/// A square button showing only an icon, styled like egui's buttons.
pub fn icon_button(ui: &mut Ui, icon: Icon, side: f32, framed: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        if framed || response.hovered() {
            ui.painter().rect(
                rect,
                visuals.corner_radius,
                visuals.weak_bg_fill,
                visuals.bg_stroke,
                StrokeKind::Inside,
            );
        }
        let glyph = Rect::from_center_size(rect.center(), Vec2::splat(side * 0.4));
        paint(ui.painter(), glyph, icon, visuals.fg_stroke.color);
    }
    response
}

/// An icon followed by text, as one frameless clickable item.
pub fn icon_link(ui: &mut Ui, icon: Icon, text: &str, color: Color32) -> Response {
    let font = FontId::new(14.0, crate::theme::semibold());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    let icon_side = 14.0;
    let gap = 8.0;
    let size = vec2(icon_side + gap + galley.size().x, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if !ui.is_enabled() {
            color.gamma_multiply(0.4)
        } else if response.hovered() {
            crate::theme::ACCENT
        } else {
            color
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + icon_side / 2.0, rect.center().y),
            Vec2::splat(icon_side),
        );
        paint(ui.painter(), icon_rect, icon, color);
        ui.painter().text(
            pos2(rect.left() + icon_side + gap, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            font,
            color,
        );
    }
    response
}

/// The big Play button: accent fill, a drawn triangle and a label.
pub fn play_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let size = vec2(170.0, 60.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let mut fill = crate::theme::ACCENT;
        if !enabled {
            fill = fill.gamma_multiply(0.35);
        } else if response.hovered() {
            fill = Color32::from_rgb(0xD8, 0xFF, 0x5A);
        }
        let ink = crate::theme::ON_ACCENT;
        ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
        let font = FontId::new(20.0, crate::theme::display());
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font.clone(), ink);
        let icon_side = 16.0;
        let gap = 12.0;
        let total = icon_side + gap + galley.size().x;
        let left = rect.center().x - total / 2.0;
        let icon_rect = Rect::from_center_size(
            pos2(left + icon_side / 2.0, rect.center().y),
            Vec2::splat(icon_side),
        );
        paint(ui.painter(), icon_rect, Icon::Play, ink);
        ui.painter().text(
            pos2(left + icon_side + gap, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            ink,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}
