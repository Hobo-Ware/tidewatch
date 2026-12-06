//! The chat list, the window's left column: Today, then a folding section per repo with its
//! pinned main row and its tabs as chat rows (a head's `···` menu acts on its repo), the Open
//! repo... row after the last section, the Parked row pinned above it, and the New agent
//! button.

use std::sync::Arc;

use egui::{
    Align2, CornerRadius, FontId, Id, Margin, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2,
};
use stdusk_core::progress::Progress;
use stdusk_core::terminal::{CmdState, PtyTerm};
use stdusk_egui::widgets::{menu_item, style_menu};
use tidewatch_core::avatar::Avatar;
use tidewatch_core::panel_view::Tone;

use super::frame::FrameIntent;
use super::repos::RepoCommand;
use super::{Tidewatch, wall_ms};
use crate::agent_avatar::{self, Face};
use crate::avatar_glue::meeseeks_avatar;
use crate::brand;
use crate::commands::Command;
use crate::job_model::{TabJob, lane_line, tab_job};
use crate::pane::{Body, Pane};
use crate::park::Fits;
use crate::progress_model::{TabRing, tab_ring};
use crate::remote_pill::Popover;
use crate::screen_kit::{Size, body, heading, primary_button_keyed};
use crate::tabs::{Action, Step, Tabs};
use crate::today_folds::Fold;
use crate::{overview_view, status_view};

mod main_row;
pub(crate) mod pill;
mod repo_menu;

pub(crate) const LIST_W: f32 = 248.0;
pub(crate) const ROW_H: f32 = 46.0;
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
const POOFED_VEIL: f32 = 0.6;
const FOOTER_H: f32 = 64.0;
/// The band above New agent the Parked row takes while it shows or a row is dragged.
const PILL_SLOT: f32 = pill::PILL_H + 8.0;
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
    pub(crate) mood: Mood,
    /// The line under the title: the lead job's `21% · 1h 52m`, else the status in words.
    pub(crate) line: String,
    /// The lead job's share done and whether it stalled, drawn as a ring at the row's end.
    pub(crate) ring: Option<(f32, bool)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mood {
    pub(crate) struggling: bool,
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
    pub(crate) open_repo: bool,
    /// How many rows the list has room for, before and after the Parked pill takes one.
    pub(crate) fits: Option<Fits>,
}

