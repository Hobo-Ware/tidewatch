//! The seams between `Flow` and the rest of the app: the facts a frame collects from the tabs and
//! views, pasting into and pressing Enter in a tab's terminal, the Diff pane's actions and the
//! flow's dialogs. They live here so `app.rs` only calls them.

use std::collections::HashMap;
use std::time::Duration;

use egui::Context;
use stdusk_core::terminal::PtyTerm;
use tidewatch_core::clock::now_ms;
use tidewatch_core::paths::sent_file_beside;
use tidewatch_core::sent::{self, Reason, Record, because};
use tidewatch_core::support;
use tidewatch_core::transcript::Source;

use crate::delivery_card::Delivery;
use crate::dev_flow::{DevFlow, Fact, Ready, SendMode, Step};
use crate::diff_pane::PaneAction;
use crate::flow::{Flow, Gate, Out, TabFacts};
use crate::flow_jobs::Which;
use crate::note_send::ENTER_DELAY_SECS;
use crate::notes_strip::StripAction;
use crate::outbox::{LINE_FULL, NO_AGENT, Offer, Origin, Ready as Next, Screen, Send};
use crate::pane::{AgentTab, Body, Pane};
use crate::post_confirm::{self, Answer, Plan};
use crate::pr_glue;
use crate::prompt_ghost;
use crate::tab_view::TabView;
use crate::tabs::Tabs;
use crate::typing::{self, Piece};
use crate::wake::request_wake;
use tidewatch_core::status::AgentStatus;

pub(crate) fn unix_now() -> i64 {
    i64::try_from(tidewatch_core::clock::now_secs()).unwrap_or(0)
}

/// The agent worktree tabs whose shell runs, as the flow sees them.
pub(crate) fn facts<T>(
    tabs: &Tabs<Pane<T>>,
    views: &HashMap<u64, TabView>,
    pr: &pr_glue::Host,
    active: u64,
    now: f64,
) -> Vec<TabFacts> {
    tabs.items()
        .iter()
        .filter_map(|tab| {
            let agent = tab.pane.agent.as_ref()?;
            let worktree = tab.pane.worktree.as_ref()?;
            if !matches!(tab.pane.body, Body::Shell(_)) {
                return None;
            }
            let agent_id = agent.run.agent_id.clone();
            let deliverable = *agent.run.status() == AgentStatus::Done;
            let pending = views.get(&tab.id).map_or(0, |view| view.notes.pending(&agent_id).len());
            let push = pr.push(tab.id);
            Some(TabFacts {
                id: tab.id,
                active: tab.id == active,
                status: agent.run.at_rest_status(now),
                deliverable,
                agent_id,
                dir: worktree.path.clone(),
                branch: worktree.branch.clone(),
                notes_file: agent.run.notes_file.clone(),
                pending,
                merged_head: push.merged_head,
                gate: if push.shut { Gate::Shut } else { Gate::Open },
                profile: agent.agent_name.clone(),
                workflow: pr.workflow(tab.id),
            })
        })
        .collect()
}

/// Whether the agent's input box is free, read off Claude Code's screen. Other CLIs, a tab that is
/// not at its prompt (a working one too, unless the send goes mid-turn) and a hand send are never
/// held by the screen.
pub(crate) fn screen_of(
    tab: &crate::tabs::Tab<Pane<PtyTerm>>,
    status: Option<&AgentStatus>,
    mid_turn: bool,
) -> Screen {
    let claude =
        tab.pane.agent.as_ref().and_then(|agent| agent.reader.source()) == Some(Source::Claude);
    if tab.pane.agent.as_ref().is_some_and(|agent| agent.reader.next_step_due().is_some()) {
        return Screen::Typed;
    }
    let read = match status {
        Some(AgentStatus::Done) => true,
        Some(AgentStatus::Working) => mid_turn,
        _ => false,
    };
    match &tab.pane.body {
        Body::Shell(term) if claude && read => prompt_ghost::screen_of(&term.grid_snapshot()),
        _ => Screen::Free,
    }
}

