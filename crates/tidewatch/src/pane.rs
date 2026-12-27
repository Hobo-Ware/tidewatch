//! What a tab holds: a shell, or the transient states of a worktree tab while git works.
//! Generic over the shell type so the transitions are testable without a pty.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tidewatch_core::agents::Level;
use tidewatch_core::autonomy::autonomous;
use tidewatch_core::prepare::Prepared;
use tidewatch_core::worktree::Worktree;

use crate::agent_run::AgentRun;
use crate::reader::Reader;
use crate::tabs::Tabs;

pub(crate) const CREATING_TITLE: &str = "new worktree";
pub(crate) const STARTING_TITLE: &str = "starting";
pub(crate) const FAILED_TITLE: &str = "failed";

pub(crate) enum Body<T> {
    Shell(T),
    /// A new tab that is still the form: nothing exists yet, and nothing of it is saved.
    Creating,
    Removing,
    Failed(String),
}

/// How an agent was started, which is what a restart needs to start it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Launched {
    /// What the agent ran with, which a saved session records so a restart opens it the same way.
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) effort: Option<String>,
    pub(crate) level: Level,
    /// The id given to the agent's `--session-id`, when its CLI takes one.
    pub(crate) session_id: Option<String>,
    /// The folder it runs in, which a tab without a worktree is saved with: a session taken over
    /// from a sibling checkout stays there while its group is the main repo.
    #[serde(default)]
    pub(crate) dir: Option<PathBuf>,
    /// The account the agent signed in with, see `tidewatch_core::accounts`.
    #[serde(default)]
    pub(crate) account: Option<String>,
}

/// Whether an agent tab still waits for its first message, which is typed in the tab, not in the
/// new-tab dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum FirstPrompt {
    /// The agent was given its task at launch, or the tab was resumed.
    #[default]
    NotNeeded,
    /// Started with no task: the tab shows its empty state and the composer.
    Awaiting,
    /// The first message went to the agent and its transcript has not shown up yet.
    Sent,
}

/// The agent a tab runs and what it is doing. Plain shells have none.
pub(crate) struct AgentTab {
    pub(crate) agent_name: String,
    pub(crate) run: AgentRun,
    pub(crate) reader: Reader,
    /// Set once the agent has started.
    pub(crate) launched: Option<Launched>,
    pub(crate) first_prompt: FirstPrompt,
    /// Why this tab's resume command waits typed at the prompt; shown until the user types.
    pub(crate) resume_note: Option<&'static str>,
    /// The command the Resume button runs in this tab's shell: set while the agent waits at a prompt
    /// instead of running, typed there or too long to type.
    pub(crate) resume_line: Option<String>,
    /// When the Resume button last ran that command, in the egui clock: a second click right after
    /// it sends nothing.
    pub(crate) resume_sent_at: Option<f64>,
    /// Why the worktree did not start from the fresh remote branch; shown until the user types.
    pub(crate) base_note: Option<String>,
    pub(crate) folder_pick: Option<PathBuf>,
    /// The owner folded the right pane to its strip for this agent.
    pub(crate) panel_folded: bool,
    /// What the agent called its tab: the label until the owner renames the session.
    pub(crate) chosen_name: Option<String>,
    /// The task given at launch or the first message typed in the tab, until the transcript has it.
    pub(crate) typed_first: Option<String>,
}

impl AgentTab {
    pub(crate) fn new(agent_name: String, run: AgentRun) -> Self {
        let reader = Reader::for_agent(&run.agent_id, None, PathBuf::new());
        Self {
            agent_name,
            run,
            reader,
            launched: None,
            first_prompt: FirstPrompt::NotNeeded,
            resume_note: None,
            resume_line: None,
            resume_sent_at: None,
            base_note: None,
            folder_pick: None,
            panel_folded: false,
            chosen_name: None,
            typed_first: None,
        }
    }