/// What the rows of one frame are drawn from, so the headless tests can build it with plain data.
pub(crate) struct Inputs<'a, 'b, T, S, E> {
    pub(crate) tabs: &'a Tabs<Pane<T>>,
    pub(crate) sections: &'a [Section],
    pub(crate) parked: Option<(&'a [pill::Row], Popover)>,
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
        let parked = self.parked_rows();
        let today = Today { on: self.overview, line: self.today_line(), needs: &needs };
        let now_ms = wall_ms() as i64;
        let table = self.agent_table();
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
                    parked: (!parked.is_empty())
                        .then_some((parked.as_slice(), self.dev_parked_popover)),
                    today,
                    now,
                    signals: tab_signals,
                    extras,
                    marker: std::marker::PhantomData,
                };
                out = chat_list(ui, &inputs, &mut frame.actions);
            });
        if let Some(fits) = out.fits {
            self.parking.set_fits(fits);
        }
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
        if out.open_repo {
            frame.repo_command = Some(RepoCommand::Open);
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
                    folded: self.today_folds.has(dir, Fold::ChatsFolded),
                    label,
                }
            })
            .collect()
    }

    fn today_line(&self) -> String {
        let agents = self.tabs.items().iter().filter_map(|tab| tab.pane.agent.as_ref());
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
        let meeseeks = agent.and_then(|agent| agent.meeseeks.as_ref());
        let mood = Mood { struggling: meeseeks.is_some_and(|m| m.struggle(now_ms).is_some()) };
        let board = self.job_live.board(id);
        let job_agent = self.job_agent(id);
        let job = board.and_then(|board| tab_job(board, now_ms, job_agent));
        let status = agent.map_or_else(String::new, |agent| {
            status_view::describe(agent.run.status()).replace(" - ", ", ")
        });
        let line = row_line(board.and_then(|board| lane_line(board, now_ms, job_agent)), status);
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
            mood,
            line,
            ring: job.map(|job| (job.fraction, job.stalled)),
        }
    }

    /// The parked tabs of every repo of the window, in list order: the pill does not follow the
    /// selection, so picking a row never moves another.
    pub(super) fn parked_rows(&self) -> Vec<pill::Row> {
        let now_ms = wall_ms() as u64;
        let today = crate::progress_glue::today();
        (0..self.workspaces.len())
            .flat_map(|group| self.tabs.parked_in(group))
            .filter_map(|(index, tab)| {
                let park = tab.park?;
                let face = match &tab.pane.agent {
                    Some(agent) => Face::of(
                        &agent.profile_name,
                        &agent.run.agent_id,
                        self.avatar_live.get(tab.id).cloned(),
                    ),
                    None if matches!(tab.pane.body, Body::Poofed(_)) => {
                        Face::Picture(meeseeks_avatar())
                    }
                    None => Face::of(&tab.title, "", None),
                };
                let line = self.parking.fake_line(tab.id).unwrap_or_else(|| {
                    let board = self.job_live.board(tab.id);
                    let job = crate::park::job_line(board, now_ms as i64);
                    let schedule =
                        self.progress.ledger(tab.id).map_or(crate::park::Schedule::None, |known| {
                            crate::park::schedule_of(&known.ledger, today)
                        });
                    crate::park::reason_line(park, now_ms, job, schedule)
                });
                let name = crate::tab_title::label(tab.pane.agent.as_ref(), &tab.title);
                Some(pill::Row { index, name, face, line })
            })
            .collect()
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

/// A chat row's second line: the lead job's line when a job runs, else the status in words.
pub(crate) fn row_line(job: Option<String>, status: String) -> String {
    job.unwrap_or(status)
}

/// How many tab rows fit under one section head and its main row in a list `height` tall: the
/// cap that parks the quietest tabs of the repo on show, as the strip's width did.
pub(crate) fn fits(height: f32) -> Fits {
    let alone = ((height - HEAD_H - ROW_H) / ROW_H).floor().max(1.0) as usize;
    Fits { alone, with_pill: alone.saturating_sub(1).max(1) }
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
    let body_h = (full.height() - ROW_H - FOOTER_H).max(ROW_H);
    out.fits = Some(fits(body_h));
    repo_menu::forget_placed(ui.ctx());
    let pill_at = pill::rect(ui.ctx());
    let pill_shows = inputs.parked.is_some() || pill::dragging(ui.ctx());
    let dock_top = full.bottom() - FOOTER_H - if pill_shows { PILL_SLOT } else { 0.0 };
    let rows_h = (dock_top - DOCK_GAP - ui.next_widget_position().y).max(ROW_H);
    let mut drag = None;
    let mut any_drag = false;
    let mut over_pill = false;
    egui::ScrollArea::vertical()
        .id_salt("chat-list-scroll")
        .auto_shrink([false, false])
        .max_height(rows_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for section in inputs.sections {
                let needs = inputs
                    .tabs
                    .in_group(section.group)
                    .any(|(_, tab)| tab.park.is_none() && needs_you(&tab.pane));
                let several = inputs.sections.len() > 1;
                let head = section_head(ui, section, inputs.tabs, (needs, several));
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
                for (index, tab) in inputs.tabs.shown_in(section.group) {
                    let selected = index == inputs.tabs.active() && !inputs.today.on;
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
                        any_drag = true;
                        drag = Some((section.group, slots.len(), pointer.y));
                        over_pill = pill_at
                            .is_some_and(|pill| pill.expand(PILL_DROP_SLACK).contains(pointer));
                    }
                    if shown.dropped_on_pill {
                        actions.push(Action::Park(index));
                    }
                    slots.push(Slot { index, rect: shown.rect });
                    out.rows.push((index, shown.rect));
                }
                if let Some((group, from, y)) = drag
                    && group == section.group
                {
                    drag_feedback(ui, &slots, from, y, over_pill, actions);
                    drag = None;
                }
            }
            ui.add_space(6.0);
            out.open_repo = repo_menu::open_row(ui).clicked();
        });
    let band = Rect::from_min_size(
        pos2(full.left() + ROW_INSET, dock_top),
        vec2(full.width() - 2.0 * ROW_INSET, pill::PILL_H),
    );
    pill_place(ui, band, inputs.parked, actions);
    pill::set_hot(ui.ctx(), over_pill);
    pill::set_dragging(ui.ctx(), any_drag);
    out.new_tab = footer(ui, full);
    out
}

const PILL_DROP_SLACK: f32 = 6.0;

fn drag_feedback(
    ui: &egui::Ui,
    slots: &[Slot],
    from: usize,
    y: f32,
    over_pill: bool,
    actions: &mut Vec<Action>,
) {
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
    if let Some(step) = drag_step(slots, from, y).filter(|_| !over_pill) {
        actions.push(Action::Move(slots[from].index, step));
    }
}

