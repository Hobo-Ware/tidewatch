//! Where the owner left off in a chat: when they last looked at it, the line over what came since,
//! and their last request held at the top once it has scrolled out of view.

use egui::{Align2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use jiff::tz::TimeZone;

use crate::brand;
use crate::job_model::clock_label;
use crate::light::{self, Lift};
use crate::reader_rows::Kind;
use crate::reader_view::ellipsized;
use crate::screen_kit::{TEXT_SECONDARY, TEXT_TAG, body, mono};

/// A shorter absence is a glance elsewhere, not leaving.
const MIN_AWAY_MS: i64 = 60_000;
const LINE_H: f32 = 36.0;
const LINE_GAP: f32 = 14.0;
pub(crate) const PIN_H: f32 = 34.0;
const PIN_PAD: f32 = 13.0;
const PIN_GAP: f32 = 10.0;

/// When a chat was last looked at. Looking is the chat drawn in the window that has the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastLook {
    seen_ms: Option<i64>,
    unfocused: bool,
    left_ms: Option<i64>,
}

impl LastLook {
    /// One drawn frame. `returned` says the chat was not on screen in the frame before.
    pub(crate) fn frame(&mut self, focused: bool, returned: bool, now_ms: i64) {
        if !focused {
            if !self.unfocused && !returned {
                self.seen_ms = Some(now_ms);
            }
            self.unfocused = true;
            return;
        }
        if (self.unfocused || returned)
            && let Some(seen) = self.seen_ms
            && now_ms - seen >= MIN_AWAY_MS
        {
            self.left_ms = Some(seen);
        }
        self.unfocused = false;
        self.seen_ms = Some(now_ms);
    }

    pub(crate) fn dev_left(&mut self, at_ms: i64) {
        self.left_ms = Some(at_ms);
    }

    /// The time to draw the line at, until the owner writes again. `rows` are the chat's rows.
    pub(crate) fn line<'a>(
        &self,
        mut rows: impl Iterator<Item = (&'a Kind, Option<i64>)>,
    ) -> Option<i64> {
        let left = self.left_ms?;
        let wrote = rows.any(|(kind, at)| *kind == Kind::User && at.is_some_and(|at| at > left));
        (!wrote).then_some(left)
    }
}

/// `New since you left at 09:12`, between two thin lines.
pub(crate) fn line(ui: &mut Ui, width: f32, left_ms: i64, zone: &TimeZone) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::hover());
    let painter = ui.painter();
    let words = match clock_label(left_ms, zone) {
        Some(clock) => format!("New since you left at {clock}"),
        None => "New since you left".to_owned(),
    };
    let text = painter.layout_no_wrap(words, body(TEXT_SECONDARY), brand::teal_text());
    let at = rect.center() - text.size() / 2.0;
    let stroke = Stroke::new(1.0, brand::teal().gamma_multiply(0.45));
    let mid = rect.center().y;
    for (from, to) in
        [(rect.left(), at.x - LINE_GAP), (at.x + text.size().x + LINE_GAP, rect.right())]
    {
        if to > from {
            painter.line_segment([pos2(from, mid), pos2(to, mid)], stroke);
        }
    }
    painter.galley(at, text, brand::teal_text());
}

/// The last request, held at the top of the chat. A click goes back to it.
pub(crate) fn pin(ui: &mut Ui, rect: Rect, request: &str, time: Option<&str>) -> Response {
    let response = ui.interact(rect, ui.id().with("last-request"), Sense::click());
    let fill = if response.hovered() { brand::item() } else { brand::card() };
    let painter = ui.painter();
    light::raised(painter, rect, 10, (fill, brand::card_line()), Lift::Hover);
    let mid = rect.center().y;
    let lead = painter.layout_no_wrap("You asked".to_owned(), body(TEXT_TAG), brand::muted());
    let mut x = rect.left() + PIN_PAD;
    let lead_w = lead.size().x;
    painter.galley(pos2(x, mid - lead.size().y / 2.0), lead, brand::muted());
    x += lead_w + PIN_GAP;
    let mut right = rect.right() - PIN_PAD;
    if let Some(time) = time {
        let drawn = painter.text(
            pos2(right, mid),
            Align2::RIGHT_CENTER,
            time,
            mono(TEXT_TAG),
            brand::muted(),
        );
        right = drawn.left() - PIN_GAP;
    }
    let one_line = tidewatch_core::text::squash(request);
    let text = ellipsized(painter, &one_line, body(TEXT_SECONDARY), brand::text(), right - x);
    painter.galley(pos2(x, mid - text.size().y / 2.0), text, brand::text());
    kelp_ui::widgets::focus_ring(ui, &response, 10.0);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Go back to your last request")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn coming_back_after_a_minute_marks_when_the_chat_was_last_seen() {
        let mut tab = LastLook::default();
        tab.frame(true, true, 0);
        tab.frame(true, false, 2 * MIN);
        assert_eq!(tab.left_ms, None, "idle reading is not leaving");
        tab.frame(true, true, 5 * MIN);
        assert_eq!(tab.left_ms, Some(2 * MIN), "another chat was in front");

        let mut window = LastLook::default();
        window.frame(true, true, 0);
        window.frame(false, false, 10 * MIN);
        window.frame(false, false, 12 * MIN);
        window.frame(true, false, 14 * MIN);
        assert_eq!(window.left_ms, Some(10 * MIN), "the window lost the focus at 10");
    }

    #[test]
    fn a_glance_elsewhere_and_a_first_look_mark_nothing() {
        let mut look = LastLook::default();
        look.frame(false, true, 0);
        look.frame(true, false, 5 * MIN);
        assert_eq!(look.left_ms, None);
        look.frame(true, true, 5 * MIN + 30_000);
        assert_eq!(look.left_ms, None);
    }

    #[test]
    fn the_line_goes_once_the_owner_writes() {
        let mut look = LastLook::default();
        look.dev_left(100);
        let old = (&Kind::User, Some(50));
        let answer = (&Kind::Assistant, Some(150));
        let reply = (&Kind::User, Some(200));
        assert_eq!(look.line([old, answer].into_iter()), Some(100));
        assert_eq!(look.line([old, answer, reply].into_iter()), None);
    }
}
