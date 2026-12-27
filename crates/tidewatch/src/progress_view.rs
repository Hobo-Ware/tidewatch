//! The Plan panel in the History card, top to bottom: the goal with the out of date mark, the one
//! status line with the agent's note, the Waiting on you cards, the timeline of every step with the
//! jobs under the lit one, and the Decisions, Not verified, Verified and Links blocks under it.
//! Which side a tab shows is kept here.

use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tidewatch_core::prefs::RightPanel;

use egui::{Frame, Margin, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use tidewatch_core::kind::Kind;
use tidewatch_core::link_board::LinkBoard;
use tidewatch_core::panel_rules::fresh;
use tidewatch_core::panel_state::{CheckSeen, MarkSeen};
use tidewatch_core::panel_view::Why;
use tidewatch_core::progress::{Ledger, State};

use crate::brand;
use crate::job_model::Card;
use crate::link_text::Text;
use crate::link_view::{self, LinkView};
use crate::panel_blocks::{self, Blocks};
use crate::plan_asks;
use crate::plan_asks_view::{self, Click};
use crate::plan_rail;
use crate::plan_rail_view;
use crate::progress_blocks::{self as blocks_view, Column, Facts, Steps};
use crate::progress_model::{self as model, Tag, Tone, entries, stage_rows, stages_shown};
use crate::progress_now_view::{self as now_view, Extras};
use crate::progress_sections_view as sections_view;
use crate::progress_state::TabLedger;
use crate::screen_kit::{TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, body, heading};
use crate::step_replies::Replies;

const WIDE_PAD: f32 = 22.0;
const NARROW_PAD: f32 = 14.0;
const NARROW_BELOW: f32 = 330.0;
/// Below this panel width a row puts its label over its value.
pub(crate) const STACK_BELOW: f32 = 360.0;
const GAP: f32 = 22.0;
const SMALL_GAP: f32 = 12.0;
const SPIN_EVERY: Duration = Duration::from_millis(40);
const GOAL_ROW_H: f32 = 22.0;
const MARK_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Progress,
    Changes,
    History,
}

impl Side {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Progress => "Plan",
            Self::Changes => "Changes",
            Self::History => "History",
        }
    }
}

pub(crate) const fn sides(has_progress: bool) -> &'static [Side] {
    if has_progress {
        &[Side::Progress, Side::Changes, Side::History]
    } else {
        &[Side::Changes, Side::History]
    }
}

impl From<RightPanel> for Side {
    fn from(panel: RightPanel) -> Self {
        match panel {
            RightPanel::Progress => Self::Progress,
            RightPanel::History => Self::History,
        }
    }
}

/// The side the card shows: Changes whenever the user chose it, else History until a ledger
/// exists, then the user's choice, else `first` (the Settings default).
pub(crate) fn side_shown(chosen: Option<Side>, has_ledger: bool, first: Side) -> Side {
    match (has_ledger, chosen) {
        (_, Some(Side::Changes)) => Side::Changes,
        (false, _) => Side::History,
        (true, Some(side)) => side,
        (true, None) => first,
    }
}

/// The switch of a folder tab with no repo: History has nothing to show there.
pub(crate) const fn folder_sides(has_progress: bool) -> &'static [Side] {
    if has_progress { &[Side::Progress, Side::Changes] } else { &[Side::Changes] }
}

pub(crate) fn folder_side_shown(chosen: Option<Side>, has_ledger: bool, first: Side) -> Side {
    match side_shown(chosen, has_ledger, first) {
        Side::History => Side::Changes,
        side => side,
    }
}

/// What the panel remembers of one tab while the app runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct TabState {
    pub(crate) chosen: Option<Side>,
    pub(crate) shown: Option<Side>,
    pub(crate) pane: Option<crate::pane_tabs::PaneTab>,
    seen: Option<u64>,
    seen_links: Option<u64>,
    all_rows: bool,
    pub(crate) links: LinkView,
    pub(crate) asked_jobs: crate::job_model::AskedJobs,
}

impl TabState {
    /// Whether the panel has something new for the owner that it has not shown yet.
    pub(crate) fn unseen(&self, attention: Option<u64>) -> bool {
        attention.is_some() && self.seen != attention
    }