fn pill_place(
    ui: &mut egui::Ui,
    band: Rect,
    parked: Option<(&[pill::Row], Popover)>,
    actions: &mut Vec<Action>,
) {
    let Some((rows, popover)) = parked else {
        pill::drop_place(ui, band);
        return;
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(band), |ui| {
        if let Some(row) = pill::show(ui, rows, popover).picked {
            actions.push(Action::Select(rows[row].index));
        }
    });
}

struct Shown {
    rect: Rect,
    dragging: bool,
    pointer: Option<egui::Pos2>,
    dropped_on_pill: bool,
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
    let poofed = matches!(tab.pane.body, Body::Poofed(_));
    let TabExtras { tip, avatar, can_draw, mood, line, ring } =
        agent.map_or_default(|_| (inputs.extras)(tab.id));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let resp = ui.interact(rect, Id::new(("chat-row", tab.id)), Sense::click_and_drag());
    let hovered = resp.contains_pointer();
    let painter = ui.painter().clone();
    row_look(&painter, rect, selected, hovered, mood.struggling);
    let face = agent
        .map(|agent| Face::of(&agent.profile_name, &agent.run.agent_id, avatar))
        .or_else(|| poofed.then(|| Face::Picture(meeseeks_avatar())));
    let face_rect = face_rect(rect);
    match &face {
        Some(face) => {
            if agent_avatar::paint_face(ui.ctx(), &painter, face_rect, face)
                && let Some(avatar) = face.avatar()
            {
                agent_avatar::hover(ui, face_rect, tab.id, avatar);
            }
            if poofed {
                painter.circle_filled(
                    face_rect.center(),
                    face_rect.width() / 2.0,
                    brand::sidebar().gamma_multiply(POOFED_VEIL),
                );
            }
        }
        None => main_row::paint_glyph(&painter, face_rect, brand::soft()),
    }
    let label = crate::tab_title::label(agent, &tab.title);
    let (pty, cmd) = (inputs.signals)(&tab.pane);
    let second = match (&tab.pane.body, agent) {
        (_, Some(_)) => line,
        (Body::Draft(_), _) => "New tab, nothing starts until Start".to_owned(),
        (Body::Poofed(_), _) => "Poofed".to_owned(),
        _ if cmd == CmdState::Running => "Running a command".to_owned(),
        _ => "Shell".to_owned(),
    };
    let text_right = rect.right() - ROW_INSET - SIDE_SLOT - 4.0;
    paint_lines(&painter, rect, (&label, &second), text_right, (selected, draft));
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
    let menu = MenuView {
        parking: if draft {
            ParkMenu::Hidden
        } else {
            ParkMenu::Offered { parkable: !needs_you(&tab.pane), keep: tab.keep }
        },
        active: index == inputs.tabs.active(),
        face: avatar_menu(
            face.as_ref().is_some_and(|face| face.avatar().is_some()),
            can_draw,
            poofed || agent_avatar::is_locked(ui.ctx(), tab.id),
        ),
    };
    tab_menu(&resp, index, tab.id, &menu, actions);
    let number = inputs
        .tabs
        .shown_in(tab.group)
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
    } else if let Body::Poofed(record) = &tab.pane.body {
        let second = crate::tab_title::task_line(&record.task).unwrap_or_else(|| tab.title.clone());
        resp.on_hover_text(format!("{}\nPoofed", tab_tip(&label, &second, number, None)))
    } else {
        resp.on_hover_text(tab_tip(&label, &label, number, None))
    };
    if close {
        actions.push(Action::Close(index));
    } else if resp.clicked() {
        actions.push(Action::Select(index));
    }
    let dragging = resp.dragged() && ui.input(|input| input.pointer.is_decidedly_dragging());
    let dropped_on_pill = resp.drag_stopped()
        && pill::rect(ui.ctx()).is_some_and(|pill| {
            ui.input(|input| input.pointer.latest_pos())
                .is_some_and(|at| pill.expand(PILL_DROP_SLACK).contains(at))
        });
    Shown { rect, dragging, pointer: resp.interact_pointer_pos(), dropped_on_pill }
}

fn face_rect(row: Rect) -> Rect {
    Rect::from_center_size(
        pos2(row.left() + ROW_INSET + FACE / 2.0, row.center().y),
        vec2(FACE, FACE),
    )
}

