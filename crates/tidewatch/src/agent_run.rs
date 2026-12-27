//! The live state of one agent tab: the status tracker fed by hooks and terminal signals, the last
//! thing the agent reported over MCP, and the status change each frame produces for notifications.
//! Nothing here touches a pty or the UI, so every rule is a plain unit test; `TermSnapshot::of`
//! is the one place that reads the terminal.

use std::path::PathBuf;

use stdusk_core::progress::Progress;
use stdusk_core::terminal::{CmdState, PtyTerm};
use tidewatch_core::events::TabEvent;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::progress::State;
use tidewatch_core::resume_mode::exit_is_abnormal;
use tidewatch_core::status::{
    AgentStatus, HookEvent, HookKind, ProgressSignal, REST_AFTER_SECS, Reason, STATUS_QUIET_SECS,
    StatusTracker, TerminalSignal, TitleSays, at_rest, title_says,
};
use tidewatch_core::support;

use crate::long_step::{self, LongStep, Steps};
use crate::outbox::Screen;

pub(crate) const SETTLE_LOOK_SECS: f64 = 2.0;
const AT_PROMPT_SECS: f64 = 1.0;
const STARTING_SECS: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Settle {
    Nothing,
    Settled,
    LookAt(f64),
}

/// A finding the agent reported with `report_finding`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) blocking: bool,
    pub(crate) text: String,
}

/// What the agent last said through the Tidewatch MCP tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) finding: Option<Finding>,
}

/// What one frame saw on the terminal side of an agent tab. One-shot flags (`bell`, `activity`) are
/// consumed by reading them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TermSnapshot {
    pub(crate) progress: Progress,
    pub(crate) bell: bool,
    pub(crate) activity: bool,
    pub(crate) title: Option<String>,
    pub(crate) exit_code: Option<i32>,
    /// The shell reports a command under way (OSC 133), so the agent typed at its prompt runs.
    pub(crate) command_running: bool,
}

impl TermSnapshot {
    pub(crate) fn of(term: &PtyTerm) -> Self {
        Self {
            progress: term.progress(),
            bell: term.take_bell(),
            activity: term.take_activity(),
            title: term.title_osc(),
            exit_code: term.exited().map(|exit| exit.code),
            command_running: term.cmd_state() == CmdState::Running,
        }
    }
}

pub(crate) fn progress_signal(progress: Progress) -> ProgressSignal {
    match progress {
        Progress::None => ProgressSignal::Off,
        Progress::Normal(_) | Progress::Indeterminate => ProgressSignal::Working,
        Progress::Error(_) => ProgressSignal::Error,
        Progress::Paused(_) => ProgressSignal::Paused,
    }
}

/// A status that just changed, for notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) from: AgentStatus,
    pub(crate) to: AgentStatus,
}

pub(crate) struct AgentRun {
    pub(crate) agent_id: String,
    pub(crate) notes_file: Option<PathBuf>,
    pub(crate) report: Report,
    tracker: StatusTracker,
    status: AgentStatus,
    started_at: f64,
    finished_at: Option<f64>,
    changed_at: f64,
    title_seen: Option<String>,
    goal: Option<String>,
    reported: Option<State>,
    detail: Option<String>,
    failed: Option<String>,
    held: Option<AgentStatus>,
    /// The first question of an `ask_user` call the user has not answered: the agent is blocked on it.
    asking: Option<String>,
    exited_abnormally: bool,
    host: Host,
    last_activity_at: Option<f64>,
    unreported: bool,
    life: Vec<Life>,
    heard_a_hook: bool,
    steps: Steps,
    /// The call the last permission prompt was about.
    asked_call: Option<String>,
    /// When the turn last opened or moved on.
    moved_at: f64,
    title_at_prompt_since: Option<f64>,
    interrupted_at: Option<f64>,
    rest_told_at: Option<f64>,
    /// When the process of a resumed conversation started: until its input box shows, text typed
    /// into it can be lost.
    starting_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Life {
    Started,
    Resumed,
    KeptRunning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    Pty,
    /// Started from a shell prompt (a resume command typed or waiting for the Resume button). Until
    /// a hook speaks it is stopped whenever the shell runs no command.
    Shell {
        command_running: bool,
    },
}

impl AgentRun {
    /// A tab whose worktree is still being made.
    pub(crate) fn setting_up(agent_id: String, now: f64) -> Self {
        let mut tracker = StatusTracker::setting_up(now);
        tracker.set_hooked(support::of(&agent_id).turn_events.yes());
        Self {
            agent_id,
            notes_file: None,
            report: Report::default(),
            tracker,
            status: AgentStatus::SettingUp,
            started_at: now,
            finished_at: None,
            changed_at: now,
            title_seen: None,
            goal: None,
            reported: None,
            detail: None,
            failed: None,
            held: None,
            asking: None,
            exited_abnormally: false,
            host: Host::Pty,
            last_activity_at: None,
            unreported: false,
            life: Vec::new(),
            heard_a_hook: false,
            steps: Steps::default(),
            asked_call: None,
            moved_at: now,
            title_at_prompt_since: None,
            interrupted_at: None,
            rest_told_at: None,
            starting_at: None,
        }
    }

    pub(crate) fn take_life(&mut self) -> Vec<Life> {
        std::mem::take(&mut self.life)
    }

    /// The agent survived a window restart: not a new start, but what hooks last said is lost.
    pub(crate) fn kept_running(&mut self) {
        self.life.clear();
        self.life.push(Life::KeptRunning);
    }

    /// The agent runs from a shell prompt this tab hosts: it reads `Stopped` until the user (or the
    /// Resume button) runs the command, and again when the command ends.
    pub(crate) fn hosted_by_shell(&mut self) {
        self.host = Host::Shell { command_running: false };
    }

