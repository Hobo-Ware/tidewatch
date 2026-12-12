//! Light and depth: the one place that draws a raised surface, a soft glow, the light across the
//! window frame and the short hover and slide motion. It adds light, never a new color, and asks
//! for a repaint only while one of its own motions runs. Surfaces run from light to shade only
//! on the dark palette; on the light one every fill is flat.

use egui::epaint::{Mesh, Shadow};
use egui::{
    Color32, Context, CornerRadius, Frame, Id, InnerResponse, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::brand::{self, Mode};

const CORNER_STEPS: usize = 8;
const SKY_STEPS: usize = 48;
const SLIDE_S: f32 = 0.16;
const WASH: f32 = 0.08;

/// How far a surface stands off what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lift {
    /// A card that is part of a page.
    Card,
    /// The same card under the pointer.
    Hover,
    /// A sheet over the page: a dialog, a menu, the palette.
    Sheet,
}

pub(crate) fn shadow(lift: Lift) -> Shadow {
    let light = brand::mode() == Mode::Light;
    let (offset, blur, alpha) = match (lift, light) {
        (Lift::Card, false) => ([0, 2], 10, 70),
        (Lift::Card, true) => ([0, 2], 10, 16),
        (Lift::Hover, false) => ([0, 6], 20, 110),
        (Lift::Hover, true) => ([0, 6], 20, 30),
        (Lift::Sheet, false) => ([0, 18], 48, 150),
        (Lift::Sheet, true) => ([0, 18], 48, 48),
    };
    let ink = if light { Color32::from_rgb(27, 36, 48) } else { Color32::BLACK };
    Shadow { offset, blur, spread: 0, color: ink.gamma_multiply_u8(alpha) }
}

fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let corners = [
        (pos2(rect.left() + r, rect.top() + r), 2.0_f32),
        (pos2(rect.right() - r, rect.top() + r), 3.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 1.0),
    ];
    corners
        .into_iter()
        .flat_map(|(center, quarter)| {
            (0..=CORNER_STEPS).map(move |step| {
                let turn = quarter + step as f32 / CORNER_STEPS as f32;
                let angle = turn * std::f32::consts::FRAC_PI_2;
                center + r * vec2(angle.cos(), angle.sin())
            })
        })
        .collect()
}

/// A rounded rect that runs from `top` to `bottom`.
pub(crate) fn gradient(rect: Rect, radius: f32, top: Color32, bottom: Color32) -> Shape {
    if !rect.is_positive() {
        return Shape::Noop;
    }
    let ink =
        |at: Pos2| top.lerp_to_gamma(bottom, ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0));
    let points = outline(rect, radius);
    let count = points.len() as u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), ink(rect.center()));
    for at in points {
        mesh.colored_vertex(at, ink(at));
    }
    for index in 0..count {
        mesh.add_triangle(0, index + 1, (index + 1) % count + 1);
    }
    mesh.into()
}

/// A wash of `ink` that falls from above on the dark palette and is one flat tint on the light one.
pub(crate) fn tint(rect: Rect, radius: f32, ink: Color32, strength: f32) -> Shape {
    match brand::mode() {
        Mode::Dark => gradient(rect, radius, ink.gamma_multiply(strength), Color32::TRANSPARENT),
        Mode::Light if !rect.is_positive() => Shape::Noop,
        Mode::Light => Shape::rect_filled(rect, radius, ink.gamma_multiply(strength * 0.5)),
    }
}

