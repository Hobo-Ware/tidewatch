//! The Progress panel's blocks under the title: Waiting on you, the status line's parts, the steps
//! (by stage for an older ledger; a typed report's lane headings and calm step rows) with each
//! step's day tag, and the Not verified and Verified lists.

use egui::epaint::text::TextFormat;
use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tidewatch_core::civil_date::Date;
use tidewatch_core::panel_state::{CheckSeen, MarkSeen};
use tidewatch_core::progress::{Entry, Mark};

use crate::brand;
use crate::link_text::Text;
use crate::panel_blocks::{self, Blocks, Proof, QUIET_PREFIX};
use crate::progress_model::{
    Asked, ItemRow, LaneKind, Now, StageRows, StepTag, Tag, TagTone, step_tag,
};
use crate::progress_ring::paint_mark;
use crate::progress_sections::when_look;
use crate::progress_view::flow;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, TagFill, body, heading, mono, paint_tag, tag_width,
};

pub(crate) const MARK_W: f32 = 18.0;
const TEXT_X: f32 = MARK_W + 12.0;
const MIN_TEXT_W: f32 = 60.0;
const ROW_GAP: f32 = 10.0;
const CARD_PAD: f32 = 12.0;
const LABEL_H: f32 = 22.0;
const TAG_CHARS: usize = 28;
const TAG_PAD: f32 = 7.0;
const TAG_GAP: f32 = 10.0;
const MIN_BESIDE: f32 = 96.0;
const STAGE_CHARS: usize = 16;
const CHIP_GAP: f32 = 8.0;
const META_GAP: f32 = 4.0;
pub(crate) const LIST_LIMIT: usize = 4;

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

/// The label of a section: 13 px semibold, with its count when it has one.
pub(crate) fn section_label(ui: &mut Ui, column: Column, text: &str, count: Option<usize>) {
    let painter = ui.painter().clone();
    let ink = column.ink(brand::soft());
    let galley = painter.layout_no_wrap(text.to_owned(), heading(TEXT_SECONDARY), ink);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, LABEL_H), Sense::hover());
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let right = at.x + galley.size().x;
    painter.galley(at, galley, ink);
    if let Some(count) = count {
        let number =
            painter.layout_no_wrap(count.to_string(), body(TEXT_SECONDARY), brand::muted());
        painter.galley(
            pos2(right + 8.0, rect.center().y - number.size().y / 2.0),
            number,
            brand::muted(),
        );
    }
}

