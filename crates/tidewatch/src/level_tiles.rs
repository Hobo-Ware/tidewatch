//! The permission levels as tiles: each level's name and one sentence of what it allows.

use std::sync::Arc;

use egui::{Color32, CursorIcon, Galley, Id, Rect, Sense, Ui, vec2};
use tidewatch_core::agents::Level;

use crate::brand;
use crate::light::{self, Lift};
use crate::new_tab::level_hint;
use crate::screen_kit::{TEXT_BODY, TEXT_TAG, body, heading};

const RADIUS: u8 = 10;
const COUNT: usize = Level::ALL.len();
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 8.0;
const LINE_GAP: f32 = 3.0;
const GAP: f32 = 8.0;
const MIN_W: f32 = 104.0;

pub(crate) struct Out {
    pub(crate) clicked: Option<Level>,
    pub(crate) tiles: [Rect; COUNT],
}

/// Five in a row, else three and two, else two to a row, else one: never a lone tile beside a gap
/// while a fuller split fits.
fn per_row(width: f32) -> usize {
    [COUNT, 3, 2].into_iter().find(|count| tile_width(width, *count) >= MIN_W).unwrap_or(1)
}

fn tile_width(width: f32, per_row: usize) -> f32 {
    (width - GAP * (per_row - 1) as f32) / per_row as f32
}

/// Where each tile goes for tiles `tile_h` tall; a short last row fills the width.
fn slots(width: f32, tile_h: f32) -> [Rect; COUNT] {
    let per_row = per_row(width);
    std::array::from_fn(|index| {
        let (row, column) = (index / per_row, index % per_row);
        let in_row = per_row.min(COUNT - row * per_row);
        let tile_w = tile_width(width, in_row);
        Rect::from_min_size(
            egui::pos2(column as f32 * (tile_w + GAP), row as f32 * (tile_h + GAP)),
            vec2(tile_w, tile_h),
        )
    })
}

fn texts(ui: &Ui, level: Level, width: f32, inks: (Color32, Color32)) -> [Arc<Galley>; 2] {
    let room = (width - 2.0 * PAD_X).max(1.0);
    let painter = ui.painter();
    [
        painter.layout(level.label().to_owned(), heading(TEXT_BODY), inks.0, room),
        painter.layout(level_hint(level).to_owned(), body(TEXT_TAG), inks.1, room),
    ]
}

fn tile_height(ui: &Ui, width: f32) -> f32 {
    let slots = slots(width, 0.0);
    Level::ALL
        .into_iter()
        .zip(slots)
        .map(|(level, slot)| {
            let [name, hint] = texts(ui, level, slot.width(), (brand::text(), brand::muted()));
            name.size().y + LINE_GAP + hint.size().y + 2.0 * PAD_Y
        })
        .fold(0.0, f32::max)
        .ceil()
}

pub(crate) fn height(ui: &Ui, width: f32) -> f32 {
    slots(width, tile_height(ui, width)).last().map_or(0.0, Rect::bottom)
}

/// Draws the tiles over the width of `ui`. A level with a `refused` reason is dimmed and says it on
/// hover; it still reports its click, so the caller can show the reason. The active one says `active_tip`.
pub(crate) fn show(
    ui: &mut Ui,
    id: Id,
    active: Level,
    refused: &[Option<String>; COUNT],
    active_tip: &str,
) -> Out {
    let width = ui.available_width();
    let slots = slots(width, tile_height(ui, width));
    let bottom = slots.last().map_or(0.0, Rect::bottom);
    let (area, _) = ui.allocate_exact_size(vec2(width, bottom), Sense::hover());
    let tiles = slots.map(|slot| slot.translate(area.min.to_vec2()));
    let mut clicked = None;
    for (index, level) in Level::ALL.into_iter().enumerate() {
        let rect = tiles[index];
        let response = ui.interact(rect, id.with(index), Sense::click());
        let on = level == active;
        let reason = refused[index].as_deref();
        let tone = (level == Level::Yolo).then(brand::red);
        let name_ink = match (on, reason.is_some(), response.hovered()) {
            (true, _, _) => tone.unwrap_or(brand::teal_text()),
            (false, true, _) => brand::faint(),
            (false, false, _) => tone.unwrap_or(brand::text()),
        };
        let hint_ink = if reason.is_some() {
            brand::faint()
        } else if on || response.hovered() {
            brand::soft()
        } else {
            brand::muted()
        };
        let warm = light::ease(ui.ctx(), response.id.with("warm"), response.hovered() && !on);
        let lit = light::ease(ui.ctx(), response.id.with("lit"), on);
        let ink = tone.unwrap_or_else(brand::teal);
        let rest = brand::segment_line().lerp_to_gamma(brand::field_line(), warm);
        light::glow(ui.painter(), rect, RADIUS, ink, lit * 0.6);
        light::raised(
            ui.painter(),
            rect,
            RADIUS,
            (brand::card(), rest.lerp_to_gamma(ink, lit)),
            if warm > 0.5 { Lift::Hover } else { Lift::Card },
        );
        if lit > 0.0 {
            let inside = rect.shrink(1.0);
            let light = light::tint(inside, f32::from(RADIUS) - 1.0, ink, 0.12 * lit);
            ui.painter().add(light);
        }
        let [name, hint] = texts(ui, level, rect.width(), (name_ink, hint_ink));
        let at = rect.min + vec2(PAD_X, PAD_Y);
        let below = at + vec2(0.0, name.size().y + LINE_GAP);
        ui.painter().galley(at, name, name_ink);
        ui.painter().galley(below, hint, hint_ink);
        let response = match reason {
            Some(reason) => response.on_hover_text(reason).on_hover_cursor(CursorIcon::NotAllowed),
            None if !on || active_tip.is_empty() => {
                response.on_hover_cursor(CursorIcon::PointingHand)
            }
            None => response.on_hover_text(active_tip).on_hover_cursor(CursorIcon::PointingHand),
        };
        if response.clicked() && !on {
            clicked = Some(level);
        }
    }
    Out { clicked, tiles }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiles_share_a_row_until_they_are_too_narrow_and_a_short_row_fills_the_width() {
        for (width, per) in [(700.0, 5), (552.0, 5), (551.0, 3), (328.0, 3), (300.0, 2), (180.0, 1)]
        {
            assert_eq!(per_row(width), per, "{width}");
            let slots = slots(width, 60.0);
            for (index, slot) in slots.iter().enumerate() {
                assert!(slot.left() >= 0.0 && slot.right() <= width + 0.01, "{width}: {slot:?}");
                for other in &slots[index + 1..] {
                    assert!(!slot.intersects(*other), "{width}: {slot:?} meets {other:?}");
                }
            }
            assert!((slots[COUNT - 1].right() - width).abs() < 0.01, "{width}");
        }
    }

    #[test]
    fn every_sentence_is_whole_inside_its_tile() {
        let ctx = crate::fonts::test_context();
        for width in [160.0, 330.0, 560.0, 900.0] {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                let tile_h = tile_height(ui, width);
                for (level, slot) in Level::ALL.into_iter().zip(slots(width, tile_h)) {
                    let inks = (brand::text(), brand::muted());
                    let [name, hint] = texts(ui, level, slot.width(), inks);
                    assert!(!hint.elided && !name.elided);
                    let needed = 2.0 * PAD_Y + name.size().y + LINE_GAP + hint.size().y;
                    assert!(needed <= tile_h, "{width} {level:?}");
                    assert!(hint.size().x <= slot.width() - 2.0 * PAD_X + 0.5);
                }
            });
        }
    }
}