    /// Whether a link began to need action since the panel last showed the links.
    pub(crate) fn unseen_links(&self, alerts: Option<u64>) -> bool {
        alerts.is_some() && self.seen_links != alerts
    }

    pub(crate) fn show_all_rows(&self) -> bool {
        self.all_rows
    }

    pub(crate) fn toggle_rows(&mut self) {
        self.all_rows ^= true;
    }
}

#[derive(Default)]
pub(crate) struct Memory {
    tabs: HashMap<u64, TabState>,
}

impl Memory {
    pub(crate) fn tab(&mut self, id: u64) -> &mut TabState {
        self.tabs.entry(id).or_default()
    }

    /// The preview is what the right pane of `id` shows.
    pub(crate) fn previews(&self, id: u64) -> bool {
        let chosen = self.tabs.get(&id).and_then(|state| state.pane);
        chosen == Some(crate::pane_tabs::PaneTab::Preview)
    }

    pub(crate) fn shown(&self, id: u64) -> Option<Side> {
        self.tabs.get(&id).and_then(|state| state.shown)
    }

    pub(crate) fn forget_except(&mut self, open: impl Fn(u64) -> bool) {
        self.tabs.retain(|id, _| open(*id));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Ask {
        job: u64,
        message: String,
    },
    CopyLink(String),
    /// Bring the question card forward, where answers happen.
    Answer,
    /// Put this text in the tab's message box and focus it; nothing is sent.
    Prefill(String),
}

pub(crate) struct Input<'a> {
    pub(crate) ledger: Option<&'a TabLedger>,
    /// The questions the agent has open with its question tool, read from the Reader's rows.
    pub(crate) open: &'a [String],
    /// The chat on screen shows the answer card, so the panel does not ask the same again.
    pub(crate) asked_in_chat: bool,
    /// The agent works on after the ledger asked the owner something (`panel_rules.rs` in core).
    pub(crate) stale: bool,
    pub(crate) jobs: &'a [Card],
    /// The board's lead job, the one every surface shows.
    pub(crate) lead_job: Option<u64>,
    pub(crate) now_ms: i64,
    pub(crate) time: f64,
    /// Whether things that turn may ask for frames.
    pub(crate) animate: bool,
    /// The side shown first once a ledger exists.
    pub(crate) first: Side,
    /// The state the tab shows everywhere, when the agent reported one that still stands.
    pub(crate) shown: Option<State>,
    /// What the agent shared and Tidewatch found, kept for the life of the tab.
    pub(crate) links: Option<&'a LinkBoard>,
    /// The repos (`owner/name` in lower case) a forwarder delivers for, which the link rows call live.
    pub(crate) link_live: &'a HashSet<String>,
    /// How many times a link began to need action; the Progress switch shows a dot while the panel
    /// has not shown the links since.
    pub(crate) link_alerts: Option<u64>,
    /// The age of each block, and whether the facts contradict the report.
    pub(crate) blocks: Blocks,
    /// The steps Tidewatch ticked itself.
    pub(crate) marks: &'a [MarkSeen],
    /// The checks Tidewatch ran and saw finish.
    pub(crate) checks: &'a [CheckSeen],
    /// What the owner wrote back about the steps only they can do.
    pub(crate) replies: &'a Replies,
}

impl Input<'_> {
    /// The ledger as the panel reads it: the report with its question and wait taken out when the
    /// facts contradict it.
    fn ledger_shown(&self) -> Option<std::borrow::Cow<'_, Ledger>> {
        self.ledger.map(|known| fresh(&known.ledger, self.stale))
    }

    /// The questions the owner is asked: the report's.
    fn asked(&self) -> Option<model::Asked> {
        match self.ledger_shown() {
            Some(ledger) => model::asked(self.open, &ledger),
            None => model::asked(self.open, &Ledger::default()),
        }
    }

    /// A number for what wants the owner's eye: a question. It changes whenever the question
    /// does, which is what makes it new.
    pub(crate) fn attention(&self) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let asked = self.asked()?;
        let mut hasher = DefaultHasher::new();
        asked.hash(&mut hasher);
        Some(hasher.finish())
    }

    /// Whether the report on show was saved before the turn that runs now.
    fn holds_last_turn(&self) -> bool {
        matches!(self.blocks.out_of_date, Some(Why::DoneButTurnRunning | Why::OlderThanTurn))
    }
}

