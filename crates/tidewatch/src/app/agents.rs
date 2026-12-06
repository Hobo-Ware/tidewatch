//! Agent profiles and probes, listener messages and per-frame agent status.

use std::time::Duration;

use stdusk_core::terminal::PtyTerm;
use tidewatch_core::events::TabEvent;
use tidewatch_core::panel_event::{ChecksWord, Fact, PrFacts, PrWord, Source};
use tidewatch_core::pr_status::{State, Summary, SummaryChecks};
use tidewatch_core::trust::TrustCli;

use super::{ANIMATION_FRAME_MS, Tidewatch, wall_ms};
use crate::agent_frame::{self, Follow, Rows, Wake};
use crate::agent_jobs;
use crate::agent_run::TermSnapshot;
use crate::notify;
use crate::pane::{Body, Pane};
use crate::pane_jobs;
use crate::panel_host;
use crate::prompt_ghost;
use crate::tabs::Tabs;
use crate::wake::{WAKE_SLACK_S, request_wake};

impl Tidewatch {
    pub(super) fn apply_agent_done(&mut self, done: agent_jobs::Done, ctx: &egui::Context) {
        match done {
            agent_jobs::Done::Loaded { profiles } => {
                let probes = self.catalog.set_profiles(profiles);
                self.probe_agents(probes, ctx);
                self.refresh_trust(ctx);
                if let Some(paths) = &self.paths {
                    self.restore.begin(ctx, paths, &self.catalog);
                }
                self.run_dev_agent(ctx);
            }
            agent_jobs::Done::Reloaded { profiles } => {
                let probes = self.catalog.set_profiles(profiles.clone());
                self.probe_agents(probes, ctx);
                let agents = self.catalog.agent_names();
                if let Some(settings) = &mut self.settings {
                    settings.pulled(&profiles, agents);
                }
            }
            agent_jobs::Done::Probed { agent, availability } => {
                self.catalog.set_availability(&agent, availability);
            }
            agent_jobs::Done::AccountsSaved { result, profiles } => match result {
                Ok(()) => {
                    let probes = self.catalog.set_profiles(profiles.clone());
                    self.probe_agents(probes, ctx);
                    if let Some(settings) = &mut self.settings {
                        settings.profiles.accounts_saved(profiles);
                    }
                }
                Err(message) => {
                    self.show_toast(format!("Could not save the accounts: {message}"), ctx);
                }
            },
            agent_jobs::Done::Saved { result, profiles } => match result {
                Ok(()) => {
                    let probes = self.catalog.set_profiles(profiles.clone());
                    self.probe_agents(probes, ctx);
                    if let Some(settings) = &mut self.settings {
                        settings.profiles_saved(&profiles);
                    }
                    self.show_toast("Profiles saved", ctx);
                }
                Err(message) => {
                    if let Some(settings) = &mut self.settings {
                        settings.profiles.save_failed(format!("Could not save: {message}"));
                    }
                }
            },
        }
    }

    fn refresh_trust(&self, ctx: &egui::Context) {
        let bins = self
            .catalog
            .agent_names()
            .iter()
            .filter_map(|(id, _)| self.catalog.agent(id))
            .filter_map(|a| TrustCli::from_wiring(a.wiring).map(|cli| (cli, a.bin.clone())))
            .collect();
        self.trust.refresh(ctx, bins, self.catalog.path.clone());
    }

    fn probe_agents(&self, agents: Vec<(String, String)>, ctx: &egui::Context) {
        for (agent, bin) in agents {
            agent_jobs::probe(&self.agent_jobs, ctx, agent, bin, self.catalog.path.clone());
        }
    }

