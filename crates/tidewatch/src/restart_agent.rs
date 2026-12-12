//! Restart agent: the tab's agent stops and its conversation goes on in the same tab, started with
//! this version's arguments, hooks, tools and launch text. This file says when that may happen
//! ([`Board`], pure) and draws the one line that tells the owner where it stands; `app/restart_agent.rs`
//! carries it out.

use std::collections::{HashMap, HashSet};

use egui::{Align2, Context, Id, Rect, Ui, UiBuilder, pos2, vec2};
use tidewatch_core::status::AgentStatus;

use crate::brand;
use crate::light::{self, Lift};
use crate::reader_view::{INSET, ellipsized};
use crate::screen_kit::{Size, TEXT_SECONDARY, body, button_width, primary_button, quiet_button};

pub(crate) const HEIGHT: f32 = 44.0;
const CARD_H: f32 = 36.0;
const PAD: f32 = 14.0;
const GAP: f32 = 8.0;
pub(crate) const LABEL: &str = "Restart agent";
const ASKED: &str = "restart-agent-asked";

/// Where a tab's restart stands between the owner's click and the new process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The agent is in a turn: the restart follows its end.
    Waiting,
    /// This many running jobs would stop with the agent: the owner says yes first.
    Stops(usize),
    /// The conversation is looked up while the agent still runs.
    Checking,
    /// The old process stops and the new one starts.
    Swapping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) mid_turn: bool,
    /// Background commands and sub-agents that run inside the agent's process.
    pub(crate) jobs: usize,
}

pub(crate) fn mid_turn(status: &AgentStatus) -> bool {
    matches!(status, AgentStatus::Working | AgentStatus::NeedsYou(_) | AgentStatus::SettingUp)
}

#[derive(Debug, Default)]
pub(crate) struct Board {
    stages: HashMap<u64, Stage>,
    hidden_hints: HashSet<u64>,
}

impl Board {
    /// The owner asked for a restart. `true` starts the check now.
    pub(crate) fn ask(&mut self, tab: u64, facts: Facts) -> bool {
        if matches!(self.stages.get(&tab), Some(Stage::Checking | Stage::Swapping)) {
            return false;
        }
        let stage = match facts {
            Facts { mid_turn: true, .. } => Stage::Waiting,
            Facts { jobs: 0, .. } => Stage::Checking,
            Facts { jobs, .. } => Stage::Stops(jobs),
        };
        self.stages.insert(tab, stage);
        stage == Stage::Checking
    }

    /// Restart now: the owner does not wait for the turn or the jobs.
    pub(crate) fn insist(&mut self, tab: u64) -> bool {
        let waits = matches!(self.stages.get(&tab), Some(Stage::Waiting | Stage::Stops(_)));
        if waits {
            self.stages.insert(tab, Stage::Checking);
        }
        waits
    }

    /// The tabs whose wait is over, each to be checked now.
    pub(crate) fn due(&mut self, facts: impl Fn(u64) -> Option<Facts>) -> Vec<u64> {
        let waiting: Vec<u64> = self
            .stages
            .iter()
            .filter(|(_, stage)| matches!(stage, Stage::Waiting | Stage::Stops(_)))
            .map(|(tab, _)| *tab)
            .collect();
        waiting
            .into_iter()
            .filter(|tab| {
                let Some(facts) = facts(*tab) else {
                    self.stages.remove(tab);
                    return false;
                };
                self.ask(*tab, facts)
            })
            .collect()
    }

    /// The conversation can be resumed. `false` when the restart was dropped meanwhile.
    pub(crate) fn swap(&mut self, tab: u64) -> bool {
        let checked = self.stages.get(&tab) == Some(&Stage::Checking);
        if checked {
            self.stages.insert(tab, Stage::Swapping);
        }
        checked
    }

    pub(crate) fn end(&mut self, tab: u64) {
        self.stages.remove(&tab);
    }

    pub(crate) fn swapping(&self, tab: u64) -> bool {
        self.stages.get(&tab) == Some(&Stage::Swapping)
    }

