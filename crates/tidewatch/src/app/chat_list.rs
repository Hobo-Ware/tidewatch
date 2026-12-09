//! The chat list, the window's left column: Today, then a folding section per repo with its
//! pinned main row and its tabs as chat rows (a head's `···` menu acts on its repo), the Open
//! repo... row after the last section, and the New agent button.

use std::sync::Arc;

use egui::{
    Align2, CornerRadius, FontId, Id, Margin, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2,
};
use stdusk_core::progress::Progress;
use stdusk_core::terminal::{CmdState, PtyTerm};
use stdusk_egui::widgets::style_menu;
use tidewatch_core::avatar::Avatar;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::status::AgentStatus;

use super::frame::FrameIntent;
use super::repos::RepoCommand;
use super::{Tidewatch, wall_ms};
use crate::agent_avatar::{self, Face};
use crate::brand;
use crate::commands::Command;
use crate::job_model::{TabJob, lane_line, tab_job};
use crate::pane::{Body, FirstPrompt, Pane};
use crate::progress_model::{TabRing, position, tab_ring};
use crate::screen_kit::{Size, body, heading, primary_button_keyed};
use crate::tabs::{Action, Step, Tabs};
use crate::today_folds::Fold;
use crate::{agent_status_line, overview_view, status_view};

mod main_row;
mod repo_menu;

pub(crate) const LIST_W: f32 = 248.0;
pub(crate) const ROW_H: f32 = 46.0;
/// A row that also shows where the agent's plan stands.
const ROW_H_PLAN: f32 = 62.0;
const HEAD_H: f32 = 28.0;
const PAD_X: i8 = 8;
const PAD_Y: i8 = 8;
const ROW_RADIUS: u8 = 9;
const ROW_INSET: f32 = 8.0;
const FACE: f32 = 28.0;
const FACE_GAP: f32 = 10.0;
const TITLE_PX: f32 = 14.0;
const LINE_PX: f32 = 12.0;
const LINES_GAP: f32 = 2.0;
const SIDE_SLOT: f32 = 22.0;
const DOT: f32 = 8.0;
const RING_R: f32 = 8.0;
const RING_W: f32 = 2.5;
const CARET: f32 = 4.0;
const HEAD_PX: f32 = 12.0;
const CLOSE_GLYPH: &str = "\u{00d7}";
const CLOSE_PX: f32 = 18.0;
const FOOTER_H: f32 = 64.0;
const DOCK_GAP: f32 = 4.0;
const NEW_AGENT: &str = "New agent";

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
    /// The line under the title: the lead job's `21% · 1h 52m`, else the status in words.
    pub(crate) line: String,
    /// Where the agent's report puts it in its plan: `Build \u{b7} stage 2 of 4`.
    pub(crate) plan: Option<String>,
    /// The lead job's share done and whether it stalled, drawn as a ring at the row's end.
    pub(crate) ring: Option<(f32, bool)>,
}

/// One repo's section: its group, its head and whether it is folded.
pub(crate) struct Section {
    pub(crate) group: usize,
    pub(crate) label: String,
    pub(crate) folded: bool,
    /// The repo's main row: whether its shell runs a command, and its tooltip.
    pub(crate) main: (bool, String),
    /// The second line of the main row: its branch.
    pub(crate) branch: String,
    /// Whether the folder is a git repo; a task folder has no main row, since it has no checkout.
    pub(crate) repo: bool,
}

/// The Today row at the top.
pub(crate) struct Today<'a> {
    pub(crate) on: bool,
    pub(crate) line: String,
    pub(crate) needs: &'a [(String, usize)],
}