    /// The owner's first message, as soon as the app has it, whatever the CLI.
    pub(crate) fn first_words(&self) -> Option<&str> {
        self.reader.first_message().or(self.typed_first.as_deref())
    }

    /// A YOLO agent: its PR watch, due items and delivery act on their own.
    pub(crate) fn autonomous(&self) -> bool {
        let yolo = self.launched.as_ref().map(|launched| launched.level);
        autonomous(yolo.unwrap_or(Level::Plan))
    }
}

pub(crate) struct Pane<T> {
    pub(crate) body: Body<T>,
    pub(crate) worktree: Option<Worktree>,
    pub(crate) agent: Option<AgentTab>,
}

/// What a tab-opening job produced: the worktree (none in Other), the folder to run in and, for an
/// agent tab, what to start there.
pub(crate) struct Opened {
    pub(crate) worktree: Option<Worktree>,
    pub(crate) dir: PathBuf,
    pub(crate) started: Option<Box<Started>>,
    /// Set when the start branch could not be fetched, for the tab to say so.
    pub(crate) base_note: Option<String>,
}

pub(crate) struct Started {
    pub(crate) agent_name: String,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) level: Level,
    pub(crate) agent_id: String,
    pub(crate) notes_file: Option<PathBuf>,
    /// The id given to the agent's `--session-id`, when its CLI takes one.
    pub(crate) session_id: Option<String>,
    /// The task the agent was launched with; none while it waits for its first prompt.
    pub(crate) task: Option<String>,
    pub(crate) awaiting_prompt: bool,
    /// The agent resumes a saved session and waits at its prompt.
    pub(crate) resumed: bool,
    pub(crate) prepared: Prepared,
    pub(crate) account: Option<String>,
}

impl Started {
    fn launched(&self, dir: &Path) -> Launched {
        Launched {
            model: self.model.clone(),
            effort: self.effort.clone(),
            level: self.level,
            session_id: self.session_id.clone(),
            dir: Some(dir.to_path_buf()),
            account: self.account.clone(),
        }
    }
}

pub(crate) enum OpenFailure {
    /// Nothing was left behind.
    Nothing(String),
    /// The worktree exists but the agent could not be set up; the tab keeps it so closing offers
    /// to remove it.
    Kept { worktree: Worktree, message: String },
}

/// What closing a tab does first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClosePolicy {
    Now,
    Confirm(Worktree),
    Wait,
}

impl<T> Tabs<Pane<T>> {
    pub(crate) fn agent(&self, id: u64) -> Option<&AgentTab> {
        self.get(id)?.pane.agent.as_ref()
    }

    pub(crate) fn agent_mut(&mut self, id: u64) -> Option<&mut AgentTab> {
        self.get_mut(id)?.pane.agent.as_mut()
    }
}

impl<T> Pane<T> {
    pub(crate) fn shell(shell: T) -> Self {
        Self { body: Body::Shell(shell), worktree: None, agent: None }
    }

    pub(crate) fn creating() -> Self {
        Self { body: Body::Creating, worktree: None, agent: None }
    }

    /// A tab whose worktree is being made for an agent: its status is "setting up" from the start.
    pub(crate) fn creating_agent(agent_name: String, agent_id: String, now: f64) -> Self {
        let run = AgentRun::setting_up(agent_id, now);
        Self { body: Body::Creating, worktree: None, agent: Some(AgentTab::new(agent_name, run)) }
    }

    pub(crate) fn close_policy(&self) -> ClosePolicy {
        match (&self.body, &self.worktree) {
            (Body::Creating | Body::Removing, _) => ClosePolicy::Wait,
            (_, Some(worktree)) => ClosePolicy::Confirm(worktree.clone()),
            (_, None) => ClosePolicy::Now,
        }
    }

