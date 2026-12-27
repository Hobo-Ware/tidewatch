//! The top of the Plan page under the goal: the one status line with the agent's note, and the
//! rows the timeline shows under the lit step: stuck jobs in orange, the wait line, running and
//! finished jobs.

use egui::{CornerRadius, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use crate::brand;
use crate::job_model::{BarCard, Card, Segment, SegmentsCard, StalledAsk, StalledCard};
use crate::job_view;
use crate::light::{self, Lift};
use crate::link_text::Text;
use crate::panel_blocks;
use crate::progress_blocks::Column;
use crate::progress_model::{Now, job_right};
use crate::progress_ring::tone_color;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_SECONDARY, TEXT_TAG, body, button_width, heading, quiet_button,
};

const MIN_TEXT_W: f32 = 60.0;
const MIN_META_W: f32 = 120.0;
const MIN_NAME_W: f32 = 96.0;
const HEAD_H: f32 = 18.0;
const JOB_NAME_H: f32 = 18.0;
const JOB_BAR_H: f32 = 5.0;
const JOB_GAP: f32 = 8.0;
const SEGMENT_GAP: f32 = 3.0;
const QUIET_H: f32 = 20.0;
const STUCK_RADIUS: u8 = 10;
const STUCK_PAD_X: f32 = 10.0;
const STUCK_PAD_Y: f32 = 8.0;
const STUCK_GAP: f32 = 10.0;
const MIN_STUCK_TEXT_W: f32 = 140.0;
const ASK_TO_CHECK: &str = "Ask agent to check";
const ASKED: &str = "Asked";

fn format(font: egui::FontId, ink: egui::Color32) -> egui::epaint::text::TextFormat {
    egui::epaint::text::TextFormat::simple(font, ink)
}

/// The parts of the status line with dots between them, on as many rows as `room` needs. A row
/// breaks between two parts, and the dot there goes.
pub(crate) fn dotted(painter: &egui::Painter, parts: &[String], room: f32) -> String {
    let fits = |row: &str| {
        let font = body(TEXT_SECONDARY);
        painter.layout_no_wrap(row.to_owned(), font, brand::muted()).size().x <= room
    };
    let mut rows: Vec<String> = Vec::new();
    for part in parts {
        let longer = rows.last().map(|row| format!("{row} \u{b7} {part}"));
        match (longer.filter(|row| fits(row)), rows.last_mut()) {
            (Some(longer), Some(row)) => *row = longer,
            _ => rows.push(part.clone()),
        }
    }
    rows.join("\n")
}

/// One line: the state word in its color, a dot, then `parts` (`5 of 8 steps done · 4m ago`), which
/// wrap on their own and drop under the word when the line leaves them too little room.
pub(crate) fn status_line(ui: &mut Ui, column: Column, now: &Now, parts: &[String]) {
    let painter = ui.painter().clone();
    let ink = tone_color(now.tone);
    let mut word = Text::new();
    word.run(now.tone.word(), &format(heading(TEXT_SECONDARY), ink));
    let word = word.lay_out(&painter);
    let dot = painter.layout_no_wrap(" \u{b7} ".to_owned(), body(TEXT_SECONDARY), brand::faint());
    let lead = word.size().x + dot.size().x;
    let beside = column.width - lead >= MIN_META_W;
    let meta = (!parts.is_empty()).then(|| {
        let room = if beside { column.width - lead } else { column.width }.max(MIN_TEXT_W);
        let mut text = Text::new();
        text.run(&dotted(&painter, parts, room), &format(body(TEXT_SECONDARY), brand::muted()));
        text.wrapped(room, usize::MAX).lay_out(&painter)
    });
    let word_h = word.size().y;
    let height = match (&meta, beside) {
        (Some(meta), true) => meta.size().y.max(word_h),
        (Some(meta), false) => word_h + 2.0 + meta.size().y,
        (None, _) => word_h,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    let word_w = word.size().x;
    word.paint_selectable(ui, ui.id().with("status-word"), rect.left_top(), ink);
    let Some(meta) = meta else { return };
    let at = if beside {
        painter.galley(pos2(rect.left() + word_w, rect.top()), dot, brand::faint());
        pos2(rect.left() + lead, rect.top() + (word_h - meta.size().y.min(word_h)) / 2.0)
    } else {
        pos2(rect.left(), rect.top() + word_h + 2.0)
    };
    meta.paint_selectable(ui, ui.id().with("status-meta"), at, brand::muted());
}

/// The agent's note as one muted line under the status line.
pub(crate) fn note_line(ui: &mut Ui, column: Column, text: &str) {
    paragraph(ui, column, (text, body(TEXT_SECONDARY), brand::muted()), ("now-note", 0));
}

/// What the timeline shows besides the steps: what the agent waits on that no job shows, and its
/// jobs.
pub(crate) struct Extras<'a> {
    pub(crate) wait: Option<String>,
    pub(crate) jobs: &'a [Card],
    pub(crate) age: Option<&'a str>,
}

