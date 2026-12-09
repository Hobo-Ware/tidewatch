//! The Progress panel's blocks under the title: the status line's parts, the steps (by stage for
//! an older ledger; one flat list for a typed report) with each step's tag, and the Decisions, Not
//! verified and Verified lists.

use egui::epaint::text::TextFormat;
use egui::{Color32, CornerRadius, FontId, Rect, Sense, Ui, pos2, vec2};
use tidewatch_core::civil_date::Date;
use tidewatch_core::panel_state::{CheckSeen, MarkSeen};
use tidewatch_core::progress::{Entry, Mark};

use crate::brand;
use crate::link_text::Text;
use crate::panel_blocks::{self, Blocks, Proof, QUIET_PREFIX};
use crate::progress_model::{ItemRow, Now, StageRows, StepTag, Tag, TagTone, step_tag};
use crate::progress_ring::paint_mark;
use crate::progress_sections::{Ink, flat_look};
use crate::progress_view::flow;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, TagFill, body, heading, paint_tag, tag_width,
};

pub(crate) const MARK_W: f32 = 18.0;
const TEXT_X: f32 = MARK_W + 12.0;
const MIN_TEXT_W: f32 = 60.0;
const ROW_GAP: f32 = 10.0;
const LABEL_H: f32 = 22.0;
const SMALL_LABEL_H: f32 = 18.0;
const TAG_CHARS: usize = 28;
const TAG_PAD: f32 = 7.0;
const TAG_GAP: f32 = 10.0;
const MIN_BESIDE: f32 = 96.0;
const STAGE_CHARS: usize = 16;
const CHIP_GAP: f32 = 8.0;
const META_GAP: f32 = 4.0;

/// How a block draws: its column, whether labels stack over values, and whether it holds a report
/// from the last turn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Column {
    pub(crate) width: f32,
    pub(crate) stack: bool,
    pub(crate) dim: bool,
}

impl Column {
    pub(crate) fn ink(self, ink: Color32) -> Color32 {
        if self.dim { ink.gamma_multiply(0.6) } else { ink }
    }
}

fn format(font: FontId, ink: Color32) -> TextFormat {
    TextFormat::simple(font, ink)
}

/// The label of a stage: 13 px semibold.
pub(crate) fn section_label(ui: &mut Ui, column: Column, text: &str) {
    let painter = ui.painter().clone();
    let ink = column.ink(brand::soft());
    let galley = painter.layout_no_wrap(text.to_owned(), heading(TEXT_SECONDARY), ink);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, LABEL_H), Sense::hover());
    painter.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, ink);
}

/// A small capitalised label over a block: `GOAL`, `DECISIONS`.
pub(crate) fn small_label(ui: &mut Ui, column: Column, text: &str) {
    let painter = ui.painter().clone();
    let ink = column.ink(brand::muted());
    let galley = painter.layout_no_wrap(text.to_owned(), heading(TEXT_TAG), ink);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, SMALL_LABEL_H), Sense::hover());
    painter.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, ink);
}

/// The parts of the status line after the state word: where the plan stands, the steps done, how
/// old the report is, what happened since. A turn gone quiet says so in place of the report's age.
pub(crate) fn now_parts(now: &Now, position: Option<&str>, blocks: &Blocks) -> Vec<String> {
    let mut parts: Vec<String> = position.map(str::to_owned).into_iter().collect();
    if let Some((done, total)) = now.steps {
        let noun = if total == 1 { "step" } else { "steps" };
        parts.push(format!("{done} of {total} {noun} done"));
    }
    match (blocks.card_age(), blocks.report.as_deref()) {
        (Some(quiet), _) if quiet.starts_with(QUIET_PREFIX) => parts.push(quiet.to_owned()),
        (_, Some(age)) => parts.push(format!("updated {age}")),
        _ => {}
    }
    if let Some(since) = &blocks.since {
        parts.push(since.clone());
    }
    parts
}

/// What a step row shows under its text: the proof word and the evidence of a finished step, the
/// reason of a blocked one (amber), the note of any other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Under {
    pub(crate) proof: Option<Proof>,
    pub(crate) text: String,
    pub(crate) blocked: bool,
}

pub(crate) fn under(
    row: &ItemRow<'_>,
    mark: Mark,
    by_tidewatch: bool,
    checks: &[CheckSeen],
) -> Option<Under> {
    let text = panel_blocks::why_with_tick(row.why, by_tidewatch);
    let proof =
        (mark == Mark::Done).then(|| panel_blocks::proof(by_tidewatch, row.why, checks)).flatten();
    match (&text, proof) {
        (None, None) => None,
        (text, proof) => Some(Under {
            proof,
            text: text.clone().unwrap_or_default(),
            blocked: mark == Mark::Blocked,
        }),
    }
}

