//! Draws one agent turn of the Reader as the model in `reader_turns` cuts it: the header, then
//! every text as a message in order with one quiet line of counts for the work between two texts,
//! the footer on the newest turn, and the live pill while it runs.

use std::collections::HashMap;
use std::time::Duration;

use egui::epaint::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, FontId, Frame, Label, Margin, OpenUrl, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use tidewatch_core::branch_files::FileStat;

use crate::brand;
use crate::emoji_motion;
use crate::job_model::clock_label;
use crate::left_off;
use crate::long_step::LongStep;
use crate::progress_ring::paint_spinner;
use crate::reader_chat_view::{
    self, AVATAR_GAP, LIVE_H, META_GAP, META_H, OUTER, Scene, agent_markdown, agent_width,
    chat_text, is_fresh,
};
use crate::reader_rows::{Asked, Kind, Row, Tool};
use crate::reader_turns::{self, Beat, Group, Line, Part, Work, fold_open};
use crate::reader_view::{ellipsized, output_preview, split_label};
use crate::ready_card::{self, Finds, PrLink, Seen};
use crate::screen_kit::{Size, TEXT_SECONDARY, TEXT_TAG, body, heading, mono};

const WORK_H: f32 = 20.0;
const CHEVRON_W: f32 = 14.0;
const LINE_GAP: f32 = 4.0;
const ROW_GAP: f32 = 8.0;
const ROW_RADIUS: u8 = 10;
const CHIP_RADIUS: u8 = 6;
const CHIP_PAD_X: f32 = 7.0;
const CHIP_PAD_Y: f32 = 2.0;
const MOST_FILES: usize = 6;
const SPIN: f32 = 11.0;
const SPIN_FRAME: Duration = Duration::from_millis(33);

/// What ends the newest turn once it is over: the tab's finds, and whether the Ready card may show
/// them (no card while the agent works or a question is open).
#[derive(Clone, Copy)]
pub(crate) struct End<'a> {
    pub(crate) finds: &'a Finds,
    pub(crate) card: bool,
}

/// Whether a row inside a turn can draw in the turn's timeline: a question or a notice. The rest
/// keep their own row.
pub(crate) fn in_place(row: &Row) -> bool {
    matches!(row.kind, Kind::Question(_) | Kind::Notice)
}

pub(crate) fn settled(row: &Row) -> bool {
    match &row.kind {
        Kind::Question(question) => question.asked != Asked::Pending,
        _ => in_place(row),
    }
}

/// Whether an aside of `group` is drawn at its place in the turn, not as a row of its own.
pub(crate) fn in_timeline(row: &Row, group: &Group) -> bool {
    !group.live && settled(row)
}

/// Draws turn `group` of `list`. `end` is set on the newest turn only. Returns whether the owner
/// asked for the changed files on the Ready card.
pub(crate) fn turn(
    ui: &mut Ui,
    scene: &Scene<'_>,
    list: &[&Row],
    group: &Group,
    folds: &mut HashMap<u64, bool>,
    (width, end): (f32, Option<End<'_>>),
) -> bool {
    let column = agent_width(width);
    let open = fold_open(folds, group);
    let mut flip = false;
    let mut see_changes = false;
    ui.add_space(OUTER);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ui.vertical(|ui| {
            ui.add_space(META_H + META_GAP);
            reader_chat_view::face(ui, scene);
        });
        ui.add_space(AVATAR_GAP);
        ui.vertical(|ui| {
            ui.set_width(column);
            let head = reader_turns::head_label(scene.profile, group, group.live, scene.zone);
            reader_chat_view::meta(ui, &head, egui::Align::Min);
            ui.add_space(META_GAP);
            let lines = group.timeline(|row| in_timeline(list[row], group));
            let new_from = scene.left_ms.and_then(|left| group.new_from(&lines, left));
            for (n, line) in lines.iter().enumerate() {
                if n > 0 {
                    ui.add_space(ROW_GAP);
                }
                if let Some(left) = scene.left_ms.filter(|_| new_from == Some(n)) {
                    left_off::line(ui, column, left, scene.zone);
                    ui.add_space(ROW_GAP);
                }
                match line {
                    Line::Beat(at) => beat(ui, scene, list, &group.beats[*at], column),
                    Line::Work { first, work } => {
                        flip |= work_line(ui, scene, list, (group, *first), work, open);
                    }
                }
            }
            if group.live {
                if !lines.is_empty() {
                    ui.add_space(ROW_GAP);
                }
                live_pill(ui, scene, list, group, column);
            } else if let Some(End { finds, card }) = end {
                if let Some(ready) = card.then(|| ready_card::ready(finds, group)).flatten() {
                    ui.add_space(ROW_GAP);
                    see_changes = ready_card::show(ui, &ready, &finds.files, column);
                    return;
                }
                let took = group.elapsed_ms().filter(|ms| *ms >= 1000);
                let (files, prs) = (finds.files.as_slice(), finds.prs.as_slice());
                if took.is_some() || !files.is_empty() || !prs.is_empty() {
                    footer_row(ui, took, files, prs);
                }
            }
        });
    });
    ui.add_space(OUTER);
    if flip {
        folds.insert(group.key, !open);
    }
    see_changes
}