impl Extras<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.wait.is_none() && self.jobs.is_empty()
    }
}

/// Draws the stuck jobs as orange rows, then the wait line and the other jobs as quiet rows.
/// Returns the job and the message of an Ask agent to check click.
pub(crate) fn extras(ui: &mut Ui, column: Column, extras: &Extras<'_>) -> Option<(u64, String)> {
    let mut action = None;
    let mut first = true;
    let mut gap = |ui: &mut Ui, space: f32| {
        if !std::mem::replace(&mut first, false) {
            ui.add_space(space);
        }
    };
    for job in extras.jobs {
        if let Card::Stalled(card) = job {
            gap(ui, 6.0);
            if let Some(message) = stuck_row(ui, column, card) {
                action = Some((card.id, message));
            }
        }
    }
    if let Some(wait) = &extras.wait {
        gap(ui, 6.0);
        wait_row(ui, column, wait);
    }
    let running = extras
        .jobs
        .iter()
        .any(|job| matches!(job, Card::Bar(_) | Card::Segments(_) | Card::Quiet(_)));
    if let (Some(age), true) = (extras.age, running) {
        gap(ui, 6.0);
        jobs_label(ui, column, age);
    }
    let mut finished = Vec::new();
    for job in extras.jobs {
        match job {
            Card::Bar(bar) => {
                gap(ui, JOB_GAP);
                bar_row(ui, column, bar);
            }
            Card::Segments(segments) => {
                gap(ui, JOB_GAP);
                segments_row(ui, column, segments);
            }
            Card::Quiet(line) => {
                gap(ui, 4.0);
                quiet_row(ui, column, &line.name, &line.elapsed, line.no_total);
            }
            Card::Finished(_) => finished.push(job.clone()),
            Card::Stalled(_) => {}
        }
    }
    if !finished.is_empty() {
        gap(ui, JOB_GAP);
        job_view::show(ui, column.width, column.stack, &finished);
    }
    action
}

/// `JOBS` at the left and how old the jobs' news is at the right.
fn jobs_label(ui: &mut Ui, column: Column, age: &str) {
    let painter = ui.painter().clone();
    let (head, _) = ui.allocate_exact_size(vec2(column.width, HEAD_H), Sense::hover());
    let word = painter.layout_no_wrap("JOBS".to_owned(), heading(TEXT_TAG), brand::muted());
    let mid = head.center().y;
    painter.galley(pos2(head.left(), mid - word.size().y / 2.0), word, brand::muted());
    panel_blocks::paint_age(&painter, head.right(), mid, age);
}

