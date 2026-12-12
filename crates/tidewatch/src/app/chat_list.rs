//! The chat list, the window's left column: Today, then a folding section per repo with its tabs
//! as chat rows (a head's `···` menu acts on its repo, an agent that needs you is marked in its
//! own place), and a footer that holds every way to add: New agent and the `+` menu.

use std::sync::Arc;

use egui::{
    Align2, CornerRadius, FontId, Id, Margin, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2,
};
use stdusk_egui::widgets::{menu_item, style_menu};
use tidewatch_core::avatar::Avatar;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::status::AgentStatus;

use super::frame::FrameIntent;
use super::repos::RepoCommand;
use super::{Tidewatch, wall_ms};
use crate::agent_avatar::{self, Face};
use crate::brand;
use crate::commands::Command;
use crate::icons::Icon;
use crate::job_model::{TabJob, lane_line, tab_job};
use crate::light;
use crate::pane::{Body, FirstPrompt, Pane};
use crate::progress_model::{TabRing, short_position, tab_ring};
use crate::reader_view::ellipsized;
use crate::repo_terminal;
use crate::screen_kit::{
    Size, body, heading, icon_button, keyed_button_width, paint_caps, primary_button_keyed,
};
use crate::tabs::{Action, Step, Tabs};
use crate::today_folds::Fold;
use crate::{agent_status_line, overview_view, restart_agent, status_view};

mod repo_menu;
mod terminal_button;

pub(crate) const LIST_W: f32 = 248.0;
pub(crate) const ROW_H: f32 = 46.0;
const HEAD_H: f32 = 28.0;
const HEAD_GAP: f32 = 12.0;
const PAD_X: i8 = 8;
const PAD_Y: i8 = 8;
const ROW_RADIUS: u8 = 9;
const ROW_INSET: f32 = 8.0;
const FACE: f32 = 24.0;
const FACE_GAP: f32 = 10.0;
const TITLE_PX: f32 = 14.0;
const LINE_PX: f32 = 12.0;
const LINES_GAP: f32 = 2.0;
const SIDE_SLOT: f32 = 22.0;
const RING_R: f32 = 8.0;
const RING_W: f32 = 2.5;
const CARET: f32 = 4.0;
const HEAD_PX: f32 = 12.0;
const CLOSE_GLYPH: &str = "\u{00d7}";
const CLOSE_PX: f32 = 18.0;
const TOOL_PX: f32 = 15.0;
const FOOTER_H: f32 = 56.0;
const DOCK_GAP: f32 = 12.0;
const NEEDS_LINE: f32 = 0.28;
const NEEDS_TINT: f32 = 0.1;
const SHORT_ROW_H: f32 = 32.0;
const FOLD_DONE_FROM: usize = 3;
const NEW_AGENT: &str = "New agent";
const EMPTY_LINE: &str = "No agents yet";
const DRAFT_LINE: &str = "New tab, nothing starts until Start";

/// The ledger's, the leading job's and the tokens' words for a tab's tooltip.
#[derive(Default)]
pub(crate) struct TabTip {
    pub(crate) ring: Option<TabRing>,
    pub(crate) job: Option<TabJob>,
    /// The tab's tokens and what Tidewatch cost, as the lines of its tooltip.
    pub(crate) tokens: Option<String>,
    /// `4 agents running`, while the tab's agent has subagents going.
    pub(crate) agents: Option<String>,
}

/// What an agent row keeps besides its title. `tip` is only called while the row is hovered.
#[derive(Default)]
pub(crate) struct TabExtras<'a> {
    pub(crate) tip: Option<Box<dyn Fn() -> TabTip + 'a>>,
    pub(crate) avatar: Option<Arc<Avatar>>,
    pub(crate) can_draw: bool,
    pub(crate) line: String,
    /// One command has run for long: an orange dot takes the place of the status.
    pub(crate) long: bool,
    /// The lead job's share done and whether it stalled, drawn as a ring at the row's end.
    pub(crate) ring: Option<(f32, bool)>,
}

/// One repo's section: its group, its head and whether it is folded.
pub(crate) struct Section {
    pub(crate) group: usize,
    pub(crate) label: String,
    pub(crate) folded: bool,
    /// The repo's `>_` button: whether its terminal is on show and what its shells did.
    pub(crate) terminal: terminal_button::State,
    pub(crate) done_shown: bool,
}

/// The Today row at the top.
pub(crate) struct Today<'a> {
    pub(crate) on: bool,
    pub(crate) line: String,
    pub(crate) needs: &'a [(String, usize)],
}