fn beat(ui: &mut Ui, scene: &Scene<'_>, list: &[&Row], beat: &Beat, column: f32) {
    let row = list[beat.row];
    ui.push_id(row.seq, |ui| match beat.part {
        Part::Text => {
            let fresh = is_fresh(beat.at, scene.fresh_after_ms);
            message(ui, &row.text, column, fresh);
        }
        Part::Aside => aside(ui, scene, row, beat),
    });
}

/// An agent text as plain text in the column, with no bubble around it (the approved board).
fn message(ui: &mut Ui, text: &str, column: f32, fresh: bool) {
    ui.vertical(|ui| {
        ui.set_width(column);
        chat_text(ui, |ui| {
            let ctx = ui.ctx().clone();
            emoji_motion::fresh_scope(&ctx, fresh, || agent_markdown(ui, text));
        });
    });
}

fn paint_chevron(painter: &egui::Painter, center: egui::Pos2, down: bool, ink: Color32) {
    let stroke = Stroke::new(1.4, ink);
    let points = if down {
        [center + vec2(-3.5, -1.8), center + vec2(0.0, 1.8), center + vec2(3.5, -1.8)]
    } else {
        [center + vec2(-1.8, -3.5), center + vec2(1.8, 0.0), center + vec2(-1.8, 3.5)]
    };
    painter.line_segment([points[0], points[1]], stroke);
    painter.line_segment([points[1], points[2]], stroke);
}

/// The work between two texts: one quiet line of counts that opens to each step by name. Returns
/// whether the line was clicked.
fn work_line(
    ui: &mut Ui,
    scene: &Scene<'_>,
    list: &[&Row],
    (group, first): (&Group, usize),
    work: &Work,
    open: bool,
) -> bool {
    let tools: Vec<&Tool> = group
        .calls
        .iter()
        .skip(first)
        .take(work.steps)
        .filter_map(|index| match &list[*index].kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect();
    let failed = tools.iter().filter(|tool| tool.error).count();
    let clicked = count_row(ui, &work.words(), failed, open);
    if open {
        ui.add_space(LINE_GAP);
        steps(ui, scene, &tools);
    }
    clicked
}

fn count_row(ui: &mut Ui, label: &str, failed: usize, open: bool) -> bool {
    let painter = ui.painter().clone();
    let text = painter.layout_no_wrap(label.to_owned(), body(TEXT_TAG), brand::faint());
    let tail = (failed > 0).then(|| {
        painter.layout_no_wrap(format!(" \u{b7} {failed} failed"), body(TEXT_TAG), brand::orange())
    });
    let width = CHEVRON_W + text.size().x + tail.as_ref().map_or(0.0, |tail| tail.size().x);
    let (rect, response) = ui.allocate_exact_size(vec2(width, WORK_H), Sense::click());
    let ink = if response.hovered() { brand::soft() } else { brand::faint() };
    paint_chevron(&painter, pos2(rect.left() + 5.0, rect.center().y), open, ink);
    let y = rect.center().y - text.size().y / 2.0;
    let text_w = text.size().x;
    painter.galley(pos2(rect.left() + CHEVRON_W, y), text, ink);
    if let Some(tail) = tail {
        painter.galley(pos2(rect.left() + CHEVRON_W + text_w, y), tail, brand::orange());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn steps(ui: &mut Ui, scene: &Scene<'_>, tools: &[&Tool]) {
    ui.horizontal_top(|ui| {
        ui.add_space(CHEVRON_W);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                for (n, tool) in tools.iter().enumerate() {
                    if n > 0 {
                        let dot = RichText::new(" \u{b7} ").size(TEXT_TAG).color(brand::faint());
                        ui.add(Label::new(dot));
                    }
                    let line = split_label(&tool.label, scene.root);
                    let argument = format!("{}{}", line.dir, line.leaf);
                    let words = reader_turns::step_words(tool, line.name, &argument);
                    let ink = if tool.error { brand::red() } else { brand::faint() };
                    ui.add(Label::new(RichText::new(words).size(TEXT_TAG).color(ink)))
                        .on_hover_ui(|ui| step_tip(ui, tool));
                }
            });
        });
    });
}

