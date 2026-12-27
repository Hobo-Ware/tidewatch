//! The app's side of the PR cards: polling GitHub for each agent tab, card actions and
//! the Overview and chat strip pills.

use tidewatch_core::closed_tabs;
use tidewatch_core::job::JobBoard;
use tidewatch_core::pr_ask;
use tidewatch_core::pr_prompt::Trigger;
use tidewatch_core::pr_status::Body;
use tidewatch_core::prefs::GithubPrefs;
use tidewatch_core::sent::{Reason, Switch, because};

use super::{Tidewatch, wall_ms};
use crate::merge_cleanup::Busy;
use crate::notify::{self, Notification};
use crate::outbox::{Offer, Origin, Send};
use crate::overview::Overview;
use crate::pane::Body as PaneBody;
use crate::pr_card_model::{CardAction, is_web_url};
use crate::pr_glue::Applied;
use crate::pr_watch::{Facts, Out, STAYS, Watch};
use crate::prefs_save::update_in_background;
use crate::tidewatch_view::Click;
use crate::wake::request_wake;
use crate::worktree_jobs;
use crate::{flow_glue, pr_strip};
use tidewatch_core::worktree::{BranchChoice, RemoveMode, Terms, Why};
use tidewatch_core::worktree_safety::Owner;

fn merged_terms(closed: Option<closed_tabs::Tab>, delivered: Option<String>) -> Terms {
    Terms::new(BranchChoice::Delete, RemoveMode::Safe)
        .why(Why::MergedTab)
        .owner(Owner::ThisWindow)
        .delivered(delivered)
        .closed(closed)
}

fn auto_because(trigger: Trigger) -> &'static str {
    match trigger {
        Trigger::FailedChecks => because::AUTO_CHECKS,
        Trigger::Reviews => because::AUTO_REVIEWS,
        Trigger::Conflicts => because::AUTO_CONFLICTS,
    }
}

const PAUSED: &str = "Auto sends are paused until you type in this tab";

fn typed_or_in_line(offer: Offer) -> bool {
    matches!(offer, Offer::Go | Offer::Wait)
}

fn now_ms() -> i64 {
    wall_ms() as i64
}