#[derive(Default)]
pub(crate) struct ListOut {
    /// Each drawn tab row with its index in the whole list.
    pub(crate) rows: Vec<(usize, Rect)>,
    pub(crate) fold: Option<usize>,
    pub(crate) today: bool,
    pub(crate) next_needs: bool,
    pub(crate) new_tab: bool,
    pub(crate) terminal: Option<usize>,
    /// What a section head's menu asked for, and for which repo.
    pub(crate) repo: Option<(usize, repo_menu::Pick)>,
    pub(crate) add: Option<Add>,
    pub(crate) empty: Option<usize>,
    pub(crate) done_fold: Option<usize>,
    /// A row's eye: peek at its tab, with the row's top.
    pub(crate) peek: Option<(u64, f32)>,
    /// A row's split icon: show its chat next to the active one.
    pub(crate) beside: Option<u64>,
    /// The agent row under the pointer, with its top.
    pub(crate) hovered: Option<(u64, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Add {
    Repo,
    Task,
}

/// What the rows of one frame are drawn from, so the headless tests can build it with plain data.
pub(crate) struct Inputs<'a, 'b, T, E> {
    pub(crate) tabs: &'a Tabs<Pane<T>>,
    pub(crate) sections: &'a [Section],
    pub(crate) today: Today<'a>,
    pub(crate) now: f64,
    pub(crate) extras: E,
    /// The chats on show side by side; empty when the active one is alone.
    pub(crate) beside: &'a [u64],
    pub(crate) marker: std::marker::PhantomData<&'b ()>,
}

impl Tidewatch {
    pub(super) fn show_chat_list(&mut self, ui: &mut egui::Ui, now: f64, frame: &mut FrameIntent) {
        if self.welcome.is_some() {
            return;
        }
        let needs = self.waiting_by_repo();
        let sections = self.sections();
        let today = Today { on: self.overview, line: self.today_line(), needs: &needs };
        let now_ms = wall_ms() as i64;
        let table = self.catalog.table();
        let extras = |id| self.row_extras(id, (now, now_ms), table);
        let mut out = ListOut::default();
        egui::Panel::left("chat-list")
            .exact_size(LIST_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(brand::sidebar())
                    .inner_margin(Margin::symmetric(PAD_X, PAD_Y)),
            )
            .show(ui, |ui| {
                let area = ui.max_rect() + Margin::symmetric(PAD_X, PAD_Y);
                light::sky(ui.painter(), ui.ctx().content_rect(), area);
                let inputs = Inputs {
                    beside: self.chats_on_show(),
                    tabs: &self.tabs,
                    sections: &sections,
                    today,
                    now,
                    extras,
                    marker: std::marker::PhantomData,
                };
                out = chat_list(ui, &inputs, &mut frame.actions);
            });
        let picked_a_row = frame.actions.iter().any(|action| matches!(action, Action::Select(_)));
        let on = today_after(self.overview, out.today, picked_a_row);
        if on != self.overview {
            self.overview = on;
            self.settings = None;
        }
        if out.new_tab {
            frame.actions.push(Action::New);
        }
        self.hovered_row = out.hovered;
        if let Some((tab, top)) = out.peek {
            self.toggle_peek(tab, top, ui.ctx());
        }
        if let Some(tab) = out.beside {
            self.open_beside(tab, ui.ctx());
        }
        if out.next_needs {
            self.next_needs(ui.ctx());
        }
        if let Some(group) = out.empty {
            frame.actions.extend([Action::ShowGroup(group), Action::New]);
        }
        if out.terminal.is_some() {
            frame.terminal = out.terminal;
        }
        if let Some((group, pick)) = out.repo {
            let (actions, command) = repo_pick(group, pick);
            frame.actions.extend(actions);
            if command.is_some() {
                frame.repo_command = command;
            }
        }
        match out.add {
            Some(Add::Repo) => frame.repo_command = Some(RepoCommand::Open),
            Some(Add::Task) => self.open_new_task_dialog(),
            None => {}
        }
        if let Some(group) = out.fold {
            let dir = self.workspaces[group].dir().to_path_buf();
            self.today_folds.flip(&dir, Fold::ChatsFolded);
        }
        if let Some(group) = out.done_fold {
            let dir = self.workspaces[group].dir().to_path_buf();
            self.today_folds.flip(&dir, Fold::DoneShown);
        }
    }

    pub(super) fn next_needs(&mut self, ctx: &egui::Context) {
        let Some(index) = next_needing(&self.tabs) else { return };
        self.overview = false;
        self.settings = None;
        reveal(ctx, self.tabs.items()[index].id);
        self.dispatch(Action::Select(index), ctx);
    }

    fn sections(&self) -> Vec<Section> {
        let showing = self.terminal_showing().then(|| self.tabs.active_group());
        self.workspaces
            .iter()
            .enumerate()
            .map(|(group, workspace)| {
                let shells = repo_terminal::shells(&self.tabs, group);
                let ids = shells.iter().map(|&index| self.tabs.items()[index].id);
                Section {
                    group,
                    terminal: terminal_button::State {
                        on: showing == Some(group),
                        mark: self.terminals.mark(ids),
                    },
                    folded: self.today_folds.has(workspace.dir(), Fold::ChatsFolded),
                    done_shown: self.today_folds.has(workspace.dir(), Fold::DoneShown),
                    label: workspace.chip_label(),
                }
            })
            .collect()
    }

    fn today_line(&self) -> String {
        let agents =
            self.tabs.items().iter().filter_map(|tab| tab.pane.agent.as_ref()).filter(|agent| {
                !agent_status_line::is_ready(agent.first_prompt, agent.run.shown_tone())
            });
        let (needs, working) =
            agents.fold((0, 0), |(needs, working), agent| match agent.run.shown_tone() {
                Tone::Needs | Tone::Blocked => (needs + 1, working),
                Tone::Working => (needs, working + 1),
                _ => (needs, working),
            });
        today_line(needs, working)
    }

    fn row_extras<'s>(
        &'s self,
        id: u64,
        (now, now_ms): (f64, i64),
        table: &'s tidewatch_core::agents::AgentTable,
    ) -> TabExtras<'s> {
        let agent = self.tabs.agent(id);
        let can_draw = agent
            .and_then(|agent| table.get(&agent.run.agent_id))
            .is_some_and(|agent| tidewatch_core::avatar_ask::can_draw(agent.wiring));
        let board = self.job_live.board(id);
        let job_agent = self.job_agent(id);
        let job = board.and_then(|board| tab_job(board, now_ms, job_agent));
        let status = agent.map_or_else(String::new, |agent| {
            status_words(agent.first_prompt, agent.run.status(), agent.run.shown_tone())
        });
        let telling = agent.is_some_and(|agent| {
            says_more_than_its_dot(agent.first_prompt, agent.run.shown_tone())
        });
        let plan = self.progress.ledger(id).and_then(|known| short_position(&known.ledger));
        let job_line = board.and_then(|board| lane_line(board, now_ms, job_agent));
        let long = agent.and_then(|agent| agent.run.long_step(now)).map(|long| long.line());
        let said = long.clone().or_else(|| telling.then(|| status.clone()));
        let line = row_line([said, plan, job_line], status);
        TabExtras {
            tip: Some(Box::new(move || TabTip {
                ring: self
                    .progress
                    .ledger(id)
                    .map(|known| tab_ring(&known.ledger, self.ledger_stale(id))),
                job: self
                    .job_live
                    .board(id)
                    .and_then(|board| tab_job(board, now_ms, self.job_agent(id))),
                tokens: self.tab_spend_tip(id),
                agents: crate::subagents_model::running_line(self.subagent_live.running(id)),
            })),
            avatar: self.avatar_live.get(id).cloned(),
            can_draw,
            line,
            long: long.is_some(),
            ring: job.map(|job| (job.fraction, job.stalled)),
        }
    }
}