/// Waiting on you: the question, and where to answer it.
pub(crate) fn asked_block(ui: &mut Ui, column: Column, asked: &Asked) {
    let painter = ui.painter().clone();
    let inner = (column.width - 2.0 * CARD_PAD).max(MIN_TEXT_W);
    let label = painter.layout_no_wrap(
        "Waiting on you".to_owned(),
        heading(TEXT_SECONDARY),
        brand::needs(),
    );
    let mut question = Text::new();
    question.run(&asked.text, &format(body(TEXT_BODY), brand::text()));
    let question = question.wrapped(inner, 4).lay_out(&painter);
    let hint = asked.hint();
    let mut note = Text::new();
    note.run(&hint, &format(body(TEXT_SECONDARY), brand::muted()));
    let note = note.wrapped(inner, 2).lay_out(&painter);
    let height = 2.0 * CARD_PAD + label.size().y + 6.0 + question.size().y + 6.0 + note.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    painter.rect(
        rect,
        CornerRadius::same(12),
        brand::needs_fill(),
        Stroke::new(1.0, brand::needs().gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
    let (left, mut y) = (rect.left() + CARD_PAD, rect.top() + CARD_PAD);
    painter.circle_filled(pos2(left + 3.0, y + label.size().y / 2.0), 3.0, brand::needs());
    let label_h = label.size().y;
    painter.galley(pos2(left + 12.0, y), label, brand::needs());
    y += label_h + 6.0;
    let question_h = question.size().y;
    question.paint_selectable(ui, ui.id().with("asked-question"), pos2(left, y), brand::text());
    y += question_h + 6.0;
    note.paint_selectable(ui, ui.id().with("asked-note"), pos2(left, y), brand::muted());
}

/// The parts of the Now block's second line: the steps done, how old the report is, what happened
/// since. A turn gone quiet says so in place of the report's age.
pub(crate) fn now_parts(now: &Now, blocks: &Blocks) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some((done, total)) = now.steps {
        let noun = if total == 1 { "step" } else { "steps" };
        parts.push(format!("{done} of {total} {noun}"));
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
        section_label(ui, column, &stage.title, None);
        for row in &stage.rows {
            spinning |= draw_step(ui, column, facts, (row, None));
        }
    }
    spinning
}

fn lane_ink(kind: LaneKind) -> Color32 {
    match kind {
        LaneKind::Doing => brand::working(),
        LaneKind::NeedsYou => brand::needs(),
        LaneKind::UpNext => brand::waiting(),
        LaneKind::Done => brand::done(),
        LaneKind::Parked => brand::faint(),
    }
}

/// A lane's heading: its dot (or the one spinner of a lane under way), its name in capitals, its
/// count and, when every row shares one stage, that stage's chip. Returns whether it spins.
pub(crate) fn lane_heading(
    ui: &mut Ui,
    column: Column,
    (kind, count): (LaneKind, usize),
    (spin, chip): (Option<f64>, Option<&str>),
) -> bool {
    let painter = ui.painter().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, LABEL_H), Sense::hover());
    let mid = rect.center().y;
    let lead = pos2(rect.left() + 4.0, mid);
    if let Some(time) = spin {
        paint_mark(&painter, lead, 11.0, Mark::Doing, time);
    } else {
        painter.circle_filled(lead, 3.5, column.ink(lane_ink(kind)));
    }
    let name_ink =
        column.ink(if kind == LaneKind::Parked { brand::faint() } else { brand::soft() });
    let name = painter.layout_no_wrap(kind.title().to_uppercase(), heading(TEXT_TAG), name_ink);
    let at = pos2(rect.left() + 14.0, mid - name.size().y / 2.0);
    let right = at.x + name.size().x;
    painter.galley(at, name, name_ink);
    let number =
        painter.layout_no_wrap(count.to_string(), mono(TEXT_TAG), column.ink(brand::faint()));
    let number_right = right + 8.0 + number.size().x;
    painter.galley(pos2(right + 8.0, mid - number.size().y / 2.0), number, brand::faint());
    if let Some(chip) = chip {
        let name = tidewatch_core::text::clip(chip, STAGE_CHARS);
        let fits = number_right + CHIP_GAP + tag_width(&painter, &name) <= rect.right();
        if fits {
            let line = TagFill::Line(column.ink(brand::field_line()));
            paint_tag(
                &painter,
                (number_right + CHIP_GAP, mid),
                &name,
                column.ink(brand::muted()),
                line,
            );
        }
    }
    spin.is_some()
}

