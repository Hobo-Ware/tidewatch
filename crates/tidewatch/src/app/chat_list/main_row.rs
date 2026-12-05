//! A repo's main checkout as the pinned first row of its section: a terminal glyph, `main` and the
//! branch, with a teal dot while its shell runs a command. It keeps its splits; it never closes,
//! parks or moves.

use egui::{Align2, FontId, Rect, Sense, pos2, vec2};

use super::{FACE, ROW_H, face_rect, paint_lines, row_look};
use crate::brand;
use crate::commands::Command;

const GLYPH: &str = "\u{E47E}";
const GLYPH_SIZE: f32 = 20.0;
const LABEL: &str = "main";
const DOT: f32 = 8.0;
const DOT_RING: f32 = 11.0;

pub(super) fn tip(label: &str, branch: Option<&str>, running: bool) -> String {
    let keys = Command::SelectTab(0).keys();
    let mut parts = vec!["main", label];
    parts.extend(branch);
    let mut tip = format!("{} \u{b7} {keys}", parts.join(" \u{b7} "));
    if running {
        tip.push_str("\nRunning a command");
    }
    tip
}

pub(super) fn dot_center(face: Rect) -> egui::Pos2 {
    pos2(face.right() - 2.0, face.top() + 3.0)
}

/// The terminal glyph on a round plate, the face of a row with no agent.
pub(super) fn paint_glyph(painter: &egui::Painter, face: Rect, ink: egui::Color32) {
    painter.circle_filled(face.center(), FACE / 2.0, brand::item());
    painter.text(
        face.center(),
        Align2::CENTER_CENTER,
        GLYPH,
        FontId::proportional(GLYPH_SIZE),
        ink,
    );
}

/// Draws the main row and says whether it was clicked.
pub(super) fn draw(
    ui: &mut egui::Ui,
    index: usize,
    selected: bool,
    (running, tip): &(bool, String),
    branch: &str,
) -> (Rect, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let resp = ui.interact(rect, ui.id().with(("chat-main", index)), Sense::click());
    let painter = ui.painter().clone();
    row_look(&painter, rect, selected, resp.hovered(), false);
    let face = face_rect(rect);
    let ink = if selected { brand::teal_text() } else { brand::soft() };
    paint_glyph(&painter, face, ink);
    paint_lines(&painter, rect, (LABEL, branch), rect.right() - 12.0, (selected, false));
    if *running {
        let center = dot_center(face);
        painter.circle_filled(center, DOT_RING / 2.0, brand::sidebar());
        painter.circle_filled(center, DOT / 2.0, brand::teal());
    }
    let clicked = resp.on_hover_text(tip.as_str()).clicked();
    (rect, clicked)
}
