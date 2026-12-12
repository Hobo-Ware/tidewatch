//! Draws the timeline of the Plan panel (`plan_rail` decides what it holds): a vertical rail with a
//! node per stage, a compact finished stage, the lit step with the jobs under it, and the rows of
//! every other step. A finished step of the current stage says on one line whether Tidewatch
//! checked it or the agent claims it, and by what.

use egui::{Color32, CornerRadius, Painter, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use tidewatch_core::progress::Mark;
use tidewatch_core::text::squash;

use crate::brand;
use crate::link_text::{Laid, Text};
use crate::panel_blocks::{self, Proof};
use crate::plan_rail::{Compact, Full, Node, Rail, Step};
use crate::progress_blocks::{Column, Facts, TagLayout, Under, under};
use crate::progress_now_view::{Extras, extras};
use crate::progress_ring::paint_mark;
use crate::progress_sections::{Ink, flat_look};
use crate::reader_view::ellipsized;
use crate::screen_kit::{Size, TEXT_BODY, TEXT_SECONDARY, body, heading};

const GUTTER: f32 = 26.0;
const LINE_X: f32 = 8.0;
const NODE_R: f32 = 7.0;
const NODE_GAP: f32 = 12.0;
const HEAD_H: f32 = 22.0;
const MARK_X: f32 = 10.0;
const TEXT_X: f32 = 26.0;
const ROW_GAP: f32 = 8.0;
const MIN_TEXT_W: f32 = 60.0;
const MIN_BESIDE: f32 = 96.0;
const TAG_GAP: f32 = 8.0;
const LIT_PAD: f32 = 4.0;
const EDGE_W: f32 = 2.0;

fn format(font: egui::FontId, ink: Color32) -> egui::epaint::text::TextFormat {
    egui::epaint::text::TextFormat::simple(font, ink)
}

/// Where a node's dot sits and how far along the plan it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dot {
    Done,
    Current,
    Later,
}

/// Draws the rail, the stuck jobs, the wait line and the jobs. They go under the lit step, or
/// above the rail when no step is lit. Returns the job and the message of an Ask agent to check
/// click.
pub(crate) fn show(
    ui: &mut Ui,
    column: Column,
    rail: &Rail<'_>,
    (facts, extras_of): (Facts<'_>, &Extras<'_>),
) -> Option<(u64, String)> {
    let mut action = None;
    if rail.lit.is_none() && !extras_of.is_empty() {
        action = extras(ui, column, extras_of);
        ui.add_space(NODE_GAP);
    }
    let left = ui.cursor().left();
    let inner = Column { width: (column.width - GUTTER).max(MIN_TEXT_W), ..column };
    let mut dots: Vec<(f32, Dot)> = Vec::with_capacity(rail.nodes.len());
    for (index, node) in rail.nodes.iter().enumerate() {
        if index > 0 {
            ui.add_space(NODE_GAP);
        }
        let top = ui.cursor().top();
        let area = Rect::from_min_size(pos2(left + GUTTER, top), vec2(inner.width, f32::INFINITY));
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(("rail-node", index)));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let dot = match node {
            Node::Compact(done) => {
                compact(&mut child, inner, done);
                Dot::Done
            }
            Node::Full(full) => {
                let under_lit = rail.lit.filter(|(at, _)| *at == index).map(|(_, step)| step);
                let clicked = open_node(&mut child, inner, full, (facts, under_lit, extras_of));
                action = clicked.or(action);
                if full.current { Dot::Current } else { Dot::Later }
            }
        };
        let used = child.min_rect().height().max(HEAD_H);
        ui.allocate_exact_size(vec2(column.width, used), Sense::hover());
        dots.push((top + HEAD_H / 2.0, dot));
    }
    paint_rail(ui, left + LINE_X, &dots);
    action
}

fn paint_rail(ui: &Ui, x: f32, dots: &[(f32, Dot)]) {
    let painter = ui.painter();
    let (Some(first), Some(last)) = (dots.first(), dots.last()) else { return };
    painter.line_segment([pos2(x, first.0), pos2(x, last.0)], Stroke::new(2.0, brand::item_line()));
    let reached = dots.iter().rev().find(|(_, dot)| *dot != Dot::Later).map(|(y, _)| *y);
    if let Some(y) = reached {
        painter.line_segment([pos2(x, first.0), pos2(x, y)], Stroke::new(2.0, brand::teal()));
    }
    for (y, dot) in dots {
        let center = pos2(x, *y);
        match dot {
            Dot::Done => {
                painter.circle_filled(center, NODE_R, brand::teal());
                let check =
                    [center + vec2(-3.0, 0.0), center + vec2(-1.0, 2.5), center + vec2(3.5, -2.5)];
                painter.add(egui::Shape::line(check.to_vec(), Stroke::new(1.8, brand::ground())));
            }
            Dot::Current => {
                painter.circle_filled(center, NODE_R, brand::ground());
                painter.circle_stroke(center, NODE_R - 1.0, Stroke::new(2.0, brand::teal()));
                painter.circle_filled(center, 2.5, brand::teal());
            }
            Dot::Later => {
                painter.circle_filled(center, NODE_R, brand::ground());
                painter.circle_stroke(center, NODE_R - 1.0, Stroke::new(2.0, brand::field_line()));
            }
        }
    }
}