    /// The Reader sent the user's answer to a permission prompt.
    pub(crate) fn permission_answered(&mut self, now: f64) {
        self.tracker.on_permission_answered(now);
        self.moved_at = now;
    }

    /// An `ask_user` call waits for the user (`Some(its first question)`) or does not any more.
    /// While it waits, a working agent shows as needing the user.
    pub(crate) fn set_asking(&mut self, question: Option<String>) {
        if question.is_some() {
            self.detail.clone_from(&question);
        }
        self.asking = question;
    }

    pub(crate) fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    pub(crate) fn is_shell_hosted(&self) -> bool {
        matches!(self.host, Host::Shell { .. })
    }

    /// Whether a prompt taken now would be reported to this window: a hook of this agent has reached
    /// it, and no menu is open that would take the keys.
    pub(crate) fn reports_prompts(&self) -> bool {
        self.heard_a_hook
            && matches!(
                self.status,
                AgentStatus::Working
                    | AgentStatus::Done
                    | AgentStatus::NeedsYou(Reason::Quiet | Reason::Input | Reason::Attention)
            )
    }

    /// The transcript shows a turn began and no hook said so. Returns whether a turn was opened.
    pub(crate) fn begin_turn_elsewhere(&mut self, now: f64) -> bool {
        if self.tracker.turn_open() {
            return false;
        }
        self.tracker.on_hook(
            &HookEvent {
                kind: HookKind::TurnStarted,
                session_id: None,
                transcript_path: None,
                message: None,
            },
            now,
        );
        self.turn_moved(now);
        self.steps.clear();
        true
    }

    /// The transcript or the process list shows the turn is over and no hook said so: settle the
    /// status as a finished turn would. Returns whether a turn was open.
    pub(crate) fn settle_ended_turn(&mut self, now: f64) -> bool {
        if !self.tracker.turn_open() {
            return false;
        }
        self.tracker.on_hook(
            &HookEvent {
                kind: HookKind::TurnDone,
                session_id: None,
                transcript_path: None,
                message: None,
            },
            now,
        );
        self.steps.clear();
        self.interrupted_at = None;
        true
    }

    fn turn_moved(&mut self, now: f64) {
        self.moved_at = now;
        self.interrupted_at = None;
    }

    /// The owner pressed Esc or Stop in this tab.
    pub(crate) fn interrupted(&mut self, now: f64) {
        if self.status == AgentStatus::Working {
            self.interrupted_at = Some(now);
        }
    }

    /// When the open turn counts as over though no event ends it, and the rule that says so. Claude
    /// reports an Esc before its first answer only by its title going back to its prompt's star.
    /// Other CLIs say nothing of an Esc, so there it takes the owner's Esc and a quiet screen.
    fn ends_unsaid(&self) -> Option<(f64, &'static str)> {
        if self.status != AgentStatus::Working || !self.tracker.turn_open() {
            return None;
        }
        if self.agent_id == "claude" {
            let since = self.title_at_prompt_since.filter(|since| *since > self.moved_at)?;
            return Some((since + AT_PROMPT_SECS, "title at prompt"));
        }
        let pressed = self.interrupted_at?;
        let printed = self.tracker.inputs().process.last_output_at.unwrap_or(pressed);
        Some((printed.max(pressed) + STATUS_QUIET_SECS, "quiet after Esc"))
    }

    /// Closes a turn that ended with no event (see `ends_unsaid`), and says which rule did.
    pub(crate) fn settle_unsaid(&mut self, now: f64) -> Option<&'static str> {
        let (_, rule) = self.ends_unsaid().filter(|(at, _)| now >= *at)?;
        self.settle_ended_turn(now).then_some(rule)
    }