/// The Today row's second line: who needs you and who works, or that nothing waits.
pub(crate) fn today_after(on: bool, clicked_today: bool, picked_a_row: bool) -> bool {
    clicked_today || (on && !picked_a_row)
}

pub(crate) fn today_line(needs: usize, working: usize) -> String {
    let mut parts = Vec::new();
    if needs > 0 {
        parts.push(if needs == 1 { "1 needs you".to_owned() } else { format!("{needs} need you") });
    }
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    if parts.is_empty() { "Nothing waits on you".to_owned() } else { parts.join(" \u{b7} ") }
}

/// What a section menu's pick asks of the frame: its repo shown first, then what New agent, Add
/// service or Close does for the repo on show.
fn repo_pick(group: usize, pick: repo_menu::Pick) -> (Vec<Action>, Option<RepoCommand>) {
    let show = Action::ShowGroup(group);
    match pick {
        repo_menu::Pick::NewAgent => (vec![show, Action::New], None),
        repo_menu::Pick::AddService => (vec![show], Some(RepoCommand::AddService)),
        repo_menu::Pick::Close => (vec![show], Some(RepoCommand::Close)),
    }
}

/// The right edge of the list's rows, where the strip's Find an agent field ends too.
pub(crate) fn rows_right() -> f32 {
    LIST_W - f32::from(PAD_X)
}

/// The status a chat row says, `Ready` exactly when the tab's header does; an open question or a
/// report that needs the owner (`shown`) wins over the raw status.
pub(crate) fn status_words(first_prompt: FirstPrompt, status: &AgentStatus, shown: Tone) -> String {
    if agent_status_line::is_ready(first_prompt, shown) {
        "Ready".to_owned()
    } else if shown != Tone::of(status) {
        status_view::label(shown).to_owned()
    } else {
        status_view::describe(status).replace(" - ", ", ")
    }
}

/// A chat row's one line under its title: the status only when the dot does not say it already,
/// then where the plan stands, then the lead job; the status in words when none of them is there.
pub(crate) fn row_line(parts: [Option<String>; 3], status: String) -> String {
    let shown: Vec<String> = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
    if shown.is_empty() { status } else { shown.join(" \u{b7} ") }
}

pub(crate) fn says_more_than_its_dot(first_prompt: FirstPrompt, shown: Tone) -> bool {
    agent_status_line::is_ready(first_prompt, shown)
        || !matches!(shown, Tone::Working | Tone::Done | Tone::Shell)
}

fn finished<T>(pane: &Pane<T>) -> bool {
    pane.agent.as_ref().is_some_and(|agent| {
        let tone = agent.run.shown_tone();
        tone == Tone::Done && !agent_status_line::is_ready(agent.first_prompt, tone)
    })
}

pub(crate) fn next_needing<T>(tabs: &Tabs<Pane<T>>) -> Option<usize> {
    let count = tabs.items().len();
    (1..=count)
        .map(|step| (tabs.active() + step) % count)
        .find(|&index| needs_you(&tabs.items()[index].pane))
}

fn reveal_id() -> Id {
    Id::new("chat-list-reveal")
}

pub(crate) fn reveal(ctx: &egui::Context, id: u64) {
    ctx.data_mut(|data| data.insert_temp(reveal_id(), id));
}

fn take_reveal(ctx: &egui::Context) -> Option<u64> {
    ctx.data_mut(|data| data.remove_temp::<u64>(reveal_id()))
}

/// A drawn row: its place in the whole list and where it sits on screen.
struct Slot {
    index: usize,
    rect: Rect,
}

