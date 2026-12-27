//! Opening, closing and answering tabs: the New agent sheet, worktree jobs and the close flow.

use std::hash::{BuildHasher, Hasher, RandomState};

use tidewatch_core::strays;
use tidewatch_core::worktree::{BranchOutcome, Terms, Why};
use tidewatch_core::worktree_safety::Owner;

use super::Tidewatch;
use crate::close_dialog::{self, Answer, Choice, Closing};
use crate::dev_worktree::DevWorktree;
use crate::new_tab::{Group, NewTab, Request};
use crate::pane::{
    CREATING_TITLE, ClosePolicy, Pane, STARTING_TITLE, agent_tabs_in_folder, finish_open,
};
use crate::pty::{spawn_agent, spawn_shell};
use crate::repo::Workspace;
use crate::repo_terminal;
use crate::tabs::Action;
use crate::worktree_jobs::{self, Done, OpenSpec, Target};

fn random_seed() -> u64 {
    RandomState::new().build_hasher().finish()
}

pub(super) fn remove_staged(dir: &std::path::Path) {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("tidewatch: cannot remove {}: {e}", dir.display()),
    }
}

impl Tidewatch {
    /// Opens the New agent sheet, with nothing made until Start. Without a home directory there are
    /// no agents to pick from, so a plain shell opens instead.
    fn new_tab(&mut self, ctx: &egui::Context) {
        self.new_tab_on(ctx, None);
    }

    pub(super) fn new_tab_on(&mut self, ctx: &egui::Context, preselect: Option<&str>) {
        if self.welcome.is_some() {
            self.run_repo_command(super::repos::RepoCommand::Open, ctx);
            return;
        }
        if self.paths.is_none() {
            self.open_tab(ctx, Request::Shell);
            return;
        }
        let state = self.start_state(preselect);
        self.open_start_sheet(ctx, state);
    }

    pub(super) fn draft_state(&self, preselect: Option<&str>) -> NewTab {
        let (group, label, dir) = match self.workspace() {
            Workspace::Repo(repo) => (Group::Repo, repo.label.clone(), repo.root.clone()),
            Workspace::Other { dir, label } => (Group::Other, label.clone(), dir.clone()),
        };
        let running = agent_tabs_in_folder(&self.tabs);
        let last = self.last_agent.as_deref();
        let mut state = NewTab::open(group, label, dir, running, last, random_seed())
            .with_defaults(self.new_tab_prefs.clone());
        state.settle(&self.catalog);
        if let Some(preselect) = preselect {
            state.jump(preselect, &self.catalog);
        }
        state
    }

    /// In a git repo a new tab is a fresh worktree; in the Other group it is a plain shell, or an
    /// agent in the folder itself. An agent tab is prepared on a job thread first.
    pub(super) fn open_tab(&mut self, ctx: &egui::Context, request: Request) {
        let agent = match request {
            Request::Shell => None,
            Request::Agent(agent) => Some(agent),
        };
        let now = ctx.input(|i| i.time);
        let pane = match &agent {
            Some(request) => {
                Pane::creating_agent(request.spec.name.clone(), request.agent.id.clone(), now)
            }
            None => Pane::creating(),
        };
        let listener = self.hooks.listener();
        let trust = self.trust.grant();
        let group = self.tabs.active_group();
        let placement = agent.as_ref().map_or_default(|agent| agent.placement.clone());
        match (&self.workspaces[group], &self.paths) {
            (Workspace::Repo(repo), Some(paths)) => {
                let (repo, paths) = (repo.root.clone(), paths.clone());
                let tab = self.tabs.push(CREATING_TITLE.to_owned(), pane);
                let target = Target::Worktree { repo, placement };
                let path_var = self.catalog.path.clone();
                let spec = OpenSpec { paths, target, agent, path_var, tab, listener, trust };
                worktree_jobs::open(&self.jobs, ctx, spec);
            }
            (workspace, Some(paths)) if agent.is_some() => {
                let dir = workspace.dir().to_path_buf();
                let paths = paths.clone();
                let tab = self.tabs.push(STARTING_TITLE.to_owned(), pane);
                let target = Target::Folder { dir };
                let path_var = self.catalog.path.clone();
                let spec = OpenSpec { paths, target, agent, path_var, tab, listener, trust };
                worktree_jobs::open(&self.jobs, ctx, spec);
            }
            _ => {
                let dir = self.workspace().dir().to_path_buf();
                self.tabs.apply(Action::New, || Pane::shell(spawn_shell(ctx, &dir)));
            }
        }
    }

