//! The tabs under the Now card and what three of them draw: Plan (Doing now and Up next), Done
//! (the finished steps newest first, then Parked) and Decisions (unconfirmed first). Links draws
//! the Links card (`link_view.rs`).

use egui::{Id, Sense, Ui, pos2, vec2};
use tidewatch_core::progress::Entry;

use crate::brand;
use crate::link_text::Text;
use crate::progress_blocks::{self as blocks, Column, Facts, calm_step, lane_heading};
use crate::progress_model::{Lane, LaneKind};
use crate::progress_sections::{
    Counts, Section, decisions_in_order, is_unconfirmed, lane, short_why, stage_chips,
};
use crate::screen_kit::{TEXT_BODY, TEXT_SECONDARY, body};
use crate::segmented;

const MIN_TEXT_W: f32 = 60.0;
const BULLET_X: f32 = 16.0;
const ROW_GAP: f32 = 8.0;

/// The tab row: one segmented control, with the orange note on Decisions. Returns the tab clicked.
pub(crate) fn tabs(
    ui: &mut Ui,
    column: Column,
    counts: &Counts,
    shown: Section,
) -> Option<Section> {
    let sections = counts.sections();
    let labels: Vec<(String, Option<String>)> =
        sections.iter().map(|section| counts.label(*section)).collect();
    let texts: Vec<&str> = labels.iter().map(|(label, _)| label.as_str()).collect();
    let notes: Vec<Option<(&str, egui::Color32)>> = labels
        .iter()
        .map(|(_, note)| note.as_deref().map(|note| (note, brand::orange())))
        .collect();
    let active = sections.iter().position(|section| *section == shown).unwrap_or(0);
    let id = Id::new("progress-sections");
    let picked = if segmented::noted_width(ui, &texts, &notes) <= column.width {
        segmented::inline_noted(ui, id, &texts, &notes, active)
    } else {
        segmented::inline_or_chips(ui, id, &texts, &[], &[], active)
    };
    picked.and_then(|index| sections.get(index).copied())
}

/// Doing now, then Up next. `spin` is the clock while the agent works, for the one spinner on the
/// Doing now heading. Returns whether it spins.
pub(crate) fn plan(
    ui: &mut Ui,
    column: Column,
    lanes: &[Lane<'_>],
    facts: Facts<'_>,
    spin: Option<f64>,
) -> bool {
    let mut spinning = false;
    let mut first = true;
    for kind in [LaneKind::Doing, LaneKind::UpNext] {
        let Some(lane) = lane(lanes, kind) else { continue };
        if !std::mem::replace(&mut first, false) {
            ui.add_space(12.0);
        }
        let chips = stage_chips(&lane.rows);
        let spin = spin.filter(|_| kind == LaneKind::Doing);
        spinning |= lane_heading(ui, column, (kind, lane.rows.len()), (spin, chips.heading));
        for (step, chip) in lane.rows.iter().zip(chips.rows) {
            calm_step(ui, column, facts, (&step.row, chip), kind == LaneKind::Doing);
        }
    }
    if first {
        quiet_line(ui, column, "No open steps");
    }
    spinning
}

/// The finished steps newest first (four, then `Show N more`), then the parked ones. Returns
/// whether the fold was clicked.
pub(crate) fn done(
    ui: &mut Ui,
    column: Column,
    lanes: &[Lane<'_>],
    facts: Facts<'_>,
    all: bool,
) -> bool {
    let mut toggled = false;
    if let Some(done) = lane(lanes, LaneKind::Done) {
        let shown = blocks::shown_count(done.rows.len(), all);
        for step in done.rows.iter().take(shown) {
            calm_step(ui, column, facts, (&step.row, None), false);
        }
        if let Some(label) = blocks::fold_label(done.rows.len(), all) {
            toggled = blocks::fold_link(ui, &label, "done-steps");
        }
    }
    if let Some(parked) = lane(lanes, LaneKind::Parked) {
        if lane(lanes, LaneKind::Done).is_some() {
            ui.add_space(12.0);
        }
        lane_heading(ui, column, (LaneKind::Parked, parked.rows.len()), (None, None));
        for step in &parked.rows {
            calm_step(ui, column, facts, (&step.row, None), false);
        }
    }
    toggled
}

/// The decisions, unconfirmed first with their reason in orange, each reason cut to one short
/// line. Returns whether the fold was clicked.
pub(crate) fn decisions(ui: &mut Ui, column: Column, list: &[&Entry], all: bool) -> bool {
    let ordered = decisions_in_order(list);
    let painter = ui.painter().clone();
    let room = (column.width - BULLET_X).max(MIN_TEXT_W);
    for (index, entry) in ordered.iter().take(blocks::shown_count(ordered.len(), all)).enumerate() {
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
    blocks::fold_label(ordered.len(), all)
        .is_some_and(|label| blocks::fold_link(ui, &label, "decisions"))
}

fn format(font: egui::FontId, ink: egui::Color32) -> egui::epaint::text::TextFormat {
    egui::epaint::text::TextFormat::simple(font, ink)
}

fn quiet_line(ui: &mut Ui, column: Column, text: &str) {
    let painter = ui.painter().clone();
    let galley = painter.layout_no_wrap(text.to_owned(), body(TEXT_SECONDARY), brand::muted());
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, 22.0), Sense::hover());
    painter.galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        brand::muted(),
    );
}
