//! What the Plan page draws under its steps: the Decisions list (unconfirmed first, a short reason,
//! the whole reason on hover). The Links card is `link_view.rs`.

use egui::{Sense, Ui, pos2, vec2};
use tidewatch_core::progress::Entry;

use crate::brand;
use crate::link_text::Text;
use crate::progress_blocks::{self as blocks, Column};
use crate::progress_sections::{decisions_in_order, is_unconfirmed, short_why};
use crate::screen_kit::{TEXT_BODY, TEXT_SECONDARY, body};

const MIN_TEXT_W: f32 = 60.0;
const BULLET_X: f32 = 16.0;
const ROW_GAP: f32 = 8.0;

/// The decisions under their label, unconfirmed first with their reason in orange, each reason cut
/// to one short line.
pub(crate) fn decisions(ui: &mut Ui, column: Column, list: &[&Entry]) {
    blocks::small_label(ui, column, "DECISIONS");
    let ordered = decisions_in_order(list);
    let painter = ui.painter().clone();
    let room = (column.width - BULLET_X).max(MIN_TEXT_W);
    for (index, entry) in ordered.iter().enumerate() {
        let why = entry.why.as_deref().map(str::trim).filter(|why| !why.is_empty());
        let unconfirmed = is_unconfirmed(why);
        let mut text = Text::new();
        text.run(entry.text.trim(), &format(body(TEXT_BODY), column.ink(brand::soft())));
        let cut = why.map(|why| {
            let (short, cut) = short_why(why);
            let ink = if unconfirmed { brand::orange() } else { brand::faint() };
            text.run(&format!("  {short}"), &format(body(TEXT_SECONDARY), column.ink(ink)));
            cut
        });
        let laid = text.wrapped(room, usize::MAX).lay_out(&painter);
        let height = laid.size().y.max(20.0) + ROW_GAP;
        let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
        painter.circle_filled(pos2(rect.left() + 5.0, rect.top() + 10.0), 2.0, brand::faint());
        let at = pos2(rect.left() + BULLET_X, rect.top() + (20.0 - laid.size().y.min(20.0)) / 2.0);
        let response =
            laid.paint_selectable(ui, ui.id().with(("decision", index)), at, brand::soft());
        if let (Some(true), Some(why)) = (cut, why) {
            response.on_hover_text(why);
        }
    }
}

fn format(font: egui::FontId, ink: egui::Color32) -> egui::epaint::text::TextFormat {
    egui::epaint::text::TextFormat::simple(font, ink)
}
