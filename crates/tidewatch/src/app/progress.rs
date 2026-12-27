//! The app's side of the progress ledgers: the agent tabs' facts go to the host each frame, and a
//! ledger an agent sends is stored and logged.

use tidewatch_core::job::{Agent, JobBoard};
use tidewatch_core::progress::{Ledger, State};
use tidewatch_core::question::{Given, Question, Reply};

use jiff::tz::TimeZone;
use std::time::Duration;

use super::settings::open_in_editor;
use super::{Tidewatch, wall_ms};
use crate::agent_avatar;
use crate::ask_model::{self, Ask};
use crate::choice;
use crate::job_glue;
use crate::job_model::{agent_of, today_line};
use crate::link_model;
use crate::note_send::{ReviewGate, review_gate};
use crate::outbox::{Offer, Origin, Send};
use crate::overview::{Overview, Stamp};
use crate::overview_checklist::Source;
use crate::panel_blocks::{Blocks, Kept, contradicted};
use crate::plan_asks;
use crate::progress_model::{ItemRow, look, look_as, questions, stage_rows, you_asks, you_steps};
use crate::progress_state::Facts;
use crate::reader_glue::Opened;
use crate::status_view::state_of;
use crate::step_replies::{self, Replies};
use crate::step_tick;
use crate::wake::WAKE_SLACK_S;
use crate::{avatar_glue, flow_glue, reader_glue};
use tidewatch_core::panel_event::{AskKind, Fact, Source as Logged, StepBy};
use tidewatch_core::panel_rules::ReportDigest;
use tidewatch_core::panel_state::StepReply;
use tidewatch_core::panel_view::PanelView;
use tidewatch_core::sent::{Reason as Said, because};
use tidewatch_core::status::AgentStatus;

const DRAW_ASK: &str = tidewatch_core::avatar_ask::ASK;