    fn follow(&mut self, follow: Follow, ctx: &egui::Context) {
        match follow {
            Follow::Finding { tab, notes_file, dir, author, finding } => {
                let dir = dir.unwrap_or_else(|| self.workspace_of_tab(tab).dir().to_path_buf());
                let now = crate::flow_glue::unix_now();
                pane_jobs::add_finding(
                    &self.pane_jobs,
                    ctx,
                    tab,
                    notes_file,
                    dir,
                    author,
                    finding,
                    now,
                );
            }
            Follow::ReloadNotes { tab } => {
                if let Some(view) = self.views.get_mut(&tab) {
                    view.reload_notes();
                    ctx.request_repaint();
                }
            }
            Follow::Progress { tab, ledger } => self.progress_arrived(tab, *ledger, ctx),
            Follow::Links { tab, links } => {
                self.link_live.arrived(tab, &links);
                ctx.request_repaint();
            }
            Follow::MeeseeksDone { tab, summary } => self.meeseeks_said(tab, summary, ctx),
            Follow::Preview { tab, source } => self.open_preview(tab, source, ctx),
            Follow::Avatar { tab, avatar } => {
                self.avatar_live.arrived(tab, *avatar);
                ctx.request_repaint();
            }
            Follow::Background { tab, signal } => {
                self.job_live.background(tab, signal, wall_ms() as i64);
                ctx.request_repaint();
            }
            Follow::Scheduled { tab, what } => self.away_watch.scheduled(tab, what),
            Follow::Services { tab, call } => self.serve_services(tab, call, ctx),
            Follow::Job { tab, report } => {
                self.job_live.report(tab, *report, wall_ms() as i64);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn drive_panel(&mut self) {
        let now_ms = wall_ms() as i64;
        for (tab, report) in self.job_live.take_told() {
            self.panel.push(tab, Source::Job, Fact::Job(report), now_ms);
        }
        for (tab, link) in self.link_live.take_told() {
            self.panel.push(tab, Source::Link, Fact::Link(link), now_ms);
        }
        for (tab, passed) in self.done_check.take_finished() {
            let check = Fact::Check { name: "done check".to_owned(), passed };
            self.panel.push(tab, Source::Tidewatch, check, now_ms);
        }
        let prs: Vec<(u64, PrFacts)> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let summary = self.pr.watch(tab.id)?.summary()?;
                Some((tab.id, pr_facts(summary)))
            })
            .collect();
        for (tab, facts) in prs {
            self.panel.pr(tab, facts, now_ms);
        }
    }

    /// Takes what agents reported, feeds terminal signals into every agent tab's status and
    /// notifies for changes while the window is away.
    pub(super) fn drive_agents(&mut self, ctx: &egui::Context, now: f64) {
        let now_ms = wall_ms() as i64;
        self.panel.sync(&self.tabs, ctx);
        for message in self.hooks.drain() {
            if matches!(message.event, TabEvent::Hook(_)) && self.panel.drops_hook() {
                if self.status_log {
                    eprintln!("tidewatch: panel dropped hook tab={} at {now_ms}", message.tab_id);
                }
                continue;
            }
            self.panel.heard(&message, now_ms);
            if self.status_log {
                eprintln!(
                    "tidewatch: hook tab={} gen={} {:?} at {}",
                    message.tab_id,
                    message.generation,
                    message.event,
                    wall_ms()
                );
            }
            if let Some(follow) = agent_frame::route(&mut self.tabs, message, now) {
                self.follow(follow, ctx);
            }
        }
        let (focused, minimized) = ctx.input(|i| (i.viewport().focused, i.viewport().minimized));
        let away = notify::window_is_away(focused, minimized);
        self.panel.collect(&mut self.tabs, now, now_ms);
        let polled =
            agent_frame::poll(&mut self.tabs, TermSnapshot::of, &mut self.notifier, away, now);
        let (targets, open) = panel_host::Host::targets(&self.tabs);
        let asks = [
            self.panel.terminal(&polled.seen, now_ms).map(|at| at - now_ms),
            self.panel.probe(targets, open, ctx, now_ms),
        ];
        if let Some(wait) = asks.into_iter().flatten().min() {
            let wait = u64::try_from(wait.max(0)).unwrap_or(0);
            ctx.request_repaint_after(
                Duration::from_millis(wait) + Duration::from_secs_f64(WAKE_SLACK_S),
            );
        }
        if self.status_log {
            for (tab, change) in &polled.changes {
                eprintln!(
                    "tidewatch: status tab={tab} {:?} -> {:?} at {}",
                    change.from,
                    change.to,
                    wall_ms()
                );
            }
        }
        self.send_dev_keys(now);
        self.send_dev_paste(ctx, now);
        self.send_dev_copy(ctx, now);
        release_typed_commands(ctx, &mut self.tabs, now);
        let rows = |term: &PtyTerm| Rows {
            lines: term.buffer_lines().into_iter().map(|(_, line)| line).collect(),
            cols: term.cols(),
        };
        let output = |term: &PtyTerm| term.output_gen();
        if let Some(at) = agent_frame::watch_links(&mut self.tabs, output, rows, now) {
            request_wake(ctx, (at - now).max(0.0));
        }
        let screen = |term: &PtyTerm| prompt_ghost::screen_of(&term.grid_snapshot());
        if let Some(at) = agent_frame::settle_restarts(&mut self.tabs, screen, now) {
            request_wake(ctx, (at - now).max(0.0));
        }
        schedule(ctx, polled.wake, now, minimized == Some(true));
    }
}

fn pr_facts(summary: &Summary) -> PrFacts {
    PrFacts {
        number: summary.number,
        state: match summary.state {
            State::Open => PrWord::Open,
            State::Merged => PrWord::Merged,
            State::Closed => PrWord::Closed,
        },
        checks: match summary.checks {
            SummaryChecks::None => None,
            SummaryChecks::Running => Some(ChecksWord::Running),
            SummaryChecks::Failed => Some(ChecksWord::Failed),
            SummaryChecks::Passed => Some(ChecksWord::Passed),
        },
    }
}

/// How long after a resumed tab starts the timer for a shell that marks no prompt may still fire:
/// the wait stdusk gives it, and a second.
const TYPED_FALLBACK_WINDOW_S: f64 = 6.0;

/// A shell that marks its prompts gets the typed resume command at the first one. One that does
/// not (fish) gets it from a timer that only runs when asked, so ask for a while after the start.
fn release_typed_commands(ctx: &egui::Context, tabs: &mut Tabs<Pane<PtyTerm>>, now: f64) {
    for tab in tabs.items_mut() {
        let Pane { body: Body::Shell(term), agent: Some(agent), .. } = &mut tab.pane else {
            continue;
        };
        if agent.resume_note.is_some() && agent.run.elapsed(now) < TYPED_FALLBACK_WINDOW_S {
            term.release_pending_after_wait();
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }
}

/// Asks for the next frame agent status needs: a short tick while a tab works (its bar moves), and
/// one wake-up at the moment a status decays. A window that is minimized does not animate.
fn schedule(ctx: &egui::Context, wake: Wake, now: f64, minimized: bool) {
    if wake.animate && !minimized {
        ctx.request_repaint_after(Duration::from_millis(ANIMATION_FRAME_MS));
    }
    if let Some(at) = wake.next_change {
        request_wake(ctx, (at - now).max(0.0));
    }
}