/// A job that stopped moving: an orange left edge, orange text and a small ghost button, which
/// reads `Asked` and is off once the agent was asked. Returns the message of a click.
fn stuck_row(ui: &mut Ui, column: Column, card: &StalledCard) -> Option<String> {
    let (label, message) = match &card.ask {
        StalledAsk::Offer(message) => (ASK_TO_CHECK, Some(message)),
        StalledAsk::Asked => (ASKED, None),
    };
    let inner_w = (column.width - 2.0 * STUCK_PAD_X).max(MIN_TEXT_W);
    let button_w = button_width(ui, label, Size::Compact).min(inner_w);
    let beside = inner_w - button_w - STUCK_GAP >= MIN_STUCK_TEXT_W;
    let room = if beside { inner_w - button_w - STUCK_GAP } else { inner_w };
    let mut run = Text::new();
    run.run(&card.line, &format(body(TEXT_SECONDARY), brand::orange()));
    let text = run.wrapped(room, usize::MAX).lay_out(ui.painter());
    let button_h = Size::Compact.height();
    let content_h = if beside {
        text.size().y.max(button_h)
    } else {
        text.size().y + STUCK_GAP / 2.0 + button_h
    };
    let (rect, _) =
        ui.allocate_exact_size(vec2(column.width, content_h + 2.0 * STUCK_PAD_Y), Sense::hover());
    let inks = (brand::struggle_fill(), brand::struggle_line());
    light::raised(ui.painter(), rect, STUCK_RADIUS, inks, Lift::Card);
    light::wash(ui.painter(), rect, STUCK_RADIUS, brand::orange());
    let left = rect.left() + STUCK_PAD_X;
    let top = rect.top() + STUCK_PAD_Y;
    let text_top = if beside { top + (content_h - text.size().y) / 2.0 } else { top };
    let text_h = text.size().y;
    text.paint_selectable(
        ui,
        ui.id().with(("stuck", card.id)),
        pos2(left, text_top),
        brand::orange(),
    );
    let button = if beside {
        Rect::from_min_size(
            pos2(rect.right() - STUCK_PAD_X - button_w, top + (content_h - button_h) / 2.0),
            vec2(button_w, button_h),
        )
    } else {
        Rect::from_min_size(pos2(left, top + text_h + STUCK_GAP / 2.0), vec2(button_w, button_h))
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(button).id_salt(("stuck-ask", card.id)));
    let clicked = quiet_button(&mut child, label, message.is_some(), Size::Compact).clicked();
    message.filter(|_| clicked).cloned()
}

fn paragraph(
    ui: &mut Ui,
    column: Column,
    (text, font, ink): (&str, egui::FontId, egui::Color32),
    salt: (&str, usize),
) {
    let painter = ui.painter().clone();
    let mut run = Text::new();
    run.run(text, &format(font, ink));
    let laid = run.wrapped(column.width.max(MIN_TEXT_W), usize::MAX).lay_out(&painter);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, laid.size().y), Sense::hover());
    laid.paint_selectable(ui, ui.id().with(salt), rect.left_top(), ink);
}

/// `Waiting:` and what, muted: beside each other, or the value under the label when narrow.
fn wait_row(ui: &mut Ui, column: Column, what: &str) {
    let painter = ui.painter().clone();
    let mut label = Text::new();
    label.run("Waiting:", &format(body(TEXT_SECONDARY), brand::faint()));
    let label = label.lay_out(&painter);
    let indent = if column.stack { 0.0 } else { label.size().x + 8.0 };
    let mut value = Text::new();
    value.run(what, &format(body(TEXT_SECONDARY), brand::muted()));
    let value =
        value.wrapped((column.width - indent).max(MIN_TEXT_W), usize::MAX).lay_out(&painter);
    let label_h = label.size().y;
    let (top, height) = if column.stack {
        (label_h + 2.0, label_h + 2.0 + value.size().y)
    } else {
        (0.0, label_h.max(value.size().y))
    };
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    label.paint_selectable(ui, ui.id().with("now-wait-label"), rect.left_top(), brand::faint());
    let at = pos2(rect.left() + indent, rect.top() + top);
    value.paint_selectable(ui, ui.id().with("now-wait"), at, brand::muted());
}

