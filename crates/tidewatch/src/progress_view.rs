//! The Progress panel in the History card, top to bottom: the goal, the status line, Waiting on
//! you, the Needs you box, the Now card with every job once, then the Plan, Done, Decisions and
//! Links tabs, and the done check. Which side a tab shows is kept here.

use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tidewatch_core::prefs::RightPanel;

use egui::{
    CornerRadius, Frame, Margin, Rect, ScrollArea, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};
use tidewatch_core::link_board::LinkBoard;
use tidewatch_core::panel_rules::fresh;
use tidewatch_core::panel_state::{CheckSeen, MarkSeen};
use tidewatch_core::panel_view::Why;
use tidewatch_core::progress::{Ledger, State};

use crate::brand;
use crate::job_model::Card;
use crate::last_turn::LastTurn;
use crate::last_turn_view;
use crate::link_text::Text;
use crate::link_view::{self, LinkView};
use crate::meeseeks_model::Card as MeeseeksCard;
use crate::meeseeks_view;
use crate::panel_blocks::{self, Blocks};
use crate::progress_blocks::{self as blocks_view, Column, Facts, Steps};
use crate::progress_model::{
    self as model, Bar, BarKind, Lane, LaneKind, StageShape, TAGS, Tag, Tone, entries, stage_rows,
    stages_shown,
};
use crate::progress_now_view::{self as now_view, NowCard};
use crate::progress_sections::{Counts, Section, section_shown};
use crate::progress_sections_view as sections_view;
use crate::progress_state::TabLedger;
use crate::reader_view::ellipsized;
use crate::screen_kit::{Size, body, heading};

const WIDE_PAD: f32 = 22.0;
const NARROW_PAD: f32 = 14.0;
const NARROW_BELOW: f32 = 330.0;
/// Below this panel width a row puts its label over its value.
pub(crate) const STACK_BELOW: f32 = 360.0;
const GAP: f32 = 22.0;
const SMALL_GAP: f32 = 12.0;
const BAR_H: f32 = 5.0;
const BAR_MIN_W: f32 = 52.0;
const BAR_MAX_W: f32 = 120.0;
const BAR_GAP: f32 = 6.0;
const SPIN_EVERY: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Progress,
    Changes,
    History,
}

impl Side {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Progress => "Progress",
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
    all_entries: [bool; 3],
    verified_open: bool,
    all_rows: bool,
    all_done: bool,
    pub(crate) section: Section,
    pub(crate) links: LinkView,
}

impl TabState {
    /// Whether the list of `tag` shows all its entries.
    pub(crate) fn shows_all(&self, tag: Tag) -> bool {
        self.all_entries[tag.index()]
    }

    pub(crate) fn toggle_entries(&mut self, tag: Tag) {
        self.all_entries[tag.index()] ^= true;
    }

    pub(crate) fn verified_open(&self) -> bool {
        self.verified_open
    }

    pub(crate) fn toggle_verified(&mut self) {
        self.verified_open ^= true;
    }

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

