//! Draws one agent turn of the Reader as the model in `reader_turns` cuts it: header, fold row,
//! timeline, report card, later lines, earlier reports, or the live pill while it runs.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use egui::epaint::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, FontId, Frame, Id, Label, Margin, OpenUrl, Rect, RichText, Sense,
    Stroke, StrokeKind, TextStyle, Ui, pos2, vec2,
};
use tidewatch_core::branch_files::FileStat;
use tidewatch_core::end_block::{self, EndBlock};
use tidewatch_core::prefs::Density;

use crate::brand;
use crate::emoji_motion;
use crate::job_model::clock_label;
use crate::progress_ring::{paint_mark, paint_spinner};
use crate::reader_chat_view::{
    self, AGENT_RADIUS, AVATAR_GAP, BODY_PX, BUBBLE_PAD, JOIN_GAP, LIVE_H, META_GAP, META_H, OUTER,
    Scene, agent_markdown, agent_width, chat_text, is_fresh,
};
use crate::reader_rows::{Asked, Kind, Row, Tool};
use crate::reader_turns::{self, Beat, Group, Line, Part, Work, fold_open};
use crate::reader_view::{ellipsized, output_preview, split_label};
use crate::screen_kit::{Size, TEXT_SECONDARY, TEXT_TAG, body, heading, mono};
use tidewatch_core::progress::Mark;

const FOLD_H: f32 = 20.0;
const FOLD_GAP: f32 = 6.0;
const CHEVRON_W: f32 = 14.0;
const LINE_INDENT: f32 = 16.0;
const LINE_X: f32 = 4.0;
const LINE_GAP: f32 = 4.0;
const TIME_GAP: f32 = 6.0;
const LATER_GAP: f32 = 6.0;
const ROW_GAP: f32 = 8.0;
const TICK_W: f32 = 22.0;
const BOX_RADIUS: u8 = 8;
const ROW_RADIUS: u8 = 10;
const ROW_H: f32 = 30.0;
const CHIP_RADIUS: u8 = 6;
const CHIP_PAD_X: f32 = 7.0;
const CHIP_PAD_Y: f32 = 2.0;
const MOST_FILES: usize = 6;
const SPIN: f32 = 11.0;
const SPIN_FRAME: Duration = Duration::from_millis(33);

/// The branch's changed files and the tab's pull requests, for the footer of the newest report.
#[derive(Clone, Debug, Default)]
pub(crate) struct Footer {
    pub(crate) files: Arc<Vec<FileStat>>,
    pub(crate) prs: Vec<PrLink>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrLink {
    pub(crate) label: String,
    pub(crate) url: String,
}

impl PrLink {
    /// `#419` for a GitHub pull request address; `None` for anything else.
    pub(crate) fn of(url: &str) -> Option<Self> {
        let (_, tail) = url.split_once("/pull/")?;
        let number: String = tail.chars().take_while(char::is_ascii_digit).collect();
        (!number.is_empty() && url.starts_with("https://"))
            .then(|| Self { label: format!("#{number}"), url: url.to_owned() })
    }
}

/// The turns the owner opened or closed by hand, and the earlier reports they opened.
pub(crate) struct Open<'a> {
    pub(crate) folds: &'a mut HashMap<u64, bool>,
    pub(crate) earlier: &'a mut HashSet<u64>,
}

fn density_id() -> Id {
    Id::new("reader-turn-density")
}

pub(crate) fn set_density(ctx: &egui::Context, density: Density) {
    ctx.data_mut(|data| data.insert_temp(density_id(), density));
}

pub(crate) fn density(ctx: &egui::Context) -> Density {
    ctx.data(|data| data.get_temp(density_id())).unwrap_or_default()
}

/// Whether a row inside a turn draws in the turn's timeline when its fold is open: a question or a
/// notice. The rest keep their own row.
pub(crate) fn in_place(row: &Row) -> bool {
    matches!(row.kind, Kind::Question(_) | Kind::Notice)
}

/// Whether an in-place row has nothing left to answer, so a closed fold may hide it.
pub(crate) fn settled(row: &Row) -> bool {
    match &row.kind {
        Kind::Question(question) => question.asked != Asked::Pending,
        _ => in_place(row),
    }
}