pub(crate) fn chat_list<'a, 'b, T, E>(
    ui: &mut egui::Ui,
    inputs: &Inputs<'a, 'b, T, E>,
    actions: &mut Vec<Action>,
) -> ListOut
where
    E: Fn(u64) -> TabExtras<'b>,
{
    let mut out = ListOut::default();
    let full = ui.available_rect_before_wrap();
    let today = today_row(ui, &inputs.today);
    out.today = today.row;
    out.next_needs = today.count;
    ui.add_space(4.0);
    repo_menu::forget_placed(ui.ctx());
    let dock_top = full.bottom() - FOOTER_H;
    let rows_h = (dock_top - DOCK_GAP - ui.next_widget_position().y).max(ROW_H);
    let revealed = take_reveal(ui.ctx());
    let mut drag = None;
    let mut waiting = Vec::new();
    let scroll = egui::ScrollArea::vertical()
        .id_salt("chat-list-scroll")
        .auto_shrink([false, false])
        .max_height(rows_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let several = inputs.sections.len() > 1;
            for section in inputs.sections {
                let rows = section_rows(inputs.tabs, section);
                let head = section_head(ui, section, &rows, several);
                if head.fold {
                    out.fold = Some(section.group);
                }
                if head.terminal {
                    out.terminal = Some(section.group);
                }
                if let Some(pick) = head.pick {
                    out.repo = Some((section.group, pick));
                }
                let mut slots = Vec::new();
                for &index in &rows.shown {
                    let tab = &inputs.tabs.items()[index];
                    let on_show = index == inputs.tabs.active() || inputs.beside.contains(&tab.id);
                    let selected = on_show && !inputs.today.on;
                    let shown = chat_row(ui, inputs, index, selected, actions);
                    if revealed == Some(tab.id) {
                        ui.scroll_to_rect(shown.rect, Some(egui::Align::Center));
                    }
                    if let Some(tool) = shown.tool {
                        match tool {
                            RowTool::Peek => out.peek = Some((tab.id, shown.rect.top())),
                            RowTool::Beside => out.beside = Some(tab.id),
                        }
                    }
                    if shown.hovered && tab.pane.agent.is_some() {
                        out.hovered = Some((tab.id, shown.rect.top()));
                    }
                    if needs_you(&tab.pane) {
                        waiting.push((tab.id, shown.rect));
                    }
                    if shown.dragging
                        && let Some(pointer) = shown.pointer
                    {
                        drag = Some((section.group, slots.len(), pointer.y));
                    }
                    slots.push(Slot { index, rect: shown.rect });
                    out.rows.push((index, shown.rect));
                }
                if let Some((group, from, y)) = drag
                    && group == section.group
                {
                    drag_feedback(ui, &slots, from, y, actions);
                    drag = None;
                }
                if section.folded {
                    continue;
                }
                if rows.agents == 0 && empty_row(ui).clicked() {
                    out.empty = Some(section.group);
                }
                let foldable =
                    rows.done_folded > 0 || (section.done_shown && rows.done >= FOLD_DONE_FROM);
                if foldable && done_row(ui, rows.done, rows.done_folded == 0).clicked() {
                    out.done_fold = Some(section.group);
                }
            }
        });
    if let Some(id) = needs_pill(ui, scroll.inner_rect, &waiting) {
        reveal(ui.ctx(), id);
    }
    let footer = footer(ui, full);
    out.new_tab = footer.new_tab;
    out.add = footer.add;
    out
}

struct SectionRows {
    shown: Vec<usize>,
    agents: usize,
    waiting: usize,
    done: usize,
    done_folded: usize,
}

fn section_rows<T>(tabs: &Tabs<Pane<T>>, section: &Section) -> SectionRows {
    let all = repo_terminal::others(tabs, section.group);
    let waiting = all.iter().filter(|&&index| needs_you(&tabs.items()[index].pane)).count();
    let done = all.iter().filter(|&&index| finished(&tabs.items()[index].pane)).count();
    let fold_done = !section.done_shown && done >= FOLD_DONE_FROM;
    let keeps = |index: usize| {
        let pane = &tabs.items()[index].pane;
        if section.folded {
            needs_you(pane)
        } else {
            !(fold_done && finished(pane) && index != tabs.active())
        }
    };
    let shown: Vec<usize> = all.iter().copied().filter(|&index| keeps(index)).collect();
    let done_folded = if section.folded || !fold_done { 0 } else { all.len() - shown.len() };
    SectionRows { shown, agents: all.len(), waiting, done, done_folded }
}

/// A pill at the list's bottom or top edge while a row that needs the owner is scrolled out of
/// sight; a click asks for that row to be scrolled into view.
fn needs_pill(ui: &mut egui::Ui, clip: Rect, waiting: &[(u64, Rect)]) -> Option<u64> {
    let below: Vec<u64> = waiting
        .iter()
        .filter(|(_, rect)| rect.center().y > clip.bottom())
        .map(|(id, _)| *id)
        .collect();
    let above: Vec<u64> = waiting
        .iter()
        .filter(|(_, rect)| rect.center().y < clip.top())
        .map(|(id, _)| *id)
        .collect();
    let mut picked = None;
    for (ids, at_bottom) in [(below, true), (above, false)] {
        let Some(&first) = (if at_bottom { ids.first() } else { ids.last() }) else { continue };
        let word = if at_bottom { "below" } else { "above" };
        let text = format!("{} {word}", ids.len());
        let galley = ui.painter().layout_no_wrap(text, heading(LINE_PX), brand::sidebar());
        let size = galley.size() + vec2(20.0, 8.0);
        let y = if at_bottom { clip.bottom() - size.y - 6.0 } else { clip.top() + 6.0 };
        let rect = Rect::from_min_size(pos2(clip.center().x - size.x / 2.0, y), size);
        let resp = ui.interact(rect, Id::new(("needs-pill", at_bottom)), Sense::click());
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::new(("needs-pill-layer", at_bottom)),
        ));
        painter.rect_filled(rect, CornerRadius::same(u8::MAX), brand::needs());
        painter.galley(rect.center() - galley.size() / 2.0, galley, brand::sidebar());
        let label = if ids.len() == 1 { "agent needs" } else { "agents need" };
        if resp
            .on_hover_text(format!("{} {label} you {word}", ids.len()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            picked = Some(first);
        }
    }
    picked
}