impl Tidewatch {
    pub(super) fn drive_progress(&mut self, ctx: &egui::Context) {
        let facts: Vec<Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                Some(Facts { id: tab.id, notes_file: agent.run.notes_file.as_deref()? })
            })
            .collect();
        self.progress.tick(&facts, ctx);
        for tab in self.tabs.items_mut() {
            if let Some(agent) = tab.pane.agent.as_mut() {
                let goal = self.progress.ledger(tab.id).map(|known| known.ledger.goal.as_str());
                agent.run.set_goal(goal);
            }
        }
        if crate::fake_tab_names::enabled() {
            crate::fake_tab_names::apply(
                self.tabs.items_mut().iter_mut().filter_map(|tab| tab.pane.agent.as_mut()),
            );
        }
        let tabs: std::collections::HashSet<u64> =
            self.tabs.items().iter().map(|tab| tab.id).collect();
        self.progress_ui.forget_except(|id| tabs.contains(&id));
        self.drive_answer_ticks();
        self.drive_step_replies();
        self.drive_reported_states();
    }

    pub(super) fn drive_avatar_choice(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let choice = agent_avatar::take_choice(ctx);
        if let Some((tab, agent_avatar::Choice::Redraw)) = choice {
            self.avatar_redraws.add(tab);
        }
        let mut toasts = self.avatar_redraws.drive(&mut self.tabs, &mut self.flow, ctx, now);
        if let Some((tab, agent_avatar::Choice::Redraw)) = choice
            && self.avatar_redraws.holds(tab)
        {
            toasts.push("The agent is busy. It will be asked to redraw when it is idle".to_owned());
        }
        for text in toasts {
            self.show_toast(text, ctx);
        }
        let Some((tab, choice)) = choice else { return };
        match choice {
            agent_avatar::Choice::Redraw => {}
            agent_avatar::Choice::Draw => {
                let now = ctx.input(|i| i.time);
                let send = Send::by_hand(DRAW_ASK, Said::Avatar, because::AVATAR_DRAW);
                if self.ask_agent(tab, &send, ctx, now) {
                    self.remember_avatar_ask(tab, ctx);
                }
            }
            agent_avatar::Choice::UseLetter => {
                let notes =
                    self.tabs.get(tab).and_then(|t| t.pane.agent.as_ref()?.run.notes_file.clone());
                if let Some(notes) = notes {
                    self.avatar_live.clear(tab, &notes, ctx);
                }
            }
        }
    }

    fn notes_of(&self, tab: u64) -> Option<std::path::PathBuf> {
        self.tabs.agent(tab)?.run.notes_file.clone()
    }

    fn remember_avatar_ask(&mut self, tab: u64, ctx: &egui::Context) {
        if let Some(notes) = self.notes_of(tab) {
            self.avatar_live.mark_asked(&notes, ctx);
        }
    }

    pub(super) fn job_agent(&self, tab: u64) -> Agent {
        if let Some(fake) = self.job_live.fake_agent() {
            return fake;
        }
        self.tabs.agent(tab).map_or(Agent::Working, |agent| agent_of(agent.run.shown_tone()))
    }

    pub(super) fn drive_jobs(&mut self, ctx: &egui::Context) {
        let now_ms = wall_ms() as i64;
        let facts: Vec<job_glue::Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let notes_file = tab.pane.agent.as_ref()?.run.notes_file.as_deref()?;
                Some(job_glue::Facts { id: tab.id, notes_file })
            })
            .collect();
        let faces: Vec<avatar_glue::Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                let notes_file = agent.run.notes_file.as_deref()?;
                Some(avatar_glue::Facts { id: tab.id, notes_file, words: agent.first_words() })
            })
            .collect();
        self.avatar_live.tick(&faces, ctx);
        if let Some(listener) = self.hooks.listener() {
            listener.exempt_from_avatar_ask(&self.avatar_live.exempt_from_ask(&faces));
        }
        let agents: Vec<(u64, Agent)> =
            self.tabs.items().iter().map(|tab| (tab.id, self.job_agent(tab.id))).collect();
        let running: Vec<u64> = agents
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| self.job_live.board(*id).is_some_and(JobBoard::has_running))
            .collect();
        self.job_live.skip_sleep(now_ms);
        let wake = self.job_live.tick(&facts, &agents, ctx, now_ms);
        let ended =
            running.iter().any(|id| !self.job_live.board(*id).is_some_and(JobBoard::has_running));
        if ended {
            ctx.request_repaint();
        }
        if let Some(at) = wake {
            let wait = u64::try_from((at - now_ms).max(0)).unwrap_or(0);
            ctx.request_repaint_after(
                Duration::from_millis(wait) + Duration::from_secs_f64(WAKE_SLACK_S),
            );
        }
    }

    pub(super) fn drive_links(&mut self, ctx: &egui::Context) {
        let now_ms = wall_ms() as i64;
        let facts: Vec<job_glue::Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let notes_file = tab.pane.agent.as_ref()?.run.notes_file.as_deref()?;
                Some(job_glue::Facts { id: tab.id, notes_file })
            })
            .collect();
        self.link_live.tick(&facts, ctx, now_ms);
        for tab in self.tabs.items_mut() {
            let id = tab.id;
            if let Some(agent) = tab.pane.agent.as_mut() {
                self.link_live.found(id, agent.reader.take_links(), ctx);
            }
        }
        for tab in self.tabs.items() {
            if tab.pane.agent.is_none() {
                continue;
            }
            let summary = self.pr.watch(tab.id).and_then(crate::pr_watch::Watch::summary);
            let lookup = self.flow.tab(tab.id).and_then(|state| state.pr.pr());
            if let Some(pr) = crate::link_model::own_pr(summary, lookup) {
                self.link_live.own_pr(tab.id, &pr, now_ms, ctx);
            }
        }
    }

    /// Asks the agent about a stuck job. The button is only there while the agent works, so the
    /// message goes in mid-turn, or waits its turn in the line.
    pub(super) fn ask_about_job(&mut self, tab: u64, job: u64, message: &str, ctx: &egui::Context) {
        let send = Send::by_hand(message, Said::StuckJob, because::STUCK_JOB);
        let now = ctx.input(|i| i.time);
        match flow_glue::send_or_queue(&mut self.tabs, &mut self.flow, tab, send, ctx, now) {
            Offer::Go | Offer::Wait => {
                let found = self
                    .job_live
                    .board(tab)
                    .and_then(|board| board.jobs.iter().find(|j| j.id == job));
                if let Some(job) = found {
                    self.progress_ui.tab(tab).asked_jobs.note(job);
                }
                ctx.request_repaint();
            }
            Offer::Refuse(reason) => self.show_toast(reason, ctx),
            Offer::Paused | Offer::Saving => {}
        }
    }

    /// Types the message and presses Enter, only while the agent is idle and no other message
    /// just went in. False when it did not go.
    pub(super) fn ask_agent(
        &mut self,
        tab: u64,
        send: &Send,
        ctx: &egui::Context,
        now: f64,
    ) -> bool {
        let status = self.tabs.agent(tab).map(|agent| agent.run.status().clone());
        if let Some(reason) = ask_blocked(status.as_ref()) {
            self.show_toast(reason, ctx);
            return false;
        }
        match flow_glue::offer_to_agent(&mut self.tabs, &mut self.flow, tab, send, ctx, now) {
            Offer::Go => true,
            Offer::Wait => {
                if send.origin == Origin::Hand {
                    self.show_toast("A message just went to the agent. Ask again in a moment", ctx);
                }
                false
            }
            Offer::Paused | Offer::Saving => false,
            Offer::Refuse(reason) => {
                self.show_toast(reason, ctx);
                false
            }
        }
    }

    pub(super) fn panel_view_of(&self, tab: u64) -> Option<PanelView> {
        self.panel.view(tab, wall_ms() as i64)
    }

    /// Whether the tab's report no longer holds: the facts contradict it, so the screens drop its
    /// question and its wait and mark it out of date.
    pub(super) fn ledger_stale(&self, tab: u64) -> bool {
        self.progress.ledger(tab).is_some()
            && contradicted(self.panel.report_mark(tab, wall_ms() as i64))
    }

    /// Ticks, on every tab, the open step of the report that each question answered since the
    /// report was saved is about. A step is ticked once; the agent's next report starts over.
    fn drive_answer_ticks(&mut self) {
        let now_ms = wall_ms() as i64;
        let ids: Vec<u64> = self
            .tabs
            .items()
            .iter()
            .filter(|tab| tab.pane.agent.is_some())
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            let answers = self.panel.answered(id);
            if answers.is_empty() {
                continue;
            }
            let Some(known) = self.progress.ledger(id) else { continue };
            let kind = known.ledger.status.kind.unwrap_or_default();
            let steps = stage_rows(&known.ledger, kind);
            let rows: Vec<ItemRow<'_>> =
                steps.iter().flat_map(|stage| stage.rows.clone()).collect();
            let marks = self.panel.marks(id, now_ms);
            let texts = step_tick::ticks(&rows, &answers, &marks);
            for step in texts {
                let fact = Fact::StepMark { step, by: StepBy::Tidewatch };
                self.panel.push(id, Logged::Tidewatch, fact, now_ms);
            }
        }
    }

    /// What the owner wrote back about the steps the tab's report leaves to them.
    pub(super) fn step_replies_of(&self, tab: u64) -> Replies {
        let Some((agent, known)) = self.tabs.agent(tab).zip(self.progress.ledger(tab)) else {
            return Replies::default();
        };
        let steps = you_steps(&known.ledger);
        if steps.is_empty() {
            return Replies::default();
        }
        step_replies::read(
            &agent.reader.rows,
            &steps,
            known.updated_ms,
            self.panel.step_replies(tab),
        )
    }

    /// Whether a question or a step of the tab's plan waits on the owner now.
    pub(super) fn waits_on_owner(&self, tab: u64) -> bool {
        if self.ask_of(tab).is_some() || !self.open_tool_questions(tab).is_empty() {
            return true;
        }
        let Some(known) = self.progress.ledger(tab) else { return false };
        let replies = self.step_replies_of(tab);
        plan_asks::asks(None, &you_asks(&known.ledger), self.link_live.board(tab), &replies)
            .iter()
            .any(plan_asks::Ask::is_due)
    }

    /// Logs each reply about a step once the transcript has it, so it holds after a restart and
    /// after the Reader dropped the row. A tab is read again only when its rows or report changed.
    fn drive_step_replies(&mut self) {
        let now_ms = wall_ms() as i64;
        let ids: Vec<u64> = self
            .tabs
            .items()
            .iter()
            .filter(|tab| tab.pane.agent.is_some())
            .map(|tab| tab.id)
            .collect();
        self.step_replies_read.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some((agent, known)) = self.tabs.agent(id).zip(self.progress.ledger(id)) else {
                continue;
            };
            let at = (agent.reader.rows.revision(), known.updated_ms);
            if !self.panel.is_ready(id) || self.step_replies_read.insert(id, at) == Some(at) {
                continue;
            }
            let steps = you_steps(&known.ledger);
            let kept = self.panel.step_replies(id);
            let new: Vec<StepReply> = step_replies::written(&agent.reader.rows, &steps)
                .into_iter()
                .filter(|reply| !kept.iter().any(|known| known.covers(reply)))
                .collect();
            for StepReply { step, answered } in new {
                let fact = Fact::StepReplied { step, answered };
                self.panel.push(id, Logged::Transcript, fact, now_ms);
            }
        }
    }

    /// Hands each agent tab the state its report stands for after the facts weighed it, so every
    /// screen shows one word. A report the log never heard of (saved by an older version) is put
    /// in the log first.
    fn drive_reported_states(&mut self) {
        let now_ms = wall_ms() as i64;
        let ids: Vec<u64> = self
            .tabs
            .items()
            .iter()
            .filter(|tab| tab.pane.agent.is_some())
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            let ledger = self.progress.ledger(id);
            let reported = self.panel.reported(id, now_ms, || {
                ledger.map(|known| (known.updated_ms, ReportDigest::of(&known.ledger)))
            });
            let still_asks = self.ask_given.contains_key(&id)
                && self.ask_of(id).is_some_and(|ask| ask.index > 0);
            if let Some(agent) = self.tabs.agent_mut(id) {
                let idle = *agent.run.status() == AgentStatus::Done;
                let reported = if still_asks && idle { Some(State::NeedsYou) } else { reported };
                agent.run.set_reported(reported);
            }
        }
    }

    pub(super) fn add_looks(&self, overview: &mut Overview) {
        let now_ms = wall_ms() as i64;
        let zone = TimeZone::system();
        let blank = Ledger::default();
        let places = overview.places.iter_mut().flat_map(|place| place.rows.iter_mut());
        for row in overview.needs.iter_mut().chain(places) {
            let stale = self.ledger_stale(row.tab_id);
            row.stamp = self.panel_view_of(row.tab_id).map_or_else(Stamp::default, |view| {
                let blocks = Blocks::of(&view, now_ms, &zone, Kept::default());
                Stamp { age: blocks.card_age().map(str::to_owned), out_of_date: blocks.out_of_date }
            });
            let tool = self.open_tool_questions(row.tab_id);
            let known = self.progress.ledger(row.tab_id);
            let report = known.map(|known| &known.ledger);
            row.look = report.or_else(|| (!tool.is_empty()).then_some(&blank)).map(|ledger| {
                let mut found = match state_of(row.tone) {
                    Some(state) => look_as(ledger, stale, state),
                    None => look(ledger, stale),
                };
                let own = if stale { Vec::new() } else { questions(ledger) };
                ask_model::add_tool_questions(&mut found, &tool, &own);
                found
            });
            row.avatar = self.avatar_live.get(row.tab_id).cloned();
            row.agents_running = self.subagent_live.running(row.tab_id);
            row.job_line = self
                .job_live
                .board(row.tab_id)
                .and_then(|board| today_line(board, now_ms, self.job_agent(row.tab_id), &zone));
        }
    }

    pub(super) fn drive_checklist(&mut self, ctx: &egui::Context, now: f64) {
        let shown = self.settings.is_some();
        let repo = self.workspace().dir().to_path_buf();
        self.checklist.tick(self.paths.as_ref(), &repo, shown, now, ctx);
    }

    pub(super) fn edit_checklist(&mut self, ctx: &egui::Context) {
        let repo = self.workspace().dir().to_path_buf();
        let (Some(paths), Some(list)) = (&self.paths, self.checklist.of(&repo)) else { return };
        let file = match list.source {
            Source::Repo => Ok(list.file.clone()),
            Source::Default | Source::Yours => tidewatch_core::checklist::ensure(paths),
        };
        match file {
            Ok(file) => open_in_editor(file),
            Err(e) => self.show_toast(format!("Could not create the checklist: {e}"), ctx),
        }
    }

    /// Closes the service log and the sub-agent chat, which are drawn over the chat.
    fn uncover_chat(&mut self) {
        self.services_ui.close_logs();
        self.subagent_chat.close();
    }

    /// The Answer button: the Reader in front, its reply box asking for the keyboard.
    pub(super) fn open_reply_box_of(&mut self, tab: u64) {
        self.uncover_chat();
        if let Some(agent) = self.tabs.agent_mut(tab) {
            agent.reader.set_wants_reader(true);
            agent.reader.view.request_reply_focus();
        }
        if let Some(view) = self.views.get_mut(&tab) {
            view.back_to_terminal();
        }
    }

    /// Reply and Ask what it needs: the Reader in front with `text` in its reply box, the cursor
    /// behind it. Nothing is sent; the owner presses send.
    pub(super) fn prefill_reply_box_of(&mut self, tab: u64, text: &str, ctx: &egui::Context) {
        self.uncover_chat();
        if let Some(agent) = self.tabs.agent_mut(tab) {
            agent.reader.set_wants_reader(true);
            agent.reader.view.prefill(ctx, text);
        }
        if let Some(view) = self.views.get_mut(&tab) {
            view.back_to_terminal();
        }
    }

    /// The questions the tab's agent has open with its question tool, read from the Reader's rows.
    pub(super) fn open_tool_questions(&self, tab: u64) -> Vec<Question> {
        self.tabs.agent(tab).map_or_else(Vec::new, |agent| {
            agent
                .reader
                .rows
                .pending_questions()
                .into_iter()
                .filter_map(|row| match &row.kind {
                    crate::reader_rows::Kind::Question(asked) => Some(asked.questions.clone()),
                    _ => None,
                })
                .flatten()
                .collect()
        })
    }

    /// What the owner did with the one open choice of tab `tab`, from the Overview's card: the
    /// question the agent's tool holds if it has one, else the report's. Answers it along its route.
    pub(super) fn answer_choice(&mut self, tab: u64, reply: Reply, ctx: &egui::Context, now: f64) {
        let tool = self.open_tool_questions(tab);
        let said = tool.first().map(|question| (question.text.clone(), spoken(&reply, question)));
        let open = self.tabs.get_mut(tab).map_or(Opened::NotOpen, |found| {
            reader_glue::answer_open(&mut found.pane, reply.clone(), now)
        });
        match open {
            Opened::Refused(reason) => self.show_toast(reason.to_owned(), ctx),
            Opened::Answered => {
                if let Some((question, answer)) = said {
                    self.note_answer(tab, Some(&question), &answer);
                }
                self.mark_answered(tab);
                ctx.request_repaint();
            }
            Opened::NotOpen => self.answer_ledger(tab, reply, ctx, now),
        }
    }

    /// What the owner did with the report's question on the card: the answer, the agent's pick or
    /// the chat message is typed to the agent as a reply. An answer moves the card to the next
    /// question; a skip or a chat closes them all, and the report reads as answered until the agent
    /// saves again.
    pub(super) fn answer_ledger(&mut self, tab: u64, reply: Reply, ctx: &egui::Context, now: f64) {
        let Some(known) = self.progress.ledger(tab) else { return };
        let asked = questions(&known.ledger);
        let (saved, total) = (known.updated_ms, asked.len());
        let step =
            ask_model::shown(total, false, self.ask_given.get(&tab).copied(), saved).unwrap_or(0);
        let Some(entry) = asked.get(step) else { return };
        let question = ask_model::question_of(entry);
        let said = spoken(&reply, &question);
        let words = reader_glue::chat_words(&reply);
        let (text, closes) = ask_model::ledger_message(&question, total, reply);
        if !text.trim().is_empty() && !self.send_ready_answer(tab, (&text, words), ctx, now) {
            self.forget_answered(tab);
            return;
        }
        self.note_answer(tab, Some(&question.text), &said);
        if let Some(given) = ask_model::after_answer(total, step, saved).filter(|_| !closes) {
            self.ask_given.insert(tab, given);
        } else {
            self.ask_given.insert(tab, (saved, total));
            self.mark_answered(tab);
        }
    }

    fn note_answer(&mut self, tab: u64, question: Option<&str>, answer: &str) {
        if let Some(question) = question {
            let fact =
                Fact::QuestionAnswered { question: question.to_owned(), answer: answer.to_owned() };
            self.panel.push(tab, Logged::App, fact, wall_ms() as i64);
        }
    }

    fn mark_answered(&mut self, tab: u64) {
        let fact = Fact::Answered { kind: AskKind::Question };
        self.panel.push(tab, Logged::App, fact, wall_ms() as i64);
    }

    fn send_ready_answer(
        &mut self,
        tab: u64,
        (text, words): (&str, Option<String>),
        ctx: &egui::Context,
        now: f64,
    ) -> bool {
        let answer = (text, words.as_deref());
        match reader_glue::send_answer(&mut self.tabs, &mut self.flow, tab, answer, (ctx, now)) {
            Ok(toast) => {
                if let Some(toast) = toast {
                    self.show_toast(toast, ctx);
                }
                ctx.request_repaint();
                true
            }
            Err(why) => {
                self.show_toast(why, ctx);
                false
            }
        }
    }

    /// The question the Reader's card shows for tab `tab`, if any.
    pub(super) fn ask_of(&self, tab: u64) -> Option<Ask> {
        let known = self.progress.ledger(tab)?;
        let asked = questions(&known.ledger);
        let given = self.ask_given.get(&tab).copied();
        let step = ask_model::shown(asked.len(), self.ledger_stale(tab), given, known.updated_ms)?;
        let entry = (*asked.get(step)?).clone();
        let read = self.link_live.board(tab).map_or_else(Vec::new, |board| {
            link_model::read_first(board, &entry.text).into_iter().cloned().collect()
        });
        Some(Ask { entry, index: step, total: asked.len(), read })
    }

    pub(super) fn progress_arrived(&mut self, tab: u64, ledger: Ledger, ctx: &egui::Context) {
        let now_ms = wall_ms() as i64;
        let digest = ReportDigest::of(&ledger);
        self.panel.push(
            tab,
            Logged::Report,
            Fact::ReportSaved { saved_ms: now_ms, digest },
            now_ms,
        );
        self.progress.arrived(tab, ledger, now_ms);
        if self.status_log
            && let Some(known) = self.progress.ledger(tab)
        {
            let ledger = &known.ledger;
            let counts = ledger.counts();
            eprintln!(
                "tidewatch: progress tab={tab} state={} phase={:?} done={}/{} at {}",
                ledger.status.state.map_or("none", |state| state.word()),
                ledger.current_phase().map_or_default(|phase| phase.title.as_str()),
                counts.done,
                counts.total,
                wall_ms()
            );
        }
        ctx.request_repaint();
    }
}