/// Draws turn `group` of `list`. `footer` is set on the newest turn only.
pub(crate) fn turn(
    ui: &mut Ui,
    scene: &Scene<'_>,
    list: &[&Row],
    group: &Group,
    open: &mut Open<'_>,
    (width, footer): (f32, Option<&Footer>),
) {
    let live = scene.running && !group.closed && group.card().is_none();
    let column = agent_width(width);
    let folded = fold_open(open.folds, scene.density, group);
    let mut flip = false;
    let mut flip_earlier = None;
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
            let head = reader_turns::head_label(scene.profile, group, live, scene.zone);
            reader_chat_view::meta(ui, &head, egui::Align::Min);
            ui.add_space(META_GAP);
            if let Some(label) = group.fold_label() {
                flip = fold_row(ui, group, &label, folded);
                ui.add_space(FOLD_GAP);
            }
            let lines = group.timeline(|row| in_place(list[row]));
            if folded && !lines.before.is_empty() {
                timeline(ui, scene, list, group, &lines.before, column);
                ui.add_space(FOLD_GAP);
            }
            if live {
                live_pill(ui, scene, list, group, column);
            } else {
                let texts: Vec<&Row> = group
                    .beats
                    .iter()
                    .filter(|beat| beat.part == Part::Card)
                    .map(|beat| list[beat.row])
                    .collect();
                if !texts.is_empty() {
                    let fresh = is_fresh(group.ended_ms.or(group.started_ms), scene.fresh_after_ms);
                    let took = group.elapsed_ms().filter(|ms| *ms >= 1000);
                    report(ui, &texts, column, (took, footer), fresh);
                }
            }
            for line in &lines.after {
                match line {
                    Line::Beat(at) => later_line(ui, scene, list, &group.beats[*at]),
                    Line::Work { first, work } if folded => {
                        ui.add_space(LINE_GAP);
                        work_line(ui, scene, list, (group, *first), work);
                    }
                    Line::Work { .. } => {}
                }
            }
            for beat in group.earlier() {
                let key = list[beat.row].seq;
                let shown = open.earlier.contains(&key);
                ui.add_space(ROW_GAP);
                if earlier_row(ui, scene, beat, shown, column) {
                    flip_earlier = Some(key);
                }
                if shown {
                    ui.add_space(ROW_GAP);
                    report(ui, &[list[beat.row]], column, (None, None), false);
                }
            }
        });
    });
    ui.add_space(OUTER);
    if flip {
        open.folds.insert(group.key, !folded);
    }
    if let Some(key) = flip_earlier {
        reader_turns::toggle(open.earlier, key);
    }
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

/// The one quiet fold row of a turn; returns whether it was clicked.
fn fold_row(ui: &mut Ui, group: &Group, label: &str, open: bool) -> bool {
    let painter = ui.painter().clone();
    let text = painter.layout_no_wrap(label.to_owned(), body(TEXT_SECONDARY), brand::muted());
    let failed = group.failed();
    let tail = (failed > 0).then(|| {
        painter.layout_no_wrap(
            format!(" \u{b7} {failed} failed"),
            body(TEXT_SECONDARY),
            brand::orange(),
        )
    });
    let width = CHEVRON_W + text.size().x + tail.as_ref().map_or(0.0, |tail| tail.size().x);
    let (rect, response) = ui.allocate_exact_size(vec2(width, FOLD_H), Sense::click());
    let ink = if response.hovered() { brand::soft() } else { brand::muted() };
    paint_chevron(&painter, pos2(rect.left() + 5.0, rect.center().y), open, ink);
    let y = rect.center().y - text.size().y / 2.0;
    let text_w = text.size().x;
    painter.galley(pos2(rect.left() + CHEVRON_W, y), text, ink);
    if let Some(tail) = tail {
        painter.galley(pos2(rect.left() + CHEVRON_W + text_w, y), tail, brand::orange());
    }
    let summary = group.summary();
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = if summary.is_empty() { response } else { response.on_hover_text(summary) };
    response.clicked()
}

