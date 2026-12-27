//! Carries out Restart agent (`crate::restart_agent` holds the rules): looks the conversation up off
//! the UI thread while the agent still runs, then stops the old process and resumes in the same tab.
//! Nothing is stopped when the conversation cannot be resumed.

use std::ffi::OsString;
use std::path::PathBuf;

use tidewatch_core::paths::{TidewatchPaths, tab_key_of};
use tidewatch_core::prefs::ResumeAgents;
use tidewatch_core::providers::{LaunchSpec, Providers};
use tidewatch_core::restore::{RealDisk, RestoreEnv, resume_saved};
use tidewatch_core::session::{SavedAgentTab, SavedTab};

use super::Tidewatch;
use crate::layout;
use crate::pane::Body;
use crate::restart_agent::{self, Board, Facts, Pressed};
use crate::restore_jobs::ReopenSpec;
use crate::session_save;

#[derive(Default)]
pub(super) struct Restarts {
    board: Board,
    jobs: crate::jobs::Jobs<Checked>,
    /// `TIDEWATCH_FAKE_OUTDATED_AGENT`: every agent reads as started by an older version.
    pretend_outdated: bool,
    /// `TIDEWATCH_DEV_RESTART_AGENT`: the tab in front restarts its agent once, after the restore.
    dev_once: bool,
}

struct Checked {
    tab: u64,
    result: Result<(LaunchSpec, String), String>,
}

struct Check {
    tab: u64,
    saved: SavedAgentTab,
    in_worktree: bool,
    providers: Providers,
    path_var: OsString,
}

fn run_check(check: &Check) -> Checked {
    let agents = check.providers.agent_table();
    let installed = agents.found_on_path(Some(&check.path_var));
    let env = RestoreEnv {
        agents: &agents,
        providers: &check.providers,
        installed: &installed,
        resume: ResumeAgents::Auto,
        crash_loop: false,
    };
    let result = resume_saved(&check.saved, check.in_worktree, &env, &RealDisk::from_env())
        .map_err(|reason| reason.text());
    Checked { tab: check.tab, result }
}

impl Restarts {
    pub(super) fn from_env() -> Self {
        let pretend_outdated = std::env::var_os("TIDEWATCH_FAKE_OUTDATED_AGENT").is_some();
        let dev_once = std::env::var_os("TIDEWATCH_DEV_RESTART_AGENT").is_some();
        Self { pretend_outdated, dev_once, ..Self::default() }
    }

    pub(super) fn any_swapping(&self) -> bool {
        self.board.any_swapping()
    }

    pub(super) fn swapping(&self, tab: u64) -> bool {
        self.board.swapping(tab)
    }

    pub(super) fn forget(&mut self, tab: u64) {
        self.board.forget(tab);
    }
}

impl Tidewatch {
    pub(super) fn restart_active_agent(&mut self, ctx: &egui::Context) {
        let tab = self.tabs.items()[self.tabs.active()].id;
        self.restart_agent(tab, ctx);
    }

    /// The owner asked for a restart, from the session menu, the palette or the line in the tab.
    pub(super) fn restart_agent(&mut self, tab: u64, ctx: &egui::Context) {
        let Some(facts) = self.restart_facts(tab) else {
            self.show_toast("There is no agent to restart in this tab", ctx);
            return;
        };
        if self.restarts.board.ask(tab, facts) {
            self.check_restart(tab, ctx);
        }
        ctx.request_repaint();
    }

    fn restart_facts(&self, tab: u64) -> Option<Facts> {
        let pane = &self.tabs.get(tab)?.pane;
        let agent = pane.agent.as_ref()?;
        agent.launched.as_ref()?;
        let Body::Shell(term) = &pane.body else { return None };
        if term.exited().is_some() {
            return Some(Facts { mid_turn: false, jobs: 0 });
        }
        let jobs = self.job_live.board(tab).map_or(0, tidewatch_core::job::JobBoard::running);
        Some(Facts {
            mid_turn: restart_agent::mid_turn(agent.run.status()),
            jobs: jobs + self.subagent_live.running(tab),
        })
    }

    pub(super) fn saved_agent(&self, tab: u64) -> Option<SavedAgentTab> {
        let dir = self.workspace_of_tab(tab).dir();
        match session_save::saved_tab(self.tabs.get(tab)?, dir)? {
            SavedTab::Agent(saved) => Some(*saved),
            SavedTab::Main | SavedTab::Shell { .. } => None,
        }
    }