    /// Hands back the shell, so the caller can stop it off the UI thread, and the worktree to
    /// remove. `None` while there is nothing to remove or a job is already running.
    pub(crate) fn begin_remove(&mut self) -> Option<(Option<T>, Worktree)> {
        let worktree = self.worktree.clone()?;
        match std::mem::replace(&mut self.body, Body::Removing) {
            Body::Shell(shell) => Some((Some(shell), worktree)),
            Body::Failed(_) => Some((None, worktree)),
            other @ (Body::Creating | Body::Removing) => {
                self.body = other;
                None
            }
        }
    }

    /// Hands back the running shell, so the caller can stop it off the UI thread, and leaves the tab
    /// as one whose agent is being started. What the owner typed and has not sent stays with it.
    pub(crate) fn begin_restart(&mut self, now: f64) -> Option<T> {
        if !matches!(self.body, Body::Shell(_)) {
            return None;
        }
        let old = self.agent.take()?;
        let run = AgentRun::setting_up(old.run.agent_id.clone(), now);
        let mut fresh = AgentTab::new(old.agent_name, run);
        fresh.folder_pick = old.folder_pick;
        fresh.panel_folded = old.panel_folded;
        fresh.chosen_name = old.chosen_name;
        fresh.reader.keep_unsent(old.reader);
        self.agent = Some(fresh);
        match std::mem::replace(&mut self.body, Body::Creating) {
            Body::Shell(shell) => Some(shell),
            _ => None,
        }
    }

    pub(crate) fn remove_failed(&mut self, message: String) {
        self.body = Body::Failed(message);
    }

    /// A removal refused after the shell was stopped: an agent whose worktree is still there gets a
    /// new shell and offers Resume, so it keeps its session and is saved as an agent tab.
    pub(crate) fn remove_refused(&mut self, message: String, shell: impl FnOnce(&Path) -> T) {
        let dir = self.worktree.as_ref().map(|worktree| worktree.path.as_path());
        match (&mut self.agent, dir.filter(|dir| dir.is_dir())) {
            (Some(agent), Some(dir)) if agent.launched.is_some() => {
                agent.run.hosted_by_shell();
                agent.resume_line = None;
                agent.resume_note = None;
                self.body = Body::Shell(shell(dir));
            }
            _ => self.remove_failed(message),
        }
    }
}

/// Titles of the tabs of the visible repo that run an agent straight in the shared folder (the
/// Other group), for the same-folder warning. A worktree tab has a folder of its own.
pub(crate) fn agent_tabs_in_folder<T>(tabs: &Tabs<Pane<T>>) -> Vec<String> {
    tabs.in_group(tabs.active_group())
        .map(|(_, tab)| tab)
        .filter(|tab| {
            tab.pane.agent.is_some()
                && tab.pane.worktree.is_none()
                && matches!(tab.pane.body, Body::Shell(_))
        })
        .map(|tab| tab.title.clone())
        .collect()
}