#[derive(Default)]
pub(crate) struct ListOut {
    /// Each drawn tab row with its index in the whole list, the main rows included.
    pub(crate) rows: Vec<(usize, Rect)>,
    /// The group whose section head was clicked.
    pub(crate) fold: Option<usize>,
    pub(crate) today: bool,
    pub(crate) new_tab: bool,
    /// What a section head's menu asked for, and for which repo.
    pub(crate) repo: Option<(usize, repo_menu::Pick)>,
    /// Which add row at the end of the list was clicked.
    pub(crate) add: Option<Add>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Add {
    Repo,
    Task,
}

/// What the rows of one frame are drawn from, so the headless tests can build it with plain data.
pub(crate) struct Inputs<'a, 'b, T, S, E> {
    pub(crate) tabs: &'a Tabs<Pane<T>>,
    pub(crate) sections: &'a [Section],
    pub(crate) today: Today<'a>,
    pub(crate) now: f64,
    pub(crate) signals: S,
    pub(crate) extras: E,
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
        let extras = |id| self.row_extras(id, now_ms, table);
        let mut out = ListOut::default();
        egui::Panel::left("chat-list")
            .exact_size(LIST_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(brand::sidebar())
                    .inner_margin(Margin::symmetric(PAD_X, PAD_Y))
                    .stroke(Stroke::new(1.0, brand::sidebar_line())),
            )
            .show(ui, |ui| {
                let inputs = Inputs {
                    tabs: &self.tabs,
                    sections: &sections,
                    today,
                    now,
                    signals: tab_signals,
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
    }

    fn sections(&self) -> Vec<Section> {
        self.workspaces
            .iter()
            .enumerate()
            .map(|(group, workspace)| {
                let (label, dir) = (workspace.chip_label(), workspace.dir());
                let branch = self.bases.get(dir);
                let running = self
                    .tabs
                    .in_group(group)
                    .find(|(_, tab)| tab.pinned)
                    .is_some_and(|(_, tab)| tab_signals(&tab.pane).1 == CmdState::Running);
                Section {
                    group,
                    main: (running, main_row::tip(&label, branch, running)),
                    branch: branch.unwrap_or("shell").to_owned(),
                    repo: workspace.is_repo(),
                    folded: self.today_folds.has(dir, Fold::ChatsFolded),
                    label,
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
        now_ms: i64,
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
        let line = row_line(board.and_then(|board| lane_line(board, now_ms, job_agent)), status);
        let plan = self.progress.ledger(id).and_then(|known| position(&known.ledger));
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
            plan,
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

/// A chat row's second line: the lead job's line when a job runs, else the status in words.
pub(crate) fn row_line(job: Option<String>, status: String) -> String {
    job.unwrap_or(status)
}

/// A drawn row: its place in the whole list and where it sits on screen.
struct Slot {
    index: usize,
    rect: Rect,
}

pub(crate) fn chat_list<'a, 'b, T, S, E>(
    ui: &mut egui::Ui,
    inputs: &Inputs<'a, 'b, T, S, E>,
    actions: &mut Vec<Action>,
) -> ListOut
where
    S: Fn(&Pane<T>) -> (Progress, CmdState),
    E: Fn(u64) -> TabExtras<'b>,
{
    let mut out = ListOut::default();
    let full = ui.available_rect_before_wrap();
    if today_row(ui, &inputs.today).clicked() {
        out.today = true;
    }
    ui.add_space(4.0);
    repo_menu::forget_placed(ui.ctx());
    let dock_top = full.bottom() - FOOTER_H;
    let rows_h = (dock_top - DOCK_GAP - ui.next_widget_position().y).max(ROW_H);
    let mut drag = None;
    egui::ScrollArea::vertical()
        .id_salt("chat-list-scroll")
        .auto_shrink([false, false])
        .max_height(rows_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let floated = floated(inputs.tabs);
            if !floated.is_empty() {
                needs_head(ui, floated.len());
                for &index in &floated {
                    let selected = index == inputs.tabs.active() && !inputs.today.on;
                    let shown = chat_row(ui, inputs, index, selected, actions);
                    out.rows.push((index, shown.rect));
                }
            }
            for section in inputs.sections {
                let several = inputs.sections.len() > 1;
                let head = section_head(ui, section, inputs.tabs, (&floated, several));
                if head.fold {
                    out.fold = Some(section.group);
                }
                if let Some(pick) = head.pick {
                    out.repo = Some((section.group, pick));
                }
                if section.folded {
                    continue;
                }
                let mut slots = Vec::new();
                for (index, tab) in inputs.tabs.in_group(section.group) {
                    let selected = index == inputs.tabs.active() && !inputs.today.on;
                    if floated.contains(&index) {
                        continue;
                    }
                    if tab.pinned && !section.repo {
                        continue;
                    }
                    if tab.pinned {
                        let (rect, clicked) =
                            main_row::draw(ui, index, selected, &section.main, &section.branch);
                        if clicked {
                            actions.push(Action::Select(index));
                        }
                        out.rows.push((index, rect));
                        continue;
                    }
                    let shown = chat_row(ui, inputs, index, selected, actions);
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
            }
            ui.add_space(6.0);
            if repo_menu::open_row(ui).clicked() {
                out.add = Some(Add::Repo);
            }
            if repo_menu::task_row(ui).clicked() {
                out.add = Some(Add::Task);
            }
        });
    out.new_tab = footer(ui, full);
    out
}

/// The agent tabs that need the owner, in tab order: they sit in one section at the top of the
/// list whatever their repo, and go back to their own section once they stop asking.
fn floated<T>(tabs: &Tabs<Pane<T>>) -> Vec<usize> {
    tabs.items()
        .iter()
        .enumerate()
        .filter(|(_, tab)| !tab.pinned && needs_you(&tab.pane))
        .map(|(index, _)| index)
        .collect()
}

fn needs_head(ui: &mut egui::Ui, count: usize) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
    let galley = ui.painter().layout_no_wrap(
        format!("NEEDS YOU \u{b7} {count}"),
        heading(HEAD_PX),
        brand::needs(),
    );
    let at = pos2(rect.left() + ROW_INSET + CARET, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, brand::needs());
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

struct Shown {
    rect: Rect,
    dragging: bool,
    pointer: Option<egui::Pos2>,
}

fn chat_row<'a, 'b, T, S, E>(
    ui: &mut egui::Ui,
    inputs: &Inputs<'a, 'b, T, S, E>,
    index: usize,
    selected: bool,
    actions: &mut Vec<Action>,
) -> Shown
where
    S: Fn(&Pane<T>) -> (Progress, CmdState),
    E: Fn(u64) -> TabExtras<'b>,
{
    let tab = &inputs.tabs.items()[index];
    let agent = tab.pane.agent.as_ref();
    let draft = matches!(tab.pane.body, Body::Draft(_));
    let TabExtras { tip, avatar, can_draw, line, plan, ring } =
        agent.map_or_default(|_| (inputs.extras)(tab.id));
    let height = if plan.is_some() { ROW_H_PLAN } else { ROW_H };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let resp = ui.interact(rect, Id::new(("chat-row", tab.id)), Sense::click_and_drag());
    let hovered = resp.contains_pointer();
    let painter = ui.painter().clone();
    row_look(&painter, rect, selected, hovered);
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
        None => main_row::paint_glyph(&painter, face_rect, brand::soft()),
    }
    let label = crate::tab_title::label(agent, &tab.title);
    let (pty, cmd) = (inputs.signals)(&tab.pane);
    let second = match (&tab.pane.body, agent) {
        (_, Some(_)) => line,
        (Body::Draft(_), _) => "New tab, nothing starts until Start".to_owned(),
        _ if cmd == CmdState::Running => "Running a command".to_owned(),
        _ => "Shell".to_owned(),
    };
    let text_right = rect.right() - ROW_INSET - SIDE_SLOT - 4.0;
    paint_lines(&painter, rect, (&label, &second, plan.as_deref()), text_right, (selected, draft));
    let side = Rect::from_center_size(
        pos2(rect.right() - ROW_INSET - SIDE_SLOT / 2.0, rect.center().y),
        vec2(SIDE_SLOT, SIDE_SLOT),
    );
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
    } else if let Some((fraction, stalled)) = ring {
        paint_ring(&painter, side.center(), fraction, stalled);
    } else if let Some(agent) = agent {
        status_view::paint_dot(ui, side.center(), agent.run.shown_tone(), inputs.now);
    } else if matches!(pty, Progress::Normal(_) | Progress::Indeterminate)
        || cmd == CmdState::Running
    {
        painter.circle_filled(side.center(), DOT / 2.0, brand::teal());
    }
    let menu = avatar_menu(face.as_ref().is_some_and(|face| face.avatar().is_some()), can_draw);
    tab_menu(&resp, tab.id, menu);
    let number = inputs
        .tabs
        .in_group(tab.group)
        .position(|(i, _)| i == index)
        .map_or(0, |position| position + 1);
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
    } else if resp.clicked() {
        actions.push(Action::Select(index));
    }
    let dragging = resp.dragged() && ui.input(|input| input.pointer.is_decidedly_dragging());
    Shown { rect, dragging, pointer: resp.interact_pointer_pos() }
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
}

fn paint_lines(
    painter: &egui::Painter,
    row: Rect,
    (title, line, plan): (&str, &str, Option<&str>),
    right: f32,
    (selected, draft): (bool, bool),
) {
    let x = row.left() + ROW_INSET + FACE + FACE_GAP;
    let width = (right - x).max(1.0);
    let title_font = if selected { heading(TITLE_PX) } else { body(TITLE_PX) };
    let title_ink = if selected { brand::teal_text() } else { brand::text() };
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_owned(), title_font, title_ink);
    job.sections[0].format.italics = draft;
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let title = painter.layout_job(job);
    let mut job =
        egui::text::LayoutJob::simple_singleline(line.to_owned(), body(LINE_PX), brand::muted());
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let line = painter.layout_job(job);
    let plan = plan.map(|text| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.to_owned(), body(LINE_PX), brand::soft());
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    });
    let plan_h = plan.as_ref().map_or(0.0, |plan| LINES_GAP + plan.size().y);
    let total = title.size().y + LINES_GAP + line.size().y + plan_h;
    let top = row.center().y - total / 2.0;
    let line_top = top + title.size().y + LINES_GAP;
    painter.galley(pos2(x, top), title, title_ink);
    painter.galley(pos2(x, line_top), line.clone(), brand::muted());
    if let Some(plan) = plan {
        painter.galley(pos2(x, line_top + line.size().y + LINES_GAP), plan, brand::soft());
    }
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

fn today_row(ui: &mut egui::Ui, today: &Today<'_>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let painter = ui.painter().clone();
    row_look(&painter, rect, today.on, resp.hovered());
    let face = face_rect(rect);
    overview_view::paint_today_face(&painter, face);
    let right = rect.right() - ROW_INSET - SIDE_SLOT - 4.0;
    paint_lines(&painter, rect, ("Overview", &today.line, None), right, (today.on, false));
    let total: usize = today.needs.iter().map(|(_, count)| count).sum();
    if total > 0 {
        let side = Rect::from_center_size(
            pos2(rect.right() - ROW_INSET - SIDE_SLOT / 2.0, rect.center().y),
            vec2(SIDE_SLOT, SIDE_SLOT),
        );
        overview_view::paint_count(&painter, side.center(), total);
    }
    resp.on_hover_text(overview_view::button_tip(&Command::Overview.keys(), today.needs))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

struct Head {
    fold: bool,
    pick: Option<repo_menu::Pick>,
}

fn section_head<T>(
    ui: &mut egui::Ui,
    section: &Section,
    tabs: &Tabs<Pane<T>>,
    (floated, several): (&[usize], bool),
) -> Head {
    ui.add_space(6.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::click());
    let dev_open = repo_menu::dev_open(&section.label);
    let open = dev_open || egui::Popup::is_id_open(ui.ctx(), repo_menu::menu_id(section.group));
    let pointed = resp.contains_pointer();
    let painter = ui.painter().clone();
    let ink = if pointed { brand::soft() } else { brand::faint() };
    let caret = pos2(rect.left() + ROW_INSET + CARET, rect.center().y);
    paint_caret(&painter, caret, section.folded, ink);
    let tab_count = tabs.in_group(section.group).filter(|(_, tab)| !tab.pinned).count();
    let count = tabs
        .in_group(section.group)
        .filter(|(index, tab)| !tab.pinned && !floated.contains(index))
        .count();
    let count_galley = painter.layout_no_wrap(count.to_string(), body(HEAD_PX), brand::faint());
    let count_x = rect.right() - ROW_INSET - count_galley.size().x;
    let more = repo_menu::more_rect(rect);
    let x = caret.x + CARET + 8.0;
    let label_end = count_x.min(more.left());
    let mut job =
        egui::text::LayoutJob::simple_singleline(section.label.clone(), body(HEAD_PX), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((label_end - x - 8.0).max(1.0));
    let label = painter.layout_job(job);
    painter.galley(pos2(x, rect.center().y - label.size().y / 2.0), label, ink);
    let mut toggled = false;
    if pointed || open {
        toggled = repo_menu::more_button(ui, section.group, more, open)
            .on_hover_text(format!("{} actions", section.label))
            .clicked();
    } else {
        painter.galley(
            pos2(count_x, rect.center().y - count_galley.size().y / 2.0),
            count_galley,
            brand::faint(),
        );
    }
    let command = if dev_open || resp.secondary_clicked() {
        Some(egui::SetOpenCommand::Bool(true))
    } else if toggled {
        Some(egui::SetOpenCommand::Toggle)
    } else {
        None
    };
    let repo = repo_menu::Repo { label: &section.label, tabs: tab_count, can_close: several };
    let pick = repo_menu::menu(ui, section.group, rect, command, &repo);
    let verb = if section.folded { "Unfold" } else { "Fold" };
    let fold = resp
        .on_hover_text(format!("{verb} {}", section.label))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    Head { fold, pick }
}

fn paint_caret(painter: &egui::Painter, center: egui::Pos2, folded: bool, ink: egui::Color32) {
    let points = if folded {
        vec![center + vec2(-2.0, -CARET), center + vec2(-2.0, CARET), center + vec2(3.0, 0.0)]
    } else {
        vec![center + vec2(-CARET, -2.0), center + vec2(CARET, -2.0), center + vec2(0.0, 3.0)]
    };
    painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// The New agent button; true when it was pressed.
fn footer(ui: &mut egui::Ui, full: Rect) -> bool {
    let area = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H + 8.0), full.max);
    let mut pressed = false;
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.vertical_centered(|ui| {
            pressed =
                primary_button_keyed(ui, NEW_AGENT, &Command::NewTab.keys(), true, Size::Compact)
                    .on_hover_text("A new tab: agent, shell or resume")
                    .clicked();
        });
    });
    pressed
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

fn tab_menu(resp: &egui::Response, tab: u64, menu: AvatarMenu) {
    if menu == AvatarMenu::None {
        return;
    }
    resp.context_menu(|ui| {
        style_menu(ui);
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

fn tab_signals(pane: &Pane<PtyTerm>) -> (Progress, CmdState) {
    match &pane.body {
        Body::Shell(term) => (term.progress(), term.cmd_state()),
        _ => (Progress::default(), CmdState::default()),
    }
}

#[cfg(test)]
mod tests;