pub(crate) struct Steps<'a> {
    pub(crate) stages: &'a [&'a StageRows<'a>],
    pub(crate) marks: &'a [MarkSeen],
    pub(crate) checks: &'a [CheckSeen],
    pub(crate) time: f64,
    pub(crate) today: Date,
}

/// What a step row needs besides the step: the ticks and checks Tidewatch saw, the clock for the
/// spinner and today for the day tags.
#[derive(Clone, Copy)]
pub(crate) struct Facts<'a> {
    pub(crate) marks: &'a [MarkSeen],
    pub(crate) checks: &'a [CheckSeen],
    pub(crate) time: f64,
    pub(crate) today: Date,
}

/// Draws one step. Returns whether it is under way.
fn draw_step(
    ui: &mut Ui,
    column: Column,
    facts: Facts<'_>,
    (row, stage): (&ItemRow<'_>, Option<&str>),
) -> bool {
    let ticked = panel_blocks::ticked_by_tidewatch(facts.marks, row.text);
    let (mark, by_tidewatch) = panel_blocks::tick(row.mark, ticked);
    let below = under(row, mark, by_tidewatch, facts.checks);
    let tag = step_tag(row, facts.today);
    let look = StepLook {
        text: row.text,
        mark,
        below: below.as_ref(),
        tag: tag.as_ref(),
        stage,
        wait: None,
        dot: false,
        ink: if mark == Mark::Skipped { brand::faint() } else { brand::text() },
    };
    step_row(ui, column, &look, facts.time);
    mark == Mark::Doing
}

/// The steps by stage. Returns whether any step is under way, so the caller asks for frames.
pub(crate) fn steps_block(ui: &mut Ui, column: Column, steps: &Steps<'_>) -> bool {
    let facts =
        Facts { marks: steps.marks, checks: steps.checks, time: steps.time, today: steps.today };
    let mut spinning = false;
    for (index, stage) in steps.stages.iter().enumerate() {
        if index > 0 {
            ui.add_space(12.0);
        }
        section_label(ui, column, &stage.title);
        for row in &stage.rows {
            spinning |= draw_step(ui, column, facts, (row, None));
        }
    }
    spinning
}

/// Every step of every stage in plan order, the stage's name on its first step.
pub(crate) fn flat_plan(ui: &mut Ui, column: Column, stages: &[StageRows<'_>], facts: Facts<'_>) {
    for stage in stages {
        for (index, row) in stage.rows.iter().enumerate() {
            let name = (index == 0).then_some(stage.title.as_str());
            flat_step(ui, column, facts, (row, name));
        }
    }
}

/// One step of the flat plan: its mark, its text and, at the right, the stage name when `stage`
/// says so and the step's own tag (`now`, `you`, a day or a wait).
pub(crate) fn flat_step(
    ui: &mut Ui,
    column: Column,
    facts: Facts<'_>,
    (row, stage): (&ItemRow<'_>, Option<&str>),
) {
    let ticked = panel_blocks::ticked_by_tidewatch(facts.marks, row.text);
    let (mark, by_tidewatch) = panel_blocks::tick(row.mark, ticked);
    let below = under(row, mark, by_tidewatch, facts.checks);
    let look = flat_look(row, mark, facts.today);
    let ink = match look.ink {
        Ink::Done => brand::muted(),
        Ink::Active => brand::text(),
        Ink::Open => brand::soft(),
        Ink::Dim => brand::faint(),
    };
    let row_look = StepLook {
        text: row.text,
        mark: look.mark,
        below: below.as_ref(),
        tag: look.tag.as_ref(),
        stage,
        wait: look.line.as_deref(),
        dot: look.mark == Mark::Doing,
        ink,
    };
    step_row(ui, column, &row_look, facts.time);
}

/// The fill and text color of a step's day tag; a ticked day has no fill.
pub(crate) fn tag_colors(tone: TagTone) -> (Option<Color32>, Color32) {
    match tone {
        TagTone::Ticked => (None, brand::faint()),
        TagTone::Due => (Some(brand::item_line()), brand::soft()),
        TagTone::Today => (Some(brand::teal_nav()), brand::teal_text()),
        TagTone::Late => (Some(brand::red_fill()), brand::red()),
        TagTone::You => (Some(brand::needs_fill()), brand::needs()),
        TagTone::Quiet => (Some(brand::item_line()), brand::muted()),
    }
}

/// A day tag laid out: its text clipped to a short pill, and the width the pill takes.
pub(crate) struct TagLayout {
    galley: std::sync::Arc<egui::Galley>,
    fill: Option<Color32>,
    ink: Color32,
    clipped: bool,
}

impl TagLayout {
    /// The pill clipped to `TAG_CHARS`, and shorter still until it is no wider than `max_w`.
    pub(crate) fn fitted(ui: &Ui, tag: &StepTag, dim: bool, max_w: f32) -> Self {
        let (fill, ink) = tag_colors(tag.tone);
        let ink = if dim { ink.gamma_multiply(0.6) } else { ink };
        let pad = if fill.is_some() { 2.0 * TAG_PAD } else { 0.0 };
        let mut chars = TAG_CHARS;
        loop {
            let shown = tidewatch_core::text::clip(&tag.text, chars);
            let clipped = shown != tag.text;
            let galley = ui.painter().layout_no_wrap(shown, body(TEXT_SECONDARY), ink);
            if galley.size().x + pad <= max_w || chars <= 4 {
                return Self { galley, fill, ink, clipped };
            }
            chars -= 1;
        }
    }

    pub(crate) fn width(&self) -> f32 {
        self.galley.size().x + if self.fill.is_some() { 2.0 * TAG_PAD } else { 0.0 }
    }

    /// Paints the pill with its right edge at `right`, centred on `mid_y`; a clipped tag shows its whole text on hover.
    pub(crate) fn paint(self, ui: &Ui, right: f32, mid_y: f32, full: &str, id: egui::Id) {
        let size = vec2(self.width(), self.galley.size().y + 4.0);
        let rect = Rect::from_min_size(pos2(right - size.x, mid_y - size.y / 2.0), size);
        if let Some(fill) = self.fill {
            ui.painter().rect_filled(rect, CornerRadius::same(255), fill);
        }
        let text_x = if self.fill.is_some() { rect.left() + TAG_PAD } else { rect.left() };
        let at = pos2(text_x, mid_y - self.galley.size().y / 2.0);
        ui.painter().galley(at, self.galley, self.ink);
        if self.clipped {
            ui.interact(rect, id, Sense::hover()).on_hover_text(full);
        }
    }
}

/// What one step row draws.
struct StepLook<'a> {
    text: &'a str,
    mark: Mark,
    below: Option<&'a Under>,
    tag: Option<&'a StepTag>,
    stage: Option<&'a str>,
    wait: Option<&'a str>,
    dot: bool,
    ink: Color32,
}

fn step_row(ui: &mut Ui, column: Column, look: &StepLook<'_>, time: f64) {
    let StepLook { text, mark, below, tag, stage, wait, dot, ink } = *look;
    let painter = ui.painter().clone();
    let ink = column.ink(ink);
    let full = (column.width - TEXT_X).max(MIN_TEXT_W);
    let tag_layout = tag.map(|tag| TagLayout::fitted(ui, tag, column.dim, full));
    let chip = stage.map(|name| tidewatch_core::text::clip(name, STAGE_CHARS));
    let chip_w = chip.as_deref().map(|name| tag_width(&painter, name));
    let tag_w = tag_layout.as_ref().map(TagLayout::width);
    let gap = if chip_w.is_some() && tag_w.is_some() { CHIP_GAP } else { 0.0 };
    let group_w = chip_w.unwrap_or(0.0) + tag_w.unwrap_or(0.0) + gap;
    let beside = group_w == 0.0 || full - group_w - TAG_GAP >= MIN_BESIDE;
    let room = if group_w > 0.0 && beside { full - group_w - TAG_GAP } else { full };
    let mut label = Text::new();
    label.run(text, &format(body(TEXT_BODY), ink));
    let label = label.wrapped(room.max(MIN_TEXT_W), usize::MAX).lay_out(&painter);
    let below_widths: Vec<f32> =
        [chip_w, tag_w].into_iter().flatten().filter(|_| !beside).collect();
    let (spots, meta_h) = flow(&below_widths, full, Size::Tag.height(), META_GAP);
    let mut spots = spots.into_iter();
    let chip_spot = chip_w.filter(|_| !beside).and_then(|_| spots.next());
    let tag_spot = tag_w.filter(|_| !beside).and_then(|_| spots.next());
    let note = below.map(|below| {
        let mut note = Text::new();
        if let Some(proof) = below.proof {
            let proof_ink = match proof {
                Proof::Checked => column.ink(brand::done()),
                Proof::Claimed => column.ink(brand::muted()),
            };
            note.run(proof.word(), &format(body(TEXT_SECONDARY), proof_ink));
            if !below.text.is_empty() {
                note.run(" \u{b7} ", &format(body(TEXT_SECONDARY), column.ink(brand::faint())));
            }
        }
        let note_ink = if below.blocked { brand::needs() } else { brand::faint() };
        note.run(&below.text, &format(body(TEXT_SECONDARY), column.ink(note_ink)));
        note.wrapped(room, usize::MAX).lay_out(&painter)
    });
    let note_h = note.as_ref().map_or(0.0, |note| note.size().y + 2.0);
    let wait = wait.map(|wait| {
        let mut line = Text::new();
        line.run(wait, &format(body(TEXT_SECONDARY), column.ink(brand::muted())));
        line.wrapped(room, usize::MAX).lay_out(&painter)
    });
    let wait_h = wait.as_ref().map_or(0.0, |wait| wait.size().y);
    let label_h = label.size().y.max(20.0);
    let meta_block = if below_widths.is_empty() { 0.0 } else { meta_h + 2.0 };
    let height = label_h + wait_h + meta_block + note_h + ROW_GAP;
    let (rect, response) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    let mark_at = pos2(rect.left() + MARK_W / 2.0, rect.top() + 10.0);
    if dot {
        painter.circle_filled(mark_at, 3.5, column.ink(brand::teal()));
    } else {
        paint_mark(&painter, mark_at, 14.0, mark, time);
    }
    let id = response.id;
    let label_top = rect.top() + (label_h - label.size().y) / 2.0;
    label.paint_selectable(ui, id.with("label"), pos2(rect.left() + TEXT_X, label_top), ink);
    let chip_ink = column.ink(brand::muted());
    let chip_line = column.ink(brand::field_line());
    let left = rect.left() + TEXT_X;
    if let Some(wait) = wait {
        wait.paint_selectable(
            ui,
            id.with("wait"),
            pos2(left, rect.top() + label_h),
            brand::muted(),
        );
    }
    let meta_top = rect.top() + label_h + wait_h + 2.0;
    let mut right = rect.right();
    let first_line = rect.top() + 10.0;
    if let (Some(layout), Some(tag)) = (tag_layout, tag) {
        let (edge, mid) = match tag_spot {
            Some((x, y)) => (left + x + layout.width(), meta_top + y + Size::Tag.height() / 2.0),
            None => (right, first_line),
        };
        right = edge - layout.width() - CHIP_GAP;
        layout.paint(ui, edge, mid, &tag.text, id.with("tag"));
    }
    if let (Some(name), Some(width)) = (chip.as_deref(), chip_w) {
        let at = match chip_spot {
            Some((x, y)) => (left + x, meta_top + y + Size::Tag.height() / 2.0),
            None => (right - width, first_line),
        };
        paint_tag(&painter, at, name, chip_ink, TagFill::Line(chip_line));
    }
    if let Some(note) = note {
        let at = pos2(left, meta_top + meta_block);
        note.paint_selectable(ui, id.with("note"), at, brand::faint());
    }
}

/// One list: Decisions, Not verified or Verified, every entry shown.
pub(crate) fn list_block(ui: &mut Ui, column: Column, (tag, list): (Tag, &[&Entry])) {
    small_label(ui, column, &tag.caption().to_uppercase());
    let painter = ui.painter().clone();
    for (index, entry) in list.iter().enumerate() {
        let mut text = Text::new();
        text.run(entry.text.trim(), &format(body(TEXT_BODY), column.ink(brand::soft())));
        if let Some(why) = entry.why.as_deref().map(str::trim).filter(|why| !why.is_empty()) {
            text.run(
                &format!("  {why}"),
                &format(body(TEXT_SECONDARY), column.ink(brand::faint())),
            );
        }
        let laid = text
            .wrapped((column.width - TEXT_X + MARK_W).max(MIN_TEXT_W), usize::MAX)
            .lay_out(&painter);
        let height = laid.size().y.max(20.0) + ROW_GAP - 2.0;
        let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
        let bullet = pos2(rect.left() + 5.0, rect.top() + 10.0);
        match tag {
            Tag::Verified => paint_mark(&painter, bullet, 12.0, Mark::Done, 0.0),
            Tag::NotVerified => paint_mark(&painter, bullet, 12.0, Mark::Todo, 0.0),
            Tag::Decisions => {
                painter.circle_filled(bullet, 2.0, column.ink(brand::faint()));
            }
        }
        let id = ui.id().with(("entry", tag.caption(), index));
        laid.paint_selectable(
            ui,
            id,
            pos2(rect.left() + 16.0, rect.top() + (20.0 - laid.size().y.min(20.0)) / 2.0),
            brand::soft(),
        );
    }
}

/// A muted link that answers a click. `salt` tells folds apart.
pub(crate) fn fold_link(ui: &mut Ui, text: &str, salt: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), body(TEXT_SECONDARY), brand::muted());
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 8.0, 22.0), Sense::click());
    let _ = salt;
    let ink = if response.hovered() { brand::text() } else { brand::muted() };
    ui.painter().galley(rect.left_center() + vec2(0.0, -galley.size().y / 2.0), galley, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
