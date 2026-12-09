//! A repo head's `>_` button: it opens the repo's terminal and shows a dot while a shell runs a
//! command or finished one nobody saw. Also the plate with the terminal glyph a draft row wears.

use egui::{Align2, Color32, CornerRadius, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind};
use egui::{pos2, vec2};

use super::FACE;
use super::repo_menu;
use crate::brand;
use crate::repo_terminal::Mark;

const GLYPH: &str = "\u{E47E}";
const GLYPH_SIZE: f32 = 20.0;
const BUTTON_GLYPH: f32 = 15.0;
const W: f32 = 26.0;
const H: f32 = 20.0;
const RADIUS: u8 = 6;
const GAP: f32 = 4.0;
const DOT: f32 = 7.0;
const DOT_RING: f32 = 10.0;
pub(super) const TIP: &str = "Terminal";

/// What a repo's button shows: whether its terminal is on show, and what its shells did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) on: bool,
    pub(crate) mark: Mark,
}

/// The button's place at the left of the `···` slot at the end of a head.
pub(super) fn rect(head: Rect) -> Rect {
    let more = repo_menu::more_rect(head);
    Rect::from_center_size(pos2(more.left() - GAP - W / 2.0, head.center().y), vec2(W, H))
}

pub(super) fn tip(mark: Mark) -> String {
    match mark {
        Mark::Quiet => TIP.to_owned(),
        Mark::Running => format!("{TIP}\nRunning a command"),
        Mark::Done => format!("{TIP}\nA command finished"),
        Mark::Failed => format!("{TIP}\nA command failed"),
    }
}

fn dot_ink(mark: Mark) -> Option<Color32> {
    match mark {
        Mark::Quiet => None,
        Mark::Running => Some(brand::working()),
        Mark::Done => Some(brand::done()),
        Mark::Failed => Some(brand::failed()),
    }
}

pub(super) fn button(ui: &egui::Ui, group: usize, rect: Rect, state: State) -> Response {
    let response = ui.interact(rect, Id::new(("repo-terminal", group)), Sense::click());
    let (fill, line, ink) = match (state.on, response.hovered()) {
        (true, _) => (brand::teal_nav(), brand::teal(), brand::teal_text()),
        (false, true) => (brand::item(), brand::faint(), brand::soft()),
        (false, false) => (Color32::TRANSPARENT, brand::item_line(), brand::muted()),
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(RADIUS),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        GLYPH,
        FontId::proportional(BUTTON_GLYPH),
        ink,
    );
    if let Some(dot) = dot_ink(state.mark) {
        let center = pos2(rect.right() - 1.0, rect.top() + 1.0);
        painter.circle_filled(center, DOT_RING / 2.0, brand::sidebar());
        painter.circle_filled(center, DOT / 2.0, dot);
    }
    kelp_ui::widgets::focus_ring(ui, &response, f32::from(RADIUS));
    repo_menu::note_terminal(ui.ctx(), group, rect);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The terminal glyph on a round plate, the face of a row with no agent.
pub(super) fn paint_plate(painter: &egui::Painter, face: Rect, ink: Color32) {
    painter.circle_filled(face.center(), FACE / 2.0, brand::item());
    painter.text(
        face.center(),
        Align2::CENTER_CENTER,
        GLYPH,
        FontId::proportional(GLYPH_SIZE),
        ink,
    );
}
