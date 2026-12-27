//! The command palette in the app: opening it, what it lists (every tab of every repo of the
//! window, with its branch and status word), and running what it picked: a tab of another repo
//! is selected through the same `Action::Select` a chat row sends, which shows its repo.

use super::Tidewatch;
use super::repos::RepoCommand;
use crate::agent_avatar::Face;
use crate::commands::Platform;
use crate::palette::{self, Palette, Sources, TabRow, Target};
use crate::palette_view::{self, Outcome};
use crate::repo::Workspace;
use crate::tabs::Action;

impl Tidewatch {
    pub(super) fn toggle_palette(&mut self) {
        if self.close_broadcast() {
            return;
        }
        if self.palette.take().is_none() {
            self.open_palette("");
        }
    }

    pub(super) fn open_palette(&mut self, query: &str) {
        self.palette = Some(Palette::open(query));
    }

    fn palette_sources(&self) -> Sources {
        let agents = self
            .catalog
            .launchable()
            .into_iter()
            .map(|agent| (agent.id.clone(), agent.name.clone()))
            .collect();
        let tabs = self
            .tabs
            .items()
            .iter()
            .map(|tab| {
                let main_branch = || {
                    let dir = self.workspaces.get(tab.group).map(Workspace::dir)?;
                    self.bases.get(dir)
                };
                let branch = match &tab.pane.worktree {
                    Some(worktree) => Some(worktree.branch.as_str()),
                    None if tab.pinned => main_branch(),
                    None => None,
                };
                TabRow::new(crate::tab_title::label(tab.pane.agent.as_ref(), &tab.title))
                    .placed(
                        tab.group,
                        branch.unwrap_or_default(),
                        tab.pane.agent.as_ref().map(|agent| agent.run.shown_tone()),
                    )
                    .shell(crate::repo_terminal::is_shell(&tab.pane))
            })
            .collect();
        Sources {
            tabs,
            active: self.tabs.active(),
            repos: self.workspaces.iter().map(Workspace::chip_label).collect(),
            repo: self.tabs.active_group(),
            agents,
            shells: self.terminal_showing(),
        }
    }

    pub(super) fn tab_face(&self, id: u64) -> Option<Face> {
        let tab = self.tabs.get(id)?;
        tab.pane.agent.as_ref().map(|agent| {
            Face::of(&agent.agent_name, &agent.run.agent_id, self.avatar_live.get(id).cloned())
        })
    }

    fn palette_faces(&self) -> Vec<Option<Face>> {
        self.tabs.items().iter().map(|tab| self.tab_face(tab.id)).collect()
    }

    pub(super) fn show_palette(&mut self, ctx: &egui::Context) {
        let Some(mut open) = self.palette.take() else { return };
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let items = palette::offered(
            palette::items(&self.palette_sources(), Platform::CURRENT),
            self.key_gate(active_id, false),
        );
        match palette_view::show(ctx, &mut open, &items, &self.palette_faces()) {
            Some(Outcome::Close) => {}
            Some(Outcome::Run(target)) => self.run_target(target, ctx),
            None => self.palette = Some(open),
        }
    }

    fn run_target(&mut self, target: Target, ctx: &egui::Context) {
        match target {
            Target::Command(command) => self.run_command(command, ctx),
            Target::Tab(index) => self.dispatch(Action::Select(index), ctx),
            Target::Repo(group) => self.dispatch(Action::ShowGroup(group), ctx),
            Target::MessageAll => self.open_broadcast(),
            Target::OpenRepo => self.run_repo_command(RepoCommand::Open, ctx),
            Target::NewTask => self.open_new_task_dialog(),
            Target::CloseRepo => self.run_repo_command(RepoCommand::Close, ctx),
            Target::Agent(id) => self.open_new_tab_dialog(ctx, Some(&id)),
        }
    }

    fn open_new_tab_dialog(&mut self, ctx: &egui::Context, preselect: Option<&str>) {
        self.close_settings();
        self.new_tab_on(ctx, preselect);
    }
}