fn drag_feedback(ui: &egui::Ui, slots: &[Slot], from: usize, y: f32, actions: &mut Vec<Action>) {
    ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Grabbing);
    let overlay = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Middle, Id::new("chat_drag_overlay")));
    overlay.rect_stroke(
        slots[from].rect,
        CornerRadius::same(ROW_RADIUS),
        Stroke::new(2.0, brand::teal()),
        StrokeKind::Inside,
    );
    if let Some(step) = drag_step(slots, from, y) {
        actions.push(Action::Move(slots[from].index, step));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowTool {
    Peek,
    Beside,
}

struct Shown {
    hovered: bool,
    tool: Option<RowTool>,
    rect: Rect,
    dragging: bool,
    pointer: Option<egui::Pos2>,
}

fn chat_row<'a, 'b, T, E>(
    ui: &mut egui::Ui,
    inputs: &Inputs<'a, 'b, T, E>,
    index: usize,
    selected: bool,
    actions: &mut Vec<Action>,
) -> Shown
where
    E: Fn(u64) -> TabExtras<'b>,
{
    let tab = &inputs.tabs.items()[index];
    let agent = tab.pane.agent.as_ref();
    let draft = matches!(tab.pane.body, Body::Draft(_));
    let TabExtras { tip, avatar, can_draw, line, long, ring } =
        agent.map_or_default(|_| (inputs.extras)(tab.id));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let resp = ui.interact(rect, Id::new(("chat-row", tab.id)), Sense::click_and_drag());
    let hovered = resp.contains_pointer();
    let painter = ui.painter().clone();
    row_look(&painter, rect, selected, hovered);
    if needs_you(&tab.pane) {
        paint_needs(&painter, rect, selected || hovered);
    }
    let face = agent.map(|agent| Face::of(&agent.agent_name, &agent.run.agent_id, avatar));
    let face_rect = face_rect(rect);
    match &face {
        Some(face) => {
            if agent_avatar::paint_face(ui.ctx(), &painter, face_rect, face)
                && let Some(avatar) = face.avatar()
            {
                agent_avatar::hover(ui, face_rect, tab.id, avatar);
            }
        }
        None => terminal_button::paint_plate(&painter, face_rect, brand::soft()),
    }
    let label = crate::tab_title::label(agent, &tab.title);
    let second = if agent.is_some() { line } else { DRAFT_LINE.to_owned() };
    let on_show = index == inputs.tabs.active() || inputs.beside.contains(&tab.id);
    let tools: &[RowTool] = match (hovered && agent.is_some() && !draft, on_show) {
        (false, _) => &[],
        (true, true) if !inputs.today.on => &[],
        (true, _) => &[RowTool::Beside, RowTool::Peek],
    };
    let side_w = SIDE_SLOT * (1 + tools.len()) as f32;
    let text_right = rect.right() - ROW_INSET - side_w - 4.0;
    let look = if selected {
        Title::Selected
    } else if draft {
        Title::Draft
    } else if finished(&tab.pane) {
        Title::Quiet
    } else {
        Title::Plain
    };
    paint_lines(&painter, rect, (&label, &second), text_right, look);
    let side = Rect::from_center_size(
        pos2(rect.right() - ROW_INSET - SIDE_SLOT / 2.0, rect.center().y),
        vec2(SIDE_SLOT, SIDE_SLOT),
    );
    let mut tool = None;
    for (n, each) in tools.iter().enumerate() {
        let spot = side.translate(vec2(-SIDE_SLOT * (n + 1) as f32, 0.0));
        let (icon, tip) = match each {
            RowTool::Peek => (Icon::Eye, "Peek without leaving this chat (Space)"),
            RowTool::Beside => (Icon::Columns, "Show next to this chat"),
        };
        let tool_resp = ui.interact(spot, Id::new(("chat-tool", tab.id, n)), Sense::click());
        let ink = if tool_resp.hovered() { brand::text() } else { brand::muted() };
        let font = FontId::proportional(TOOL_PX);
        painter.text(spot.center(), Align2::CENTER_CENTER, icon.glyph(), font, ink);
        if tool_resp.on_hover_text(tip).clicked() {
            tool = Some(*each);
        }
    }
    let mut close = false;
    if hovered {
        let close_resp = ui.interact(side, Id::new(("chat-close", tab.id)), Sense::click());
        let ink = if close_resp.hovered() { brand::text() } else { brand::muted() };
        painter.text(
            side.center(),
            Align2::CENTER_CENTER,
            CLOSE_GLYPH,
            FontId::proportional(CLOSE_PX),
            ink,
        );
        close = close_resp.on_hover_text(format!("Close ({})", Command::CloseTab.keys())).clicked();
    } else if long {
        painter.circle_filled(side.center(), status_view::DOT / 2.0, brand::orange());
    } else if let Some((fraction, stalled)) = ring {
        paint_ring(&painter, side.center(), fraction, stalled);
    } else if let Some(agent) = agent {
        status_view::paint_dot(ui, side.center(), agent.run.shown_tone(), inputs.now);
    }
    let menu = avatar_menu(face.as_ref().is_some_and(|face| face.avatar().is_some()), can_draw);
    tab_menu(&resp, tab.id, tab.pane.agent.is_some(), menu);
    let number = repo_terminal::others(inputs.tabs, tab.group)
        .iter()
        .position(|&i| i == index)
        .map_or(0, |position| position + 2);
    let resp = if agent.is_some() {
        resp.on_hover_ui(|ui| {
            let second = crate::tab_title::subtitle(agent, &tab.title);
            let TabTip { ring, job, tokens, agents } =
                tip.map_or_else(TabTip::default, |tip| tip());
            let tip = tab_tip(&label, &second, number, job.as_ref());
            let ring = ring.as_ref().map(|ring| ring.tip.as_str());
            let tip = tip_lines(&tip, [ring, agents.as_deref(), tokens.as_deref()]);
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(egui::Label::new(tip));
        })
    } else {
        resp.on_hover_text(tab_tip(&label, &label, number, None))
    };
    if close {
        actions.push(Action::Close(index));
    } else if tool.is_none() && resp.clicked() {
        actions.push(Action::Select(index));
    }
    let dragging = resp.dragged() && ui.input(|input| input.pointer.is_decidedly_dragging());
    Shown { hovered, tool, rect, dragging, pointer: resp.interact_pointer_pos() }
}

fn face_rect(row: Rect) -> Rect {
    Rect::from_center_size(
        pos2(row.left() + ROW_INSET + FACE / 2.0, row.center().y),
        vec2(FACE, FACE),
    )
}

/// Fills the selected row with the teal of the nav and a hovered one with the item grey.
fn row_look(painter: &egui::Painter, rect: Rect, selected: bool, hovered: bool) {
    let fill = if selected {
        Some(brand::teal_nav())
    } else if hovered {
        Some(brand::item())
    } else {
        None
    };
    if let Some(fill) = fill {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), fill);
    }
    if selected {
        crate::screen_kit::paint_picked_light(painter, rect);
    }
}

