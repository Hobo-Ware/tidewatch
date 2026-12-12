//! The new-tab form's geometry as pure functions of the rect it gets: header, pane, fields and footer.

use crate::screen_kit::Size;
use egui::{Rect, pos2, vec2};

pub(crate) const SIDE_PAD: f32 = 26.0;
pub(crate) const TOP_PAD: f32 = 8.0;
const COLUMN_MAX_W: f32 = 1100.0;
pub(crate) const HEADER_H: f32 = 46.0;
const HEADER_GAP: f32 = 18.0;
pub(crate) const COLUMN_GAP: f32 = 20.0;
const LANE_TARGET_SHARE: f32 = 0.30;
const LANE_MAX_SHARE: f32 = 0.38;
const LANE_MIN_W: f32 = 240.0;
const LANE_MAX_W: f32 = 280.0;
pub(crate) const FILTER_H: f32 = Size::Compact.height();
const LANE_LIST_GAP: f32 = 8.0;

pub(crate) const ROW_H: f32 = crate::screen_kit::FACE_LINE_H;
const ROW_GAP: f32 = 2.0;

pub(crate) const SECTION_GAP: f32 = 16.0;
pub(crate) const LABEL_H: f32 = crate::screen_kit::LABEL_H;
pub(crate) const LABEL_GAP: f32 = 6.0;
pub(crate) const FIELD_H: f32 = Size::Regular.height();
pub(crate) const PROBLEM_H: f32 = 24.0;
pub(crate) const FIELDS_GAP: f32 = 12.0;
const STACK_BELOW: f32 = 380.0;
const PAIR_STACK_BELOW: f32 = 300.0;
pub(crate) const MESSAGE_MIN_H: f32 = 72.0;
pub(crate) const MESSAGE_H: f32 = 112.0;
const LANE_MIN_ROWS: f32 = 2.0;
pub(crate) const FOOTER_H: f32 = Size::Regular.height();
const FOOTER_GAP: f32 = 12.0;
const BOTTOM_PAD: f32 = 14.0;
pub(crate) const SCROLL_GUTTER: f32 = crate::brand::SCROLL_ROOM;

pub(crate) fn form_rect(area: Rect) -> Rect {
    let width = (area.width() - 2.0 * SIDE_PAD).clamp(0.0, COLUMN_MAX_W);
    Rect::from_min_size(
        pos2(area.left() + SIDE_PAD, area.top() + TOP_PAD),
        vec2(width, (area.height() - TOP_PAD).max(0.0)),
    )
}

fn lane_width(form_w: f32) -> f32 {
    (form_w * LANE_TARGET_SHARE).clamp(LANE_MIN_W, LANE_MAX_W).min(form_w * LANE_MAX_SHARE)
}

/// The header and the body under it.
pub(crate) fn header_and_body(form: Rect) -> (Rect, Rect) {
    let top = (form.top() + HEADER_H + HEADER_GAP).min(form.bottom());
    (
        Rect::from_min_size(form.min, vec2(form.width(), HEADER_H)),
        Rect::from_min_max(pos2(form.left(), top), form.max),
    )
}

pub(crate) fn lane_parts(lane: Rect) -> (Rect, Rect) {
    let top = Rect::from_min_size(lane.min, vec2(lane.width(), FILTER_H.min(lane.height())));
    let list_top = (top.bottom() + LANE_LIST_GAP).min(lane.bottom());
    (top, Rect::from_min_max(pos2(lane.left(), list_top), lane.max))
}

/// `(top, height)` of each of `rows` rows of the lane, and the height of the list.
pub(crate) fn lane_slots(rows: usize) -> (Vec<(f32, f32)>, f32) {
    let placed: Vec<(f32, f32)> =
        (0..rows).map(|row| (row as f32 * (ROW_H + ROW_GAP), ROW_H)).collect();
    let total = placed.last().map_or(0.0, |(top, height)| top + height);
    (placed, total)
}

pub(crate) fn fields_stacked(width: f32) -> bool {
    width < STACK_BELOW
}

pub(crate) fn field_block_h() -> f32 {
    LABEL_H + LABEL_GAP + FIELD_H
}

/// The worktree name and the start branch: side by side, or the name over the branch when the
/// pane is narrow. A problem under the name adds its line.
pub(crate) fn fields_height(width: f32, problem: bool) -> f32 {
    let name = field_block_h() + if problem { 2.0 + PROBLEM_H } else { 0.0 };
    if fields_stacked(width) { name + FIELDS_GAP + field_block_h() } else { name }
}

pub(crate) fn field_rects(area: Rect, problem: bool) -> (Rect, Rect) {
    let name_h = field_block_h() + if problem { 2.0 + PROBLEM_H } else { 0.0 };
    if fields_stacked(area.width()) {
        let name = Rect::from_min_size(area.min, vec2(area.width(), name_h));
        let base = Rect::from_min_size(
            pos2(area.left(), name.bottom() + FIELDS_GAP),
            vec2(area.width(), field_block_h()),
        );
        (name, base)
    } else {
        let each = (area.width() - FIELDS_GAP) / 2.0;
        let name = Rect::from_min_size(area.min, vec2(each, name_h));
        let base = Rect::from_min_size(
            pos2(area.left() + each + FIELDS_GAP, area.top()),
            vec2(each, field_block_h()),
        );
        (name, base)
    }
}