fn step_tip(ui: &mut Ui, tool: &Tool) {
    ui.set_max_width(480.0);
    ui.label(RichText::new(&tool.label).font(mono(TEXT_TAG)).color(brand::text()));
    if !tool.output.is_empty() {
        let ink = if tool.error { brand::red() } else { brand::muted() };
        ui.label(RichText::new(output_preview(&tool.output)).font(mono(TEXT_TAG)).color(ink));
    }
}

fn time_of(scene: &Scene<'_>, beat: &Beat) -> Option<String> {
    beat.at.and_then(|at| clock_label(at, scene.zone))
}

/// What became of a question, in a few words: `you picked Retry`, `skipped`.
pub(crate) fn outcome(asked: &Asked) -> String {
    match asked {
        Asked::Answered(pairs) | Asked::Sent(pairs) => {
            let verb = if matches!(asked, Asked::Sent(_)) { "sending" } else { "you picked" };
            match pairs.as_slice() {
                [(_, answer)] => format!("{verb} {}", answer.trim()),
                pairs => format!("you answered {}", pairs.len()),
            }
        }
        Asked::Declined => "skipped".to_owned(),
        Asked::Ended => "no answer in time".to_owned(),
        Asked::Closed => "closed in the terminal".to_owned(),
        Asked::Pending => "waiting for your answer".to_owned(),
    }
}

/// A question or notice that arrived inside the turn, in its place: `Question · 18:02 · text · you
/// picked Retry`.
fn aside(ui: &mut Ui, scene: &Scene<'_>, row: &Row, beat: &Beat) {
    let (name, ink, text, tail) = match &row.kind {
        Kind::Question(question) => {
            let text = question
                .questions
                .first()
                .map(|question| question.text.clone())
                .or_else(|| match &question.asked {
                    Asked::Answered(pairs) | Asked::Sent(pairs) => {
                        pairs.first().map(|(q, _)| q.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            ("Question", brand::blue(), text, Some(outcome(&question.asked)))
        }
        _ => ("Notice", brand::red(), row.text.clone(), None),
    };
    let mut job = LayoutJob::default();
    let format = |font: FontId, ink: Color32| TextFormat::simple(font, ink);
    job.append(name, 0.0, format(heading(TEXT_SECONDARY), ink));
    if let Some(time) = time_of(scene, beat) {
        job.append(&format!(" \u{b7} {time}"), 0.0, format(body(TEXT_SECONDARY), brand::muted()));
    }
    let text = text.trim();
    if !text.is_empty() {
        job.append(" \u{b7} ", 0.0, format(body(TEXT_SECONDARY), brand::muted()));
        job.append(text, 0.0, format(body(TEXT_SECONDARY), brand::soft()));
    }
    if let Some(tail) = tail {
        job.append(&format!(" \u{b7} {tail}"), 0.0, format(body(TEXT_SECONDARY), brand::muted()));
    }
    Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::answer_line()))
        .corner_radius(CornerRadius::same(ROW_RADIUS))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(job).wrap());
        });
}