/// The light ground is grey, so a see-through amber turns brown on it; there the row takes a solid fill.
fn needs_row_fill() -> egui::Color32 {
    match brand::mode() {
        brand::Mode::Dark => brand::needs().gamma_multiply(NEEDS_TINT),
        brand::Mode::Light => brand::needs_fill(),
    }
}

fn paint_needs(painter: &egui::Painter, rect: Rect, filled: bool) {
    if !filled {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), needs_row_fill());
    }
    if brand::mode() == brand::Mode::Dark {
        painter.add(light::tint(rect, f32::from(ROW_RADIUS), brand::needs(), NEEDS_TINT));
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(ROW_RADIUS),
        Stroke::new(1.0, brand::needs().gamma_multiply(NEEDS_LINE)),
        egui::StrokeKind::Inside,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Title {
    Plain,
    Selected,
    Draft,
    Quiet,
}

fn paint_lines(
    painter: &egui::Painter,
    row: Rect,
    (title, line): (&str, &str),
    right: f32,
    look: Title,
) {
    let x = row.left() + ROW_INSET + FACE + FACE_GAP;
    let width = (right - x).max(1.0);
    let title_font = if look == Title::Selected { heading(TITLE_PX) } else { body(TITLE_PX) };
    let title_ink = match look {
        Title::Selected => brand::teal_text(),
        Title::Quiet => brand::soft(),
        Title::Plain | Title::Draft => brand::text(),
    };
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_owned(), title_font, title_ink);
    job.sections[0].format.italics = look == Title::Draft;
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let title = painter.layout_job(job);
    let mut job =
        egui::text::LayoutJob::simple_singleline(line.to_owned(), body(LINE_PX), brand::muted());
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let line = painter.layout_job(job);
    let total = title.size().y + LINES_GAP + line.size().y;
    let top = row.center().y - total / 2.0;
    painter.galley(pos2(x, top), title, title_ink);
    painter.galley(pos2(x, top + total - line.size().y), line, brand::muted());
}

fn paint_ring(painter: &egui::Painter, center: egui::Pos2, fraction: f32, stalled: bool) {
    painter.circle_stroke(center, RING_R, Stroke::new(RING_W, brand::item_line()));
    let ink = if stalled { brand::orange() } else { brand::teal() };
    let steps = 32;
    let reach = fraction.clamp(0.0, 1.0);
    let lit = (steps as f32 * reach).ceil() as usize;
    if lit == 0 {
        return;
    }
    let points: Vec<egui::Pos2> = (0..=lit)
        .map(|step| {
            let angle = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * reach * step as f32 / lit as f32;
            center + RING_R * vec2(angle.cos(), angle.sin())
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(RING_W, ink)));
}

struct TodayClicks {
    row: bool,
    count: bool,
}