fn pad_of(width: f32) -> f32 {
    if width < NARROW_BELOW { NARROW_PAD } else { WIDE_PAD }
}

pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    input: &Input<'_>,
    state: &mut TabState,
) -> Option<Action> {
    let mut action = None;
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("progress-panel"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let pad = pad_of(rect.width()) as i8;
    state.seen = input.attention();
    state.seen_links = input.link_alerts;
    let stack = rect.width() < STACK_BELOW;
    ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        Frame::new().inner_margin(Margin::symmetric(pad, pad)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            action = content(ui, input, state, stack);
        });
    });
    action
}

/// The Plan tab of an agent that has not reported yet.
pub(crate) fn show_empty(ui: &mut Ui, rect: Rect) {
    let pad = pad_of(rect.width());
    let area = rect.shrink(pad);
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("plan-empty"));
    child.label(egui::RichText::new(EMPTY_TITLE).font(heading(TEXT_BODY)).color(brand::text()));
    child.add_space(4.0);
    child.label(egui::RichText::new(EMPTY_HINT).size(TEXT_SECONDARY).color(brand::muted()));
}

const EMPTY_TITLE: &str = "No plan yet";
const EMPTY_HINT: &str =
    "The agent reports its plan, its steps and where it is as soon as it starts real work.";

/// The space between two blocks: none before the first.
struct Gaps(bool);

impl Gaps {
    fn before(&mut self, ui: &mut Ui) {
        if std::mem::replace(&mut self.0, true) {
            ui.add_space(GAP);
        }
    }

    fn before_small(&mut self, ui: &mut Ui) {
        if std::mem::replace(&mut self.0, true) {
            ui.add_space(SMALL_GAP);
        }
    }
}

fn content(ui: &mut Ui, input: &Input<'_>, state: &mut TabState, stack: bool) -> Option<Action> {
    let width = ui.available_width();
    let mut action = None;
    let mut gaps = Gaps(false);
    let old = input.holds_last_turn();
    let column = Column { width, stack, dim: false };
    let ledger = input.ledger_shown();
    let ledger = ledger.as_deref();
    let tone = match (input.shown, ledger) {
        (Some(state), _) => model::tone_of(state),
        (None, Some(ledger)) => model::tone(ledger),
        (None, None) => Tone::Working,
    };
    let stages = ledger.map_or_else(Vec::new, |ledger| stage_rows(ledger, Kind::default()));
    let now = ledger.map(|ledger| model::now_line(ledger, tone, input.jobs, old, input.lead_job));
    if let (Some(ledger), Some(now)) = (ledger, now.as_ref()) {
        gaps.before(ui);
        goal_row(ui, column, &input.blocks);
        header(ui, width, ledger);
        ui.add_space(8.0);
        let parts = blocks_view::now_parts(now, &input.blocks, input.blocks.out_of_date.is_some());
        now_view::status_line(ui, column, now, &parts);
        if let Some(note) = note_of(now, &stages) {
            ui.add_space(4.0);
            now_view::note_line(ui, column, note);
        }
    }
    let asked = input.asked().filter(|_| !input.asked_in_chat);
    let you = ledger.map_or_else(Vec::new, model::you_asks);
    let asks = plan_asks::asks(asked.as_ref(), &you, input.links, input.replies);
    if !asks.is_empty() {
        gaps.before_small(ui);
        action = plan_asks_view::show(ui, column, &asks).map(|click| match click {
            Click::Answer => Action::Answer,
            Click::Prefill(text) => Action::Prefill(text),
        });
    }
    let extras = Extras {
        wait: ledger.and_then(|ledger| model::wait_line(ledger, tone, input.jobs)),
        jobs: input.jobs,
        age: input.blocks.jobs.as_deref(),
    };
    if let Some(ledger) = ledger {
        gaps.before_small(ui);
        let report = Column { dim: old, ..column };
        let plan = Plan { ledger, stages: &stages, extras: &extras };
        action = plan_block(ui, input, &plan, report, state).or(action);
    } else if !extras.is_empty() {
        gaps.before_small(ui);
        let picked = now_view::extras(ui, column, &extras);
        action = picked.map(|(job, message)| Action::Ask { job, message }).or(action);
    }
    if ledger.is_none()
        && let Some(board) = input.links.filter(|board| !board.is_empty())
    {
        gaps.before(ui);
        action = link_card(ui, width, stack, board, input, state).or(action);
    }
    action
}

