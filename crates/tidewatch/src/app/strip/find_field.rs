//! The Find an agent field at the top-left of the strip, over the chat list: it looks like a
//! search box with the palette chord as New agent's key cap, and a click opens the palette. It
//! takes no typing; the palette does.

use egui::{Align2, CornerRadius, FontId, Response, Sense, Stroke, StrokeKind, pos2, vec2};
use stdusk_egui::ui::icons;

use crate::brand;
use crate::screen_kit::{Size, TEXT_SECONDARY, body, paint_button_cap};

pub(super) const LABEL: &str = "Find an agent";
pub(super) const TIP: &str = "Search every agent of every repo by name, branch or status";
const SIZE: Size = Size::Regular;
const GLYPH_PX: f32 = 14.0;
const GLYPH_GAP: f32 = 8.0;

pub(super) fn show(ui: &mut egui::Ui, width: f32, keys: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, SIZE.height()), Sense::click());
    let hot = response.hovered() || response.is_pointer_button_down_on();
    let (fill, line, ink) = if hot {
        (brand::button(), brand::faint(), brand::soft())
    } else {
        (egui::Color32::TRANSPARENT, brand::field_line(), brand::muted())
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(SIZE.radius()),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let mid = rect.center().y;
    let glyph_x = rect.left() + SIZE.pad();
    painter.text(
        pos2(glyph_x, mid),
        Align2::LEFT_CENTER,
        icons::MAGNIFYING_GLASS,
        FontId::proportional(GLYPH_PX),
        ink,
    );
    let cap_left = paint_button_cap(painter, rect.right() - SIZE.pad(), mid, keys);
    let text_left = glyph_x + GLYPH_PX + GLYPH_GAP;
    let text = crate::reader_view::ellipsized(
        painter,
        LABEL,
        body(TEXT_SECONDARY),
        ink,
        cap_left - GLYPH_GAP - text_left,
    );
    painter.galley(pos2(text_left, mid - text.size().y / 2.0), text, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(TIP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::painted_text_rects;
    use egui::{Event, PointerButton, RawInput, Rect};

    const KEYS: &str = "Cmd+K";

    struct Strip {
        ctx: egui::Context,
        field: Rect,
        clicked: bool,
        texts: Vec<(String, Rect)>,
    }

    impl Strip {
        fn new() -> Self {
            let mut strip = Self {
                ctx: crate::fonts::test_context(),
                field: Rect::NOTHING,
                clicked: false,
                texts: Vec::new(),
            };
            strip.frame(vec![]);
            strip
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 48.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let output = ctx.run_ui(raw, |ui| {
                ui.horizontal(|ui| {
                    let resp = show(ui, 228.0, KEYS);
                    self.field = resp.rect;
                    self.clicked |= resp.clicked();
                });
            });
            self.texts.clear();
            for clipped in &output.shapes {
                painted_text_rects(&clipped.shape, &mut self.texts);
            }
        }

        fn text(&self, label: &str) -> Option<Rect> {
            self.texts.iter().find(|(text, _)| text == label).map(|(_, rect)| *rect)
        }
    }

    #[test]
    fn the_field_reads_find_an_agent_with_the_palette_chord_as_a_cap_at_its_right() {
        let strip = Strip::new();
        assert_eq!(strip.field.size(), vec2(228.0, SIZE.height()));
        let label = strip.text(LABEL).expect("the words");
        let cap = strip.text(KEYS).expect("the key cap");
        assert!(strip.field.contains_rect(label) && strip.field.contains_rect(cap));
        assert!(cap.left() > label.right(), "{label:?} {cap:?}");
        assert!(
            strip.field.right() - cap.right() <= SIZE.pad() + 8.0,
            "the cap ends at the right edge"
        );
    }

    #[test]
    fn a_click_on_the_field_asks_for_the_palette() {
        let mut strip = Strip::new();
        let at = strip.field.center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        strip.frame(vec![Event::PointerMoved(at)]);
        assert!(!strip.clicked);
        strip.frame(vec![button(true)]);
        strip.frame(vec![button(false)]);
        assert!(strip.clicked);
    }
}