/// Fills the selected row with the teal of the nav and a hovered one with the item grey; the
/// struggling Meeseeks gets an orange outline instead of a tint.
fn row_look(painter: &egui::Painter, rect: Rect, selected: bool, hovered: bool, struggling: bool) {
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
    if struggling {
        painter.rect_stroke(
            rect,
            CornerRadius::same(ROW_RADIUS),
            Stroke::new(1.0, brand::orange()),
            StrokeKind::Inside,
        );
    }
}

fn paint_lines(
    painter: &egui::Painter,
    row: Rect,
    (title, line): (&str, &str),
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
    let total = title.size().y + LINES_GAP + line.size().y;
    let top = row.center().y - total / 2.0;
    let line_top = top + title.size().y + LINES_GAP;
    painter.galley(pos2(x, top), title, title_ink);
    painter.galley(pos2(x, line_top), line, brand::muted());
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
    row_look(&painter, rect, today.on, resp.hovered(), false);
    let face = face_rect(rect);
    overview_view::paint_today_face(&painter, face);
    let right = rect.right() - ROW_INSET - SIDE_SLOT - 4.0;
    paint_lines(&painter, rect, ("Today", &today.line), right, (today.on, false));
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
    (needs, several): (bool, bool),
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
    let count = tabs.in_group(section.group).filter(|(_, tab)| !tab.pinned).count();
    let count_galley = painter.layout_no_wrap(count.to_string(), body(HEAD_PX), brand::faint());
    let count_x = rect.right() - ROW_INSET - count_galley.size().x;
    let more = repo_menu::more_rect(rect);
    let x = caret.x + CARET + 8.0;
    let dot_room = if section.folded && needs { DOT + 8.0 } else { 0.0 };
    let label_end = count_x.min(more.left());
    let mut job =
        egui::text::LayoutJob::simple_singleline(section.label.clone(), body(HEAD_PX), ink);
    job.wrap =
        egui::text::TextWrapping::truncate_at_width((label_end - x - dot_room - 8.0).max(1.0));
    let label = painter.layout_job(job);
    let label_w = label.size().x;
    painter.galley(pos2(x, rect.center().y - label.size().y / 2.0), label, ink);
    if section.folded && needs {
        painter.circle_filled(
            pos2(x + label_w + 8.0 + DOT / 2.0, rect.center().y),
            DOT / 2.0,
            brand::needs(),
        );
    }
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
    let repo = repo_menu::Repo { label: &section.label, tabs: count, can_close: several };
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
                    .on_hover_text("A new tab: agent, Meeseeks, shell or resume")
                    .clicked();
        });
    });
    pressed
}

struct MenuView {
    parking: ParkMenu,
    active: bool,
    face: AvatarMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AvatarMenu {
    None,
    Picture,
    Letter,
}

fn avatar_menu(has_picture: bool, can_draw: bool, locked: bool) -> AvatarMenu {
    match (locked, has_picture, can_draw) {
        (true, _, _) | (false, false, false) => AvatarMenu::None,
        (false, true, _) => AvatarMenu::Picture,
        (false, false, true) => AvatarMenu::Letter,
    }
}

#[derive(Clone, Copy)]
enum ParkMenu {
    Hidden,
    Offered { parkable: bool, keep: bool },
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

fn tab_menu(
    resp: &egui::Response,
    index: usize,
    tab: u64,
    menu: &MenuView,
    actions: &mut Vec<Action>,
) {
    let offered = matches!(menu.parking, ParkMenu::Offered { .. });
    resp.context_menu(|ui| {
        style_menu(ui);
        if menu_item(ui, "Change this tab...", "").clicked() {
            actions.push(Action::Change(index));
            ui.close();
        }
        if offered || menu.face != AvatarMenu::None {
            ui.separator();
        }
        if let ParkMenu::Offered { parkable, keep } = menu.parking {
            let keys = if menu.active { Command::ParkTab.keys() } else { String::new() };
            let park = ui.add_enabled_ui(parkable, |ui| menu_item(ui, "Park", &keys)).inner;
            if park.clicked() {
                actions.push(Action::Park(index));
                ui.close();
            }
            let keep = if keep { "Allow parking this tab" } else { "Never park this tab" };
            if menu_item(ui, keep, "").clicked() {
                actions.push(Action::ToggleKeep(index));
                ui.close();
            }
        }
        if menu.face != AvatarMenu::None {
            if offered {
                ui.separator();
            }
            agent_avatar::menu_items(ui, tab, menu.face == AvatarMenu::Picture);
        }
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