    pub(crate) fn swapping_tabs(&self) -> Vec<u64> {
        self.stages
            .iter()
            .filter(|(_, stage)| **stage == Stage::Swapping)
            .map(|(tab, _)| *tab)
            .collect()
    }

    pub(crate) fn any_swapping(&self) -> bool {
        self.stages.values().any(|stage| *stage == Stage::Swapping)
    }

    pub(crate) fn hide_hint(&mut self, tab: u64) {
        self.hidden_hints.insert(tab);
    }

    pub(crate) fn forget(&mut self, tab: u64) {
        self.stages.remove(&tab);
        self.hidden_hints.remove(&tab);
    }

    /// The line to draw in the tab. `outdated` is an agent another Tidewatch version started, whose
    /// conversation can be resumed.
    pub(crate) fn line(&self, tab: u64, outdated: bool, facts: Facts) -> Option<Line> {
        match self.stages.get(&tab) {
            Some(Stage::Waiting) => Some(Line::Waiting),
            Some(Stage::Stops(jobs)) => Some(Line::Stops(*jobs)),
            Some(Stage::Checking | Stage::Swapping) => None,
            None => (outdated && !facts.mid_turn && !self.hidden_hints.contains(&tab))
                .then_some(Line::Outdated),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Outdated,
    Waiting,
    Stops(usize),
}

impl Line {
    fn text(self) -> String {
        match self {
            Self::Outdated => "Started by an older Tidewatch".to_owned(),
            Self::Waiting => "Restarts when this turn ends".to_owned(),
            Self::Stops(1) => "A restart stops 1 running job".to_owned(),
            Self::Stops(jobs) => format!("A restart stops {jobs} running jobs"),
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Self::Outdated => {
                "Restart agent keeps the conversation and gives the agent this version's tools and instructions"
            }
            Self::Waiting => "The conversation, your draft and your held messages stay",
            Self::Stops(_) => "Background commands and sub-agents run inside the agent",
        }
    }

    fn buttons(self) -> (&'static str, &'static str) {
        match self {
            Self::Outdated => (LABEL, "Not now"),
            Self::Waiting | Self::Stops(_) => ("Restart now", "Cancel"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Go,
    Leave,
}

/// Draws the line in `band` (`HEIGHT` tall).
pub(crate) fn show(ui: &mut Ui, band: Rect, line: Line) -> Option<Pressed> {
    let card = Rect::from_center_size(band.center(), vec2(band.width() - 2.0 * INSET, CARD_H));
    light::raised(ui.painter(), card, 10, (brand::card(), brand::card_line()), Lift::Card);
    let (go, leave) = line.buttons();
    let mut right = card.right() - GAP;
    let mut pressed = None;
    for (label, primary, outcome) in [(go, true, Pressed::Go), (leave, false, Pressed::Leave)] {
        let width = button_width(ui, label, Size::Compact);
        let rect = Rect::from_min_size(
            pos2(right - width, card.center().y - Size::Compact.height() / 2.0),
            vec2(width, Size::Compact.height()),
        );
        right = rect.left() - GAP;
        let clicked = ui
            .scope_builder(UiBuilder::new().id_salt(label).max_rect(rect), |ui| {
                let button = if primary { primary_button } else { quiet_button };
                button(ui, label, true, Size::Compact).clicked()
            })
            .inner;
        if clicked {
            pressed = Some(outcome);
        }
    }
    let left = card.left() + PAD;
    let text = ellipsized(
        ui.painter(),
        &line.text(),
        body(TEXT_SECONDARY),
        brand::soft(),
        (right - left).max(0.0),
    );
    let at = Align2::LEFT_CENTER.anchor_size(pos2(left, card.center().y), text.size());
    ui.painter().galley(at.min, text, brand::soft());
    ui.interact(at, ui.id().with("restart-agent-line"), egui::Sense::hover())
        .on_hover_text(line.tip());
    pressed
}

/// Remembers the click on the session menu until the app takes it this frame or the next.
pub(crate) fn choose(ctx: &Context, tab: u64) {
    ctx.data_mut(|data| data.insert_temp(Id::new(ASKED), tab));
    ctx.request_repaint();
}

pub(crate) fn take_choice(ctx: &Context) -> Option<u64> {
    ctx.data_mut(|data| data.remove_temp::<u64>(Id::new(ASKED)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::status::Reason;

    const IDLE: Facts = Facts { mid_turn: false, jobs: 0 };
    const BUSY: Facts = Facts { mid_turn: true, jobs: 0 };

    #[test]
    fn an_idle_agent_restarts_at_once_and_a_second_click_changes_nothing() {
        let mut board = Board::default();
        assert!(board.ask(1, IDLE));
        assert!(!board.ask(1, IDLE), "the check already runs");
        assert!(board.swap(1));
        assert!(board.swapping(1) && !board.ask(1, IDLE));
        board.end(1);
        assert!(board.ask(1, IDLE), "it can be restarted again later");
    }

    #[test]
    fn a_working_agent_is_left_alone_until_its_turn_ends() {
        let mut board = Board::default();
        assert!(!board.ask(1, BUSY));
        assert_eq!(board.line(1, false, BUSY), Some(Line::Waiting));
        assert_eq!(board.due(|_| Some(BUSY)), Vec::<u64>::new());
        assert_eq!(board.due(|_| Some(IDLE)), [1]);
        assert_eq!(board.line(1, true, IDLE), None);
    }

    #[test]
    fn running_jobs_are_named_before_they_stop() {
        let mut board = Board::default();
        assert!(!board.ask(1, Facts { mid_turn: false, jobs: 2 }));
        let line = board.line(1, false, IDLE).unwrap();
        assert_eq!(line.text(), "A restart stops 2 running jobs");
        assert!(board.insist(1));
        assert!(!board.insist(1), "once");
        let mut board = Board::default();
        board.ask(1, BUSY);
        assert_eq!(board.due(|_| Some(Facts { mid_turn: false, jobs: 1 })), Vec::<u64>::new());
        assert_eq!(board.line(1, false, IDLE), Some(Line::Stops(1)));
        assert_eq!(board.due(|_| Some(IDLE)), [1], "the jobs ended on their own");
    }

    #[test]
    fn a_cancelled_or_closed_tab_never_restarts() {
        let mut board = Board::default();
        board.ask(1, BUSY);
        board.end(1);
        assert_eq!(board.due(|_| Some(IDLE)), Vec::<u64>::new());
        board.ask(2, BUSY);
        assert_eq!(board.due(|_| None), Vec::<u64>::new());
        assert_eq!(board.due(|_| Some(IDLE)), Vec::<u64>::new());
        board.ask(3, IDLE);
        board.forget(3);
        assert!(!board.swap(3), "the tab closed during the check");
    }

    #[test]
    fn the_hint_shows_only_on_a_resting_agent_of_another_version_until_it_is_hidden() {
        let mut board = Board::default();
        assert_eq!(board.line(1, true, IDLE), Some(Line::Outdated));
        assert_eq!(board.line(1, true, BUSY), None);
        assert_eq!(board.line(1, false, IDLE), None);
        board.hide_hint(1);
        assert_eq!(board.line(1, true, IDLE), None);
        assert!(board.ask(1, IDLE), "the menu still restarts it");
    }

    #[test]
    fn a_question_or_a_start_counts_as_a_turn() {
        for (status, want) in [
            (AgentStatus::Working, true),
            (AgentStatus::SettingUp, true),
            (AgentStatus::NeedsYou(Reason::Permission), true),
            (AgentStatus::Done, false),
            (AgentStatus::Failed("crashed".into()), false),
            (AgentStatus::Paused, false),
            (AgentStatus::Stopped, false),
        ] {
            assert_eq!(mid_turn(&status), want, "{status:?}");
        }
    }

    #[test]
    fn the_menu_choice_is_read_once() {
        let ctx = Context::default();
        choose(&ctx, 7);
        assert_eq!(take_choice(&ctx), Some(7));
        assert_eq!(take_choice(&ctx), None);
    }
}
