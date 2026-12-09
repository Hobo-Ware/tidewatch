//! The top of the Plan page under the goal: the status line with the agent's note, the amber Needs
//! you box and the Now card, which draws every job once.

use egui::epaint::RectShape;
use egui::{CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use crate::brand;
use crate::history_pane::CARD_RADIUS;
use crate::job_model::{BarCard, Card, Segment, SegmentsCard};
use crate::job_view;
use crate::link_text::Text;
use crate::panel_blocks::{self, Blocks};
use crate::progress_blocks::{Column, now_parts};
use crate::progress_model::{Asked, Now, job_right};
use crate::progress_ring::tone_color;
use crate::reader_view::ellipsized;
use crate::screen_kit::{TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, body, heading};

const PAD: f32 = 12.0;
const MIN_TEXT_W: f32 = 60.0;
const MIN_META_W: f32 = 120.0;
const MIN_NAME_W: f32 = 96.0;
const HEAD_H: f32 = 18.0;
const JOB_NAME_H: f32 = 18.0;
const JOB_BAR_H: f32 = 5.0;
const JOB_GAP: f32 = 8.0;
const SEGMENT_GAP: f32 = 3.0;
const QUIET_H: f32 = 20.0;

fn format(font: egui::FontId, ink: egui::Color32) -> egui::epaint::text::TextFormat {
    egui::epaint::text::TextFormat::simple(font, ink)
}

/// One line: the state word in its color, a dot, then `Build · stage 3 of 4 · 5 of 8 steps done ·
/// updated 2m ago`, which wraps on its own and drops under the word when the line leaves it too
/// little room.
pub(crate) fn status_line(
    ui: &mut Ui,
    column: Column,
    (now, position): (&Now, Option<&str>),
    blocks: &Blocks,
) {
    let painter = ui.painter().clone();
    let ink = tone_color(now.tone);
    let mut word = Text::new();
    word.run(now.tone.word(), &format(heading(TEXT_SECONDARY), ink));
    let word = word.lay_out(&painter);
    let parts = now_parts(now, position, blocks);
    let dot = painter.layout_no_wrap(" \u{b7} ".to_owned(), body(TEXT_SECONDARY), brand::faint());
    let lead = word.size().x + dot.size().x;
    let beside = column.width - lead >= MIN_META_W;
    let meta = (!parts.is_empty()).then(|| {
        let mut text = Text::new();
        text.run(&parts.join(" \u{b7} "), &format(body(TEXT_SECONDARY), brand::muted()));
        let room = if beside { column.width - lead } else { column.width };
        text.wrapped(room.max(MIN_TEXT_W), usize::MAX).lay_out(&painter)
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

/// What needs the owner, in one amber box: `NEEDS YOU`, the open question with where to answer
/// it, then a line per step only the owner can do.
pub(crate) fn needs_box(ui: &mut Ui, column: Column, asked: Option<&Asked>, steps: &[String]) {
    let painter = ui.painter().clone();
    let inner = (column.width - 2.0 * PAD).max(MIN_TEXT_W);
    let label = painter.layout_no_wrap("NEEDS YOU".to_owned(), heading(TEXT_TAG), brand::needs());
    let line = |text: &str, font: egui::FontId, ink, rows| {
        let mut run = Text::new();
        run.run(text, &format(font, ink));
        (run.wrapped(inner, rows).lay_out(&painter), ink)
    };
    let hint = asked.map(Asked::hint);
    let lines: Vec<_> =
        asked
            .map(|asked| line(&asked.text, body(TEXT_BODY), column.ink(brand::text()), 4))
            .into_iter()
            .chain(hint.as_deref().map(|hint| line(hint, body(TEXT_SECONDARY), brand::muted(), 2)))
            .chain(steps.iter().map(|step| {
                line(step.trim(), body(TEXT_BODY), column.ink(brand::text()), usize::MAX)
            }))
            .collect();
    let lines_h: f32 = lines.iter().map(|(galley, _)| galley.size().y + 2.0).sum();
    let height = 2.0 * PAD + label.size().y + 4.0 + lines_h;
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    painter.rect(
        rect,
        CornerRadius::same(CARD_RADIUS),
        brand::needs_fill(),
        Stroke::new(1.0, brand::needs().gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
    let (left, mut y) = (rect.left() + PAD, rect.top() + PAD);
    let label_h = label.size().y;
    painter.galley(pos2(left, y), label, brand::needs());
    y += label_h + 4.0;
    for (index, (galley, ink)) in lines.into_iter().enumerate() {
        let line_h = galley.size().y;
        galley.paint_selectable(ui, ui.id().with(("needs-you", index)), pos2(left, y), ink);
        y += line_h + 2.0;
    }
}

/// What the Now card holds: what the agent waits on that no job shows, its jobs.
pub(crate) struct NowCard<'a> {
    pub(crate) wait: Option<String>,
    pub(crate) jobs: &'a [Card],
    pub(crate) age: Option<&'a str>,
}

impl NowCard<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.wait.is_none() && self.jobs.is_empty()
    }
}

/// Draws the Now card and returns the job and the message of an Ask agent click.
pub(crate) fn now_card(ui: &mut Ui, column: Column, card: &NowCard<'_>) -> Option<(u64, String)> {
    let frame = ui.painter().add(Shape::Noop);
    let top_left = ui.cursor().min;
    let inner_w = (column.width - 2.0 * PAD).max(MIN_TEXT_W);
    let area = Rect::from_min_size(top_left + vec2(PAD, PAD), vec2(inner_w, f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("now-card"));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let inner = Column { width: inner_w, ..column };
    let action = card_content(&mut child, inner, card);
    let used = child.min_rect().height().max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, used + 2.0 * PAD), Sense::hover());
    ui.painter().set(
        frame,
        RectShape::new(
            rect,
            CornerRadius::same(CARD_RADIUS),
            brand::item(),
            Stroke::new(1.0, brand::item_line()),
            StrokeKind::Inside,
        ),
    );
    action
}

fn card_content(ui: &mut Ui, column: Column, card: &NowCard<'_>) -> Option<(u64, String)> {
    let painter = ui.painter().clone();
    let (head, _) = ui.allocate_exact_size(vec2(column.width, HEAD_H), Sense::hover());
    let word =
        painter.layout_no_wrap("Now".to_owned(), heading(TEXT_SECONDARY), brand::teal_text());
    let mid = head.center().y;
    painter.galley(pos2(head.left(), mid - word.size().y / 2.0), word, brand::teal_text());
    if let Some(age) = card.age.filter(|_| !card.jobs.is_empty()) {
        panel_blocks::paint_age(&painter, head.right(), mid, age);
    }
    if let Some(wait) = &card.wait {
        ui.add_space(4.0);
        wait_row(ui, column, wait);
    }
    let mut action = None;
    let mut rest = Vec::new();
    for job in card.jobs {
        match job {
            Card::Bar(bar) => {
                ui.add_space(JOB_GAP);
                bar_row(ui, column, bar);
            }
            Card::Segments(segments) => {
                ui.add_space(JOB_GAP);
                segments_row(ui, column, segments);
            }
            Card::Quiet(line) => {
                ui.add_space(4.0);
                quiet_row(ui, column, &line.name, &line.elapsed, line.no_total);
            }
            Card::Stalled(_) | Card::Finished(_) => rest.push(job.clone()),
        }
    }
    if !rest.is_empty() {
        ui.add_space(JOB_GAP);
        action = job_view::show(ui, column.width, column.stack, &rest);
    }
    action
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

/// `Waiting for` and what, muted: beside each other, or the value under the label when narrow.
fn wait_row(ui: &mut Ui, column: Column, what: &str) {
    let painter = ui.painter().clone();
    let mut label = Text::new();
    label.run("Waiting for", &format(body(TEXT_SECONDARY), brand::faint()));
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
        painter.rect_filled(
            Rect::from_min_size(track.min, vec2(fill, JOB_BAR_H)),
            radius,
            brand::teal(),
        );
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