/// A job's name at the left and its right-hand value beside it, or under it in a narrow panel or
/// when the name would get under `MIN_NAME_W`.
fn name_line(ui: &mut Ui, column: Column, (name, right): (&str, Option<&str>)) -> Rect {
    let painter = ui.painter().clone();
    let right = right
        .map(|text| ellipsized(&painter, text, body(TEXT_SECONDARY), brand::muted(), column.width));
    let right_w = right.as_ref().map_or(0.0, |galley| galley.size().x + 10.0);
    let stacked = right.is_some() && (column.stack || column.width - right_w < MIN_NAME_W);
    let rows = if stacked { 2.0 } else { 1.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, JOB_NAME_H * rows), Sense::hover());
    let room = if stacked { column.width } else { (column.width - right_w).max(1.0) };
    let name = ellipsized(&painter, name, body(TEXT_SECONDARY), brand::soft(), room);
    let mid = rect.top() + JOB_NAME_H / 2.0;
    painter.galley(pos2(rect.left(), mid - name.size().y / 2.0), name, brand::soft());
    if let Some(right) = right {
        let (x, mid) = if stacked {
            (rect.left(), mid + JOB_NAME_H)
        } else {
            (rect.right() - right.size().x, mid)
        };
        painter.galley(pos2(x, mid - right.size().y / 2.0), right, brand::muted());
    }
    rect
}

fn bar_row(ui: &mut Ui, column: Column, bar: &BarCard) {
    let right = job_right(bar);
    let line = name_line(ui, column, (&bar.name, right.as_deref()));
    let (track, _) = ui.allocate_exact_size(vec2(column.width, JOB_BAR_H + 4.0), Sense::hover());
    let track = Rect::from_min_size(track.min + vec2(0.0, 2.0), vec2(column.width, JOB_BAR_H));
    let painter = ui.painter();
    let radius = CornerRadius::same(3);
    painter.rect_filled(track, radius, brand::item_line());
    let fill = track.width() * bar.fraction.clamp(0.0, 1.0);
    if fill > 0.0 {
        light::bar(painter, Rect::from_min_size(track.min, vec2(fill, JOB_BAR_H)), brand::teal());
    }
    let tip: Vec<&str> =
        [bar.detail.as_str(), bar.stats.as_str()].into_iter().filter(|t| !t.is_empty()).collect();
    if !tip.is_empty() {
        let area = line.union(track);
        ui.interact(area, ui.id().with(("now-job", bar.id)), Sense::hover())
            .on_hover_text(tip.join("\n"));
    }
}

fn segments_row(ui: &mut Ui, column: Column, card: &SegmentsCard) {
    let right = Some(card.label.as_str()).filter(|label| !label.is_empty());
    let line = name_line(ui, column, (&card.name, right));
    let (row, _) = ui.allocate_exact_size(vec2(column.width, JOB_BAR_H + 4.0), Sense::hover());
    let count = card.segments.len().max(1) as f32;
    let each = ((column.width - SEGMENT_GAP * (count - 1.0)) / count).max(1.0);
    let painter = ui.painter();
    for (index, segment) in card.segments.iter().enumerate() {
        let left = row.left() + index as f32 * (each + SEGMENT_GAP);
        let cell = Rect::from_min_size(pos2(left, row.top() + 2.0), vec2(each, JOB_BAR_H));
        let fill = match segment {
            Segment::Done => brand::teal(),
            Segment::Active => brand::blue().gamma_multiply(0.6),
            Segment::Todo => brand::item_line(),
        };
        painter.rect_filled(cell, CornerRadius::same(3), fill);
    }
    if !card.sub.is_empty() {
        ui.interact(line.union(row), ui.id().with(("now-segments", card.id)), Sense::hover())
            .on_hover_text(&card.sub);
    }
}

/// A job with nothing to measure: `Sleep hold · 19h 57m`, muted, or orange with no total yet.
fn quiet_row(ui: &mut Ui, column: Column, name: &str, elapsed: &str, no_total: bool) {
    let painter = ui.painter().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, QUIET_H), Sense::hover());
    let text =
        if elapsed.is_empty() { name.to_owned() } else { format!("{name} \u{b7} {elapsed}") };
    let ink = if no_total { brand::orange() } else { brand::muted() };
    let galley = ellipsized(&painter, &text, body(TEXT_SECONDARY), ink, column.width);
    painter.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, ink);
}
