//! Closed sessions, the window's side: what a closing agent tab leaves in the list, reading the list
//! while a new-tab form shows (its Resume side lists them), and bringing a tab back (the job makes
//! its worktree, the tab opens through the restore path like a restored session).

use std::collections::HashSet;
use std::path::Path;

use tidewatch_core::avatar::Avatar;
use tidewatch_core::clock::now_secs;
use tidewatch_core::closed_tabs::Tab;
use tidewatch_core::prepare::Prepared;
use tidewatch_core::restore::{RealDisk, WindowPlan};

use super::Tidewatch;
use crate::closed_jobs::{self, Done, Landed, ReviveSpec};
use crate::closed_state::{Row, fake_requested, fake_rows};
use crate::pane::Body;
use crate::pty::{spawn_agent, spawn_shell_noted, spawn_typed};
use crate::restore_glue::{Env as RunEnv, Spawn};
use crate::tab_title;
use crate::tab_view::TabView;
use crate::tabs::Action;

impl Tidewatch {
    pub(super) fn closed_facts(&self, id: u64) -> Option<Tab> {
        let tab = self.tabs.get(id)?;
        let agent = tab.pane.agent.as_ref()?;
        let launched = agent.launched.as_ref()?;
        Some(Tab {
            title: tab.title.clone(),
            agent: agent.run.agent_id.clone(),
            model: launched.model.clone(),
            effort: launched.effort.clone(),
            level: launched.level,
            session_id: launched.session_id.clone(),
            label: tab_title::of_agent(agent, &tab.title).1,
            chosen_name: agent.chosen_name.clone(),
            summary: agent.run.goal().map(str::to_owned),
            avatar: self.avatar_live.get(id).map(|avatar| Avatar::clone(avatar)),
        })
    }

    pub(super) fn note_kept_tab(&self, id: u64, ctx: &egui::Context) {
        let Some(paths) = self.paths.clone() else { return };
        let Some(facts) = self.closed_facts(id) else { return };
        let Some(worktree) = self.tabs.get(id).and_then(|t| t.pane.worktree.clone()) else {
            return;
        };
        closed_jobs::note_kept(&self.closed_jobs, ctx, paths, worktree, facts);
    }

    /// Notes an agent tab that ran in a folder with no worktree, as it closes.
    pub(super) fn note_folder_tab(&self, id: u64, ctx: &egui::Context) {
        let Some(paths) = self.paths.clone() else { return };
        let Some(tab) = self.tabs.get(id).filter(|tab| tab.pane.worktree.is_none()) else {
            return;
        };
        let Some(facts) = self.closed_facts(id) else { return };
        let repo = self.workspace_of_tab(id).dir().to_path_buf();
        let dir = tab
            .pane
            .agent
            .as_ref()
            .and_then(|agent| agent.launched.as_ref()?.dir.clone())
            .unwrap_or_else(|| repo.clone());
        closed_jobs::note_in_folder(&self.closed_jobs, ctx, paths, repo, dir, facts);
    }

    fn open_sessions(&self) -> HashSet<String> {
        self.tabs
            .items()
            .iter()
            .filter_map(|tab| tab.pane.agent.as_ref()?.launched.as_ref()?.session_id.clone())
            .collect()
    }

    pub(super) fn drive_closed(&mut self, ctx: &egui::Context) {
        for done in self.closed_jobs.drain() {
            self.apply_closed_done(done, ctx);
        }
        let draft = self
            .tabs
            .items()
            .get(self.tabs.active())
            .is_some_and(|tab| matches!(tab.pane.body, Body::Draft(_)));
        let shown = draft
            && !self.overview
            && self.settings.is_none()
            && self.welcome.is_none()
            && !self.shell.window_hidden();
        if let Some(paths) = self.paths.clone()
            && self.closed.begin_load(shown)
        {
            closed_jobs::load(&self.closed_jobs, ctx, paths, RealDisk::from_env());
        }
    }