fn head(ui: &mut Ui, column: Column, (name, ink): (&str, Color32), date: Option<&str>) -> Rect {
    let painter = ui.painter().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, HEAD_H), Sense::hover());
    let mid = rect.center().y;
    let date_w = date.map_or(0.0, |date| {
        panel_blocks::paint_age(&painter, rect.right(), mid, date);
        panel_blocks::age_width(&painter, date) + 8.0
    });
    let name =
        ellipsized(&painter, name, heading(TEXT_BODY), column.ink(ink), rect.width() - date_w);
    painter.galley(pos2(rect.left(), mid - name.size().y / 2.0), name, ink);
    rect
}

fn compact(ui: &mut Ui, column: Column, stage: &Compact<'_>) {
    let top = ui.cursor().top();
    head(ui, column, (stage.title, brand::soft()), stage.date.as_deref());
    if let Some(last) = stage.last {
        let painter = ui.painter().clone();
        let (rect, _) = ui.allocate_exact_size(vec2(column.width, 20.0), Sense::hover());
        paint_mark(&painter, pos2(rect.left() + 6.0, rect.center().y), 12.0, Mark::Done, 0.0);
        let text = ellipsized(
            &painter,
            last,
            body(TEXT_SECONDARY),
            brand::muted(),
            rect.width() - TEXT_X + 12.0,
        );
        painter.galley(
            pos2(rect.left() + 18.0, rect.center().y - text.size().y / 2.0),
            text,
            brand::muted(),
        );
    }
    let whole = Rect::from_min_max(
        pos2(ui.min_rect().left(), top),
        pos2(ui.min_rect().right(), ui.cursor().top()),
    );
    let tip = stage.every.join("\n");
    ui.interact(whole, ui.id().with(("compact-stage", stage.title)), Sense::hover())
        .on_hover_text(tip);
}

fn open_node(
    ui: &mut Ui,
    column: Column,
    stage: &Full<'_>,
    (facts, lit, extras_of): (Facts<'_>, Option<usize>, &Extras<'_>),
) -> Option<(u64, String)> {
    let ink = if stage.current { brand::text() } else { brand::soft() };
    head(ui, column, (stage.title, ink), None);
    let mut action = None;
    for (index, step) in stage.steps.iter().enumerate() {
        let id = ui.id().with(("rail-step", stage.title, index));
        step_row(ui, column, facts, (step, stage.current, id));
        if lit == Some(index) && !extras_of.is_empty() {
            let at = ui.cursor().min + vec2(TEXT_X, 0.0);
            let area = Rect::from_min_size(at, vec2(column.width - TEXT_X, f32::INFINITY));
            let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("rail-extras"));
            child.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let inner = Column { width: column.width - TEXT_X, ..column };
            action = extras(&mut child, inner, extras_of).or(action);
            let used = child.min_rect().height();
            ui.allocate_exact_size(vec2(column.width, used + ROW_GAP), Sense::hover());
        }
    }
    action
}

/// `checked` or `claimed` and what shows it, on one line cut to `width`.
fn proof_line(painter: &Painter, column: Column, below: &Under, width: f32) -> Option<Laid> {
    let proof = below.proof?;
    let word_ink = match proof {
        Proof::Checked => brand::done(),
        Proof::Claimed => brand::muted(),
    };
    let mut run = Text::new();
    run.run(proof.word(), &format(body(TEXT_SECONDARY), column.ink(word_ink)));
    let evidence = squash(&below.text);
    if !evidence.is_empty() {
        let ink = column.ink(brand::muted());
        run.run(&std::format!(" \u{b7} {evidence}"), &format(body(TEXT_SECONDARY), ink));
    }
    Some(run.wrapped(width, 1).lay_out(painter))
}