/// Runs `add` with the chat's markdown at `px` in `ink`.
fn small_text<R>(ui: &mut Ui, px: f32, ink: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let styles = &mut ui.style_mut().text_styles;
        styles.insert(TextStyle::Body, FontId::proportional(px));
        styles.insert(TextStyle::Monospace, FontId::monospace(px * 0.88));
        ui.visuals_mut().override_text_color = Some(ink);
        ui.visuals_mut().code_bg_color = brand::item();
        add(ui)
    })
    .inner
}

fn time_of(scene: &Scene<'_>, beat: &Beat) -> Option<String> {
    beat.at.and_then(|at| clock_label(at, scene.zone))
}

/// A muted text with its time before it: an update in the timeline, or a later line.
fn timed_text(ui: &mut Ui, time: Option<&str>, text: &str, ink: Color32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if let Some(time) = time {
            ui.add(Label::new(RichText::new(time).size(TEXT_TAG).color(brand::faint())));
            ui.add_space(TIME_GAP);
        }
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            small_text(ui, TEXT_SECONDARY, ink, |ui| agent_markdown(ui, text.trim()));
        });
    });
}

fn timeline(
    ui: &mut Ui,
    scene: &Scene<'_>,
    list: &[&Row],
    group: &Group,
    lines: &[Line],
    column: f32,
) {
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    let drawn = ui.horizontal_top(|ui| {
        ui.add_space(LINE_INDENT);
        ui.vertical(|ui| {
            ui.set_width(column - LINE_INDENT);
            for (n, line) in lines.iter().enumerate() {
                if n > 0 {
                    ui.add_space(LINE_GAP);
                }
                match line {
                    Line::Work { first, work } => work_line(ui, scene, list, (group, *first), work),
                    Line::Beat(at) => {
                        let beat = &group.beats[*at];
                        let row = list[beat.row];
                        ui.push_id(row.seq, |ui| {
                            if beat.part == Part::Aside {
                                aside(ui, scene, row, beat);
                            } else {
                                let time = time_of(scene, beat);
                                timed_text(ui, time.as_deref(), &row.text, brand::muted());
                            }
                        });
                    }
                }
            }
        });
    });
    let bottom = drawn.response.rect.bottom();
    ui.painter().vline(left + LINE_X, top..=bottom, Stroke::new(1.0, brand::item_line()));
}

/// The work between two beats: one quiet line of counts, or with Everything each step by name.
fn work_line(
    ui: &mut Ui,
    scene: &Scene<'_>,
    list: &[&Row],
    (group, first): (&Group, usize),
    work: &Work,
) {
    if scene.density != Density::Everything {
        ui.add(Label::new(RichText::new(work.words()).size(TEXT_TAG).color(brand::faint())));
        return;
    }
    let calls = group.calls.iter().skip(first).take(work.steps);
    let tools: Vec<&Tool> = calls
        .filter_map(|index| match &list[*index].kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        for (n, tool) in tools.iter().enumerate() {
            if n > 0 {
                ui.add(Label::new(RichText::new(" \u{b7} ").size(TEXT_TAG).color(brand::faint())));
            }
            let line = split_label(&tool.label, scene.root);
            let argument = format!("{}{}", line.dir, line.leaf);
            let words = reader_turns::step_words(tool, line.name, &argument);
            let ink = if tool.error { brand::red() } else { brand::faint() };
            ui.add(Label::new(RichText::new(words).size(TEXT_TAG).color(ink))).on_hover_ui(|ui| {
                ui.set_max_width(480.0);
                ui.label(RichText::new(&tool.label).font(mono(TEXT_TAG)).color(brand::text()));
                if !tool.output.is_empty() {
                    let ink = if tool.error { brand::red() } else { brand::muted() };
                    ui.label(
                        RichText::new(output_preview(&tool.output)).font(mono(TEXT_TAG)).color(ink),
                    );
                }
            });
        }
    });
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

fn later_line(ui: &mut Ui, scene: &Scene<'_>, list: &[&Row], beat: &Beat) {
    ui.add_space(LATER_GAP);
    let row = list[beat.row];
    ui.push_id(row.seq, |ui| {
        let time = time_of(scene, beat);
        timed_text(ui, time.as_deref(), &row.text, brand::soft());
    });
}

/// The first line of `text` with its markdown marks taken off, for one line in the live pill.
pub(crate) fn plain_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line = line.trim_start_matches(['#', '-', '*', '>', ' ']);
    line.replace("**", "").replace('`', "").trim().to_owned()
}