fn today_row(ui: &mut egui::Ui, today: &Today<'_>) -> TodayClicks {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let painter = ui.painter().clone();
    row_look(&painter, rect, today.on, resp.hovered());
    let face = face_rect(rect);
    overview_view::paint_today_face(&painter, face);
    let right = rect.right() - ROW_INSET - SIDE_SLOT - 4.0;
    let look = if today.on { Title::Selected } else { Title::Plain };
    paint_lines(&painter, rect, ("Overview", &today.line), right, look);
    let total: usize = today.needs.iter().map(|(_, count)| count).sum();
    let mut count = false;
    if total > 0 {
        let side = Rect::from_center_size(
            pos2(rect.right() - ROW_INSET - SIDE_SLOT / 2.0, rect.center().y),
            vec2(SIDE_SLOT, SIDE_SLOT),
        );
        overview_view::paint_count(&painter, side.center(), total);
        count = ui
            .interact(side, Id::new("today-needs-count"), Sense::click())
            .on_hover_text(format!("Next agent that needs you ({})", Command::NextNeeds.keys()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }
    let row = resp
        .on_hover_text(overview_view::button_tip(&Command::Overview.keys(), today.needs))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    TodayClicks { row: row && !count, count }
}

struct Head {
    fold: bool,
    pick: Option<repo_menu::Pick>,
    terminal: bool,
}

fn section_head(ui: &mut egui::Ui, section: &Section, rows: &SectionRows, several: bool) -> Head {
    ui.add_space(HEAD_GAP);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::click());
    let dev_open = repo_menu::dev_open(&section.label);
    let open = dev_open || egui::Popup::is_id_open(ui.ctx(), repo_menu::menu_id(section.group));
    let pointed = resp.contains_pointer();
    let on = section.terminal.on;
    let painter = ui.painter().clone();
    if on {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), brand::teal_nav());
    } else if pointed {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), brand::item());
    }
    let ink = match (on, pointed) {
        (true, _) => brand::teal_text(),
        (false, true) => brand::soft(),
        (false, false) => brand::faint(),
    };
    let caret_zone = caret_rect(rect);
    let caret_resp =
        ui.interact(caret_zone, Id::new(("repo-head-caret", section.group)), Sense::click());
    let caret_ink = if caret_resp.hovered() { brand::text() } else { ink };
    let caret = pos2(rect.left() + ROW_INSET + CARET, rect.center().y);
    paint_caret(&painter, caret, section.folded, caret_ink);
    let tail = if section.folded && rows.waiting > 0 {
        Some((format!("{} waiting", rows.waiting), brand::needs()))
    } else if section.folded {
        Some((rows.agents.to_string(), brand::faint()))
    } else {
        None
    };
    let tail =
        tail.map(|(text, color)| (painter.layout_no_wrap(text, heading(HEAD_PX), color), color));
    let tail_x = tail.as_ref().map(|(galley, _)| rect.right() - ROW_INSET - galley.size().x);
    let more = repo_menu::more_rect(rect);
    let shows_terminal =
        pointed || open || on || section.terminal.mark != repo_terminal::Mark::Quiet;
    let x = caret.x + CARET + 8.0;
    let mut label_end = tail_x.unwrap_or(more.left());
    if pointed || open {
        label_end = label_end.min(more.left());
    }
    if shows_terminal {
        label_end = label_end.min(terminal_button::rect(rect).left());
    }
    let font = if on { heading(HEAD_PX) } else { body(HEAD_PX) };
    let mut job = egui::text::LayoutJob::simple_singleline(section.label.clone(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((label_end - x - 8.0).max(1.0));
    let label = painter.layout_job(job);
    painter.galley(pos2(x, rect.center().y - label.size().y / 2.0), label, ink);
    let terminal = shows_terminal
        && terminal_button::button(
            ui,
            section.group,
            terminal_button::rect(rect),
            section.terminal,
        )
        .on_hover_text(terminal_button::tip(section.terminal.mark))
        .clicked();
    let mut toggled = false;
    if pointed || open {
        toggled = repo_menu::more_button(ui, section.group, more, open)
            .on_hover_text(format!("{} actions", section.label))
            .clicked();
    } else if let (Some((galley, color)), Some(at)) = (tail, tail_x) {
        painter.galley(pos2(at, rect.center().y - galley.size().y / 2.0), galley, color);
    }
    let command = if dev_open || resp.secondary_clicked() {
        Some(egui::SetOpenCommand::Bool(true))
    } else if toggled {
        Some(egui::SetOpenCommand::Toggle)
    } else {
        None
    };
    let repo = repo_menu::Repo { label: &section.label, tabs: rows.agents, can_close: several };
    let pick = repo_menu::menu(ui, section.group, rect, command, &repo);
    let verb = if section.folded { "Unfold" } else { "Fold" };
    let fold = caret_resp.on_hover_text(format!("{verb} {}", section.label)).clicked();
    let shown = resp
        .on_hover_text(format!("Show {}", section.label))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    Head { fold, pick, terminal: terminal || (shown && !fold && !on) }
}

fn caret_rect(head: Rect) -> Rect {
    Rect::from_min_max(head.min, pos2(head.left() + ROW_INSET + CARET * 2.0 + 8.0, head.bottom()))
}

fn paint_caret(painter: &egui::Painter, center: egui::Pos2, folded: bool, ink: egui::Color32) {
    let points = if folded {
        vec![center + vec2(-2.0, -CARET), center + vec2(-2.0, CARET), center + vec2(3.0, 0.0)]
    } else {
        vec![center + vec2(-CARET, -2.0), center + vec2(CARET, -2.0), center + vec2(0.0, 3.0)]
    };
    painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
}

struct FooterOut {
    new_tab: bool,
    add: Option<Add>,
}

fn footer(ui: &mut egui::Ui, full: Rect) -> FooterOut {
    let top = full.bottom() - FOOTER_H;
    ui.painter().hline(full.x_range(), top, Stroke::new(1.0, brand::sidebar_line()));
    let area = Rect::from_min_max(pos2(full.left(), top + 12.0), full.max);
    let mut out = FooterOut { new_tab: false, add: None };
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let plus_w = Size::Compact.height();
            let width = keyed_button_width(ui, NEW_AGENT, &Command::NewTab.keys(), Size::Compact);
            ui.add_space(((ui.available_width() - width - plus_w - 6.0) / 2.0).max(0.0));
            out.new_tab =
                primary_button_keyed(ui, NEW_AGENT, &Command::NewTab.keys(), true, Size::Compact)
                    .on_hover_text("A new agent in the repo on show")
                    .clicked();
            let plus = icon_button(ui, Icon::More, "Open a repo or start a task", Size::Compact);
            out.add = repo_menu::add_menu(ui, &plus);
        });
    });
    out
}

