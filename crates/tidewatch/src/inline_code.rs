//! Inline code in a chat message: its words sit on a small rounded plate around the letters. The
//! text layout can only fill the whole line height, with square corners.

use std::ops::Range;

use egui::epaint::text::LayoutJob;
use egui::{Color32, CornerRadius, Galley, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::brand;

const RADIUS: u8 = 5;
const SIDE: f32 = 4.0;
const ABOVE: f32 = 0.16;

/// The characters one plate covers, and its fill.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plate {
    chars: Range<usize>,
    fill: Color32,
}

/// Takes the filled stretches out of `job`, so `shape` can draw them as plates, and makes room for
/// the sides of each plate.
pub(crate) fn take(job: &mut LayoutJob) -> Vec<Plate> {
    let LayoutJob { text, sections, .. } = job;
    let mut plates: Vec<Plate> = Vec::new();
    let mut after_plate = false;
    for section in sections.iter_mut() {
        let plate = section.format.background.a() > 0;
        if plate != after_plate {
            section.leading_space += SIDE;
        }
        after_plate = plate;
        if !plate {
            continue;
        }
        let range = section.byte_range.start.0..section.byte_range.end.0;
        let start = text[..range.start].chars().count();
        let chars = start..start + text[range].chars().count();
        let fill = std::mem::replace(&mut section.format.background, Color32::TRANSPARENT);
        match plates.last_mut() {
            Some(last) if last.chars.end == chars.start && last.fill == fill => {
                last.chars.end = chars.end;
            }
            _ => plates.push(Plate { chars, fill }),
        }
    }
    plates
}

/// Where each plate lands in `galley` drawn at `pos`: one rect per line it runs over.
fn rects(plates: &[Plate], galley: &Galley, pos: Pos2) -> Vec<(Rect, Color32)> {
    let mut found = Vec::new();
    let mut first = 0;
    for row in &galley.rows {
        let count = row.glyphs.len();
        for plate in plates {
            let from = plate.chars.start.max(first);
            let to = plate.chars.end.min(first + count);
            if from >= to {
                continue;
            }
            let glyphs = &row.glyphs[from - first..to - first];
            let (Some(left), Some(right)) = (glyphs.first(), glyphs.last()) else { continue };
            let base = row.pos.y + left.pos.y;
            let above = left.font_ascent + left.font_height * ABOVE;
            let below = left.font_height - left.font_ascent + left.font_height * ABOVE;
            let rect = Rect::from_min_max(
                pos2(row.pos.x + left.pos.x, base - above),
                pos2(row.pos.x + right.max_x(), base + below),
            );
            found.push((rect.expand2(vec2(SIDE, 0.0)).translate(pos.to_vec2()), plate.fill));
        }
        first += count + usize::from(row.ends_with_newline);
    }
    found
}

pub(crate) fn shape(plates: &[Plate], galley: &Galley, pos: Pos2) -> Shape {
    let line = Stroke::new(1.0, brand::item_line());
    rects(plates, galley, pos)
        .into_iter()
        .map(|(rect, fill)| {
            Shape::from(egui::epaint::RectShape::new(
                rect,
                CornerRadius::same(RADIUS),
                fill,
                line,
                StrokeKind::Inside,
            ))
        })
        .collect::<Vec<_>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::text::TextFormat;
    use egui::{Context, FontId, RawInput};

    const FILL: Color32 = Color32::RED;

    fn job(parts: &[(&str, bool)], width: f32) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        for (text, code) in parts {
            let mut format = TextFormat::simple(FontId::monospace(12.0), Color32::WHITE);
            if *code {
                format.background = FILL;
            }
            job.append(text, 0.0, format);
        }
        job
    }

    fn plates_of(parts: &[(&str, bool)], width: f32) -> (Vec<Plate>, Vec<Rect>, f32) {
        let ctx = Context::default();
        let mut job = job(parts, width);
        let plates = take(&mut job);
        assert!(job.sections.iter().all(|section| section.format.background.a() == 0));
        let mut found = (Vec::new(), 0.0);
        let _ = ctx.run_ui(RawInput::default(), |ui| {
            let galley = ui.painter().layout_job(job.clone());
            let advance = galley.rows[0].glyphs[0].advance_width;
            let rects = rects(&plates, &galley, Pos2::ZERO);
            found = (rects.into_iter().map(|(rect, _)| rect).collect(), advance);
        });
        (plates, found.0, found.1)
    }

    #[test]
    fn a_plate_hugs_the_code_words_and_nothing_else() {
        let (plates, rects, advance) =
            plates_of(&[("run ", false), ("né x", true), (" now", false)], 900.0);
        assert_eq!(plates, vec![Plate { chars: 4..8, fill: FILL }]);
        assert_eq!(rects.len(), 1);
        assert!((rects[0].left() - 4.0 * advance).abs() < 0.6, "{rects:?}");
        assert!((rects[0].right() - (8.0 * advance + 2.0 * SIDE)).abs() < 0.6, "{rects:?}");
    }

    #[test]
    fn code_that_wraps_gets_a_plate_on_each_line() {
        let (_, rects, _) = plates_of(&[("aaaa bbbb", true)], 40.0);
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert!(rects[1].top() > rects[0].top());
    }

    #[test]
    fn two_pieces_of_the_same_code_share_a_plate() {
        let (plates, ..) = plates_of(&[("ab", true), ("cd", true), ("\n", false)], 900.0);
        assert_eq!(plates, vec![Plate { chars: 0..4, fill: FILL }]);
    }
}