fn step_row(
    ui: &mut Ui,
    column: Column,
    facts: Facts<'_>,
    (step, in_current_stage, id): (&Step<'_>, bool, egui::Id),
) {
    let painter = ui.painter().clone();
    let row = &step.row;
    let shown = if step.lit { Mark::Doing } else { step.mark };
    let look = flat_look(row, shown, facts.today);
    let ink = match look.ink {
        Ink::Done => brand::muted(),
        Ink::Active => brand::text(),
        Ink::Open => brand::soft(),
        Ink::Dim => brand::faint(),
    };
    let ink = column.ink(ink);
    let pad = if step.lit { LIT_PAD } else { 0.0 };
    let full = (column.width - TEXT_X - pad).max(MIN_TEXT_W);
    let tag = look.tag.as_ref().map(|tag| TagLayout::fitted(ui, tag, column.dim, full));
    let tag_w = tag.as_ref().map_or(0.0, TagLayout::width);
    let beside = tag.is_none() || full - tag_w - TAG_GAP >= MIN_BESIDE;
    let room = if tag.is_some() && beside { full - tag_w - TAG_GAP } else { full };
    let mut label = Text::new();
    label.run(row.text, &format(body(TEXT_BODY), ink));
    let label = label.wrapped(room.max(MIN_TEXT_W), usize::MAX).lay_out(&painter);
    let line = look.line.as_deref().map(|text| {
        let mut run = Text::new();
        run.run(text, &format(body(TEXT_SECONDARY), column.ink(brand::muted())));
        run.wrapped(full, usize::MAX).lay_out(&painter)
    });
    let below = under(row, step.mark, step.by_tidewatch, facts.checks);
    let reason = below
        .as_ref()
        .filter(|below| step.mark != Mark::Done && !below.text.is_empty())
        .map(|below| {
            let ink = if below.blocked { brand::needs() } else { brand::faint() };
            let mut run = Text::new();
            run.run(&below.text, &format(body(TEXT_SECONDARY), column.ink(ink)));
            run.wrapped(full, usize::MAX).lay_out(&painter)
        });
    let proof = below
        .as_ref()
        .filter(|_| in_current_stage && step.mark == Mark::Done)
        .and_then(|below| proof_line(&painter, column, below, full));
    let label_h = label.size().y.max(20.0);
    let tag_below = if beside { 0.0 } else { Size::Tag.height() + 2.0 };
    let line_h = line.as_ref().map_or(0.0, |line| line.size().y);
    let reason_h = reason.as_ref().map_or(0.0, |reason| reason.size().y + 2.0);
    let proof_h = proof.as_ref().map_or(0.0, |proof| proof.size().y);
    let height = label_h + tag_below + line_h + reason_h + proof_h + ROW_GAP;
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    if step.lit {
        let lit = Rect::from_min_max(
            pos2(rect.left(), rect.top() - 2.0),
            pos2(rect.right(), rect.bottom() - ROW_GAP / 2.0),
        );
        painter.rect_filled(lit, CornerRadius::same(6), brand::item());
        painter.rect_filled(
            Rect::from_min_size(lit.min, vec2(EDGE_W, lit.height())),
            CornerRadius::same(1),
            brand::teal(),
        );
    }
    let mark_at = pos2(rect.left() + MARK_X, rect.top() + 10.0);
    if step.lit || shown == Mark::Doing {
        painter.circle_filled(mark_at, 3.5, column.ink(brand::teal()));
    } else {
        paint_mark(&painter, mark_at, 14.0, look.mark, facts.time);
    }
    let left = rect.left() + TEXT_X;
    let label_top = rect.top() + (label_h - label.size().y) / 2.0;
    label.paint_selectable(ui, id.with("label"), pos2(left, label_top), ink);
    let mut y = rect.top() + label_h;
    if let Some(tag) = tag {
        let (edge, mid) = if beside {
            (rect.right() - pad, rect.top() + 10.0)
        } else {
            (left + tag.width(), y + 1.0 + Size::Tag.height() / 2.0)
        };
        let text = look.tag.as_ref().map_or("", |tag| tag.text.as_str());
        tag.paint(ui, edge, mid, text, id.with("tag"));
        y += tag_below;
    }
    if let Some(line) = line {
        let height = line.size().y;
        line.paint_selectable(ui, id.with("line"), pos2(left, y), brand::muted());
        y += height;
    }
    if let Some(reason) = reason {
        reason.paint_selectable(ui, id.with("reason"), pos2(left, y + 2.0), brand::faint());
    }
    let proof_text = proof
        .map(|proof| proof.paint_selectable(ui, id.with("proof"), pos2(left, y), brand::muted()));
    let evidence = below.filter(|_| step.mark == Mark::Done).map(|below| {
        match (below.proof, below.text.is_empty()) {
            (Some(proof), false) => format!("{} \u{b7} {}", proof.word(), below.text),
            (Some(proof), true) => proof.word().to_owned(),
            (None, _) => below.text,
        }
    });
    if let Some(text) = evidence.filter(|text| !text.is_empty()) {
        if let Some(line) = proof_text {
            line.on_hover_text(&text);
        }
        ui.interact(rect, id.with("row"), Sense::hover()).on_hover_text(text);
    }
}