impl Tidewatch {
    pub(super) fn drive_pr(&mut self, ctx: &egui::Context, now: f64) {
        let Some(paths) = &self.paths else { return };
        let live = self.github_events.live_repos();
        let facts: Vec<Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                let worktree = tab.pane.worktree.as_ref()?;
                if !matches!(tab.pane.body, PaneBody::Shell(_)) {
                    return None;
                }
                let pr = self
                    .flow
                    .tab(tab.id)
                    .and_then(|state| state.pr.pr())
                    .map(|pr| (pr.number, pr.head_sha.as_str()));
                Some(Facts {
                    id: tab.id,
                    status: agent.run.status(),
                    title: &tab.title,
                    dir: &worktree.path,
                    repo: &worktree.repo,
                    name: worktree.name(),
                    branch: &worktree.branch,
                    live: live.contains(&worktree.repo),
                    workflow: self.workflow.profile(&worktree.repo),
                    pr,
                    autonomous: agent.autonomous(),
                    spent: self.flow.outbox.paused(tab.id),
                    busy: Busy::of(
                        &agent.run.at_rest_status(now),
                        self.progress.ledger(tab.id).map(|known| &known.ledger),
                        self.job_live.board(tab.id).is_some_and(JobBoard::has_running),
                    ),
                })
            })
            .collect();
        let ms = now_ms();
        let (mut applied, wake) = self.pr.tick(&facts, paths, ctx, now, ms);
        applied.extend(self.pr.drain(now, ms));
        self.apply_pr(applied, ctx, now);
        if let Some(at) = wake {
            request_wake(ctx, (at - now).max(0.0));
        }
    }

    fn apply_pr(&mut self, applied: Vec<Applied>, ctx: &egui::Context, now: f64) -> bool {
        let mut told: Option<Trigger> = None;
        let mut took = false;
        for Applied { tab, out } in applied {
            match out {
                Out::Told(trigger) => told = Some(trigger),
                Out::Paste(text) => {
                    let send = match told.take() {
                        Some(trigger) => Send::auto(&text, Reason::AutoFix, auto_because(trigger)),
                        None => Send::untold(&text, Origin::Hand),
                    };
                    took |= self.send_pr_text(tab, send, ctx, now);
                }
                Out::Ended(text) => {
                    let send = Send::auto(&text, Reason::PullRequest, because::PR_ENDED);
                    self.send_pr_text(tab, send, ctx, now);
                }
                Out::SawEnd => {
                    self.flow.pr_ended(tab);
                    ctx.request_repaint();
                }
                Out::Toast(text) => self.show_toast(text, ctx),
                Out::Notify(notice) => {
                    let (focused, minimized) =
                        ctx.input(|i| (i.viewport().focused, i.viewport().minimized));
                    let away = notify::window_is_away(focused, minimized);
                    let notification = Notification { title: notice.what, body: notice.detail };
                    self.notifier.offer_pr(tab, notice.tone, notification, away, now);
                }
                Out::Save => {}
                Out::Remove => self.remove_merged(tab, ctx),
            }
        }
        took
    }

    fn send_pr_text(&mut self, tab: u64, send: Send, ctx: &egui::Context, now: f64) -> bool {
        let offer = flow_glue::send_or_queue(&mut self.tabs, &mut self.flow, tab, send, ctx, now);
        match offer {
            Offer::Refuse(reason) => self.show_toast(reason, ctx),
            Offer::Paused => self.show_toast(PAUSED, ctx),
            Offer::Go | Offer::Wait | Offer::Saving => {}
        }
        typed_or_in_line(offer)
    }

    pub(super) fn apply_pr_actions(
        &mut self,
        tab: u64,
        actions: Vec<CardAction>,
        ctx: &egui::Context,
        now: f64,
    ) {
        let ms = now_ms();
        let mut applied = Vec::new();
        for action in actions {
            match action {
                CardAction::Ask(card) => {
                    let outs = self.pr.ask(tab, card, now, ms);
                    if self.apply_pr(outs, ctx, now) {
                        self.pr.asked(tab, card);
                    }
                }
                CardAction::Open(url) => self.open_pr_page(&url, ctx),
                CardAction::Rerun(run) => applied.extend(self.pr.rerun(tab, run, ctx)),
                CardAction::OpenNotes => self.flow.pull_comments(tab, ctx),
                CardAction::CloseTab => {
                    if let Some(index) = self.tabs.index_of(tab) {
                        self.close_tab(index, ctx);
                    }
                }
                CardAction::Cleanup => self.begin_cleanup(tab, ctx, now),
                CardAction::KeepIt(card) => self.pr.dismiss(tab, card, false),
                CardAction::NotNow(card) => self.pr.dismiss(tab, card, true),
                CardAction::PushFix(card) => self.ask_to_push(tab, card, ctx, now),
                CardAction::SendNow(id) => applied.extend(self.pr.send_now(tab, id, now, ms)),
                CardAction::Cancel(id) => self.pr.cancel(tab, id),
            }
        }
        self.apply_pr(applied, ctx, now);
    }

    /// A button under one of Tidewatch's rows: the workflow its words came from, or the setting that
    /// stops its kind. A pull request kind is turned off for this tab, as the strip's popover does.
    pub(super) fn apply_tidewatch_clicks(
        &mut self,
        tab: u64,
        clicks: Vec<Click>,
        ctx: &egui::Context,
        now: f64,
    ) {
        for click in clicks {
            match click {
                Click::ChangeWorkflow => self.open_updates_settings(),
                Click::TurnOff(Switch::Auto(job)) => {
                    let policy = self.pr.policy(tab).with(job, false);
                    self.pr.set_policy(tab, policy, now);
                    self.show_toast("Turned off for this tab. The PR strip turns it back on", ctx);
                }
            }
        }
    }

    fn busy_now(&self, tab: u64, now: f64) -> Busy {
        let Some(agent) = self.tabs.agent(tab) else {
            return Busy::default();
        };
        Busy::of(
            &agent.run.at_rest_status(now),
            self.progress.ledger(tab).map(|known| &known.ledger),
            self.job_live.board(tab).is_some_and(JobBoard::has_running),
        )
    }

    fn begin_cleanup(&mut self, tab: u64, ctx: &egui::Context, now: f64) {
        let Some(paths) = self.paths.clone() else { return };
        let Some(worktree) = self.tabs.get_mut(tab).and_then(|t| t.pane.worktree.clone()) else {
            return;
        };
        let busy = self.busy_now(tab, now);
        let refused = self.pr.check_before_removal(tab, worktree, busy, &paths, ctx);
        self.apply_pr(refused, ctx, now);
    }

    fn remove_merged(&mut self, tab: u64, ctx: &egui::Context) {
        if self.busy_now(tab, ctx.input(|i| i.time)).any() {
            self.show_toast(STAYS, ctx);
            return;
        }
        let Some(paths) = self.paths.clone() else { return };
        let closed = self.closed_facts(tab);
        let Some((shell, worktree)) = self.tabs.get_mut(tab).and_then(|t| t.pane.begin_remove())
        else {
            return;
        };
        let trust = self.trust.grant();
        let terms =
            merged_terms(closed, self.pr.watch(tab).and_then(crate::pr_watch::Watch::pr_head));
        worktree_jobs::remove(&self.jobs, ctx, paths, tab, shell, worktree, terms, trust);
    }

    pub(super) fn open_pr_page(&mut self, url: &str, ctx: &egui::Context) {
        if !self.pr.outside_reachable() {
            self.show_toast(format!("Dev run: would open {url}"), ctx);
        } else if is_web_url(url) {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    }

    fn ask_to_push(&mut self, tab: u64, card: u64, ctx: &egui::Context, now: f64) {
        let Some(Body::PushFix { commits, .. }) = self.pr.body(tab, card) else { return };
        let Some(repo) = self
            .tabs
            .get(tab)
            .and_then(|candidate| candidate.pane.worktree.as_ref())
            .map(|worktree| worktree.repo.clone())
        else {
            return;
        };
        let number = self.pr.watch(tab).and_then(|watch| watch.cards.number);
        let text = pr_ask::push_commits(number, commits, self.workflow.profile(&repo));
        let send = Send::by_hand(&text, Reason::PullRequest, because::ASK_PUSH_CLICK);
        let offer = flow_glue::send_or_queue(&mut self.tabs, &mut self.flow, tab, send, ctx, now);
        if let Offer::Refuse(reason) = offer {
            self.show_toast(reason, ctx);
        }
        if typed_or_in_line(offer) {
            self.pr.asked(tab, card);
        }
    }

    pub(super) fn updates_line_for(&self, tab: u64) -> String {
        let live = self.pr.watch(tab).is_some_and(Watch::live);
        let why = self.pr.watch(tab).and_then(|watch| self.github_events.why_polled(&watch.repo));
        pr_strip::updates_line(live, why)
    }

    pub(super) fn set_github_default(&mut self, prefs: GithubPrefs) {
        self.pr.set_default(prefs);
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.github = prefs);
        }
    }

    pub(super) fn add_pr_pills(&self, overview: &mut Overview) {
        let places = overview.places.iter_mut().flat_map(|place| place.rows.iter_mut());
        for row in overview.needs.iter_mut().chain(places) {
            row.pr = self.pr.watch(row.tab_id).and_then(Watch::pill);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::sent::Record;

    #[test]
    fn only_a_message_typed_or_waiting_in_line_counts_as_taken() {
        let cases = [
            (Offer::Go, true),
            (Offer::Wait, true),
            (Offer::Paused, false),
            (Offer::Saving, false),
            (Offer::Refuse("no agent"), false),
        ];
        for (offer, want) in cases {
            assert_eq!(typed_or_in_line(offer), want, "{offer:?}");
        }
    }

    #[test]
    fn removing_a_merged_tab_keeps_its_session_for_resume() {
        let tab = closed_tabs::Tab {
            title: "heron".into(),
            agent: "claude".into(),
            model: None,
            effort: None,
            level: tidewatch_core::agents::Level::Edits,
            session_id: Some("3f2b".into()),
            label: String::new(),
            chosen_name: None,
            summary: None,
            avatar: None,
        };
        let terms = merged_terms(Some(tab.clone()), Some("abc".into()));
        assert_eq!((terms.closed, terms.delivered), (Some(tab), Some("abc".into())));
    }

    #[test]
    fn every_kind_of_auto_fix_is_told_with_the_switch_of_its_own_job() {
        for trigger in [Trigger::FailedChecks, Trigger::Reviews, Trigger::Conflicts] {
            let record = Record::new(Reason::AutoFix, auto_because(trigger), "x", None);
            assert_eq!(record.switch(), Some(Switch::Auto(trigger.job())), "{trigger:?}");
        }
    }
}