/// The one place a message is typed into an agent: the record first, then the text and its Enter.
pub(crate) fn deliver(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    send: &Send,
    ctx: &Context,
    now: f64,
) -> bool {
    let cap = flow.outbox.cap_for(tab, send);
    let Some(pane) = tabs.get_mut(tab).map(|found| &mut found.pane) else { return false };
    let Body::Shell(term) = &mut pane.body else { return false };
    let record = send.tell.as_ref().map(|tell| Record {
        typed: true,
        hand: send.origin == Origin::Hand,
        ..Record::new(tell.reason, &tell.because, &send.text, cap)
    });
    type_message(term, flow, (tab, pane.agent.as_mut()), &send.text, record.clone(), now);
    if let (Some(record), Some(agent)) = (record, pane.agent.as_mut()) {
        if let Some(notes) = &agent.run.notes_file {
            let _ = sent::append(&sent_file_beside(notes), &record);
        }
        agent.reader.tidewatch_said(record);
    }
    flow.outbox.sent(tab, send, now);
    request_wake(ctx, ENTER_DELAY_SECS);
    if flow.typing_tabs().contains(&tab) {
        ctx.request_repaint();
    }
    true
}

/// Starts putting `text` into the tab's input box the way its CLI takes it best, and follows it until
/// its receipt when the CLI sends one.
pub(crate) fn type_message(
    term: &mut PtyTerm,
    flow: &mut Flow,
    (tab, agent): (u64, Option<&mut AgentTab>),
    text: &str,
    record: Option<Record>,
    now: f64,
) {
    let with_receipts =
        agent.filter(|agent| support::of_source(agent.reader.source()).receipts.yes());
    let pieces = match with_receipts {
        Some(agent) => {
            if !typing::runs_in_the_cli(text) {
                agent.reader.rows.track(text, now_ms(), record);
            }
            typing::pieces(text)
        }
        None => vec![Piece::Pasted(text.to_owned())],
    };
    flow.type_out(tab, pieces, now);
    type_next(term, flow, tab, now);
}

/// Writes the next piece of the message being typed into the tab, if one is due.
pub(crate) fn type_next(term: &mut PtyTerm, flow: &mut Flow, tab: u64, now: f64) {
    match flow.next_piece(tab, now) {
        Some(Piece::Typed(text)) => term.send(text.as_bytes()),
        Some(Piece::Pasted(text)) => term.paste(&text),
        Some(Piece::Keys(keys)) => term.send(&keys),
        None => {}
    }
}

/// Goes on with every message that is being typed.
pub(crate) fn type_on(tabs: &mut Tabs<Pane<PtyTerm>>, flow: &mut Flow, now: f64) {
    for tab in flow.typing_tabs() {
        if let Some(Body::Shell(term)) = tabs.get_mut(tab).map(|found| &mut found.pane.body) {
            type_next(term, flow, tab, now);
        }
    }
}

fn runs_on_its_own(tabs: &Tabs<Pane<PtyTerm>>, tab: u64) -> bool {
    tabs.agent(tab).is_some_and(AgentTab::autonomous)
}

fn status_of(tabs: &Tabs<Pane<PtyTerm>>, tab: u64) -> Option<AgentStatus> {
    let found = tabs.get(tab)?;
    found.pane.agent.as_ref().map(|agent| agent.run.status().clone())
}

/// Types `send` into the tab's agent if the one gate says it may go now. Anything else is the
/// caller's to keep: `Wait` means ask again later.
pub(crate) fn offer_to_agent(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    send: &Send,
    ctx: &Context,
    now: f64,
) -> Offer {
    let status = status_of(tabs, tab);
    flow.outbox.set_autonomous(tab, runs_on_its_own(tabs, tab));
    let held = flow.outbox.held(tab, now) && status == Some(AgentStatus::Done);
    let screen = match tabs.get(tab) {
        Some(found) if send.origin == Origin::Auto && !held => {
            screen_of(found, status.as_ref(), send.mid_turn)
        }
        _ => Screen::Free,
    };
    let offer = flow.outbox.offer(tab, send, status.as_ref(), screen, now);
    if offer == Offer::Go && !deliver(tabs, flow, tab, send, ctx, now) {
        return Offer::Refuse(NO_AGENT);
    }
    offer
}