    pub(super) fn close_tab(&mut self, index: usize, ctx: &egui::Context) {
        let Some(tab) = self.tabs.items().get(index) else { return };
        if tab.pinned {
            return;
        }
        let id = tab.id;
        match tab.pane.close_policy() {
            ClosePolicy::Now => {
                self.note_folder_tab(id, ctx);
                self.tabs.apply(Action::Close(index), || unreachable!());
                self.close_tab_for_good(id);
            }
            ClosePolicy::Wait => {}
            ClosePolicy::Confirm(worktree) => {
                if self.closing.is_none()
                    && let Some(paths) = self.paths.clone()
                {
                    self.closing =
                        Some(Closing::Inspecting { tab: id, worktree: worktree.clone() });
                    worktree_jobs::inspect(&self.jobs, ctx, paths, id, worktree);
                }
            }
        }
    }

    /// The tab is closed for good: its own services stop and are removed with it.
    pub(super) fn close_tab_for_good(&mut self, id: u64) {
        self.services.close_tab(id);
        self.forget_tab(id);
    }

    pub(super) fn forget_tab(&mut self, id: u64) {
        self.hooks.close_tab(id);
        self.notifier.forget(id);
        self.flow.forget(id);
        self.held_keys.forget(id);
        self.pr.forget(id);
        self.restarts.forget(id);
        self.copies.forget(id);
        self.main_splits.remove(&id);
    }

    pub(super) fn answer_close(&mut self, answer: Answer, ctx: &egui::Context) {
        let Some(Closing::Asking { tab, .. }) = self.closing.take() else { return };
        match answer {
            Answer::Cancel => {}
            Answer::Pick(Choice::KeepWorktree) => {
                self.note_kept_tab(tab, ctx);
                let worktree = self.tabs.get(tab).and_then(|t| t.pane.worktree.clone());
                self.tabs.remove_id(tab);
                self.close_tab_for_good(tab);
                if let Some(worktree) = worktree {
                    std::thread::spawn(move || strays::stop_escaped(&worktree.path));
                }
            }
            Answer::Pick(Choice::Remove { branch, mode }) => {
                let Some(paths) = self.paths.clone() else { return };
                let Some((shell, worktree)) =
                    self.tabs.get_mut(tab).and_then(|t| t.pane.begin_remove())
                else {
                    return;
                };
                let trust = self.trust.grant();
                let terms = Terms::new(branch, mode)
                    .why(Why::ClosedTab)
                    .owner(Owner::ThisWindow)
                    .closed(self.closed_facts(tab));
                worktree_jobs::remove(&self.jobs, ctx, paths, tab, shell, worktree, terms, trust);
            }
        }
    }

    pub(super) fn apply_done(&mut self, done: Done, ctx: &egui::Context) {
        match done {
            Done::Opened { tab, mut result } => {
                let created = result.is_ok();
                let base_note = result.as_mut().ok().and_then(|opened| opened.base_note.take());
                let now = ctx.input(|i| i.time);
                let notes =
                    finish_open(&mut self.tabs, tab, result, now, |dir, prepared| match prepared {
                        Some(prepared) => spawn_agent(ctx, dir, prepared),
                        None => spawn_shell(ctx, dir),
                    });
                if let Some(note) = notes.first() {
                    self.show_toast(format!("Started without part of the setup: {note}"), ctx);
                }
                if let Some(note) = base_note {
                    match self.tabs.agent_mut(tab) {
                        Some(agent) => agent.base_note = Some(note),
                        None => self.show_toast(note, ctx),
                    }
                }
                if created
                    && self.dev.is_some_and(DevWorktree::closes_after_opening)
                    && let Some(index) = self.tabs.index_of(tab)
                {
                    self.close_tab(index, ctx);
                }
            }
            Done::Inspected { tab, worktree, safety } => {
                if self.dev.is_some_and(DevWorktree::holds_the_check) {
                    return;
                }
                let dev_choice = close_dialog::choices(&safety).get(1).copied();
                if !Closing::land(&mut self.closing, tab, &worktree, safety) {
                    return;
                }
                if self.dev.is_some_and(DevWorktree::answers_the_dialog)
                    && let Some(choice) = dev_choice
                {
                    self.answer_close(Answer::Pick(choice), ctx);
                }
            }
            Done::Removed { tab, result, kept } => match result {
                Ok(outcome) => {
                    self.tabs.remove_id(tab);
                    self.close_tab_for_good(tab);
                    self.closed.mark_changed();
                    if let Some(toast) = kept_extra_worktrees_toast(&kept) {
                        self.show_toast(toast, ctx);
                    }
                    match outcome {
                        BranchOutcome::Kept
                        | BranchOutcome::KeptCommits { .. }
                        | BranchOutcome::Deleted { restore: None } => {}
                        BranchOutcome::Deleted { restore: Some(command) } => {
                            self.show_toast(
                                format!("Branch deleted. To bring it back: {command}"),
                                ctx,
                            );
                        }
                        BranchOutcome::DeleteFailed(message) => {
                            self.show_toast(
                                format!("Worktree removed, branch kept: {message}"),
                                ctx,
                            );
                        }
                    }
                }
                Err(message) => {
                    self.show_toast(format!("Could not close the tab: {message}"), ctx);
                    if let Some(tab) = self.tabs.get_mut(tab) {
                        tab.pane.remove_refused(message, |dir| crate::pty::spawn_shell(ctx, dir));
                    }
                }
            },
        }
    }