/// Model and Effort: side by side, down to a narrower pane than the name and branch fields, so the
/// form keeps its height; one over the other below that.
pub(crate) fn pair_stacked(width: f32) -> bool {
    width < PAIR_STACK_BELOW
}

pub(crate) fn pair_height(width: f32) -> f32 {
    if pair_stacked(width) { 2.0 * field_block_h() + FIELDS_GAP } else { field_block_h() }
}

pub(crate) fn pair_rects(area: Rect) -> (Rect, Rect) {
    let block = field_block_h();
    if pair_stacked(area.width()) {
        let first = Rect::from_min_size(area.min, vec2(area.width(), block));
        let second = Rect::from_min_size(
            pos2(area.left(), first.bottom() + FIELDS_GAP),
            vec2(area.width(), block),
        );
        (first, second)
    } else {
        let each = (area.width() - FIELDS_GAP) / 2.0;
        let first = Rect::from_min_size(area.min, vec2(each, block));
        let second = Rect::from_min_size(
            pos2(area.left() + each + FIELDS_GAP, area.top()),
            vec2(each, block),
        );
        (first, second)
    }
}

/// The blocks of the pane under the message box, each as tall as it was measured, and how much the
/// message box and the fields behind Change want.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Blocks {
    pub(crate) hint: f32,
    /// The height at which the whole message shows.
    pub(crate) message: f32,
    pub(crate) permission: f32,
    pub(crate) warnings: f32,
    pub(crate) summary: f32,
    /// The least and the most height of the fields behind Change; zero while they are folded.
    pub(crate) details: (f32, f32),
}

impl Blocks {
    fn under_the_message(&self) -> f32 {
        [self.permission, self.warnings, self.summary, self.details.0]
            .into_iter()
            .filter(|height| *height > 0.0)
            .map(|height| height + SECTION_GAP)
            .sum()
    }

    fn without_the_box(&self) -> f32 {
        LABEL_H + LABEL_GAP + self.hint + self.under_the_message()
    }
}

/// The least and the most height of the fields behind Change: the fields at the right, or the
/// agents at the left when those need more.
pub(crate) fn details_heights(fields_h: f32, agents: usize) -> (f32, f32) {
    let above = LABEL_H + LABEL_GAP + FILTER_H + LANE_LIST_GAP;
    let list = lane_slots(agents).1;
    let least = fields_h.max(above + list.min(LANE_MIN_ROWS * (ROW_H + ROW_GAP)));
    (least, least.max(above + list))
}

/// The agents at the left of the fields behind Change, under their label, and the fields.
pub(crate) fn details_rects(area: Rect) -> (Rect, Rect) {
    let lane_w = lane_width(area.width());
    let lane = Rect::from_min_max(area.min, pos2(area.left() + lane_w, area.bottom()));
    let fields = Rect::from_min_max(
        pos2((lane.right() + COLUMN_GAP).min(area.right()), area.top()),
        area.max,
    );
    (lane, fields)
}

/// The width of the fields behind Change in a pane `width` wide.
pub(crate) fn details_fields_width(width: f32) -> f32 {
    details_rects(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 0.0))).1.width()
}

/// The pane under the header: the body, the footer right under it, and what the message box and the
/// fields behind Change take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pane {
    pub(crate) body: Rect,
    pub(crate) footer: Rect,
    pub(crate) content_w: f32,
    pub(crate) message_h: f32,
    pub(crate) details_h: f32,
    pub(crate) scrolls: bool,
}

/// Shares `rect` out. The message box is as tall as its text, from [`MESSAGE_H`] up to the room there
/// is, and gives room back down to its minimum; the list of agents takes what is left. When even that
/// does not fit, the body scrolls as a whole and the footer stays at the bottom.
pub(crate) fn pane(rect: Rect, measure: impl Fn(f32) -> Blocks) -> Pane {
    let footer_bottom = rect.bottom() - BOTTOM_PAD.min(rect.height());
    let footer_top = (footer_bottom - FOOTER_H).max(rect.top());
    let most = (footer_top - FOOTER_GAP - rect.top()).max(0.0);
    let blocks = measure(rect.width());
    let room = most - blocks.without_the_box();
    if room < MESSAGE_MIN_H {
        return Pane {
            body: Rect::from_min_size(rect.min, vec2(rect.width(), most)),
            footer: Rect::from_min_max(
                pos2(rect.left(), footer_top),
                pos2(rect.right(), footer_bottom),
            ),
            content_w: (rect.width() - SCROLL_GUTTER).max(0.0),
            message_h: MESSAGE_MIN_H,
            details_h: measure((rect.width() - SCROLL_GUTTER).max(0.0)).details.0,
            scrolls: true,
        };
    }
    let message_h = blocks.message.max(MESSAGE_H).min(room);
    let (least, most_details) = blocks.details;
    let details_h = (least + room - message_h).min(most_details);
    let body_h = blocks.without_the_box() + message_h + details_h - least;
    let body = Rect::from_min_size(rect.min, vec2(rect.width(), body_h));
    let footer = Rect::from_min_size(
        pos2(rect.left(), body.bottom() + FOOTER_GAP),
        vec2(rect.width(), FOOTER_H),
    );
    Pane { body, footer, content_w: rect.width(), message_h, details_h, scrolls: false }
}

#[cfg(test)]
mod tests;