/// A one point line along the top edge that fades out toward both corners.
fn rim_shape(rect: Rect, radius: f32, ink: Color32) -> Shape {
    let (left, right) = (rect.left() + radius, rect.right() - radius);
    if right <= left {
        return Shape::Noop;
    }
    let mut mesh = Mesh::default();
    for (x, color) in [
        (left, Color32::TRANSPARENT),
        (left + (right - left) * 0.3, ink),
        (right, Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(pos2(x, rect.top()), color);
        mesh.colored_vertex(pos2(x, rect.top() + 1.0), color);
    }
    for at in [0, 2] {
        mesh.add_triangle(at, at + 1, at + 2);
        mesh.add_triangle(at + 1, at + 2, at + 3);
    }
    mesh.into()
}

/// The light a raised surface catches on the dark palette, to paint right over its fill.
pub(crate) fn lit(rect: Rect, radius: f32) -> Shape {
    if brand::mode() == Mode::Light {
        return Shape::Noop;
    }
    let sheen = Color32::from_rgba_premultiplied(5, 9, 15, 9);
    Shape::Vec(vec![
        gradient(rect.shrink(1.0), radius - 1.0, sheen, Color32::TRANSPARENT),
        rim_shape(rect, radius, Color32::from_white_alpha(30)),
    ])
}

/// A raised surface: its shadow, its fill with a hairline, and the light on it.
pub(crate) fn raised(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    (fill, line): (Color32, Color32),
    lift: Lift,
) {
    let corner = CornerRadius::same(radius);
    painter.add(shadow(lift).as_shape(rect, corner));
    painter.rect(rect, corner, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    painter.add(lit(rect, f32::from(radius)));
}

/// Shows `frame` with the light of a raised surface between its fill and its content.
pub(crate) fn lit_frame<R>(
    ui: &mut Ui,
    frame: Frame,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let radius = f32::from(frame.corner_radius.nw);
    let shown = frame.show(ui, |ui| {
        let slot = ui.painter().add(Shape::Noop);
        (slot, add(ui))
    });
    let (slot, inner) = shown.inner;
    ui.painter().set(slot, lit(shown.response.rect, radius));
    InnerResponse { inner, response: shown.response }
}

/// Shows `add` with the light of a raised surface under it, for a sheet whose frame someone else
/// draws. `margin` is the room that frame keeps around the content.
pub(crate) fn lit_content<R>(
    ui: &mut Ui,
    radius: f32,
    margin: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let slot = ui.painter().add(Shape::Noop);
    let inner = add(ui);
    ui.painter().set(slot, lit(ui.min_rect().expand(margin), radius));
    inner
}

/// A soft light around `rect`, `strength` from 0 to 1.
pub(crate) fn glow_shape(rect: Rect, radius: u8, ink: Color32, strength: f32) -> Shape {
    if strength <= 0.0 {
        return Shape::Noop;
    }
    let most = if brand::mode() == Mode::Light { 0.22 } else { 0.34 };
    let shade =
        Shadow { offset: [0, 0], blur: 14, spread: 0, color: ink.gamma_multiply(most * strength) };
    shade.as_shape(rect, CornerRadius::same(radius)).into()
}

pub(crate) fn glow(painter: &Painter, rect: Rect, radius: u8, ink: Color32, strength: f32) {
    if strength > 0.0 {
        painter.add(glow_shape(rect, radius, ink, strength));
    }
}

/// A wash of a status color over a raised card, inside its line.
pub(crate) fn wash(painter: &Painter, rect: Rect, radius: u8, ink: Color32) {
    painter.add(tint(rect.shrink(1.0), f32::from(radius) - 1.0, ink, WASH));
}

/// A status light: a dot in a soft ring of its own color.
pub(crate) fn dot(painter: &Painter, center: Pos2, radius: f32, ink: Color32) {
    painter.circle_filled(center, radius * 2.1, ink.gamma_multiply(0.16));
    painter.circle_filled(center, radius, ink);
}

/// The fill of a bar, brighter toward its leading end on the dark palette.
pub(crate) fn bar(painter: &Painter, rect: Rect, ink: Color32) {
    if !rect.is_positive() {
        return;
    }
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, radius, ink);
    let inner = rect.shrink2(vec2(rect.height() / 2.0, 0.0));
    if !inner.is_positive() || brand::mode() == Mode::Light {
        return;
    }
    let bright = Color32::from_white_alpha(70);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(inner.left_top(), Color32::TRANSPARENT);
    mesh.colored_vertex(inner.left_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(inner.right_top(), bright);
    mesh.colored_vertex(inner.right_bottom(), bright);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(mesh);
}

fn pool(center: Pos2, reach: Vec2, ink: Color32) -> Shape {
    let rings = [(0.35, 0.72), (0.7, 0.22), (1.0, 0.0)];
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, ink);
    for (size, strength) in rings {
        for step in 0..SKY_STEPS {
            let angle = std::f32::consts::TAU * step as f32 / SKY_STEPS as f32;
            let at = center + size * vec2(angle.cos() * reach.x, angle.sin() * reach.y);
            mesh.colored_vertex(at, ink.gamma_multiply(strength));
        }
    }
    let steps = SKY_STEPS as u32;
    for step in 0..steps {
        let next = (step + 1) % steps;
        mesh.add_triangle(0, 1 + step, 1 + next);
        for ring in 0..rings.len() as u32 - 1 {
            let (inner, outer) = (1 + ring * steps, 1 + (ring + 1) * steps);
            mesh.add_triangle(inner + step, outer + step, outer + next);
            mesh.add_triangle(inner + step, outer + next, inner + next);
        }
    }
    mesh.into()
}

/// The light that falls over the window frame from its top left corner, on the dark palette. It is
/// placed on the window, not on `area`, so the top bar and the chat list read as one surface.
pub(crate) fn sky(painter: &Painter, window: Rect, area: Rect) {
    if brand::mode() == Mode::Light {
        return;
    }
    let strength = 0.17;
    let painter = painter.with_clip_rect(area);
    let corner = window.left_top();
    painter.add(pool(corner, vec2(520.0, 360.0), brand::teal().gamma_multiply(strength)));
    painter.add(pool(
        corner + vec2(window.width() * 0.62, -30.0),
        vec2(460.0, 110.0),
        brand::violet().gamma_multiply(strength * 0.9),
    ));
}

pub(crate) const PAGE_RADIUS: u8 = 14;

/// The page the window frame holds: the ground on one sheet, rounded where the top bar meets the
/// chat list.
pub(crate) fn page(painter: &Painter, window: Rect, area: Rect) {
    sky(painter, window, area);
    let corner = CornerRadius { nw: PAGE_RADIUS, ..CornerRadius::ZERO };
    let sheet = Rect::from_min_max(area.min, area.max + vec2(2.0, 2.0));
    painter.with_clip_rect(area).rect(
        sheet,
        corner,
        brand::ground(),
        Stroke::new(1.0, brand::sidebar_line()),
        StrokeKind::Inside,
    );
}

/// From 0 to 1 while `on` takes hold, at once when the system asks for less motion.
pub(crate) fn ease(ctx: &Context, id: Id, on: bool) -> f32 {
    if ctx.global_style().animation_time <= 0.0 {
        return f32::from(u8::from(on));
    }
    ctx.animate_bool_responsive(id, on)
}

/// `to`, reached over a moment when it changes, at once when the system asks for less motion.
pub(crate) fn slide(ctx: &Context, id: Id, to: f32) -> f32 {
    if ctx.global_style().animation_time <= 0.0 {
        return to;
    }
    ctx.animate_value_with_time(id, to, SLIDE_S)
}

/// Turns the window's short motions off while the system asks for less motion.
pub(crate) fn set_motion(ctx: &Context, allowed: bool) {
    let time = if allowed { egui::Style::default().animation_time } else { 0.0 };
    if (ctx.global_style().animation_time - time).abs() > f32::EPSILON {
        ctx.all_styles_mut(|style| style.animation_time = time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(shape: Shape) -> Mesh {
        match shape {
            Shape::Mesh(mesh) => (*mesh).clone(),
            other => panic!("a mesh was expected, got {other:?}"),
        }
    }

    const RECT: Rect = Rect { min: pos2(10.0, 20.0), max: pos2(210.0, 120.0) };

    #[test]
    fn a_gradient_stays_inside_its_rect_and_runs_from_top_to_bottom() {
        let mesh = mesh(gradient(RECT, 12.0, Color32::RED, Color32::BLUE));
        assert!(mesh.is_valid());
        for vertex in &mesh.vertices {
            assert!(RECT.expand(0.01).contains(vertex.pos), "{:?}", vertex.pos);
            if vertex.pos.y < RECT.top() + 0.01 {
                assert_eq!(vertex.color, Color32::RED);
            }
            if vertex.pos.y > RECT.bottom() - 0.01 {
                assert_eq!(vertex.color, Color32::BLUE);
            }
        }
    }

    #[test]
    fn only_the_dark_palette_paints_gradients() {
        for (mode, graded) in [(Mode::Dark, true), (Mode::Light, false)] {
            brand::set_mode(mode);
            let out = Context::default().run_ui(egui::RawInput::default(), |ui| {
                let inks = (brand::card(), brand::card_line());
                raised(ui.painter(), RECT, 12, inks, Lift::Card);
                wash(ui.painter(), RECT, 12, brand::needs());
                bar(ui.painter(), RECT, brand::teal());
            });
            brand::set_mode(Mode::Dark);
            let meshes = out.shapes.iter().filter(|drawn| match &drawn.shape {
                Shape::Mesh(_) => true,
                Shape::Vec(inner) => inner.iter().any(|shape| matches!(shape, Shape::Mesh(_))),
                _ => false,
            });
            assert_eq!(meshes.count() > 0, graded, "{mode:?}");
        }
    }

    #[test]
    fn a_rect_smaller_than_its_corners_still_draws() {
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(6.0, 4.0));
        let mesh = mesh(gradient(tiny, 40.0, Color32::RED, Color32::RED));
        assert!(mesh.vertices.iter().all(|vertex| tiny.expand(0.01).contains(vertex.pos)));
        assert!(matches!(gradient(Rect::NOTHING, 4.0, Color32::RED, Color32::RED), Shape::Noop));
    }

    #[test]
    fn the_sky_fades_to_nothing_at_its_edge() {
        let mesh = mesh(pool(pos2(0.0, 0.0), vec2(100.0, 50.0), brand::teal()));
        assert!(mesh.is_valid());
        let edge = mesh.vertices.iter().filter(|v| v.pos.to_vec2().length() > 99.0);
        assert!(edge.clone().count() > 0);
        assert!(edge.into_iter().all(|v| v.color == Color32::TRANSPARENT));
    }

    #[test]
    fn less_motion_lands_at_once_and_asks_for_no_repaint() {
        let ctx = Context::default();
        set_motion(&ctx, false);
        let mut seen = Vec::new();
        for on in [false, true] {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                let id = Id::new("a");
                seen.push((ease(ui.ctx(), id, on), slide(ui.ctx(), id, f32::from(u8::from(on)))));
            });
        }
        assert!(seen.contains(&(0.0, 0.0)));
        assert_eq!(seen.last(), Some(&(1.0, 1.0)));
        set_motion(&ctx, true);
        assert!(ctx.global_style().animation_time > 0.0);
    }
}