/// Why Ask is off, or `None` when the agent is idle and may be given the message.
fn ask_blocked(status: Option<&AgentStatus>) -> Option<&'static str> {
    match review_gate(status) {
        ReviewGate::Now => None,
        ReviewGate::WhenIdle => Some("The agent is busy. Ask when it is idle"),
        ReviewGate::Refused(reason) => Some(reason),
    }
}

/// The answer as the panel log records it: the picked or typed text, or the chat label.
fn spoken(reply: &Reply, question: &Question) -> String {
    match reply {
        Reply::Answered(given) => given
            .first()
            .map_or_default(|given: &Given| tidewatch_core::question::answer_line(question, given)),
        Reply::Skipped => "Skipped".to_owned(),
        Reply::Chat(_) => choice::CHAT_LABEL.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::status::Reason;

    #[test]
    fn ask_is_open_only_for_an_idle_agent() {
        let cases = [
            (Some(AgentStatus::Done), false),
            (Some(AgentStatus::Working), true),
            (Some(AgentStatus::NeedsYou(Reason::Question)), true),
            (Some(AgentStatus::SettingUp), true),
            (Some(AgentStatus::Failed("x".into())), true),
            (None, true),
        ];
        for (status, blocked) in cases {
            assert_eq!(ask_blocked(status.as_ref()).is_some(), blocked, "{status:?}");
        }
    }
}
