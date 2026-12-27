//! The window's side of the repo terminals: the `>_` button and chord, the shell tabs and their
//! strip, Back, and the marks on the button. A repo's terminal is on show while its shell is the
//! active tab (`repo_terminal`); no shell is a row of the chat list.

use stdusk_core::progress::Progress;
use stdusk_core::terminal::CmdState;

use super::Tidewatch;
use super::frame::FrameIntent;
use crate::commands::Command;
use crate::pane::{Body, Pane};
use crate::pty::spawn_shell;
use crate::repo_terminal::{self, Back, Move, Signal};
use crate::tabs::{Action, Step};
use crate::terminal_strip::{self, StripTab};

impl Tidewatch {
    pub(super) fn terminal_showing(&self) -> bool {
        self.welcome.is_none()
            && self.settings.is_none()
            && repo_terminal::showing(&self.tabs, self.overview)
    }

    /// Shows the terminal of `group`, or goes back to what was on show before it.
    pub(super) fn toggle_terminal(&mut self, group: usize, ctx: &egui::Context) {
        let Some(go) = self.terminals.toggle(&self.tabs, group, self.overview) else { return };
        match go {
            Move::Open(index) => self.dispatch(Action::Select(index), ctx),
            Move::Leave(Back::Overview) => {
                self.close_settings();
                self.overview = true;
            }
            Move::Leave(Back::Tab(id)) => {
                if let Some(index) = self.tabs.index_of(id) {
                    self.dispatch(Action::Select(index), ctx);
                }
            }
        }
    }

    /// A new shell tab in the repo on show: its main checkout, or the folder of a task.
    pub(super) fn new_shell_tab(&mut self, ctx: &egui::Context) {
        let dir = self.workspace().dir().to_path_buf();
        self.tabs.apply(Action::New, || Pane::shell(spawn_shell(ctx, &dir)));
    }

    pub(super) fn step_shell(&mut self, step: Step) {
        if let Some(index) = repo_terminal::step_from(&self.tabs, step) {
            self.tabs.apply(Action::Select(index), || unreachable!());
        }
    }

    pub(super) fn nth_tab(&self, n: usize) -> Option<usize> {
        repo_terminal::nth(&self.tabs, n, self.terminal_showing())
    }

    /// Per frame: a closed shell never leaves the view, the last shell is remembered and the marks
    /// of the shells that are not on show are folded.
    pub(super) fn drive_terminals(&mut self) {
        if let Some(index) = self.terminals.settle(&self.tabs, self.overview) {
            self.tabs.apply(Action::Select(index), || unreachable!());
        }
        self.terminals.remember(&self.tabs, self.overview);
        let signals: Vec<Signal> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| match &tab.pane.body {
                Body::Shell(term) if repo_terminal::is_shell(&tab.pane) => {
                    Some(Signal { id: tab.id, progress: term.progress(), cmd: term.cmd_state() })
                }
                _ => None,
            })
            .collect();
        let shown = self.terminal_showing().then(|| self.tabs.items()[self.tabs.active()].id);
        self.terminals.tick(&signals, shown);
    }

    fn strip_tab(&self, index: usize) -> StripTab {
        let tab = &self.tabs.items()[index];
        let fallback = if tab.pinned {
            self.workspaces
                .get(tab.group)
                .map_or_else(|| tab.title.clone(), crate::repo::Workspace::chip_label)
        } else {
            tab.title.clone()
        };
        let (title, progress, cmd) = match &tab.pane.body {
            Body::Shell(term) => (
                repo_terminal::shell_title(
                    term.title_osc().as_deref(),
                    term.cwd().as_deref(),
                    &fallback,
                ),
                term.progress(),
                term.cmd_state(),
            ),
            _ => (tab.title.clone(), Progress::None, CmdState::Idle),
        };
        StripTab { id: tab.id, title, pinned: tab.pinned, progress, cmd }
    }

    /// Draws the strip over `band` and queues what it was asked for.
    pub(super) fn show_terminal_strip(
        &mut self,
        ui: &mut egui::Ui,
        band: egui::Rect,
        frame: &mut FrameIntent,
    ) {
        let shells = repo_terminal::shells(&self.tabs, self.tabs.active_group());
        let tabs: Vec<StripTab> = shells.iter().map(|&index| self.strip_tab(index)).collect();
        let active = shells.iter().position(|&index| index == self.tabs.active()).unwrap_or(0);
        let tip = format!("New shell tab ({})", Command::NewShell.keys());
        let out = terminal_strip::show(ui, band, &tabs, active, &tip);
        if let Some(position) = out.select {
            frame.actions.push(Action::Select(shells[position]));
        }
        if let Some(position) = out.close {
            frame.actions.push(Action::Close(shells[position]));
        }
        frame.new_shell |= out.new;
    }
}