    pub(super) fn resumable(&self, repo: &Path) -> Vec<Row> {
        if fake_requested() {
            return fake_rows();
        }
        let open = self.open_sessions();
        self.closed.rows(repo, now_secs(), &|id| open.contains(id))
    }

    /// Starts bringing the session back; `false` when it could not start (a toast says why).
    pub(super) fn reopen_closed(&mut self, session_id: &str, ctx: &egui::Context) -> bool {
        let (Some(paths), Some(providers)) = (self.paths.clone(), self.catalog.defaults().cloned())
        else {
            self.show_toast("Agents are still loading", ctx);
            return false;
        };
        let Some(closed) = self.closed.press(session_id, now_secs()) else { return false };
        let spec = ReviveSpec {
            paths,
            closed,
            providers,
            path_var: self.catalog.path.clone(),
            disk: RealDisk::from_env(),
        };
        closed_jobs::revive(&self.closed_jobs, ctx, spec);
        true
    }

    fn apply_closed_done(&mut self, done: Done, ctx: &egui::Context) {
        match done {
            Done::Loaded(records) => self.closed.finish_load(records),
            Done::Noted => self.closed.mark_changed(),
            Done::Refused { session_id, text } => {
                self.closed.finished(&session_id);
                self.show_toast(text, ctx);
            }
            Done::Revived(landed) => self.place_revived(*landed, ctx),
        }
    }

    fn place_revived(&mut self, landed: Landed, ctx: &egui::Context) {
        let Landed { closed, workspace, plan, notes } = landed;
        if let Some(id) = &closed.session_id {
            self.closed.finished(id);
        }
        let dir = workspace.dir().to_path_buf();
        let group = match self.group_of_dir(&dir) {
            Some(group) => group,
            None => self.add_workspace(workspace, ctx),
        };
        let before: HashSet<u64> = self.tabs.in_group(group).map(|(_, tab)| tab.id).collect();
        let now = ctx.input(|i| i.time);
        self.apply_planned_tab(&plan, group, ctx, now);
        if let Some(note) = notes.first() {
            self.show_toast(format!("Started without part of the setup: {note}"), ctx);
        }
        let opened =
            self.tabs.in_group(group).map(|(_, tab)| tab.id).find(|id| !before.contains(id));
        if let Some(id) = opened {
            self.show_reader_of(id, ctx);
        }
    }

    fn apply_planned_tab(
        &mut self,
        plan: &WindowPlan,
        group: usize,
        ctx: &egui::Context,
        now: f64,
    ) {
        let Some(paths) = &self.paths else { return };
        let env = RunEnv {
            paths,
            catalog: &self.catalog,
            listener: self.hooks.listener(),
            trust: self.trust.grant(),
        };
        let agent = |dir: &Path, prepared: &Prepared| spawn_agent(ctx, dir, prepared);
        let typed = |dir: &Path, prepared: &Prepared| spawn_typed(ctx, dir, prepared);
        let shell = |dir: &Path, note: Option<&str>| spawn_shell_noted(ctx, dir, note);
        let spawn = Spawn { agent: &agent, typed: &typed, shell: &shell };
        let report = self.restore.apply(plan, group, ctx, &mut self.tabs, &env, &spawn, now);
        for text in report.toasts {
            self.show_toast(text, ctx);
        }
        self.notice = report.notice.or(self.notice.take());
    }

    /// Selects tab `id` and puts its chat in front.
    fn show_reader_of(&mut self, id: u64, ctx: &egui::Context) {
        if let Some(index) = self.tabs.index_of(id) {
            self.dispatch(Action::Select(index), ctx);
        }
        if let Some(agent) = self.tabs.agent_mut(id) {
            agent.reader.set_wants_reader(true);
        }
        if let Some(view) = self.views.get_mut(&id) {
            TabView::back_to_terminal(view);
        }
    }
}