/// One step of the calmer page: the stage chip only where `chip` says, a day as a pill and any
/// other wait as one quiet line under the text, and a filled dot for a step under way when `dot`.
pub(crate) fn calm_step(
    ui: &mut Ui,
    column: Column,
    facts: Facts<'_>,
    (row, chip): (&ItemRow<'_>, Option<&str>),
    dot: bool,
) {
    let ticked = panel_blocks::ticked_by_tidewatch(facts.marks, row.text);
    let (mark, by_tidewatch) = panel_blocks::tick(row.mark, ticked);
    let below = under(row, mark, by_tidewatch, facts.checks);
    let when = when_look(row, facts.today);
    let look = StepLook {
        text: row.text,
        mark,
        below: below.as_ref(),
        tag: when.pill.as_ref(),
        stage: chip,
        wait: when.line.as_deref(),
        dot: dot && mark == Mark::Doing,
    };
    step_row(ui, column, &look, facts.time);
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
    pub(crate) fn new(ui: &Ui, tag: &StepTag, dim: bool) -> Self {
        Self::fitted(ui, tag, dim, f32::INFINITY)
    }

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
}

fn step_row(ui: &mut Ui, column: Column, look: &StepLook<'_>, time: f64) {
    let StepLook { text, mark, below, tag, stage, wait, dot } = *look;
    let painter = ui.painter().clone();
    let muted = matches!(mark, Mark::Skipped);
    let ink = column.ink(if muted { brand::faint() } else { brand::text() });
    let full = (column.width - TEXT_X).max(MIN_TEXT_W);
    let tag_layout = tag.map(|tag| TagLayout::fitted(ui, tag, column.dim, full));
    let tag_w = tag_layout.as_ref().map_or(0.0, |tag| tag.width() + TAG_GAP);
    let beside = full - tag_w >= MIN_BESIDE;
    let room = if beside { (full - tag_w).max(MIN_TEXT_W) } else { full };
    let mut label = Text::new();
    label.run(text, &format(body(TEXT_BODY), ink));
    let label = label.wrapped(room, usize::MAX).lay_out(&painter);
    let chip = stage.map(|name| tidewatch_core::text::clip(name, STAGE_CHARS));
    let chip_w = chip.as_deref().map(|name| tag_width(&painter, name));
    let end = label.end();
    let chip_inline =
        label.rows() == 1 && chip_w.is_some_and(|width| end.x + CHIP_GAP + width <= room);
    let chip_below = chip_w.filter(|_| !chip_inline);
    let day_below = tag_layout.as_ref().filter(|_| !beside).map(TagLayout::width);
    let widths: Vec<f32> = chip_below.into_iter().chain(day_below).collect();
    let (spots, meta_h) = flow(&widths, full, Size::Tag.height(), META_GAP);
    let mut spots = spots.into_iter();
    let chip_spot = chip_below.and_then(|_| spots.next());
    let day_spot = day_below.and_then(|_| spots.next());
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
    let meta_block = if widths.is_empty() { 0.0 } else { meta_h + 2.0 };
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
    if let (Some(name), true) = (chip.as_deref(), chip_inline) {
        let at = (left + end.x + CHIP_GAP, label_top + end.y);
        paint_tag(&painter, at, name, chip_ink, TagFill::Line(chip_line));
    }
    if let (Some(name), Some((x, y))) = (chip.as_deref(), chip_spot) {
        let at = (left + x, meta_top + y + Size::Tag.height() / 2.0);
        paint_tag(&painter, at, name, chip_ink, TagFill::Line(chip_line));
    }
    if let Some(note) = note {
        let at = pos2(left, meta_top + meta_block);
        note.paint_selectable(ui, id.with("note"), at, brand::faint());
    }
    if let (Some(layout), Some(tag)) = (tag_layout, tag) {
        let (right, mid) = match day_spot {
            Some((x, y)) => (left + x + layout.width(), meta_top + y + Size::Tag.height() / 2.0),
            None => (rect.right(), rect.top() + 10.0),
        };
        layout.paint(ui, right, mid, &tag.text, id.with("tag"));
    }
}

pub(crate) fn shown_count(len: usize, all: bool) -> usize {
    if all { len } else { len.min(LIST_LIMIT) }
}

/// A fold's wording: `Show 3 more`, or `Show less` once open.
pub(crate) fn fold_label(len: usize, all: bool) -> Option<String> {
    if len <= LIST_LIMIT {
        return None;
    }
    Some(if all { "Show less".to_owned() } else { format!("Show {} more", len - LIST_LIMIT) })
}

/// One list: Decisions, Not verified or Verified. Returns whether its fold was clicked.
pub(crate) fn list_block(
    ui: &mut Ui,
    column: Column,
    (tag, list): (Tag, &[&Entry]),
    all: bool,
) -> bool {
    section_label(ui, column, tag.caption(), Some(list.len()));
    let painter = ui.painter().clone();
    for (index, entry) in list.iter().take(shown_count(list.len(), all)).enumerate() {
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
    fold_label(list.len(), all).is_some_and(|label| fold_link(ui, &label, tag.caption()))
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