/// The live pill of a running turn: a spinner, the call it is on and how long it has run. Asks for
/// frames only while it is drawn.
fn live_pill(ui: &mut Ui, scene: &Scene<'_>, list: &[&Row], group: &Group, column: f32) {
    let tool = group.current.and_then(|index| match &list[index].kind {
        Kind::Tool(tool) => Some(tool),
        _ => None,
    });
    let waiting = scene.waiting && tool.is_some_and(|tool| !tool.done);
    let long = scene.long_step.filter(|_| !waiting);
    let (lead, lead_ink) = match tool {
        _ if long.is_some() => ("Running".to_owned(), brand::orange()),
        _ if waiting => ("Waiting for permission".to_owned(), brand::orange()),
        Some(tool) => (reader_turns::live_verb(tool.kind).to_owned(), brand::teal_text()),
        None => ("Working".to_owned(), brand::teal_text()),
    };
    let command = tool.map(|tool| {
        let line = split_label(&tool.label, scene.root);
        format!("{}{}", line.dir, line.leaf)
    });
    let command = long.map(|long| long.what.clone()).or(command);
    let of_turn =
        || group.started_ms.map(|from| reader_turns::duration_label((scene.now_ms - from).max(0)));
    let elapsed = long.map(LongStep::timer).or_else(of_turn);
    let painter = ui.painter().clone();
    let font = body(TEXT_SECONDARY);
    let dot = painter.layout_no_wrap(" \u{b7} ".to_owned(), font.clone(), brand::faint());
    let took = elapsed.map(|took| painter.layout_no_wrap(took, font.clone(), brand::faint()));
    let pad = 12.0;
    let lead_x = pad + SPIN + 8.0;
    let fixed = lead_x + pad + took.as_ref().map_or(0.0, |took| dot.size().x + took.size().x);
    let room = (column - fixed).max(60.0);
    let command = command.filter(|command| !command.is_empty());
    let lead_room = if command.is_some() { room * 0.6 } else { room };
    let lead = ellipsized(&painter, &lead, font.clone(), lead_ink, lead_room);
    let command_room = room - lead.size().x - dot.size().x;
    let command = command
        .filter(|_| command_room > 40.0)
        .map(|command| ellipsized(&painter, &command, mono(TEXT_TAG), brand::soft(), command_room));
    let width = fixed
        + lead.size().x
        + command.as_ref().map_or(0.0, |command| dot.size().x + command.size().x);
    let (row, response) = ui.allocate_exact_size(vec2(column, LIVE_H), Sense::hover());
    let pill = Rect::from_min_size(
        pos2(row.left(), row.center().y - Size::Compact.height() / 2.0),
        vec2(width, Size::Compact.height()),
    );
    let loud = waiting || long.is_some();
    let line = if loud { brand::orange().gamma_multiply(0.5) } else { brand::item_line() };
    painter.rect_stroke(pill, CornerRadius::same(255), Stroke::new(1.0, line), StrokeKind::Inside);
    let time = ui.input(|input| input.time);
    let spin_ink = if loud { brand::orange() } else { brand::teal() };
    paint_spinner(
        &painter,
        pos2(pill.left() + pad + SPIN / 2.0, pill.center().y),
        SPIN,
        time,
        spin_ink,
    );
    let mut x = pill.left() + lead_x;
    let mid = pill.center().y;
    let parts = [
        Some((lead, lead_ink)),
        command.map(|c| (c, brand::soft())),
        took.map(|t| (t, brand::faint())),
    ];
    for (n, (galley, ink)) in parts.into_iter().flatten().enumerate() {
        if n > 0 {
            painter.galley(pos2(x, mid - dot.size().y / 2.0), dot.clone(), brand::faint());
            x += dot.size().x;
        }
        let w = galley.size().x;
        painter.galley(pos2(x, mid - galley.size().y / 2.0), galley, ink);
        x += w;
    }
    if let Some(so_far) = group.so_far() {
        response.on_hover_text(so_far);
    }
    ui.ctx().request_repaint_after(SPIN_FRAME);
}

fn file_chip_job(file: &FileStat) -> LayoutJob {
    let mut job = LayoutJob::default();
    let leaf = file.path.rsplit('/').next().unwrap_or(&file.path);
    job.append(leaf, 0.0, TextFormat::simple(mono(TEXT_TAG), brand::step_text()));
    if let Some((added, removed)) = file.lines {
        job.append(&format!(" +{added}"), 0.0, TextFormat::simple(mono(TEXT_TAG), brand::green()));
        job.append(
            &format!(" \u{2212}{removed}"),
            0.0,
            TextFormat::simple(mono(TEXT_TAG), brand::red()),
        );
    }
    job
}

fn chip(ui: &mut Ui, mut job: LayoutJob) -> egui::Response {
    job.wrap.max_width = f32::INFINITY;
    let galley = ui.painter().layout_job(job);
    let pad = vec2(CHIP_PAD_X, CHIP_PAD_Y);
    let (rect, response) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::hover());
    let painter = ui.painter();
    painter.rect_stroke(
        rect,
        CornerRadius::same(CHIP_RADIUS),
        Stroke::new(1.0, brand::field_line()),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, brand::step_text());
    response
}

fn footer_row(ui: &mut Ui, took: Option<i64>, files: &[FileStat], prs: &[Seen<PrLink>]) {
    ui.add_space(ROW_GAP);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if let Some(took) = took {
            let text = reader_turns::duration_label(took);
            ui.add(Label::new(RichText::new(text).size(TEXT_TAG).color(brand::muted())));
        }
        for file in files.iter().take(MOST_FILES) {
            chip(ui, file_chip_job(file)).on_hover_text(&file.path);
        }
        if files.len() > MOST_FILES {
            let more = files.len() - MOST_FILES;
            let rest: Vec<&str> =
                files[MOST_FILES..].iter().map(|file| file.path.as_str()).collect();
            ui.add(Label::new(
                RichText::new(format!("{more} more")).size(TEXT_TAG).color(brand::faint()),
            ))
            .on_hover_text(rest.join("\n"));
        }
        for Seen { what: pr, .. } in prs {
            let mut job = LayoutJob::default();
            job.append(&pr.label, 0.0, TextFormat::simple(mono(TEXT_TAG), brand::teal_text()));
            let response = chip(ui, job).interact(Sense::click());
            if response
                .on_hover_text(&pr.url)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().open_url(OpenUrl::new_tab(&pr.url));
            }
        }
    });
}

#[cfg(test)]
mod tests;