    fn forget_short_folds(&mut self, counts: [usize; 3]) {
        for tag in TAGS {
            if counts[tag.index()] <= blocks_view::LIST_LIMIT {
                self.all_entries[tag.index()] = false;
            }
        }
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

    pub(crate) fn shown(&self, id: u64) -> Option<Side> {
        self.tabs.get(&id).and_then(|state| state.shown)
    }

    pub(crate) fn forget_except(&mut self, open: impl Fn(u64) -> bool) {
        self.tabs.retain(|id, _| open(*id));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Ask { job: u64, message: String },
    TakeOver,
    GiveUp,
    DoneCheck(crate::done_check_view::Action),
    CopyLink(String),
}

pub(crate) struct Input<'a> {
    pub(crate) ledger: Option<&'a TabLedger>,
    /// The questions the agent has open with its question tool, read from the Reader's rows.
    pub(crate) open: &'a [String],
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
    pub(crate) meeseeks: Option<&'a MeeseeksCard>,
    pub(crate) last_turn: Option<LastTurn>,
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

    /// A number for what wants the owner's eye: a question and the last turn's done check. It
    /// changes whenever either does, which is what makes them new.
    pub(crate) fn attention(&self) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let turn = self.last_turn.as_ref().and_then(LastTurn::attention);
        let asked = self.asked();
        if turn.is_none() && asked.is_none() {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        (turn, asked).hash(&mut hasher);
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
    if let Some(card) = input.meeseeks {
        gaps.before(ui);
        action = meeseeks_view::show(ui, width, card).map(|clicked| match clicked {
            meeseeks_view::Action::TakeOver => Action::TakeOver,
            meeseeks_view::Action::GiveUp => Action::GiveUp,
        });
    }
    let ledger = input.ledger_shown();
    let ledger = ledger.as_deref();
    let shape = input.meeseeks.map_or_else(StageShape::default, |card| card.shape);
    let tone = match (input.shown, ledger) {
        (Some(state), _) => model::tone_of(state),
        (None, Some(ledger)) => model::tone(ledger),
        (None, None) => Tone::Working,
    };
    let stages = ledger.map_or_else(Vec::new, |ledger| stage_rows(ledger, shape.kind));
    let lanes = model::lanes(&stages);
    let now = ledger.map(|ledger| model::now_line(ledger, tone, input.jobs, old, input.lead_job));
    if let (Some(ledger), Some(now)) = (ledger, now.as_ref()) {
        gaps.before(ui);
        header(ui, width, ledger, &input.blocks);
        ui.add_space(6.0);
        now_view::status_line(ui, column, now, &input.blocks);
    }
    if let Some(asked) = input.asked() {
        gaps.before_small(ui);
        blocks_view::asked_block(ui, column, &asked);
    }
    if let Some(needs) = crate::progress_sections::lane(&lanes, LaneKind::NeedsYou) {
        gaps.before_small(ui);
        now_view::needs_box(ui, column, &needs.rows);
    }
    let card = NowCard {
        texts: now.as_ref().map_or_else(Vec::new, |now| now_texts(now, &lanes)),
        wait: ledger.and_then(|ledger| model::wait_line(ledger, tone, input.jobs)),
        jobs: input.jobs,
        age: input.blocks.jobs.as_deref(),
    };
    if !card.is_empty() {
        gaps.before_small(ui);
        let picked = now_view::now_card(ui, column, &card);
        action = action.or(picked.map(|(job, message)| Action::Ask { job, message }));
    }
    let bars: Vec<Bar> = input.meeseeks.map_or_else(Vec::new, |card| {
        let mut bars = ledger.map_or_else(Vec::new, |ledger| model::bars(ledger, shape));
        bars.extend(card.checks_bar());
        bars
    });
    if !bars.is_empty() {
        gaps.before(ui);
        phase_bars(ui, width, &bars, tone);
    }
    if let Some(ledger) = ledger {
        gaps.before_small(ui);
        let report = Column { dim: old, ..column };
        let sections = Sections { ledger, stages: &stages, lanes: &lanes, tone, old };
        action = sections_block(ui, input, &sections, report, state).or(action);
    }
    if let Some(turn) = input.last_turn.as_ref() {
        gaps.before(ui);
        let picked = last_turn_view::show_check(ui, width, turn, input.blocks.turn.as_deref());
        action = picked.or(action);
    }
    if ledger.is_none()
        && let Some(board) = input.links.filter(|board| !board.is_empty())
    {
        gaps.before(ui);
        action = link_card(ui, width, stack, board, input, state).or(action);
    }
    action
}

/// What the Now card says the agent does: its note, else the steps under way.
fn now_texts<'a>(now: &'a model::Now, lanes: &[Lane<'a>]) -> Vec<&'a str> {
    if !now.text.trim().is_empty() {
        return vec![now.text.as_str()];
    }
    crate::progress_sections::lane(lanes, LaneKind::Doing)
        .map_or_else(Vec::new, |lane| lane.rows.iter().map(|step| step.row.text.trim()).collect())
}

fn old_heading(ui: &mut Ui, column: Column, shown: &mut bool) {
    if !std::mem::replace(shown, true) {
        blocks_view::section_label(ui, Column { dim: false, ..column }, "From the last turn", None);
        ui.add_space(4.0);
    }
}

/// What the tabs draw from: the report, its steps by stage and by lane.
struct Sections<'s, 'a> {
    ledger: &'a Ledger,
    stages: &'s [model::StageRows<'a>],
    lanes: &'s [Lane<'a>],
    tone: Tone,
    old: bool,
}

/// The tab row and the tab on show. A report from the last turn draws dimmed under one heading.
fn sections_block(
    ui: &mut Ui,
    input: &Input<'_>,
    sections: &Sections<'_, '_>,
    column: Column,
    state: &mut TabState,
) -> Option<Action> {
    let ledger = sections.ledger;
    let checked = entries(ledger, Tag::Verified).len() + entries(ledger, Tag::NotVerified).len();
    let links = input.links.map_or(0, LinkBoard::len);
    let counts = Counts::of(sections.lanes, &entries(ledger, Tag::Decisions), checked, links);
    state.forget_short_folds(TAGS.map(|tag| entries(ledger, tag).len()));
    if counts.done <= blocks_view::LIST_LIMIT {
        state.all_done = false;
    }
    let shown = section_shown(state.section, &counts);
    let typed = model::is_typed(ledger);
    let plan_empty = if typed { counts.plan == 0 } else { sections.stages.is_empty() };
    let tabs = counts.sections().len() > 1;
    if !tabs && plan_empty {
        return None;
    }
    if tabs {
        let plain = Column { dim: false, ..column };
        if let Some(picked) = sections_view::tabs(ui, plain, &counts, shown) {
            state.section = picked;
            ui.ctx().request_repaint();
        }
        ui.add_space(10.0);
    }
    let mut heading_shown = !sections.old;
    let has_content = match shown {
        Section::Plan => !plan_empty,
        Section::Done | Section::Decisions => true,
        Section::Links => false,
    };
    if has_content {
        old_heading(ui, column, &mut heading_shown);
    }
    let facts = Facts {
        marks: input.marks,
        checks: input.checks,
        time: input.time,
        today: crate::progress_glue::today(),
    };
    match shown {
        Section::Plan if typed => {
            let spin = (sections.tone == Tone::Working && !sections.old).then_some(input.time);
            let spinning = sections_view::plan(ui, column, sections.lanes, facts, spin);
            if spinning && input.animate {
                ui.ctx().request_repaint_after(SPIN_EVERY);
            }
        }
        Section::Plan => steps_block(ui, column, sections.stages, input, state),
        Section::Done => {
            if sections_view::done(ui, column, sections.lanes, facts, state.all_done) {
                state.all_done ^= true;
            }
            checked_lists(ui, ledger, column, state);
        }
        Section::Decisions => {
            let list = entries(ledger, Tag::Decisions);
            if sections_view::decisions(ui, column, &list, state.shows_all(Tag::Decisions)) {
                state.toggle_entries(Tag::Decisions);
            }
        }
        Section::Links => {
            let board = input.links.filter(|board| !board.is_empty())?;
            return link_card(ui, column.width, column.stack, board, input, state);
        }
    }
    None
}

/// Not verified, then Verified folded behind `Show N verified`, under the Done tab's steps.
fn checked_lists(ui: &mut Ui, ledger: &Ledger, column: Column, state: &mut TabState) {
    for tag in [Tag::NotVerified, Tag::Verified] {
        let list = entries(ledger, tag);
        if list.is_empty() {
            continue;
        }
        ui.add_space(14.0);
        if tag == Tag::Verified && !state.verified_open() {
            let text = format!("Show {} verified", list.len());
            if blocks_view::fold_link(ui, &text, "verified") {
                state.toggle_verified();
            }
            continue;
        }
        if blocks_view::list_block(ui, column, (tag, &list), state.shows_all(tag)) {
            state.toggle_entries(tag);
        }
        if tag == Tag::Verified && blocks_view::fold_link(ui, "Hide verified", "verified-hide") {
            state.toggle_verified();
        }
    }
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

/// The goal as the panel's title, wrapped, with the mark of a report the facts contradict beside
/// it or, when the title leaves no room, under it.
fn header(ui: &mut Ui, width: f32, ledger: &Ledger, blocks: &Blocks) {
    let narrow = width < NARROW_BELOW - 2.0 * NARROW_PAD;
    let title_size = if narrow { 15.0 } else { 17.0 };
    let painter = ui.painter().clone();
    let title =
        if ledger.title.trim().is_empty() { ledger.goal.trim() } else { ledger.title.trim() };
    let flag_w = blocks.out_of_date.map(|_| panel_blocks::out_of_date_width(&painter));
    let mut text = Text::new();
    text.run(title, &egui::epaint::text::TextFormat::simple(heading(title_size), brand::text()));
    let title = text.wrapped(width.max(40.0), 3).lay_out(&painter);
    let size = title.size();
    let single = size.y < title_size * 1.8;
    let beside = flag_w.is_some_and(|flag| single && size.x + 8.0 + flag <= width);
    let below = flag_w.is_some() && !beside;
    let extra = if below { Size::Tag.height() + 6.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, size.y + extra), Sense::hover());
    title
        .paint_selectable(
            ui,
            ui.id().with("progress-goal-text"),
            pos2(rect.left(), rect.top()),
            brand::muted(),
        )
        .on_hover_text(ledger.goal.trim());
    if let Some(why) = blocks.out_of_date {
        let (left, mid) = if beside {
            (rect.left() + size.x + 8.0, rect.top() + size.y / 2.0)
        } else {
            (rect.left(), rect.top() + size.y + 6.0 + Size::Tag.height() / 2.0)
        };
        panel_blocks::paint_out_of_date(ui, left, mid, why);
    }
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

/// How many bars fit in a row of `width` when none may be narrower than `min`, and so how the
/// phases wrap.
pub(crate) fn bar_columns(width: f32, count: usize, min: f32) -> usize {
    let fit = ((width + BAR_GAP) / (min.max(BAR_MIN_W) + BAR_GAP)).floor() as usize;
    fit.clamp(1, count.max(1))
}

fn phase_bars(ui: &mut Ui, width: f32, bars: &[Bar], tone: Tone) {
    let painter = ui.painter().clone();
    let labels: Vec<_> = bars
        .iter()
        .map(|bar| painter.layout_no_wrap(bar.label.clone(), body(12.0), brand::muted()))
        .collect();
    let widest = labels.iter().map(|galley| galley.size().x).fold(0.0, f32::max);
    let columns = bar_columns(width, bars.len(), widest.min(BAR_MAX_W));
    let col_w = (width - BAR_GAP * (columns - 1) as f32) / columns as f32;
    let label_h = 16.0;
    let row_h = BAR_H + 7.0 + label_h;
    for (line, chunk) in bars.chunks(columns).enumerate() {
        if line > 0 {
            ui.add_space(12.0);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
        for (index, bar) in chunk.iter().enumerate() {
            let left = rect.left() + (col_w + BAR_GAP) * index as f32;
            let column = Rect::from_min_size(pos2(left, rect.top()), vec2(col_w, row_h));
            paint_bar(ui, column, bar, tone, line * columns + index);
        }
    }
}

fn paint_bar(ui: &mut Ui, column: Rect, bar: &Bar, tone: Tone, index: usize) {
    let painter = ui.painter();
    let track = Rect::from_min_size(column.min, vec2(column.width(), BAR_H));
    let radius = CornerRadius::same((BAR_H / 2.0) as u8);
    match bar.kind {
        BarKind::Skipped => {
            let y = track.center().y;
            painter.extend(Shape::dashed_line(
                &[pos2(track.left() + 2.0, y), pos2(track.right() - 2.0, y)],
                Stroke::new(1.5, brand::faint().gamma_multiply(0.6)),
                4.0,
                3.0,
            ));
        }
        BarKind::Plain => {
            painter.rect_filled(track, radius, brand::field_line());
            if bar.fill > 0.0 {
                let fill = Rect::from_min_size(track.min, vec2(track.width() * bar.fill, BAR_H));
                let ink = if tone == Tone::Done { brand::done() } else { brand::teal() };
                painter.rect_filled(fill, radius, ink);
            }
        }
    }
    let ink = if bar.current { brand::text() } else { brand::muted() };
    let label = ellipsized(painter, &bar.label, body(12.0), ink, column.width());
    let at = pos2(column.left(), track.bottom() + 7.0);
    painter.galley(at, label, ink);
    let area = Rect::from_min_size(column.min, vec2(column.width(), column.height()));
    let tip = if bar.total == 0 {
        bar.label.clone()
    } else {
        format!("{}: {}/{}", bar.label, bar.done, bar.total)
    };
    ui.interact(area, ui.id().with(("progress-bar", index)), Sense::hover()).on_hover_text(tip);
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