    pub(super) fn dispatch(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Move(index, step) => {
                return repo_terminal::move_among_kind(&mut self.tabs, index, step);
            }
            Action::MoveActive(step) => {
                let active = self.tabs.active();
                return repo_terminal::move_among_kind(&mut self.tabs, active, step);
            }
            _ => {}
        }
        match Leaves::of(action) {
            Leaves::Nothing => {}
            Leaves::Settings => self.close_settings(),
            Leaves::SettingsAndOverview => {
                self.close_settings();
                self.overview = false;
            }
        }
        match action {
            Action::New if self.welcome.is_some() => {
                self.run_repo_command(super::repos::RepoCommand::Open, ctx);
            }
            Action::New => self.new_tab(ctx),
            Action::CloseActive if self.close_main_pane() => {}
            Action::CloseActive => self.close_tab(self.tabs.active(), ctx),
            Action::Close(index) => self.close_tab(index, ctx),
            Action::SelectNth(n) => {
                if let Some(index) = self.nth_tab(n) {
                    self.tabs.apply(Action::Select(index), || unreachable!());
                }
            }
            Action::Select(_)
            | Action::Move(..)
            | Action::MoveActive(_)
            | Action::NextGroup
            | Action::PrevGroup
            | Action::ShowGroup(_) => self.tabs.apply(action, || unreachable!()),
        }
    }
}

/// The screens a tab action leaves. Closing a tab shows none, so it leaves none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    Nothing,
    Settings,
    SettingsAndOverview,
}

impl Leaves {
    fn of(action: Action) -> Self {
        match action {
            Action::Close(_) | Action::CloseActive => Self::Nothing,
            Action::New => Self::Settings,
            _ => Self::SettingsAndOverview,
        }
    }
}

fn kept_extra_worktrees_toast(kept: &[std::path::PathBuf]) -> Option<String> {
    let home = tidewatch_core::paths::home_dir();
    let folders: Vec<String> = kept
        .iter()
        .map(|path| tidewatch_core::folder_repos::tilde(path, home.as_deref()))
        .collect();
    (!folders.is_empty()).then(|| {
        format!(
            "Kept {} with uncommitted or unpushed work: {}",
            tidewatch_core::text::plural(folders.len(), "extra worktree", "extra worktrees"),
            folders.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use tidewatch_core::paths::TidewatchPaths;

    use super::{Leaves, remove_staged};
    use crate::attachments;
    use crate::tabs::Action;

    #[test]
    fn closing_a_tab_leaves_the_owner_on_the_screen_they_are_on() {
        let cases = [
            (Action::Close(2), Leaves::Nothing),
            (Action::CloseActive, Leaves::Nothing),
            (Action::New, Leaves::Settings),
            (Action::Select(1), Leaves::SettingsAndOverview),
            (Action::ShowGroup(1), Leaves::SettingsAndOverview),
        ];
        for (action, want) in cases {
            assert_eq!(Leaves::of(action), want, "{action:?}");
        }
    }

    #[test]
    fn closing_a_draft_removes_what_its_box_staged_and_nothing_of_another_draft() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let source = home.path().join("notes.csv");
        std::fs::write(&source, "a,b").unwrap();
        let staged = |key: u64| {
            let dir = paths.draft_dir(key).join(crate::pictures::PASTES_DIR);
            attachments::stage(std::slice::from_ref(&source), &dir).paths
        };
        let (mine, other) = (staged(1), staged(2));
        assert!(mine[0].is_file() && other[0].is_file());
        remove_staged(&paths.draft_dir(1));
        assert!(!mine[0].exists() && !paths.draft_dir(1).exists());
        assert!(other[0].is_file(), "another draft keeps its files");
        remove_staged(&paths.draft_dir(1));
        assert!(source.is_file(), "the original is never touched");
    }

    #[test]
    fn closing_a_tab_names_the_extra_worktrees_it_kept_and_says_nothing_when_none() {
        assert_eq!(super::kept_extra_worktrees_toast(&[]), None);
        let kept = [std::path::PathBuf::from("/x/web-fix"), std::path::PathBuf::from("/x/api-fix")];
        assert_eq!(
            super::kept_extra_worktrees_toast(&kept).as_deref(),
            Some(
                "Kept 2 extra worktrees with uncommitted or unpushed work: /x/web-fix, /x/api-fix"
            )
        );
    }
}