/// `offer_to_agent` for a message nobody can ask again for: one that has to wait goes in the tab's
/// line and is typed when the agent is next free.
pub(crate) fn send_or_queue(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    send: Send,
    ctx: &Context,
    now: f64,
) -> Offer {
    let offer = offer_to_agent(tabs, flow, tab, &send, ctx, now);
    if offer == Offer::Wait {
        if flow.outbox.enqueue(tab, send).is_err() {
            return Offer::Refuse(LINE_FULL);
        }
        ctx.request_repaint_after(Duration::from_secs_f64(0.5));
    }
    offer
}

/// Each agent that is to open a pull request is asked through the one send gate. Only once the
/// message went does the card say the agent was asked. An agent that cannot take it leaves the
/// card's button for the owner. Returns the toasts for the owner's refused asks.
pub(crate) fn ask_agents(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    ctx: &Context,
    now: f64,
) -> Vec<String> {
    let mut toasts = Vec::new();
    for ask in flow.asking() {
        let send = Send::by_hand(&ask.text, Reason::PullRequest, because::ASK_PR_CLICK);
        match offer_to_agent(tabs, flow, ask.tab, &send, ctx, now) {
            Offer::Go => flow.asked(ask.tab, now),
            Offer::Wait => ctx.request_repaint_after(Duration::from_secs_f64(0.5)),
            Offer::Paused | Offer::Saving => flow.not_asked(ask.tab),
            Offer::Refuse(reason) => {
                flow.not_asked(ask.tab);
                toasts.push(reason.to_owned());
            }
        }
    }
    toasts
}

/// Types what is due from each tab's line. Returns a line for every message that left a line
/// without being typed, so none goes without the owner being told.
pub(crate) fn drain_outbox(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    ctx: &Context,
    now: f64,
) -> Vec<String> {
    let mut told = Vec::new();
    for tab in flow.outbox.waiting_tabs() {
        let status = status_of(tabs, tab);
        let held = flow.outbox.held(tab, now) && status == Some(AgentStatus::Done);
        let screen = tabs
            .get(tab)
            .filter(|_| !held)
            .map_or(Screen::Free, |found| screen_of(found, status.as_ref(), false));
        match flow.outbox.next_ready(tab, status.as_ref(), screen, now) {
            Next::Nothing => {}
            Next::Send(send) => {
                if !deliver(tabs, flow, tab, &send, ctx, now) {
                    flow.outbox.forget(tab);
                    told.push(
                        "A queued message could not be typed: the tab has no terminal".into(),
                    );
                }
            }
            Next::Dropped(dropped) => told.push(dropped.line()),
        }
    }
    for tab in tabs.items_mut() {
        if let Some(agent) = tab.pane.agent.as_mut() {
            flow.outbox.set_autonomous(tab.id, agent.autonomous());
            agent.reader.rows.set_auto_paused(flow.outbox.paused(tab.id));
        }
    }
    if !flow.outbox.waiting_tabs().is_empty() {
        ctx.request_repaint_after(Duration::from_secs_f64(0.5));
    }
    told
}

pub(crate) fn output_of(tabs: &Tabs<Pane<PtyTerm>>, tab: u64) -> Option<u64> {
    match &tabs.get(tab)?.pane.body {
        Body::Shell(term) => Some(term.output_gen()),
        _ => None,
    }
}

pub(crate) fn press_enter(tabs: &mut Tabs<Pane<PtyTerm>>, tab: u64) {
    let Some(pane) = tabs.get_mut(tab).map(|found| &mut found.pane) else { return };
    if let Body::Shell(term) = &mut pane.body {
        term.send(b"\r");
        if let Some(agent) = pane.agent.as_mut() {
            agent.reader.rows.entered(now_ms());
        }
    }
}

/// Applies what finished jobs produced. Returns the toasts to show.
pub(crate) fn apply_outs(
    outs: Vec<Out>,
    tabs: &mut Tabs<Pane<PtyTerm>>,
    views: &mut HashMap<u64, TabView>,
    flow: &mut Flow,
    ctx: &Context,
    now: f64,
) -> Vec<String> {
    let mut toasts = Vec::new();
    for out in outs {
        match out {
            Out::Paste { tab, text, ids, auto } => {
                let origin = if auto { Origin::Auto } else { Origin::Hand };
                let send = Send::untold(&text, origin);
                if let Offer::Refuse(reason) = send_or_queue(tabs, flow, tab, send, ctx, now) {
                    flow.unsend(tab, ids, ctx);
                    toasts.push(format!(
                        "Could not send the review: {reason}. Its notes are back in your draft"
                    ));
                }
            }
            Out::Notes { tab, notes } => {
                if let Some(view) = views.get_mut(&tab) {
                    view.set_notes(*notes);
                }
            }
            Out::Toast(text) => toasts.push(text),
        }
    }
    toasts
}