    /// The rule that decided what this tab shows now when no event did, told once.
    pub(crate) fn fallback_rule(&mut self, changed: bool, now: f64) -> Option<&'static str> {
        if changed {
            self.rest_told_at = None;
            return self.tracker.fallback(now);
        }
        if self.rest_told_at.is_some() || self.at_rest_status(now) == self.status {
            return None;
        }
        self.rest_told_at = Some(now);
        Some("at rest")
    }

    /// The call that has run for long while the agent works.
    pub(crate) fn long_step(&self, now: f64) -> Option<LongStep> {
        self.steps.long(now).filter(|_| self.status == AgentStatus::Working)
    }

    pub(crate) fn put_long_step_away(&mut self, now: f64) {
        self.steps.put_away(now);
    }

    /// Whether the screen should be read for new output of an open call.
    pub(crate) fn wants_a_look(&self, now: f64) -> bool {
        self.agent_id == "claude" && self.steps.wants_a_look(now)
    }

    pub(crate) fn looked(&mut self, screen: long_step::Screen, now: f64) {
        self.steps.looked(screen, now);
    }

    /// Opens a turn whose one call has run for `ran` seconds, for a capture.
    pub(crate) fn show_long_step(&mut self, command: &str, (ran, silent): (f64, f64), now: f64) {
        let key = format!("Bash\n{command}");
        self.on_event(TabEvent::Hook(HookEvent::bare(HookKind::TurnStarted)), now);
        self.steps.began(&key, None, now - ran);
        self.steps.looked(long_step::Screen::default(), now - silent);
    }

    #[cfg(test)]
    pub(crate) fn hold(&mut self, status: Option<AgentStatus>, detail: Option<String>) {
        if self.held != status {
            self.held = status;
            if detail.is_some() {
                self.detail = detail;
            }
        }
    }

    /// The agent process starts now.
    pub(crate) fn started(&mut self, notes_file: Option<PathBuf>, now: f64) {
        self.notes_file = notes_file;
        self.exited_abnormally = false;
        self.tracker.agent_started(now);
        self.steps.clear();
        self.turn_moved(now);
        self.started_at = now;
        self.life.push(Life::Started);
    }

    /// The agent came over a handover while it was not at its prompt, or the old window could not
    /// tell: its next hook says where it is.
    pub(crate) fn await_report(&mut self) {
        self.unreported = true;
    }

    /// True while the agent reports by hooks, came over a handover not known to wait at its prompt,
    /// and no hook has spoken since.
    pub(crate) fn unreported(&self) -> bool {
        self.unreported
    }

    pub(crate) fn settle_restart(&mut self, screen: impl FnOnce() -> Screen, now: f64) -> Settle {
        if !self.unreported || self.status != AgentStatus::NeedsYou(Reason::Quiet) {
            return Settle::Nothing;
        }
        let rests_at = self.heard_at() + REST_AFTER_SECS;
        if now >= rests_at || screen() == Screen::Free {
            self.unreported = false;
            self.tracker.agent_resumed(now);
            return Settle::Settled;
        }
        Settle::LookAt((now + SETTLE_LOOK_SECS).min(rests_at))
    }

    /// The agent process resumed a saved session: it waits at its prompt, which reads as done.
    pub(crate) fn resumed(&mut self, now: f64) {
        self.tracker.agent_resumed(now);
        self.life.push(Life::Resumed);
    }

    pub(crate) fn waits_for_its_box(&mut self, now: f64) {
        self.starting_at = Some(now);
    }

    pub(crate) fn is_starting(&self, now: f64) -> bool {
        self.starting_at.is_some_and(|at| now - at < STARTING_SECS)
    }

    /// The tab never got an agent: it shows this error as its status.
    pub(crate) fn fail(&mut self, message: String) {
        self.failed = Some(message);
    }

    pub(crate) fn exited_abnormally(&self) -> bool {
        self.exited_abnormally
    }

    pub(crate) fn status(&self) -> &AgentStatus {
        &self.status
    }

    #[cfg(test)]
    pub(crate) fn set_status(&mut self, status: AgentStatus) {
        self.status = status;
    }

    /// The agent's last message, the prompt it waits on, or its error: what a notification or the
    /// Overview shows next to the status.
    pub(crate) fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn tracker(&self) -> &StatusTracker {
        &self.tracker
    }

    /// Seconds since the agent started, frozen while it is done or failed.
    pub(crate) fn elapsed(&self, now: f64) -> f64 {
        (self.finished_at.unwrap_or(now) - self.started_at).max(0.0)
    }

    fn hooked(&self) -> bool {
        support::of(&self.agent_id).turn_events.yes()
    }

    pub(crate) fn note_activity(&mut self, now: f64) {
        self.last_activity_at = Some(now);
        self.tracker.on_transcript(now);
    }

    fn heard_at(&self) -> f64 {
        self.last_activity_at.map_or(self.changed_at, |at| at.max(self.changed_at))
    }

    pub(crate) fn at_rest_status(&self, now: f64) -> AgentStatus {
        if self.tracker.by_events() {
            return self.status.clone();
        }
        at_rest(&self.status, now - self.heard_at())
    }

    /// Seconds since the status last changed.
    pub(crate) fn since_change(&self, now: f64) -> f64 {
        (now - self.changed_at).max(0.0)
    }

    pub(crate) fn on_event(&mut self, event: TabEvent, now: f64) {
        match event {
            TabEvent::Hook(hook) => {
                self.note_activity(now);
                self.host = Host::Pty;
                self.unreported = false;
                self.heard_a_hook = true;
                match (&hook.kind, &hook.message) {
                    (HookKind::TurnFailed(reason), _) => self.detail = Some(reason.clone()),
                    (HookKind::IdleWaiting, _) => {}
                    (_, Some(message)) => self.detail = Some(message.clone()),
                    _ => {}
                }
                self.follow_steps(&hook.kind, now);
                self.tracker.on_hook(&hook, now);
            }
            TabEvent::Finding { file, line, blocking, text } => {
                self.report.finding = Some(Finding { file, line, blocking, text });
            }
            TabEvent::NoteReply { .. }
            | TabEvent::Receipt { .. }
            | TabEvent::Progress { .. }
            | TabEvent::Links { .. }
            | TabEvent::Job { .. }
            | TabEvent::Background(_)
            | TabEvent::Scheduled(_)
            | TabEvent::Avatar { .. }
            | TabEvent::Preview { .. }
            | TabEvent::TabName { .. }
            | TabEvent::Ask { .. }
            | TabEvent::Permission { .. }
            | TabEvent::Services(_) => {}
        }
    }

    /// Claude reports a message sent mid-turn as a new turn, though the call goes on: only a turn
    /// that follows an end or an Esc starts with no open call.
    fn follow_steps(&mut self, kind: &HookKind, now: f64) {
        match kind {
            HookKind::TurnStarted => {
                if !self.tracker.turn_open() || self.interrupted_at.is_some() {
                    self.steps.clear();
                }
                self.turn_moved(now);
            }
            HookKind::ToolStarted { key, id } => {
                self.steps.began(key, id.as_deref(), now);
                self.turn_moved(now);
            }
            HookKind::ToolFinished { key, id } => self.steps.ended(key, id.as_deref()),
            HookKind::ToolPermission(key) => self.asked_call = Some(key.clone()),
            HookKind::TurnDone | HookKind::TurnFailed(_) | HookKind::IdleWaiting => {
                self.steps.clear();
            }
            _ => {}
        }
    }

    pub(crate) fn terminal_title(&self) -> Option<&str> {
        self.title_seen.as_deref()
    }

    pub(crate) fn goal(&self) -> Option<&str> {
        self.goal.as_deref()
    }

    /// The state the agent's report stands for right now, `None` when it made no report.
    pub(crate) fn set_reported(&mut self, reported: Option<State>) {
        self.reported = reported;
    }

    #[cfg(test)]
    pub(crate) fn reported(&self) -> Option<State> {
        self.reported
    }

    /// The one tone every screen shows for this tab.
    pub(crate) fn shown_tone(&self) -> Tone {
        Tone::shown(&self.status, self.reported)
    }

    /// The state the plan names: the report's, unless the agent stands at a prompt right now.
    pub(crate) fn plan_state(&self) -> Option<State> {
        if self.shown_tone() == Tone::Needs { Some(State::NeedsYou) } else { self.reported }
    }

    pub(crate) fn set_goal(&mut self, goal: Option<&str>) {
        if self.goal.as_deref() != goal {
            self.goal = goal.map(str::to_owned);
        }
    }

    /// Feeds what the terminal showed this frame into the tracker.
    pub(crate) fn feed(&mut self, snapshot: TermSnapshot, now: f64) {
        if let Host::Shell { command_running } = &mut self.host {
            *command_running = snapshot.command_running;
        }
        self.tracker.on_terminal(TerminalSignal::Progress(progress_signal(snapshot.progress)), now);
        if snapshot.title != self.title_seen {
            self.title_seen = snapshot.title;
            let says = self.title_seen.as_deref().and_then(|t| title_says(&self.agent_id, t));
            if says != Some(TitleSays::AtPrompt) {
                self.title_at_prompt_since = None;
            } else if self.title_at_prompt_since.is_none() {
                self.title_at_prompt_since = Some(now);
            }
            self.tracker.on_terminal(TerminalSignal::TitleChanged, now);
        }
        if snapshot.bell {
            self.tracker.on_terminal(TerminalSignal::Bell, now);
        }
        if snapshot.activity {
            self.tracker.on_output(now);
            if !self.hooked() {
                self.note_activity(now);
            }
        }
        if let Some(code) = snapshot.exit_code
            && self.tracker.inputs().process.alive
        {
            self.tracker.on_exit(Some(code));
            self.steps.clear();
            self.exited_abnormally = exit_is_abnormal(code);
        }
    }

    fn waits_at_the_prompt(&self) -> bool {
        self.host == Host::Shell { command_running: false } && self.tracker.inputs().process.alive
    }

    /// Recomputes the status at `now` and reports a change.
    pub(crate) fn refresh(&mut self, now: f64) -> Option<Change> {
        let next = match (&self.failed, &self.held) {
            (Some(message), _) => AgentStatus::Failed(message.clone()),
            (None, Some(held)) => held.clone(),
            (None, None) if self.waits_at_the_prompt() => AgentStatus::Stopped,
            (None, None) => match self.tracker.status(now) {
                AgentStatus::Working if self.asking.is_some() => {
                    AgentStatus::NeedsYou(Reason::Question)
                }
                tracked => tracked,
            },
        };
        if next == self.status {
            return None;
        }
        let from = std::mem::replace(&mut self.status, next.clone());
        if from == AgentStatus::NeedsYou(Reason::Permission)
            && let Some(call) = self.asked_call.take()
        {
            self.steps.allowed(&call, now);
        }
        let finished = matches!(next, AgentStatus::Done | AgentStatus::Failed(_));
        self.finished_at = finished.then_some(now);
        self.changed_at = now;
        Some(Change { from, to: next })
    }

    /// When the status next changes with no new input, in the egui clock.
    pub(crate) fn next_change_at(&self, now: f64) -> Option<f64> {
        let working = self.status == AgentStatus::Working;
        let due = self.steps.next_due(now).filter(|_| working);
        let unsaid = self.ends_unsaid().map(|(at, _)| at).filter(|at| *at > now);
        let rest =
            matches!(self.status, AgentStatus::Working | AgentStatus::NeedsYou(Reason::Quiet))
                .then(|| self.heard_at() + REST_AFTER_SECS)
                .filter(|at| *at > now && !self.tracker.by_events());
        [self.tracker.next_change_at(now), rest, due, unsaid]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(kind: HookKind, message: Option<&str>) -> TabEvent {
        TabEvent::Hook(HookEvent {
            kind,
            session_id: None,
            transcript_path: None,
            message: message.map(str::to_owned),
        })
    }

    fn running(now: f64) -> AgentRun {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        run.started(None, now);
        run
    }

    fn restarted_and_quiet() -> AgentRun {
        let mut run = running(0.0);
        run.await_report();
        run.refresh(STATUS_QUIET_SECS);
        assert_eq!(run.status(), &AgentStatus::NeedsYou(Reason::Quiet));
        run
    }

    #[test]
    fn a_restarted_agent_with_an_empty_input_box_settles_to_done_without_a_hook() {
        let mut run = restarted_and_quiet();
        let now = STATUS_QUIET_SECS + 1.0;
        assert_eq!(run.settle_restart(|| Screen::Free, now), Settle::Settled);
        run.refresh(now);
        assert_eq!((run.status(), run.unreported()), (&AgentStatus::Done, false));
        assert_eq!(run.settle_restart(|| Screen::Free, now + 1.0), Settle::Nothing);
    }

    #[test]
    fn a_restarted_agent_whose_screen_is_not_a_free_box_is_looked_at_again_until_it_rests() {
        for screen in [Screen::Typed, Screen::NoBox] {
            let mut run = restarted_and_quiet();
            let now = STATUS_QUIET_SECS + 1.0;
            assert_eq!(
                run.settle_restart(|| screen, now),
                Settle::LookAt(now + SETTLE_LOOK_SECS),
                "{screen:?}"
            );
            assert!(run.unreported());
            let rests_at = run.heard_at() + REST_AFTER_SECS;
            assert_eq!(
                run.settle_restart(|| screen, rests_at - 1.0),
                Settle::LookAt(rests_at),
                "{screen:?}"
            );
            assert_eq!(run.settle_restart(|| screen, rests_at), Settle::Settled, "{screen:?}");
            run.refresh(rests_at);
            assert_eq!((run.status(), run.unreported()), (&AgentStatus::Done, false));
        }
    }

    #[test]
    fn the_screen_is_not_read_for_an_agent_that_is_working_reported_or_never_restarted() {
        let unread = || -> Screen { panic!("the screen must not be read") };
        let mut working = running(0.0);
        working.await_report();
        working.refresh(1.0);
        assert_eq!(working.settle_restart(unread, 1.0), Settle::Nothing);
        let mut spoken = restarted_and_quiet();
        spoken.on_event(hook(HookKind::TurnStarted, None), 20.0);
        spoken.refresh(20.0);
        assert_eq!(spoken.settle_restart(unread, 21.0), Settle::Nothing);
        let mut fresh = running(0.0);
        fresh.refresh(STATUS_QUIET_SECS);
        assert_eq!(fresh.settle_restart(unread, STATUS_QUIET_SECS), Settle::Nothing);
    }

    #[test]
    fn a_silent_agent_no_hook_was_heard_from_is_at_rest_after_ten_minutes_and_life_resets_it() {
        let mut run = running(0.0);
        run.refresh(1.0);
        run.feed(TermSnapshot { progress: Progress::Indeterminate, ..Default::default() }, 1.0);
        run.refresh(1.0);
        assert_eq!(run.at_rest_status(1.0 + REST_AFTER_SECS - 1.0), AgentStatus::Working);
        assert_eq!(run.at_rest_status(1.0 + REST_AFTER_SECS), AgentStatus::Done);
        assert_eq!(run.next_change_at(2.0), Some(1.0 + REST_AFTER_SECS));
        run.note_activity(300.0);
        assert_eq!(run.at_rest_status(300.0 + REST_AFTER_SECS - 1.0), AgentStatus::Working);
        assert_eq!(run.at_rest_status(300.0 + REST_AFTER_SECS), AgentStatus::Done);
        assert_eq!(run.next_change_at(400.0), Some(300.0 + REST_AFTER_SECS));
        assert_eq!(run.fallback_rule(false, 400.0), None);
        assert_eq!(run.fallback_rule(false, 300.0 + REST_AFTER_SECS), Some("at rest"));
        assert_eq!(run.fallback_rule(false, 301.0 + REST_AFTER_SECS), None, "told once");
    }

    #[test]
    fn a_silent_ten_minute_command_of_a_hooked_agent_still_reads_working() {
        for id in ["claude", "codex", "aider"] {
            let mut run = AgentRun::setting_up(id.into(), 0.0);
            run.started(None, 0.0);
            run.on_event(hook(HookKind::TurnStarted, None), 1.0);
            let key = "Bash\nsleep 600".to_owned();
            run.on_event(hook(HookKind::ToolStarted { key, id: None }, None), 2.0);
            run.refresh(2.0);
            assert_eq!(run.next_change_at(3.0), Some(602.0), "{id}: only the long step notice");
            for at in [30.0, 601.0, 7200.0] {
                run.refresh(at);
                assert_eq!(run.status(), &AgentStatus::Working, "{id} at {at}");
                assert_eq!(run.at_rest_status(at), AgentStatus::Working, "{id} at {at}");
            }
            run.on_event(hook(HookKind::TurnDone, None), 7201.0);
            run.refresh(7201.0);
            assert_eq!((run.status(), run.long_step(7202.0)), (&AgentStatus::Done, None));
        }
    }

    fn titled(title: &str) -> TermSnapshot {
        TermSnapshot { title: Some(title.into()), activity: true, ..Default::default() }
    }

    #[test]
    fn an_esc_before_claudes_first_answer_ends_the_turn_within_two_seconds_by_its_title() {
        let mut run = running(0.0);
        run.feed(titled("\u{2733} Claude Code"), 1.0);
        run.on_event(hook(HookKind::TurnStarted, None), 10.0);
        run.refresh(10.0);
        assert_eq!(run.settle_unsaid(15.0), None, "the star from before the turn says nothing");
        run.feed(titled("\u{25d0} Claude Code"), 10.1);
        assert_eq!(run.settle_unsaid(30.0), None);
        run.feed(titled("\u{2733} Claude Code"), 31.0);
        assert_eq!(run.next_change_at(31.0), Some(32.0));
        assert_eq!(run.settle_unsaid(31.5), None);
        assert_eq!(run.settle_unsaid(32.0), Some("title at prompt"));
        run.refresh(32.0);
        assert_eq!(run.status(), &AgentStatus::Done);
        assert_eq!(run.settle_unsaid(40.0), None);
    }

    #[test]
    fn claudes_title_changes_nothing_while_a_turn_goes_on_or_a_prompt_waits() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.feed(titled("\u{2733} x"), 2.0);
        run.feed(titled("\u{25d1} x"), 2.4);
        run.refresh(9.0);
        assert_eq!(run.settle_unsaid(9.0), None, "the next turn began at once");
        run.feed(titled("\u{2733} x"), 10.0);
        run.on_event(hook(HookKind::PermissionNeeded, None), 10.2);
        run.refresh(12.0);
        assert_eq!(run.settle_unsaid(12.0), None);
        assert_eq!(run.status(), &AgentStatus::NeedsYou(Reason::Permission));
    }

    #[test]
    fn another_cli_settles_after_the_owners_esc_only_once_its_screen_is_quiet() {
        let mut run = AgentRun::setting_up("gemini".into(), 0.0);
        run.started(None, 0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.refresh(1.0);
        assert_eq!(run.settle_unsaid(500.0), None, "silence alone ends nothing");
        run.interrupted(500.0);
        run.feed(TermSnapshot { activity: true, ..Default::default() }, 503.0);
        assert_eq!(run.settle_unsaid(510.0), None);
        assert_eq!(run.settle_unsaid(503.0 + STATUS_QUIET_SECS), Some("quiet after Esc"));
    }

    #[test]
    fn a_long_step_survives_a_message_sent_mid_turn_and_leaves_out_the_wait_for_the_owner() {
        let call = || HookKind::ToolStarted { key: "Bash\npytest".into(), id: Some("t".into()) };
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.on_event(hook(call(), None), 2.0);
        run.refresh(2.0);
        run.on_event(hook(HookKind::TurnStarted, None), 300.0);
        run.refresh(602.0);
        assert_eq!(run.long_step(602.0).unwrap().line(), "pytest for 10m");
        run.on_event(hook(HookKind::TurnDone, None), 700.0);
        run.on_event(hook(HookKind::TurnStarted, None), 800.0);
        run.on_event(hook(call(), None), 801.0);
        run.on_event(hook(HookKind::ToolPermission("Bash\npytest".into()), None), 802.0);
        run.refresh(802.0);
        assert_eq!(run.long_step(2000.0), None, "it waits for the owner");
        run.permission_answered(2000.0);
        run.refresh(2000.0);
        assert_eq!(run.long_step(2100.0), None);
        assert!(run.long_step(2600.0).is_some());
        run.on_event(
            hook(HookKind::ToolFinished { key: "x".into(), id: Some("t".into()) }, None),
            2601.0,
        );
        assert_eq!(run.long_step(2601.0), None);
    }

    #[test]
    fn a_spinner_keeps_a_cli_with_no_hooks_busy_but_not_one_whose_hooks_were_not_heard() {
        for (id, rests) in [("claude", true), ("codex", true), ("aider", false)] {
            let mut run = AgentRun::setting_up(id.into(), 0.0);
            run.started(None, 0.0);
            run.refresh(1.0);
            for second in 2..=661 {
                run.feed(TermSnapshot { activity: true, ..Default::default() }, f64::from(second));
            }
            run.refresh(661.0);
            let status = run.at_rest_status(661.0);
            assert_eq!(status == AgentStatus::Done, rests, "{id}: {status:?}");
        }
    }

    #[test]
    fn a_prompt_waiting_on_the_owner_never_counts_as_at_rest() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::PermissionNeeded, Some("Bash: ls")), 1.0);
        run.refresh(1.0);
        assert_eq!(run.at_rest_status(5000.0), AgentStatus::NeedsYou(Reason::Permission));
    }

    #[test]
    fn a_tab_starts_setting_up_then_works() {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        assert_eq!(run.refresh(0.0), None);
        assert_eq!(run.status(), &AgentStatus::SettingUp);
        run.started(None, 3.0);
        let change = run.refresh(3.5).unwrap();
        assert_eq!(change.from, AgentStatus::SettingUp);
        assert_eq!(change.to, AgentStatus::Working);
    }

    #[test]
    fn a_permission_hook_turns_the_tab_amber_in_the_same_frame() {
        let mut run = running(0.0);
        run.refresh(1.0);
        run.on_event(hook(HookKind::TurnStarted, None), 2.0);
        run.on_event(hook(HookKind::PermissionNeeded, Some("Bash: touch hello.txt")), 3.0);
        let change = run.refresh(3.0).unwrap();
        assert_eq!(change.to, AgentStatus::NeedsYou(Reason::Permission));
        assert_eq!(run.detail(), Some("Bash: touch hello.txt"));
    }

    #[test]
    fn a_stop_hook_makes_it_done_and_freezes_the_elapsed_time() {
        let mut run = running(10.0);
        run.on_event(hook(HookKind::TurnStarted, None), 11.0);
        run.refresh(11.0);
        assert_eq!(run.elapsed(20.0), 10.0);
        run.on_event(hook(HookKind::TurnDone, Some("All done")), 25.0);
        assert_eq!(run.refresh(25.0).unwrap().to, AgentStatus::Done);
        assert_eq!(run.elapsed(500.0), 15.0);
        assert_eq!(run.detail(), Some("All done"));
        run.on_event(hook(HookKind::TurnStarted, None), 600.0);
        run.refresh(600.0);
        assert_eq!(run.elapsed(610.0), 600.0);
    }

    #[test]
    fn a_failed_turn_keeps_its_reason_as_the_detail() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnFailed("billing_error".into()), None), 5.0);
        let change = run.refresh(5.0).unwrap();
        assert_eq!(change.to, AgentStatus::Failed("billing_error".into()));
        assert_eq!(run.detail(), Some("billing_error"));
    }

    #[test]
    fn a_usage_limit_pauses_the_run_instead_of_failing_it() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnFailed("rate_limit".into()), None), 5.0);
        assert_eq!(run.refresh(5.0).unwrap().to, AgentStatus::Paused);
    }

    #[test]
    fn terminal_signals_decide_when_no_hook_arrives() {
        let mut run = running(0.0);
        run.refresh(0.5);
        run.feed(
            TermSnapshot {
                progress: Progress::Indeterminate,
                activity: true,
                ..Default::default()
            },
            1.0,
        );
        assert_eq!(run.refresh(2.0), None);
        assert_eq!(run.status(), &AgentStatus::Working);
        run.feed(TermSnapshot { bell: true, activity: true, ..Default::default() }, 3.0);
        run.feed(TermSnapshot::default(), 3.1);
        assert_eq!(run.refresh(3.2).unwrap().to, AgentStatus::NeedsYou(Reason::Attention));
    }

    #[test]
    fn an_agent_waiting_at_a_shell_prompt_reads_stopped_until_its_command_runs() {
        let mut run = running(0.0);
        run.resumed(0.0);
        run.hosted_by_shell();
        run.feed(TermSnapshot::default(), 1.0);
        assert_eq!(run.refresh(1.0).unwrap().to, AgentStatus::Stopped);
        assert_eq!(run.refresh(3600.0), None, "it never decays into Needs you");
        run.feed(TermSnapshot { command_running: true, ..Default::default() }, 5.0);
        assert_eq!(run.refresh(5.0).unwrap().to, AgentStatus::Done);
        run.feed(TermSnapshot::default(), 90.0);
        assert_eq!(run.refresh(90.0).unwrap().to, AgentStatus::Stopped, "the command ended");
    }

    #[test]
    fn a_hook_proves_the_agent_runs_so_a_shell_without_command_marks_cannot_stop_it() {
        let mut run = running(0.0);
        run.hosted_by_shell();
        run.feed(TermSnapshot::default(), 1.0);
        assert_eq!(run.refresh(1.0).unwrap().to, AgentStatus::Stopped);
        run.on_event(hook(HookKind::TurnStarted, None), 2.0);
        run.feed(TermSnapshot::default(), 2.5);
        assert_eq!(run.refresh(2.5).unwrap().to, AgentStatus::Working);
    }

    #[test]
    fn a_shell_that_exited_reads_as_its_exit_not_stopped() {
        let mut run = running(0.0);
        run.hosted_by_shell();
        run.feed(TermSnapshot { exit_code: Some(0), ..Default::default() }, 4.0);
        assert_eq!(run.refresh(4.0).unwrap().to, AgentStatus::Done);
    }

    #[test]
    fn only_an_exit_that_is_not_a_plain_quit_marks_the_run_as_ended_abnormally() {
        for (code, want) in [(0, false), (130, false), (143, false), (1, true), (137, true)] {
            let mut run = running(0.0);
            assert!(!run.exited_abnormally());
            run.feed(TermSnapshot { exit_code: Some(code), ..Default::default() }, 4.0);
            assert_eq!(run.exited_abnormally(), want, "exit {code}");
        }
    }

    #[test]
    fn a_crashed_agent_started_again_is_running_and_no_longer_crashed() {
        let mut run = running(0.0);
        run.feed(TermSnapshot { exit_code: Some(-1), ..Default::default() }, 4.0);
        run.refresh(4.0);
        assert!(run.exited_abnormally());
        run.started(None, 10.0);
        run.resumed(10.0);
        assert!(!run.exited_abnormally());
        assert_eq!(run.refresh(10.0).unwrap().to, AgentStatus::Done);
    }

    #[test]
    fn a_run_that_is_still_going_has_not_ended_abnormally() {
        let mut run = running(0.0);
        run.feed(TermSnapshot::default(), 4.0);
        assert!(!run.exited_abnormally());
    }

    #[test]
    fn a_new_title_counts_once_and_the_same_title_does_not() {
        let mut run = running(0.0);
        let titled = || TermSnapshot { title: Some("Fixing tests".into()), ..Default::default() };
        run.feed(titled(), 5.0);
        assert_eq!(run.tracker().inputs().terminal.title_changed_at, Some(5.0));
        run.feed(titled(), 6.0);
        assert_eq!(run.tracker().inputs().terminal.title_changed_at, Some(5.0));
        run.feed(TermSnapshot::default(), 7.0);
        assert_eq!(run.tracker().inputs().terminal.title_changed_at, Some(7.0));
    }

    #[test]
    fn the_exit_code_ends_the_run_once() {
        let mut run = running(0.0);
        run.feed(TermSnapshot { exit_code: Some(2), ..Default::default() }, 4.0);
        assert_eq!(run.refresh(4.0).unwrap().to, AgentStatus::Failed("exited with code 2".into()));
        run.feed(TermSnapshot { exit_code: Some(0), ..Default::default() }, 5.0);
        assert_eq!(run.refresh(5.0), None);

        let mut clean = running(0.0);
        clean.feed(TermSnapshot { exit_code: Some(0), ..Default::default() }, 4.0);
        assert_eq!(clean.refresh(4.0).unwrap().to, AgentStatus::Done);
    }

    #[test]
    fn an_agent_that_never_started_shows_its_error() {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        run.fail("disk full".into());
        assert_eq!(run.refresh(1.0).unwrap().to, AgentStatus::Failed("disk full".into()));
        assert_eq!(run.refresh(2.0), None);
    }

    #[test]
    fn a_working_agent_blocked_on_a_question_shows_as_needing_the_user() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.refresh(1.0);
        assert_eq!(run.status(), &AgentStatus::Working);
        run.set_asking(Some("Where should it live?".into()));
        assert_eq!(run.refresh(1.5).unwrap().to, AgentStatus::NeedsYou(Reason::Question));
        assert_eq!(run.detail(), Some("Where should it live?"));
        run.set_asking(None);
        assert_eq!(run.refresh(2.0).unwrap().to, AgentStatus::Working);
    }

    #[test]
    fn mcp_findings_are_kept() {
        let mut run = running(0.0);
        run.on_event(
            TabEvent::Finding {
                file: "src/a.rs".into(),
                line: 4,
                blocking: true,
                text: "x".into(),
            },
            2.0,
        );
        run.on_event(
            TabEvent::Finding {
                file: "src/b.rs".into(),
                line: 9,
                blocking: false,
                text: "y".into(),
            },
            3.0,
        );
        assert_eq!(
            run.report.finding,
            Some(Finding { file: "src/b.rs".into(), line: 9, blocking: false, text: "y".into() })
        );
    }

    #[test]
    fn the_plan_says_needs_you_while_the_agent_stands_at_a_prompt_and_its_report_says_working() {
        let mut run = running(0.0);
        run.set_reported(Some(State::Working));
        run.status = AgentStatus::Working;
        assert_eq!(run.plan_state(), Some(State::Working));
        run.status = AgentStatus::NeedsYou(Reason::Permission);
        assert_eq!(run.plan_state(), Some(State::NeedsYou));
    }

    #[test]
    fn a_tab_shows_one_tone_the_reported_one_unless_a_process_fact_says_more() {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        assert_eq!(run.shown_tone(), Tone::Setup);
        run.set_reported(Some(State::Waiting));
        assert_eq!(run.shown_tone(), Tone::Setup, "setting up is Tidewatch's own fact");
        run.status = AgentStatus::Done;
        assert_eq!(run.shown_tone(), Tone::Waiting);
        assert_eq!(run.reported(), Some(State::Waiting));
        run.status = AgentStatus::NeedsYou(Reason::Permission);
        assert_eq!(run.shown_tone(), Tone::Needs);
        run.set_reported(None);
        run.status = AgentStatus::Done;
        assert_eq!(run.shown_tone(), Tone::Done);
    }

    #[test]
    fn progress_maps_onto_the_status_layer() {
        let cases = [
            (Progress::None, ProgressSignal::Off),
            (Progress::Normal(40), ProgressSignal::Working),
            (Progress::Normal(0), ProgressSignal::Working),
            (Progress::Indeterminate, ProgressSignal::Working),
            (Progress::Error(10), ProgressSignal::Error),
            (Progress::Paused(10), ProgressSignal::Paused),
        ];
        for (progress, signal) in cases {
            assert_eq!(progress_signal(progress), signal, "{progress:?}");
        }
    }

    #[test]
    fn an_idle_notice_does_not_replace_what_the_agent_said() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnDone, Some("Created hello.txt")), 5.0);
        run.on_event(hook(HookKind::IdleWaiting, Some("Claude is waiting for your input")), 65.0);
        run.refresh(65.0);
        assert_eq!(run.status(), &AgentStatus::Done);
        assert_eq!(run.detail(), Some("Created hello.txt"));
    }

    #[test]
    fn the_terminal_title_and_the_ledger_goal_are_kept_for_the_tab_label() {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        assert_eq!((run.terminal_title(), run.goal()), (None, None));
        run.feed(TermSnapshot { title: Some("Fixing tests".into()), ..Default::default() }, 1.0);
        run.set_goal(Some("Ship it"));
        assert_eq!((run.terminal_title(), run.goal()), (Some("Fixing tests"), Some("Ship it")));
        run.set_goal(None);
        assert_eq!(run.goal(), None);
    }

    #[test]
    fn the_time_since_the_last_status_change_restarts_with_each_change() {
        let mut run = running(0.0);
        assert_eq!(run.refresh(0.5).unwrap().to, AgentStatus::Working);
        assert_eq!(run.since_change(25.0), 24.5);
        let quiet_at = 0.5 + tidewatch_core::status::STATUS_QUIET_SECS + 1.0;
        run.feed(TermSnapshot { activity: true, ..Default::default() }, 0.5);
        assert_eq!(run.refresh(quiet_at).unwrap().to, AgentStatus::NeedsYou(Reason::Quiet));
        assert_eq!(run.since_change(quiet_at + 120.0), 120.0);
        assert_eq!(run.since_change(quiet_at - 100.0), 0.0);
    }

    #[test]
    fn a_turn_the_hooks_never_closed_settles_when_told_it_is_over() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.refresh(2.0);
        assert_eq!(run.status(), &AgentStatus::Working);
        assert!(run.settle_ended_turn(3.0));
        run.refresh(3.0);
        assert_eq!(run.status(), &AgentStatus::Done);
    }

    #[test]
    fn settling_a_turn_that_is_not_open_changes_nothing() {
        let mut run = running(0.0);
        assert!(!run.settle_ended_turn(1.0));
        run.on_event(hook(HookKind::TurnStarted, None), 2.0);
        run.on_event(hook(HookKind::TurnDone, None), 3.0);
        run.refresh(3.0);
        assert!(!run.settle_ended_turn(4.0));
        assert_eq!(run.status(), &AgentStatus::Done);
    }

    #[test]
    fn a_permission_prompt_and_a_question_are_open_turns_a_settle_closes() {
        let mut run = running(0.0);
        run.on_event(hook(HookKind::TurnStarted, None), 1.0);
        run.on_event(hook(HookKind::PermissionNeeded, None), 2.0);
        run.refresh(2.0);
        assert_eq!(run.status(), &AgentStatus::NeedsYou(Reason::Permission));
        assert!(run.settle_ended_turn(3.0));
        run.refresh(3.0);
        assert_eq!(run.status(), &AgentStatus::Done);
    }

    #[test]
    fn the_life_of_the_agent_is_told_once_in_order_and_a_kept_run_replaces_a_start() {
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        assert_eq!(run.take_life(), Vec::<Life>::new());
        run.started(None, 1.0);
        run.resumed(1.0);
        assert_eq!(run.take_life(), [Life::Started, Life::Resumed]);
        assert_eq!(run.take_life(), Vec::<Life>::new());
        run.started(None, 2.0);
        run.kept_running();
        run.resumed(2.0);
        assert_eq!(run.take_life(), [Life::KeptRunning, Life::Resumed]);
    }

    #[test]
    fn an_agent_typed_at_a_shell_says_so() {
        let mut run = running(0.0);
        assert!(!run.is_shell_hosted());
        run.hosted_by_shell();
        assert!(run.is_shell_hosted());
    }

    #[test]
    fn a_turn_the_transcript_opened_reads_as_working_once_and_is_not_opened_twice() {
        let mut run = running(0.0);
        run.refresh(1.0);
        assert!(run.begin_turn_elsewhere(2.0));
        run.refresh(2.0);
        assert_eq!(run.status(), &AgentStatus::Working);
        assert!(!run.begin_turn_elsewhere(2.5));
    }
}