/// What the live pill says of a text: its first line, or for a report its summary, else its first
/// Done item.
pub(crate) fn live_line(text: &str) -> String {
    let Some(split) = end_block::split(text) else { return plain_line(text) };
    let before = plain_line(split.before);
    if !before.is_empty() {
        return before;
    }
    split.block.done.first().map_or_else(String::new, |item| plain_line(item))
}

/// The live pill of a running turn: a spinner, its newest update, the call it is on and how long it
/// has run. Asks for frames only while it is drawn.
fn live_pill(ui: &mut Ui, scene: &Scene<'_>, list: &[&Row], group: &Group, column: f32) {
    let tool = group.current.and_then(|index| match &list[index].kind {
        Kind::Tool(tool) => Some(tool),
        _ => None,
    });
    let waiting = scene.waiting && tool.is_some_and(|tool| !tool.done);
    let said = group.live().map(|beat| live_line(&list[beat.row].text)).filter(|s| !s.is_empty());
    let (lead, lead_ink) = match (&said, tool) {
        _ if waiting => ("Waiting for permission".to_owned(), brand::orange()),
        (Some(said), _) => (said.clone(), brand::step_text()),
        (None, Some(tool)) => (reader_turns::live_verb(tool.kind).to_owned(), brand::teal_text()),
        (None, None) => ("Working".to_owned(), brand::teal_text()),
    };
    let command = tool.map(|tool| {
        let line = split_label(&tool.label, scene.root);
        format!("{}{}", line.dir, line.leaf)
    });
    let elapsed =
        group.started_ms.map(|from| reader_turns::duration_label((scene.now_ms - from).max(0)));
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
    let line = if waiting { brand::orange().gamma_multiply(0.5) } else { brand::item_line() };
    painter.rect_stroke(pill, CornerRadius::same(255), Stroke::new(1.0, line), StrokeKind::Inside);
    let time = ui.input(|input| input.time);
    let spin_ink = if waiting { brand::orange() } else { brand::teal() };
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

/// A row for an earlier report of the turn: `› Earlier report · 18:06 · its first line`. Returns
/// whether it was clicked.
fn earlier_row(ui: &mut Ui, scene: &Scene<'_>, beat: &Beat, open: bool, column: f32) -> bool {
    let Part::Earlier(first) = &beat.part else { return false };
    let time = time_of(scene, beat);
    let first = (!first.is_empty()).then(|| plain_line(first));
    let label = std::iter::once("Earlier report".to_owned())
        .chain(time)
        .chain(first)
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    let (rect, response) = ui.allocate_exact_size(vec2(column, ROW_H), Sense::click());
    let hot = response.hovered() || open;
    let painter = ui.painter();
    let line = if hot { brand::field_line() } else { brand::card_line() };
    painter.rect_stroke(
        rect,
        CornerRadius::same(ROW_RADIUS),
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let ink = if response.hovered() { brand::text() } else { brand::soft() };
    paint_chevron(painter, pos2(rect.left() + 10.0 + 4.0, rect.center().y), open, ink);
    let text_x = rect.left() + 10.0 + CHEVRON_W;
    let galley =
        ellipsized(painter, &label, body(TEXT_SECONDARY), ink, rect.right() - 10.0 - text_x);
    painter.galley(pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The text before an end block cut into its summary (the first paragraph, when it is plain prose)
/// and the rest.
pub(crate) fn summary_split(before: &str) -> (Option<&str>, &str) {
    let before = before.trim();
    let (first, rest) = before.split_once("\n\n").unwrap_or((before, ""));
    let first = first.trim();
    let starts_block = first.starts_with(['#', '`', '-', '*', '|', '>', '<', '!'])
        || first.chars().next().is_some_and(|c| c.is_ascii_digit()) && first.contains(". ");
    if first.is_empty() || starts_block {
        return (None, before);
    }
    (Some(first), rest.trim())
}

fn semibold_markdown(text: &str) -> String {
    if text.contains("**") || text.contains("__") { text.to_owned() } else { format!("**{text}**") }
}

fn report(
    ui: &mut Ui,
    texts: &[&Row],
    column: f32,
    (took, footer): (Option<i64>, Option<&Footer>),
    fresh: bool,
) {
    Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::card_line()))
        .corner_radius(AGENT_RADIUS)
        .inner_margin(BUBBLE_PAD)
        .show(ui, |ui| {
            ui.set_width(column - f32::from(BUBBLE_PAD.left + BUBBLE_PAD.right) - 2.0);
            chat_text(ui, |ui| {
                for (n, row) in texts.iter().enumerate() {
                    if n > 0 {
                        ui.add_space(JOIN_GAP);
                    }
                    ui.push_id(row.seq, |ui| {
                        let ctx = ui.ctx().clone();
                        emoji_motion::fresh_scope(&ctx, fresh, || report_text(ui, &row.text));
                    });
                }
            });
            let files = footer.map_or(&[][..], |footer| footer.files.as_slice());
            let prs = footer.map_or(&[][..], |footer| footer.prs.as_slice());
            if took.is_some() || !files.is_empty() || !prs.is_empty() {
                card_footer(ui, took, files, prs);
            }
        });
}

fn report_text(ui: &mut Ui, text: &str) {
    let Some(split) = end_block::split(text) else {
        agent_markdown(ui, text);
        return;
    };
    let (summary, rest) = summary_split(split.before);
    let mut gap = false;
    let mut space = |ui: &mut Ui| {
        if std::mem::replace(&mut gap, true) {
            ui.add_space(JOIN_GAP);
        }
    };
    if let Some(summary) = summary {
        space(ui);
        ui.push_id("summary", |ui| agent_markdown(ui, &semibold_markdown(summary)));
    }
    if !rest.is_empty() {
        space(ui);
        ui.push_id("rest", |ui| agent_markdown(ui, rest));
    }
    if block_has_lines(&split.block) {
        space(ui);
        block(ui, &split.block);
    }
    let after = split.after.trim();
    if !after.is_empty() {
        space(ui);
        ui.push_id("after", |ui| agent_markdown(ui, after));
    }
}

fn block_has_lines(block: &EndBlock) -> bool {
    !block.done.is_empty() || block.needs_input() || !block.next.is_empty()
}

/// Done items with green ticks, an amber Needs you box only when it asks, Next as teal lines.
fn block(ui: &mut Ui, block: &EndBlock) {
    for (n, item) in block.done.iter().enumerate() {
        if n > 0 {
            ui.add_space(LINE_GAP);
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(TICK_W, BODY_PX * 1.4), Sense::hover());
            let time = ui.input(|input| input.time);
            paint_mark(
                ui.painter(),
                pos2(rect.left() + 7.0, rect.center().y),
                14.0,
                Mark::Done,
                time,
            );
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.push_id(("done", n), |ui| agent_markdown(ui, item));
            });
        });
    }
    let asks: Vec<&str> = block.asks().collect();
    if !asks.is_empty() {
        ui.add_space(ROW_GAP);
        Frame::new()
            .fill(brand::needs_fill())
            .stroke(Stroke::new(1.0, brand::struggle_line()))
            .corner_radius(CornerRadius::same(BOX_RADIUS))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.visuals_mut().override_text_color = Some(brand::amber());
                for (n, item) in asks.iter().enumerate() {
                    let text = if n == 0 {
                        format!("Needs you \u{b7} {item}")
                    } else {
                        (*item).to_owned()
                    };
                    ui.push_id(("needs", n), |ui| agent_markdown(ui, &text));
                }
            });
    }
    if !block.next.is_empty() {
        ui.add_space(ROW_GAP);
        ui.scope(|ui| {
            ui.visuals_mut().override_text_color = Some(brand::teal_text());
            for (n, item) in block.next.iter().enumerate() {
                ui.push_id(("next", n), |ui| agent_markdown(ui, &format!("\u{2192} {item}")));
            }
        });
    }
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

fn card_footer(ui: &mut Ui, took: Option<i64>, files: &[FileStat], prs: &[PrLink]) {
    ui.add_space(ROW_GAP + 2.0);
    let rule = ui.available_rect_before_wrap();
    ui.painter().hline(rule.x_range(), rule.top(), Stroke::new(1.0, brand::card_line()));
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
        for pr in prs {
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