/// The agent's note, unless it only says what a step already says.
fn note_of<'a>(now: &'a model::Now, stages: &[model::StageRows<'_>]) -> Option<&'a str> {
    let text = now.text.trim();
    let repeats = stages
        .iter()
        .flat_map(|stage| &stage.rows)
        .any(|row| row.text.trim().eq_ignore_ascii_case(text));
    (!text.is_empty() && !repeats).then_some(text)
}

/// What the plan draws from: the report, its steps by stage and what goes under the lit step.
struct Plan<'s, 'a> {
    ledger: &'a Ledger,
    stages: &'s [model::StageRows<'a>],
    extras: &'s Extras<'s>,
}

/// Every step, then Decisions, Not verified, Verified and Links, each only when it holds something
/// and always open. A report from the last turn draws its steps dimmed.
fn plan_block(
    ui: &mut Ui,
    input: &Input<'_>,
    plan: &Plan<'_, '_>,
    column: Column,
    state: &mut TabState,
) -> Option<Action> {
    let ledger = plan.ledger;
    let decisions = entries(ledger, Tag::Decisions);
    let checked = [Tag::NotVerified, Tag::Verified].map(|tag| (tag, entries(ledger, tag)));
    let mut action = None;
    let mut gaps = Gaps(false);
    let timeline = model::is_typed(ledger) && !plan.stages.is_empty();
    if !timeline && !plan.extras.is_empty() {
        gaps.before(ui);
        let picked = now_view::extras(ui, Column { dim: false, ..column }, plan.extras);
        action = picked.map(|(job, message)| Action::Ask { job, message });
    }
    if !plan.stages.is_empty() {
        gaps.before(ui);
        let facts = Facts {
            marks: input.marks,
            checks: input.checks,
            time: input.time,
            today: crate::progress_glue::today(),
        };
        if timeline {
            let tick = |row: &model::ItemRow<'_>| {
                let ticked = panel_blocks::ticked_by_tidewatch(input.marks, row.text);
                panel_blocks::tick(row.mark, ticked)
            };
            let replied = |step: &str| input.replies.answered(step);
            let rail = plan_rail::rail(plan.stages, facts.today, tick, replied);
            let picked = plan_rail_view::show(ui, column, &rail, (facts, plan.extras));
            action = picked.map(|(job, message)| Action::Ask { job, message });
        } else {
            steps_block(ui, column, plan.stages, input, state);
        }
    }
    if !decisions.is_empty() {
        gaps.before(ui);
        sections_view::decisions(ui, column, &decisions);
    }
    for (tag, list) in checked.iter().filter(|(_, list)| !list.is_empty()) {
        gaps.before(ui);
        blocks_view::list_block(ui, column, (*tag, list));
    }
    let Some(board) = input.links.filter(|board| !board.is_empty()) else { return action };
    gaps.before(ui);
    link_card(ui, column.width, column.stack, board, input, state).or(action)
}

fn link_card(
    ui: &mut Ui,
    width: f32,
    stack: bool,
    board: &LinkBoard,
    input: &Input<'_>,
    state: &mut TabState,
) -> Option<Action> {
    let links = link_view::Links {
        board,
        live: input.link_live,
        now_ms: input.now_ms,
        age: input.blocks.links.as_deref(),
        stack,
    };
    let copied = link_view::show(ui, width, &links, &mut state.links);
    copied.map(Action::CopyLink)
}