/// Puts the message of each review that will not be sent back in its tab's review field.
pub(crate) fn return_reviews(tabs: &mut Tabs<Pane<PtyTerm>>, flow: &mut Flow) {
    for (tab, message) in flow.take_returned() {
        if let Some(agent) = tabs.agent_mut(tab) {
            agent.reader.view.return_review_message(&message);
        }
    }
}

/// Does what the Diff pane asked. Returns a toast when something cannot go.
pub(crate) fn pane_actions(
    flow: &mut Flow,
    view: &mut TabView,
    tab: u64,
    actions: Vec<PaneAction>,
    ctx: &Context,
) -> Vec<String> {
    let unix = unix_now();
    let mut toasts = Vec::new();
    for action in actions {
        match action {
            PaneAction::SendReview => {
                toasts.extend(flow.send(tab, Which::Review(String::new()), ctx, unix));
            }
            PaneAction::OpenReview => {}
            PaneAction::PullPr => flow.pull_comments(tab, ctx),
            PaneAction::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            PaneAction::Strip(StripAction::Send(id)) => {
                toasts.extend(flow.send(tab, Which::One(id), ctx, unix));
            }
            PaneAction::Strip(StripAction::PostToPr(id)) => {
                let plan = view
                    .notes
                    .threads
                    .iter()
                    .find(|thread| thread.id == id)
                    .and_then(|thread| Plan::of(thread, &view.notes));
                flow.ask_post(tab, plan);
            }
            PaneAction::Strip(StripAction::Jump(path)) => view.select_file(&path),
        }
    }
    toasts
}

/// The flow's dialog for the active tab: the post confirm.
pub(crate) fn dialogs(ctx: &Context, flow: &mut Flow) {
    let Some(confirm) = &flow.confirm else { return };
    match post_confirm::show(ctx, confirm) {
        Some(Answer::Post) => flow.approve_post(ctx),
        Some(Answer::Cancel) => flow.cancel_post(),
        None => {}
    }
}

/// Does what the `TIDEWATCH_DEV_*` flow switches ask, as soon as the active tab is ready for it.
pub(crate) fn dev_drive(
    dev: &mut DevFlow,
    flow: &mut Flow,
    view: Option<&TabView>,
    tab: u64,
    ctx: &Context,
) {
    let Some(state) = flow.tab(tab) else { return };
    let checks = [
        (Fact::Notes, view.is_some_and(|v| v.notes_ready && !v.notes.threads.is_empty())),
        (Fact::Card, matches!(state.delivery, Delivery::Ready { .. })),
        (Fact::Pr, state.pr.pr().is_some()),
        (Fact::Lines, state.pr.lines_known()),
        (Fact::Confirm, flow.confirm.is_some()),
    ];
    let ready = Ready(checks.into_iter().filter(|(_, on)| *on).map(|(fact, _)| fact).collect());
    let unix = unix_now();
    for step in dev.steps(&ready) {
        match step {
            Step::EnableAuto => {
                flow.hold_review(tab, String::new());
            }
            Step::Send(mode) => {
                let which = match (mode, view.and_then(|v| v.notes.threads.first())) {
                    (SendMode::One, Some(thread)) => Which::One(thread.id),
                    _ => Which::Review(dev.message.clone()),
                };
                if let Some(reason) = flow.send(tab, which, ctx, unix) {
                    eprintln!("tidewatch: dev send refused: {reason}");
                }
            }
            Step::AskCard => flow.ask_to_open(tab),
            Step::ShowAsked => flow.show_asked(tab, ctx.input(|i| i.time)),
            Step::ShowMissing => flow.show_missing(tab),
            Step::Pull => flow.pull_comments(tab, ctx),
            Step::AskPost => {
                let plan = view.and_then(|v| {
                    v.notes.threads.first().and_then(|thread| Plan::of(thread, &v.notes))
                });
                flow.ask_post(tab, plan);
            }
            Step::ApprovePost => flow.approve_post(ctx),
        }
    }
}