fn empty_row(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), SHORT_ROW_H), Sense::click());
    let painter = ui.painter();
    let line = if resp.hovered() { brand::faint() } else { brand::item_line() };
    let inner = rect.shrink2(vec2(ROW_INSET, 2.0));
    paint_dashed(painter, inner, line);
    let mid = inner.center().y;
    let caps_left = paint_caps(painter, inner.right() - 8.0, mid, &Command::NewTab.keys());
    let ink = if resp.hovered() { brand::teal_text() } else { brand::muted() };
    let text = ellipsized(painter, EMPTY_LINE, body(LINE_PX), ink, caps_left - inner.left() - 18.0);
    painter.galley(pos2(inner.left() + 10.0, mid - text.size().y / 2.0), text, ink);
    resp.on_hover_text("Start an agent in this repo")
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn paint_dashed(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.0, color);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        painter.extend(Shape::dashed_line(&[*from, *to], stroke, 4.0, 3.0));
    }
}

/// The row that folds a repo's finished agents: `3 done` while folded, `Hide 3 done` while shown.
fn done_row(ui: &mut egui::Ui, count: usize, shown: bool) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), SHORT_ROW_H), Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), brand::item());
    }
    let ink = if resp.hovered() { brand::text() } else { brand::muted() };
    let text = if shown { format!("Hide {count} done") } else { format!("{count} done") };
    let x = rect.left() + ROW_INSET + FACE + FACE_GAP;
    let galley = painter.layout_no_wrap(text, body(LINE_PX), ink);
    let mid = rect.center().y;
    painter.galley(pos2(x, mid - galley.size().y / 2.0), galley.clone(), ink);
    paint_caret(painter, pos2(x + galley.size().x + 10.0, mid), !shown, ink);
    let tip = if shown { "Fold the finished agents" } else { "Show the finished agents" };
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AvatarMenu {
    None,
    Picture,
    Letter,
}

fn avatar_menu(has_picture: bool, can_draw: bool) -> AvatarMenu {
    match (has_picture, can_draw) {
        (false, false) => AvatarMenu::None,
        (true, _) => AvatarMenu::Picture,
        (false, true) => AvatarMenu::Letter,
    }
}

/// `tip` followed by each of `lines` that is there, one to a line.
fn tip_lines(tip: &str, lines: [Option<&str>; 3]) -> String {
    lines.into_iter().flatten().fold(tip.to_owned(), |all, line| format!("{all}\n{line}"))
}

fn tab_tip(label: &str, name: &str, number: usize, job: Option<&TabJob>) -> String {
    let keys = number.checked_sub(1).map(Command::SelectTab).map_or_default(Command::keys);
    let place = if number <= 9 && !keys.is_empty() {
        format!("Tab {number} ({keys})")
    } else {
        format!("Tab {number}")
    };
    let head = if label == name { label.to_owned() } else { format!("{label}\n{name}") };
    match job {
        Some(job) => format!("{head}\n{place}\n{}", job.tip),
        None => format!("{head}\n{place}"),
    }
}

fn tab_menu(resp: &egui::Response, tab: u64, agent: bool, menu: AvatarMenu) {
    if !agent {
        return;
    }
    resp.context_menu(|ui| {
        style_menu(ui);
        if menu_item(ui, restart_agent::LABEL, "").clicked() {
            restart_agent::choose(ui.ctx(), tab);
            ui.close();
        }
        if menu == AvatarMenu::None {
            return;
        }
        ui.separator();
        agent_avatar::menu_items(ui, tab, menu == AvatarMenu::Picture);
    });
}

/// The swap a drag asks for: the pointer past the middle of the next row above or below. Asked
/// again every frame, so a long drag moves the row one place at a time.
fn drag_step(slots: &[Slot], from: usize, pointer_y: f32) -> Option<Step> {
    let after = slots.get(from + 1);
    let before = from.checked_sub(1).and_then(|n| slots.get(n));
    if after.is_some_and(|slot| pointer_y > slot.rect.center().y) {
        Some(Step::Right)
    } else if before.is_some_and(|slot| pointer_y < slot.rect.center().y) {
        Some(Step::Left)
    } else {
        None
    }
}

pub(super) fn needs_you<T>(pane: &Pane<T>) -> bool {
    pane.agent
        .as_ref()
        .is_some_and(|agent| matches!(agent.run.shown_tone(), Tone::Needs | Tone::Blocked))
}

#[cfg(test)]
mod tests;