/// Applies a finished tab opening: the shell or agent starts in its folder and the tab takes its
/// name, or the tab shows the error. `spawn` gets what to start (nothing means a plain shell).
/// Returns the notes the preparation left, for the UI to mention.
pub(crate) fn finish_open<T>(
    tabs: &mut Tabs<Pane<T>>,
    id: u64,
    result: Result<Opened, OpenFailure>,
    now: f64,
    spawn: impl FnOnce(&Path, Option<&Prepared>) -> T,
) -> Vec<String> {
    let Some(tab) = tabs.get_mut(id) else { return Vec::new() };
    if !matches!(tab.pane.body, Body::Creating) {
        return Vec::new();
    }
    match result {
        Ok(opened) => {
            let notes = opened.started.as_ref().map_or_default(|s| s.prepared.notes.clone());
            let title = match (&opened.worktree, &opened.started) {
                (Some(worktree), _) => worktree.name().to_owned(),
                (None, Some(started)) => started.agent_name.clone(),
                (None, None) => tab.title.clone(),
            };
            title.clone_into(&mut tab.title);
            let shell = spawn(&opened.dir, opened.started.as_ref().map(|s| &s.prepared));
            let previous = tab.pane.agent.take();
            let folder_pick = previous.as_ref().and_then(|agent| agent.folder_pick.clone());
            let panel_folded = previous.as_ref().is_some_and(|agent| agent.panel_folded);
            let chosen_name = previous.as_ref().and_then(|agent| agent.chosen_name.clone());
            tab.pane = Pane {
                body: Body::Shell(shell),
                worktree: opened.worktree,
                agent: opened.started.map(|started| {
                    let (mut run, unsent) = previous.map_or_else(
                        || (AgentRun::setting_up(started.agent_id.clone(), now), None),
                        |agent| (agent.run, Some(agent.reader)),
                    );
                    run.started(started.notes_file.clone(), now);
                    if started.resumed {
                        run.resumed(now);
                        run.waits_for_its_box(now);
                    }
                    let launched = started.launched(&opened.dir);
                    let mut reader = Reader::for_agent(
                        &started.agent_id,
                        started.session_id,
                        opened.dir.clone(),
                    );
                    if let Some(unsent) = unsent {
                        reader.keep_unsent(unsent);
                    }
                    AgentTab {
                        agent_name: started.agent_name,
                        run,
                        reader,
                        launched: Some(launched),
                        first_prompt: if started.awaiting_prompt {
                            FirstPrompt::Awaiting
                        } else {
                            FirstPrompt::NotNeeded
                        },
                        resume_note: None,
                        resume_line: None,
                        resume_sent_at: None,
                        base_note: None,
                        folder_pick,
                        panel_folded,
                        chosen_name,
                        typed_first: started.task,
                    }
                }),
            };
            notes
        }
        Err(OpenFailure::Nothing(message)) => {
            FAILED_TITLE.clone_into(&mut tab.title);
            if let Some(agent) = &mut tab.pane.agent {
                agent.run.fail(message.clone());
            }
            tab.pane.body = Body::Failed(message);
            Vec::new()
        }
        Err(OpenFailure::Kept { worktree, message }) => {
            worktree.name().clone_into(&mut tab.title);
            let mut agent = tab.pane.agent.take();
            if let Some(agent) = &mut agent {
                agent.run.fail(message.clone());
            }
            tab.pane = Pane { body: Body::Failed(message), worktree: Some(worktree), agent };
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tidewatch_core::status::AgentStatus;

    fn shell_of(pane: &Pane<u32>) -> Option<u32> {
        match pane.body {
            Body::Shell(n) => Some(n),
            _ => None,
        }
    }

    fn worktree() -> Worktree {
        Worktree {
            repo: PathBuf::from("/work/web"),
            path: PathBuf::from("/home/.tidewatch/web-abc123/brave-otter"),
            branch: "agent/brave-otter".into(),
        }
    }

    fn tabs_with_creating() -> (Tabs<Pane<u32>>, u64) {
        let mut tabs = Tabs::new(Pane::shell(0));
        let id = tabs.push(CREATING_TITLE.into(), Pane::creating());
        (tabs, id)
    }

    fn opened(started: Option<Box<Started>>) -> Opened {
        Opened { worktree: Some(worktree()), dir: worktree().path, started, base_note: None }
    }

    fn started(notes: &[&str]) -> Box<Started> {
        Box::new(Started {
            agent_name: "Builder".into(),
            model: None,
            effort: None,
            level: Level::Edits,
            agent_id: "claude".into(),
            notes_file: None,
            session_id: None,
            task: None,
            awaiting_prompt: false,
            resumed: false,
            prepared: Prepared {
                launch: tidewatch_core::launch::Launch {
                    program: "claude".into(),
                    args: Vec::new(),
                    env: Vec::new(),
                    experimental: false,
                },
                env: Vec::new(),
                setup: String::new(),
                notes: notes.iter().map(|n| (*n).to_owned()).collect(),
            },
            account: None,
        })
    }

    #[test]
    fn opened_worktree_starts_the_shell_inside_it_and_names_the_tab() {
        let (mut tabs, id) = tabs_with_creating();
        let mut seen = None;
        let notes = finish_open(&mut tabs, id, Ok(opened(None)), 0.0, |path, prepared| {
            seen = Some((path.to_path_buf(), prepared.is_some()));
            5
        });
        assert_eq!(seen, Some((worktree().path, false)));
        assert_eq!(notes, Vec::<String>::new());
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.title, "brave-otter");
        assert_eq!(shell_of(&tab.pane), Some(5));
        assert_eq!(tab.pane.worktree, Some(worktree()));
        assert!(tab.pane.agent.is_none());
    }

    #[test]
    fn an_agent_tab_gets_what_to_start_remembers_its_profile_and_returns_the_notes() {
        let (mut tabs, id) = tabs_with_creating();
        let mut got_prepared = false;
        let notes = finish_open(
            &mut tabs,
            id,
            Ok(opened(Some(started(&["house style: x"])))),
            0.0,
            |_, p| {
                got_prepared = p.is_some();
                6
            },
        );
        assert!(got_prepared);
        assert_eq!(notes, ["house style: x"]);
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.title, "brave-otter");
        assert_eq!(tab.pane.agent.as_ref().map(|a| a.agent_name.as_str()), Some("Builder"));
        assert_eq!(tab.pane.agent.as_ref().unwrap().run.status(), &AgentStatus::SettingUp);
        assert_eq!(tab.pane.close_policy(), ClosePolicy::Confirm(worktree()));
    }

    #[test]
    fn an_agent_tab_in_other_has_no_worktree_and_is_named_after_its_profile() {
        let (mut tabs, id) = tabs_with_creating();
        let in_other = Opened {
            worktree: None,
            dir: PathBuf::from("/notes"),
            started: Some(started(&[])),
            base_note: None,
        };
        finish_open(&mut tabs, id, Ok(in_other), 0.0, |_, _| 7);
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.title, "Builder");
        assert_eq!(tab.pane.worktree, None);
        assert_eq!(tab.pane.close_policy(), ClosePolicy::Now);
    }

    #[test]
    fn agent_lookups_find_the_agent_of_a_tab_and_nothing_for_a_shell_or_an_unknown_id() {
        let mut tabs = Tabs::new(Pane::shell(0));
        let shell = tabs.items()[0].id;
        let agent = tabs
            .push("Builder".into(), Pane::creating_agent("Builder".into(), "claude".into(), 0.0));
        assert_eq!(tabs.agent(agent).map(|a| a.agent_name.as_str()), Some("Builder"));
        assert_eq!(tabs.agent_mut(agent).map(|a| a.agent_name.clone()), Some("Builder".into()));
        assert_eq!(tabs.agent(shell).map(|a| a.agent_name.as_str()), None);
        assert_eq!(tabs.agent_mut(shell).map(|a| a.agent_name.clone()), None);
        assert_eq!(tabs.agent(agent + 100).map(|a| a.agent_name.as_str()), None);
    }

    #[test]
    fn a_folder_tab_keeps_the_repo_the_owner_picked_when_it_finishes_opening() {
        let mut tabs = Tabs::new(Pane::shell(0));
        let mut creating = Pane::creating_agent("Builder".into(), "claude".into(), 0.0);
        creating.agent.as_mut().unwrap().folder_pick = Some(PathBuf::from("/ws/api"));
        let id = tabs.push(CREATING_TITLE.into(), creating);
        let in_folder = Opened {
            worktree: None,
            dir: PathBuf::from("/ws"),
            started: Some(started(&[])),
            base_note: None,
        };
        finish_open(&mut tabs, id, Ok(in_folder), 0.0, |_, _| 7);
        let agent = tabs.get_mut(id).unwrap().pane.agent.take().unwrap();
        assert_eq!(agent.folder_pick, Some(PathBuf::from("/ws/api")));
    }

    #[test]
    fn a_tab_keeps_the_name_its_agent_chose_when_it_finishes_opening() {
        let mut tabs = Tabs::new(Pane::shell(0));
        let mut creating = Pane::creating_agent("Builder".into(), "claude".into(), 0.0);
        creating.agent.as_mut().unwrap().chosen_name = Some("fix-login-redirect".into());
        let id = tabs.push(CREATING_TITLE.into(), creating);
        let in_folder = Opened {
            worktree: None,
            dir: PathBuf::from("/ws"),
            started: Some(started(&[])),
            base_note: None,
        };
        finish_open(&mut tabs, id, Ok(in_folder), 0.0, |_, _| 7);
        let agent = tabs.get_mut(id).unwrap().pane.agent.take().unwrap();
        assert_eq!(agent.chosen_name.as_deref(), Some("fix-login-redirect"));
    }

    #[test]
    fn failed_opening_shows_the_error_and_keeps_no_worktree() {
        let (mut tabs, id) = tabs_with_creating();
        finish_open(
            &mut tabs,
            id,
            Err(OpenFailure::Nothing("disk full".into())),
            0.0,
            |_, _| unreachable!(),
        );
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.title, FAILED_TITLE);
        assert!(matches!(&tab.pane.body, Body::Failed(m) if m == "disk full"));
        assert_eq!(tab.pane.close_policy(), ClosePolicy::Now);
    }

    #[test]
    fn an_agent_that_could_not_be_set_up_keeps_its_worktree_so_closing_can_remove_it() {
        let (mut tabs, id) = tabs_with_creating();
        let failure = OpenFailure::Kept { worktree: worktree(), message: "no flags".into() };
        finish_open(&mut tabs, id, Err(failure), 0.0, |_, _| unreachable!());
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.title, "brave-otter");
        assert!(matches!(&tab.pane.body, Body::Failed(m) if m == "no flags"));
        assert_eq!(tab.pane.close_policy(), ClosePolicy::Confirm(worktree()));
    }

    #[test]
    fn a_result_for_a_closed_tab_or_a_settled_tab_is_ignored() {
        let (mut tabs, id) = tabs_with_creating();
        finish_open(&mut tabs, 99, Ok(opened(None)), 0.0, |_, _| unreachable!());
        finish_open(
            &mut tabs,
            id,
            Err(OpenFailure::Nothing("x".into())),
            0.0,
            |_, _| unreachable!(),
        );
        finish_open(&mut tabs, id, Ok(opened(None)), 0.0, |_, _| unreachable!());
        assert!(matches!(tabs.get_mut(id).unwrap().pane.body, Body::Failed(_)));
    }

    #[test]
    fn only_agents_running_in_the_shared_folder_count_for_the_warning() {
        let mut tabs: Tabs<Pane<u32>> = Tabs::new(Pane::shell(0));
        let agent =
            || Some(AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0)));
        tabs.push("a".into(), Pane { body: Body::Shell(1), worktree: None, agent: agent() });
        tabs.push("shell".into(), Pane::shell(2));
        tabs.push(
            "b".into(),
            Pane { body: Body::Shell(3), worktree: Some(worktree()), agent: agent() },
        );
        assert_eq!(agent_tabs_in_folder(&tabs), ["a"]);
    }

    #[test]
    fn close_policy_by_tab_kind() {
        let plain = Pane::shell(1);
        assert_eq!(plain.close_policy(), ClosePolicy::Now);
        assert_eq!(Pane::<u32>::creating().close_policy(), ClosePolicy::Wait);
        let agent = Pane { body: Body::Shell(1), worktree: Some(worktree()), agent: None };
        assert_eq!(agent.close_policy(), ClosePolicy::Confirm(worktree()));
        let removing =
            Pane::<u32> { body: Body::Removing, worktree: Some(worktree()), agent: None };
        assert_eq!(removing.close_policy(), ClosePolicy::Wait);
        let failed =
            Pane::<u32> { body: Body::Failed("x".into()), worktree: Some(worktree()), agent: None };
        assert_eq!(failed.close_policy(), ClosePolicy::Confirm(worktree()));
    }

    #[test]
    fn begin_remove_hands_over_the_shell_once() {
        let mut pane = Pane { body: Body::Shell(3), worktree: Some(worktree()), agent: None };
        assert_eq!(pane.begin_remove(), Some((Some(3), worktree())));
        assert!(matches!(pane.body, Body::Removing));
        assert_eq!(pane.begin_remove(), None);
        assert!(matches!(pane.body, Body::Removing));
    }

    #[test]
    fn a_restarted_agent_keeps_its_tab_its_name_and_what_was_typed_but_not_sent() {
        let mut tabs: Tabs<Pane<u32>> = Tabs::new(Pane::shell(0));
        let mut agent =
            AgentTab::new("Claude Code".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.chosen_name = Some("fix-login".into());
        agent.reader.view.reply = "half a thought".into();
        agent.reader.view.line.hold("run the tests", 0).unwrap();
        let pane = Pane { body: Body::Shell(3), worktree: Some(worktree()), agent: Some(agent) };
        let id = tabs.push("fix-login".into(), pane);

        assert_eq!(tabs.get_mut(id).unwrap().pane.begin_restart(5.0), Some(3), "the old process");
        assert_eq!(tabs.get_mut(id).unwrap().pane.begin_restart(5.0), None, "once");
        assert_eq!(*tabs.agent(id).unwrap().run.status(), AgentStatus::SettingUp);

        let started = Opened { worktree: Some(worktree()), ..opened(Some(started(&[]))) };
        finish_open(&mut tabs, id, Ok(started), 6.0, |_, _| 4);
        let pane = &tabs.get(id).unwrap().pane;
        assert_eq!(shell_of(pane), Some(4));
        let agent = pane.agent.as_ref().unwrap();
        assert_eq!(agent.chosen_name.as_deref(), Some("fix-login"));
        assert_eq!(agent.reader.view.reply, "half a thought");
        assert_eq!(agent.reader.view.line.len(), 1);
    }

    #[test]
    fn a_tab_without_an_agent_has_nothing_to_restart() {
        assert_eq!(Pane::shell(3).begin_restart(0.0), None);
        assert_eq!(
            Pane::<u32>::creating_agent("a".into(), "claude".into(), 0.0).begin_restart(0.0),
            None
        );
    }

    #[test]
    fn a_plain_shell_has_nothing_to_remove() {
        let mut pane = Pane::shell(3);
        assert_eq!(pane.begin_remove(), None);
        assert_eq!(shell_of(&pane), Some(3));
    }

    #[test]
    fn a_failed_removal_can_be_retried() {
        let mut pane = Pane { body: Body::Shell(3), worktree: Some(worktree()), agent: None };
        pane.begin_remove();
        pane.remove_failed("locked".into());
        assert!(matches!(&pane.body, Body::Failed(m) if m == "locked"));
        assert_eq!(pane.begin_remove(), Some((None, worktree())));
    }

    #[test]
    fn a_refused_removal_keeps_the_agent_session_and_gives_its_tab_a_shell_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut tabs, id) = tabs_with_creating();
        finish_open(&mut tabs, id, Ok(opened(Some(started(&[])))), 0.0, |_, _| 6);
        let pane = &mut tabs.get_mut(id).unwrap().pane;
        pane.worktree.as_mut().unwrap().path = dir.path().to_path_buf();
        pane.begin_remove();
        pane.remove_refused("2 uncommitted files".into(), |_| 9);
        assert_eq!(shell_of(pane), Some(9));
        let agent = pane.agent.as_mut().unwrap();
        agent.run.refresh(1.0);
        assert_eq!(agent.run.status(), &AgentStatus::Stopped);
        let saved = crate::session_save::saved_tab(tabs.get(id).unwrap(), dir.path());
        assert!(matches!(saved, Some(tidewatch_core::session::SavedTab::Agent(_))));
    }

    #[test]
    fn a_refused_removal_of_a_worktree_that_is_gone_stays_an_error() {
        let mut pane = Pane { body: Body::Shell(3), worktree: Some(worktree()), agent: None };
        pane.begin_remove();
        pane.remove_refused("locked".into(), |_| 9);
        assert!(matches!(&pane.body, Body::Failed(m) if m == "locked"));
    }

    #[test]
    fn a_tab_created_for_an_agent_is_setting_up_until_the_agent_starts() {
        let pane = Pane::<u32>::creating_agent("Builder".into(), "claude".into(), 1.0);
        let agent = pane.agent.as_ref().unwrap();
        assert_eq!(agent.agent_name, "Builder");
        assert_eq!(agent.run.status(), &AgentStatus::SettingUp);
        assert!(matches!(pane.body, Body::Creating));
    }

    #[test]
    fn an_opening_that_fails_marks_the_agent_failed() {
        let mut tabs: Tabs<Pane<u32>> = Tabs::new(Pane::shell(0));
        let id = tabs.push(
            CREATING_TITLE.into(),
            Pane::creating_agent("Builder".into(), "claude".into(), 0.0),
        );
        finish_open(
            &mut tabs,
            id,
            Err(OpenFailure::Nothing("disk full".into())),
            1.0,
            |_, _| unreachable!(),
        );
        let run = &mut tabs.get_mut(id).unwrap().pane.agent.as_mut().unwrap().run;
        assert_eq!(run.refresh(1.0).unwrap().to, AgentStatus::Failed("disk full".into()));
    }

    #[test]
    fn an_agent_opened_with_no_task_waits_for_its_first_message_and_one_with_a_task_does_not() {
        for (awaiting, want) in [(true, FirstPrompt::Awaiting), (false, FirstPrompt::NotNeeded)] {
            let (mut tabs, id) = tabs_with_creating();
            let mut agent = started(&[]);
            agent.awaiting_prompt = awaiting;
            agent.task = (!awaiting).then(|| "Fix the login".to_owned());
            finish_open(&mut tabs, id, Ok(opened(Some(agent))), 0.0, |_, _| 1);
            let tab = tabs.get_mut(id).unwrap();
            let agent = tab.pane.agent.as_ref().unwrap();
            assert_eq!(agent.first_prompt, want);
            assert_eq!(agent.first_words(), (!awaiting).then_some("Fix the login"));
        }
    }

    #[test]
    fn an_agent_whose_setup_failed_keeps_its_worktree_and_shows_failed() {
        let mut tabs: Tabs<Pane<u32>> = Tabs::new(Pane::shell(0));
        let id = tabs.push(
            CREATING_TITLE.into(),
            Pane::creating_agent("Builder".into(), "claude".into(), 0.0),
        );
        let failure = OpenFailure::Kept { worktree: worktree(), message: "no flags".into() };
        finish_open(&mut tabs, id, Err(failure), 1.0, |_, _| unreachable!());
        let tab = tabs.get_mut(id).unwrap();
        assert_eq!(tab.pane.close_policy(), ClosePolicy::Confirm(worktree()));
        let run = &mut tab.pane.agent.as_mut().unwrap().run;
        assert_eq!(run.refresh(1.0).unwrap().to, AgentStatus::Failed("no flags".into()));
    }

    #[test]
    fn the_agent_starting_keeps_the_run_that_was_setting_up() {
        let mut tabs: Tabs<Pane<u32>> = Tabs::new(Pane::shell(0));
        let id = tabs.push(
            CREATING_TITLE.into(),
            Pane::creating_agent("Builder".into(), "claude".into(), 0.0),
        );
        finish_open(&mut tabs, id, Ok(opened(Some(started(&[])))), 5.0, |_, _| 9);
        let run = &mut tabs.get_mut(id).unwrap().pane.agent.as_mut().unwrap().run;
        assert_eq!(run.refresh(5.5).unwrap().to, AgentStatus::Working);
        assert_eq!(run.elapsed(15.0), 10.0);
    }
}