/// `GOAL` at the left and, when the facts contradict the report, the out of date mark at the
/// right with how much happened since.
fn goal_row(ui: &mut Ui, column: Column, blocks: &Blocks) {
    let painter = ui.painter().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, GOAL_ROW_H), Sense::hover());
    let mid = rect.center().y;
    let label =
        painter.layout_no_wrap("GOAL".to_owned(), heading(TEXT_TAG), column.ink(brand::muted()));
    let label_w = label.size().x;
    painter.galley(pos2(rect.left(), mid - label.size().y / 2.0), label, brand::muted());
    let Some(why) = blocks.out_of_date else { return };
    let tag_w = panel_blocks::out_of_date_width(&painter);
    let since = blocks.since.as_deref().map(since_short).map(|text| {
        painter.layout_no_wrap(format!("\u{b7} {text}"), body(TEXT_TAG), brand::muted())
    });
    let since_w = since.as_ref().map_or(0.0, |text| text.size().x + MARK_GAP);
    let with_since = label_w + MARK_GAP + tag_w + since_w <= rect.width();
    let total = tag_w + if with_since { since_w } else { 0.0 };
    let left = (rect.right() - total).max(rect.left() + label_w + MARK_GAP);
    panel_blocks::paint_out_of_date(ui, left, mid, why);
    if let (Some(since), true) = (since, with_since) {
        let at = pos2(left + tag_w + MARK_GAP, mid - since.size().y / 2.0);
        painter.galley(at, since, brand::muted());
    }
}

/// `8 things happened since` as `8 since`; an answer count reads as it is.
pub(crate) fn since_short(since: &str) -> String {
    since.replace(" things happened since", " since").replace(" thing happened since", " since")
}

/// The goal as the panel's title, wrapped.
fn header(ui: &mut Ui, width: f32, ledger: &Ledger) {
    let narrow = width < NARROW_BELOW - 2.0 * NARROW_PAD;
    let title_size = if narrow { 15.0 } else { 17.0 };
    let painter = ui.painter().clone();
    let title =
        if ledger.title.trim().is_empty() { ledger.goal.trim() } else { ledger.title.trim() };
    let mut text = Text::new();
    text.run(title, &egui::epaint::text::TextFormat::simple(heading(title_size), brand::text()));
    let title = text.wrapped(width.max(40.0), 3).lay_out(&painter);
    let (rect, _) = ui.allocate_exact_size(vec2(width, title.size().y), Sense::hover());
    title
        .paint_selectable(
            ui,
            ui.id().with("progress-goal-text"),
            pos2(rect.left(), rect.top()),
            brand::muted(),
        )
        .on_hover_text(ledger.goal.trim());
}

/// Where pills of `row_h` tall, `gap` apart, sit when they flow in rows of `width`: the top left
/// of each, and the height of everything.
pub(crate) fn flow(widths: &[f32], width: f32, row_h: f32, gap: f32) -> (Vec<(f32, f32)>, f32) {
    let mut at = Vec::with_capacity(widths.len());
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for pill in widths {
        if x > 0.0 && x + pill > width {
            x = 0.0;
            y += row_h + gap;
        }
        at.push((x, y));
        x += pill + gap;
    }
    (at, if widths.is_empty() { 0.0 } else { y + row_h })
}

fn steps_block(
    ui: &mut Ui,
    column: Column,
    stages: &[model::StageRows<'_>],
    input: &Input<'_>,
    state: &mut TabState,
) {
    let all = state.show_all_rows();
    let shown = stages_shown(stages, all);
    let hidden = stages.len() - shown.len();
    let folds = stages.iter().any(|stage| stage.over) && stages.iter().any(|stage| !stage.over);
    let steps = Steps {
        stages: &shown,
        marks: input.marks,
        checks: input.checks,
        time: input.time,
        today: crate::progress_glue::today(),
    };
    let spinning = blocks_view::steps_block(ui, column, &steps);
    if spinning && input.animate {
        ui.ctx().request_repaint_after(SPIN_EVERY);
    }
    if !folds {
        state.all_rows = false;
        return;
    }
    let text = if all {
        "Show less".to_owned()
    } else {
        format!("Show {hidden} finished stage{}", if hidden == 1 { "" } else { "s" })
    };
    ui.add_space(4.0);
    if blocks_view::fold_link(ui, &text, "stages") {
        state.toggle_rows();
    }
}

#[cfg(test)]
mod tests;