    fn check_restart(&mut self, tab: u64, ctx: &egui::Context) {
        let ready = self.catalog.defaults().cloned().zip(self.saved_agent(tab));
        let Some((providers, saved)) = ready else {
            self.restarts.board.end(tab);
            self.show_toast("Agents are still loading", ctx);
            return;
        };
        let check = Check {
            tab,
            in_worktree: saved.branch.is_some(),
            saved,
            providers,
            path_var: self.catalog.path.clone(),
        };
        self.restarts.jobs.spawn(ctx, move || run_check(&check));
    }

    pub(super) fn drive_restarts(&mut self, ctx: &egui::Context, now: f64) {
        if self.restarts.dev_once && self.restore.settled() && now > 3.0 {
            self.restarts.dev_once = false;
            self.restart_active_agent(ctx);
        }
        if let Some(tab) = restart_agent::take_choice(ctx) {
            self.restart_agent(tab, ctx);
        }
        let mut board = std::mem::take(&mut self.restarts.board);
        let due = board.due(|tab| self.restart_facts(tab));
        self.restarts.board = board;
        for tab in due {
            self.check_restart(tab, ctx);
        }
        for Checked { tab, result } in self.restarts.jobs.drain() {
            match result {
                Ok((spec, session_id)) => self.swap_agent(tab, spec, session_id, ctx, now),
                Err(why) => {
                    self.restarts.board.end(tab);
                    self.show_toast(format!("Not restarted, the agent still runs: {why}"), ctx);
                }
            }
        }
        for tab in self.restarts.board.swapping_tabs() {
            let done =
                self.tabs.get(tab).is_none_or(|tab| !matches!(tab.pane.body, Body::Creating));
            if done {
                self.restarts.board.end(tab);
            }
        }
    }

    fn swap_agent(
        &mut self,
        tab: u64,
        spec: LaunchSpec,
        session_id: String,
        ctx: &egui::Context,
        now: f64,
    ) {
        if !self.restarts.board.swap(tab) {
            return;
        }
        let parts = self.paths.clone().zip(self.catalog.agent(&spec.agent).cloned());
        let (Some((paths, agent)), Some(saved)) = (parts, self.saved_agent(tab)) else {
            self.restarts.board.end(tab);
            return;
        };
        let reopen = ReopenSpec {
            paths: TidewatchPaths::clone(&paths),
            tab,
            repo: self.workspace_of_tab(tab).dir().to_path_buf(),
            worktree: self.tabs.get(tab).and_then(|tab| tab.pane.worktree.clone()),
            dir: PathBuf::clone(&saved.dir),
            agent,
            yolo_anywhere: spec.level == tidewatch_core::agents::Level::Yolo,
            spec,
            session_id,
            fresh: false,
            typed: None,
            path_var: self.catalog.path.clone(),
            listener: self.hooks.listener(),
            trust: self.trust.grant(),
            state_key: self
                .tabs
                .agent(tab)
                .and_then(|agent| agent.run.notes_file.as_deref().and_then(tab_key_of))
                .map(str::to_owned),
            resumed_as: tidewatch_core::context_refresh::Why::Resumed,
        };
        let Some(shell) = self.tabs.get_mut(tab).and_then(|tab| tab.pane.begin_restart(now)) else {
            self.restarts.board.end(tab);
            return;
        };
        self.job_live.agent_restarted(tab);
        self.restore.replace(ctx, shell, reopen);
    }

    /// The line above the tab's content while a restart waits, or when the agent was started by
    /// another version and could be restarted.
    pub(super) fn show_restart_line(
        &mut self,
        ui: &mut egui::Ui,
        terminal: &mut egui::Rect,
        ctx: &egui::Context,
        tab: u64,
    ) {
        let Some(facts) = self.restart_facts(tab) else { return };
        let outdated = self.can_resume(tab)
            && (self.restarts.pretend_outdated
                || self.hooks.credential_of(tab).is_some_and(|c| c.is_outdated()));
        let Some(line) = self.restarts.board.line(tab, outdated, facts) else { return };
        let band = layout::band_above(terminal, restart_agent::HEIGHT);
        match restart_agent::show(ui, band, line) {
            Some(Pressed::Go) if self.restarts.board.insist(tab) => self.check_restart(tab, ctx),
            Some(Pressed::Go) => self.restart_agent(tab, ctx),
            Some(Pressed::Leave) if line == restart_agent::Line::Outdated => {
                self.restarts.board.hide_hint(tab);
            }
            Some(Pressed::Leave) => self.restarts.board.end(tab),
            None => {}
        }
    }

    fn can_resume(&self, tab: u64) -> bool {
        self.tabs.agent(tab).is_some_and(|agent| {
            let session = agent.launched.as_ref().is_some_and(|l| l.session_id.is_some());
            let resumes =
                self.catalog.agent(&agent.run.agent_id).is_some_and(|a| a.resume.is_some());
            session && resumes
        })
    }
}