#[cfg(test)]
mod tests {
    use tidewatch_core::tools::Tools;
    use tidewatch_core::workflow_profile::Workflow;

    use super::*;

    fn lone_agent_tab() -> (Tabs<Pane<PtyTerm>>, u64) {
        let mut tabs = Tabs::new(Pane::creating());
        let id =
            tabs.push("agent".into(), Pane::creating_agent("Builder".into(), "claude".into(), 0.0));
        (tabs, id)
    }

    #[test]
    fn a_review_for_an_agent_that_can_no_longer_take_it_says_so_and_is_not_typed_or_queued() {
        let (mut tabs, id) = lone_agent_tab();
        let mut flow = Flow::new(Tools::default());
        let outs = vec![Out::Paste { tab: id, text: "review".into(), ids: vec![1, 2], auto: true }];
        let toasts =
            apply_outs(outs, &mut tabs, &mut HashMap::new(), &mut flow, &Context::default(), 1.0);
        assert_eq!(toasts.len(), 1);
        assert!(toasts[0].starts_with("Could not send the review: There is no running agent"));
        assert!(toasts[0].ends_with("Its notes are back in your draft"));
        assert_eq!(flow.outbox.waiting_tabs(), Vec::<u64>::new());
    }

    fn done_facts(tab: u64) -> TabFacts {
        TabFacts {
            id: tab,
            active: true,
            status: AgentStatus::Done,
            deliverable: true,
            agent_id: "claude".into(),
            dir: std::path::PathBuf::from("/w"),
            branch: "agent/brave-otter".into(),
            notes_file: None,
            pending: 0,
            merged_head: None,
            gate: Gate::Open,
            profile: "Builder".into(),
            workflow: Workflow::default(),
        }
    }

    #[test]
    fn a_cancelled_review_puts_its_message_back_without_losing_what_was_typed_since() {
        let (mut tabs, id) = lone_agent_tab();
        let mut flow = Flow::new(Tools::default());
        flow.ready_for_ask(&done_facts(id), 0);
        for (typed, want) in [("", "mind the tests"), ("and docs", "mind the tests\n\nand docs")] {
            let view = &mut tabs.agent_mut(id).unwrap().reader.view;
            view.type_review(typed);
            flow.hold_review(id, "mind the tests".into());
            flow.release_review(id);
            return_reviews(&mut tabs, &mut flow);
            assert_eq!(tabs.agent(id).unwrap().reader.view.review_message(), want);
        }
    }

    #[test]
    fn a_refused_click_says_why_and_the_button_stays() {
        let (mut tabs, id) = lone_agent_tab();
        let mut flow = Flow::new(Tools::default());
        flow.ready_for_ask(&done_facts(id), 2);
        flow.ask_to_open(id);
        let toasts = ask_agents(&mut tabs, &mut flow, &Context::default(), 1.0);
        assert_eq!(toasts, [NO_AGENT.to_owned()]);
        let (ask, delivery) = flow.push_state(id).unwrap();
        assert_eq!(ask, crate::flow::PrAsk::Spent);
        assert_eq!(delivery, Delivery::Ready { commits: 2 });
        assert_eq!(flow.outbox.waiting_tabs(), Vec::<u64>::new());
        assert_eq!(flow.asking(), []);
    }

    #[test]
    fn a_message_for_a_tab_with_no_agent_is_refused_and_a_closed_tab_is_too() {
        let (mut tabs, id) = lone_agent_tab();
        let mut flow = Flow::new(Tools::default());
        let ctx = Context::default();
        let send = Send::auto("x", tidewatch_core::sent::Reason::KeepGoing, "the agent stopped");
        assert_eq!(
            offer_to_agent(&mut tabs, &mut flow, id, &send, &ctx, 1.0),
            Offer::Refuse(NO_AGENT)
        );
        assert_eq!(
            offer_to_agent(&mut tabs, &mut flow, 999, &send, &ctx, 1.0),
            Offer::Refuse(NO_AGENT)
        );
    }
}
