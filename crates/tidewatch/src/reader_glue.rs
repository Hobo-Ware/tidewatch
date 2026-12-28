//! The seams between the Reader and the rest of the app: starting each agent tab's feed, toggling
//! the view, drawing it in the terminal area and typing what the user chose into the pty.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::{Context, Id, Rect, RichText, Ui, UiBuilder, pos2, vec2};
use stdusk_core::terminal::PtyTerm;
use tidewatch_core::avatar::Avatar;
use tidewatch_core::clock::now_ms;
use tidewatch_core::note_paste;
use tidewatch_core::paths::{home_dir, sent_file_beside};
use tidewatch_core::question::{self, Reply};
use tidewatch_core::question_words;
use tidewatch_core::sent::{self, Record, because};
use tidewatch_core::status::{AgentStatus, Reason};
use tidewatch_core::support;
use tidewatch_core::transcript::Source;

use crate::agent_avatar::Face;
use crate::agent_ready::Ready;
use crate::ask_model::Ask;
use crate::brand;
use crate::broadcast::Went;
use crate::choice::{self, Delivery, Route};
use crate::commands::Command;
use crate::dev_reader::DevReader;
use crate::flow::Flow;
use crate::flow_glue;
use crate::note_send::ENTER_DELAY_SECS;
use crate::outbox::{Offer, Screen, Send};
use crate::pane::{AgentTab, Body, FirstPrompt, Pane};
use crate::pr_card_model::CardAction;
use crate::pr_cards_view::Data as PrData;
use crate::question_bulk;
use crate::question_screen::{Look, ShowsScreen, menu_look};
use crate::reader::{MenuWatch, Note, Shown, Step};
use crate::reader_keys;
use crate::reader_rows::{Asked, Kind, Origin, QuestionRow};
use crate::reader_view::{self, Action, Blocked, Facts, Prompt, Turn};
use crate::recall::Recall;
use crate::review::ReviewFacts;
use crate::screen_kit::{Size, button_width, quiet_button};
use crate::send_line::{Until, is_command};
use crate::slash;
use crate::tabs::Tabs;
use crate::typing::runs_in_the_cli;
use crate::wake::request_wake;

const NOTE_H: f32 = 24.0;
const NOTE_PAD: f32 = 8.0;
const NOTE_MARGIN_X: f32 = 8.0;
const NOTE_MARGIN_Y: f32 = 4.0;
/// The pause between two key presses typed into an agent's menu.
const KEY_GAP_S: f64 = ENTER_DELAY_SECS;
/// How long a menu needs to close after Esc before text can follow.
const MENU_CLOSE_S: f64 = 0.8;
/// How long the agent gets to end its turn after Esc before a message is typed.
const INTERRUPT_GAP_S: f64 = 0.8;
const RESUME_DEBOUNCE_S: f64 = 3.0;
/// How long a closed menu must stay off the agent's screen before its card is closed.
const MENU_GONE_AFTER_S: f64 = 2.0;
const LINE_FULL_TOAST: &str =
    "Too many messages are waiting for the agent. Yours is back in the box";
/// How long Claude Code gets to put the queued messages in its box before they are cleared from it.
/// It took under 0.15 s (2.1.346).
const TAKE_BACK_GAP_S: f64 = 0.25;
const NOT_TAKEN_BACK: &str =
    "The agent's input box is not free, so the message stays queued. Press Up again in a moment";
const BOX_NOT_FREE: &str = "The agent's input box is not free. The message was not sent again";
const NOT_READY_FOR_IT: &str = "The agent cannot take it yet. The message stays in line";
const ANSWER_LINE_FULL: &str =
    "Too many messages are waiting for the agent. The answer was not sent";
const DEV_LONG_STEP: (f64, f64) = (860.0, 680.0);
const MENU_GONE: &str =
    "The agent's question is no longer on its screen. Nothing was typed. Check the terminal";
const ALREADY_ANSWERED: &str = "That question was already answered. Nothing was typed";

/// Starts the feed of every agent tab that has an agent running and none yet.
pub(crate) fn start(tabs: &mut Tabs<Pane<PtyTerm>>, ctx: &Context, dev: &DevReader) {
    for tab in tabs.items_mut() {
        let Some(agent) = tab.pane.agent.as_mut() else { continue };
        if !matches!(tab.pane.body, Body::Shell(_)) || !agent.reader.needs_start() {
            continue;
        }
        let Some(home) = home_dir() else { continue };
        if dev.raw {
            agent.reader.set_wants_reader(false);
        }
        let ctx = ctx.clone();
        agent.reader.start(&home, move || ctx.request_repaint());
    }
}

/// Takes what every feed read since the last frame, and types what is due into the tabs that were
/// answering a question. A pasted message gets its Enter from the flow's Enter queue.
pub(crate) fn drain(tabs: &mut Tabs<Pane<PtyTerm>>, flow: &mut Flow, ctx: &Context, now: f64) {
    for tab in tabs.items_mut() {
        let id = tab.id;
        drop_keys_for_a_gone_menu(&mut tab.pane, now);
        if let Pane { body: Body::Shell(term), agent: Some(agent), .. } = &mut tab.pane {
            while !flow.typing_tabs().contains(&id)
                && let Some(step) = agent.reader.take_due_step(now)
            {
                match step {
                    Step::Keys(bytes) => {
                        term.send(&bytes);
                        agent.reader.look_again();
                    }
                    Step::Paste(text) => {
                        let to = (id, Some(&mut *agent));
                        flow_glue::type_message(term, flow, to, &text, None, now);
                        request_wake(ctx, ENTER_DELAY_SECS);
                    }
                }
            }
            if let Some(due) = agent.reader.next_step_due() {
                request_wake(ctx, (due - now).max(0.0));
            }
        }
        if let Some(agent) = tab.pane.agent.as_mut() {
            if !agent.reader.has_sent_file()
                && let Some(notes) = &agent.run.notes_file
            {
                agent.reader.attach_sent(sent_file_beside(notes));
            }
            agent.reader.poll_sent(now);
            if agent.reader.drain() {
                agent.run.note_activity(now);
            }
            for record in agent.reader.rows.take_to_send_again() {
                let _ = flow
                    .outbox
                    .enqueue(id, Send::by_hand(&record.text, record.reason, &record.because));
            }
            look_for_overdue(agent, ctx);
            close_ended_asks(agent);
            keep_reply_box(agent, ctx, now);
        }
        if let Some(left) = close_gone_menu(&mut tab.pane, now) {
            request_wake(ctx, left);
        }
        if let Some(agent) = tab.pane.agent.as_mut() {
            if agent.first_prompt != FirstPrompt::NotNeeded && agent.reader.rows.len() > 0 {
                agent.first_prompt = FirstPrompt::NotNeeded;
            }
            if let Some(launched) = agent.launched.as_mut()
                && launched.session_id.is_none()
            {
                launched.session_id = agent.reader.codex_session_id();
            }
        }
    }
}

fn look_for_overdue(agent: &mut AgentTab, ctx: &Context) {
    let now = now_ms();
    if let Some(due) = agent.reader.rows.look_for_overdue(now, agent.run.reports_prompts()) {
        request_wake(ctx, Duration::from_millis(due.abs_diff(now)).as_secs_f64());
    }
}

/// Brings back a tab's sent messages, half-written reply and held messages the first time its notes
/// folder is known, and saves them as they change.
fn keep_reply_box(agent: &mut AgentTab, ctx: &Context, now: f64) {
    if !agent.reader.store.is_attached()
        && let Some(notes) = agent.run.notes_file.clone()
    {
        let (entries, draft) = agent.reader.store.attach(&notes);
        let view = &mut agent.reader.view;
        view.recall = Recall::with_entries(entries);
        if let Some(draft) = &draft {
            view.line.bring_back(&draft.held, Until::Owner);
        }
        if let Some(draft) = draft.filter(|_| view.reply.is_empty()) {
            view.reply = draft.text;
            crate::tokens::append(
                &mut view.reply,
                draft.pictures.into_iter().map(crate::tokens::Target::File),
            );
        }
    }
    let view = &agent.reader.view;
    if let Some(wake) = agent.reader.store.tick(&view.reply, &view.line, now) {
        request_wake(ctx, wake);
    }
}

/// A digit that reaches Claude while its menu is off the screen stays in the input box and rides
/// along with the next message (Claude Code 2.1.316, checked in a pty), so the menu is looked for
/// again right before its first press goes out.
fn drop_keys_for_a_gone_menu<T: ShowsScreen>(pane: &mut Pane<T>, now: f64) {
    let (Body::Shell(term), Some(agent)) = (&pane.body, pane.agent.as_mut()) else { return };
    let Some(questions) = agent.reader.take_menu_check(now) else { return };
    if menu_look(term, &questions) == Look::Gone {
        agent.reader.drop_queued_keys(now);
    }
}

/// Closes the card of a Claude question when its menu has been gone from the agent's screen for a
/// while: it was answered or closed in the terminal, and the card would wait for ever.
fn close_gone_menu<T: ShowsScreen>(pane: &mut Pane<T>, now: f64) -> Option<f64> {
    let (Body::Shell(term), Some(agent)) = (&pane.body, pane.agent.as_mut()) else {
        return None;
    };
    let held = agent.reader.held_permission();
    let waiting = agent.reader.rows.pending_question().and_then(|row| match &row.kind {
        Kind::Question(q)
            if matches!(q.origin, Origin::Claude)
                && !held.is_some_and(|held| held.asks(&q.questions)) =>
        {
            Some((row.seq, menu_look(term, &q.questions)))
        }
        _ => None,
    });
    let Some((seq, look)) = waiting else {
        agent.reader.menu_watch = MenuWatch::Unseen;
        return None;
    };
    let watch = match (look, agent.reader.menu_watch) {
        (Look::Open, _) => MenuWatch::Seen(seq),
        (Look::Gone, MenuWatch::Seen(known)) if known == seq => MenuWatch::GoneSince(seq, now),
        (Look::Gone, MenuWatch::GoneSince(known, since)) if known == seq => {
            MenuWatch::GoneSince(seq, since)
        }
        (Look::Unreadable, MenuWatch::Seen(known) | MenuWatch::GoneSince(known, _))
            if known == seq =>
        {
            MenuWatch::Seen(seq)
        }
        _ => MenuWatch::Unseen,
    };
    agent.reader.menu_watch = watch;
    let MenuWatch::GoneSince(_, since) = watch else { return None };
    let left = since + MENU_GONE_AFTER_S - now;
    if left > 0.0 {
        return Some(left);
    }
    if agent.reader.rows.set_asked(seq, Asked::Closed) {
        agent.reader.menu_watch = MenuWatch::Unseen;
        agent.reader.mark_answered();
        refresh_asking(agent);
    }
    None
}

/// The Reader chord on the active tab. `None` for a tab that is not an agent's.
pub(crate) fn toggle(pane: &mut Pane<PtyTerm>) -> Option<Shown> {
    pane.agent.as_mut().map(|agent| agent.reader.toggle())
}

pub(crate) fn shown(pane: &Pane<PtyTerm>) -> Option<Shown> {
    pane.agent.as_ref().map(|agent| match agent.first_prompt {
        FirstPrompt::NotNeeded => agent.reader.shown(),
        FirstPrompt::Awaiting | FirstPrompt::Sent => agent.reader.shown_before_first_message(),
    })
}

pub(crate) fn toggle_text(shown: Shown) -> String {
    let keys = Command::Reader.keys();
    match shown {
        Shown::Reader => format!("Reader view ({keys} for the raw terminal)"),
        Shown::Terminal(_) => format!("Raw terminal ({keys} for the Reader)"),
    }
}

fn waits_for_input(status: &AgentStatus) -> bool {
    matches!(
        status,
        AgentStatus::Done
            | AgentStatus::NeedsYou(Reason::Input | Reason::Attention | Reason::Quiet)
    )
}

fn prompt_of(status: &AgentStatus) -> Option<Prompt> {
    match status {
        AgentStatus::NeedsYou(Reason::Permission) => Some(Prompt::Permission),
        AgentStatus::NeedsYou(Reason::Question) => Some(Prompt::Question),
        _ => None,
    }
}

fn prompt_waiting(agent: &AgentTab) -> Option<Prompt> {
    prompt_of(agent.run.status())
        .map(|prompt| match prompt {
            Prompt::Permission if agent.reader.rows.claude_asks_last() => Prompt::Question,
            other => other,
        })
        .filter(|_| !agent.reader.prompt_answered())
}

/// Why a ready answer cannot go to the agent now, or `None`: the reply box's own gate, which also
/// shuts while a permission or question prompt waits for its answer.
pub(crate) fn answer_blocked(agent: &AgentTab) -> Option<&'static str> {
    reply_blocked(agent)
        .map(Blocked::hint)
        .or_else(|| blocked_by_prompt(agent.run.status(), agent.reader.prompt_answered()))
}

fn blocked_by_prompt(status: &AgentStatus, answered: bool) -> Option<&'static str> {
    prompt_of(status).filter(|_| !answered).map(|_| reader_view::REPLY_BLOCKED)
}

/// Where a chat is drawn and what its window adds to it.
#[derive(Clone, Copy)]
pub(crate) struct Seated<'a> {
    pub(crate) seat: reader_view::Seat,
    pub(crate) move_on: Option<&'a crate::move_on::MoveOn>,
    pub(crate) keys_free: bool,
}

/// A chat's column, header included, draws under ids made from its tab, active or not, so a click
/// still lands after the press moved the focus to that column.
pub(crate) fn chat_column(tab: u64) -> UiBuilder {
    UiBuilder::new().id(Id::new(("chat-column", tab)))
}

/// The same for the Reader alone. The peek card may show a tab that is also on screen behind it.
fn chat_scope(tab: u64, seat: reader_view::Seat) -> UiBuilder {
    UiBuilder::new().id(Id::new(("chat", tab, seat == reader_view::Seat::Peek)))
}

/// Draws the Reader of the tab in `area`, and returns what the user (or a dev switch) asked for.
pub(crate) fn draw(
    ui: &mut Ui,
    area: Rect,
    tab: u64,
    pane: &mut Pane<PtyTerm>,
    dev: &mut DevReader,
    now: f64,
    review: Option<ReviewFacts<'_>>,
    pr: Option<PrData<'_>>,
    ask: Option<&Ask>,
    avatar: Option<Arc<Avatar>>,
    agents: &[tidewatch_core::subagents::Agent],
    account: Option<&str>,
    seated: Seated<'_>,
) -> Vec<Action> {
    let Some(agent) = pane.agent.as_mut() else { return Vec::new() };
    if let Some(command) = dev.take_long_step() {
        agent.run.show_long_step(&command, DEV_LONG_STEP, now);
        ui.ctx().request_repaint();
    }
    let prompt =
        if dev.permission.is_some() { Some(Prompt::Permission) } else { prompt_waiting(agent) };
    let held = dev
        .permission
        .as_ref()
        .or_else(|| agent.reader.held_permission())
        .filter(|_| prompt == Some(Prompt::Permission))
        .cloned();
    let ready = (agent.first_prompt == FirstPrompt::Awaiting)
        .then_some(Ready { profile: &agent.agent_name, agent_id: &agent.run.agent_id });
    let root = pane.worktree.as_ref().map(|worktree| worktree.path.as_path());
    let turn = match agent.run.status() {
        _ if dev.working => Turn::Running,
        AgentStatus::Working | AgentStatus::NeedsYou(_) => Turn::Running,
        _ => Turn::Finished,
    };
    let face = Face::of(&agent.agent_name, &agent.run.agent_id, avatar);
    let agents = crate::subagents_model::list(agents, now_ms());
    agent.reader.view.pastes = agent
        .run
        .notes_file
        .as_deref()
        .and_then(Path::parent)
        .map(|dir| dir.join(crate::pictures::PASTES_DIR));
    agent.reader.view.long_step = agent.run.long_step(now);
    let facts = Facts {
        tab,
        source: agent.reader.source(),
        prompt,
        held: held.as_ref(),
        ready,
        root,
        review,
        pr,
        ask,
        profile: &agent.agent_name,
        face: Some(&face),
        turn,
        working: *agent.run.status() == AgentStatus::Working || dev.working,
        reply_blocked: dev.blocked.or_else(|| reply_blocked(agent).filter(|_| !dev.working)),
        agents: agents.as_ref(),
        account,
        aside: support::of_source(agent.reader.source()).just_ask.yes()
            && agent.reader.rows.len() > 0
            && agent.launched.as_ref().is_some_and(|launched| launched.session_id.is_some()),
        seat: seated.seat,
        move_on: seated.move_on,
        keys_free: seated.keys_free,
    };
    let reader = &mut agent.reader;
    let reads_screen = reader.source() == Some(Source::Claude)
        && prompt.is_none()
        && waits_for_input(agent.run.status())
        && reader.rows.len() > 0;
    match (&pane.body, reads_screen) {
        (Body::Shell(term), true) => {
            reader.view.ghost.refresh(term.output_gen(), || term.grid_snapshot());
        }
        _ => reader.view.ghost.clear(),
    }
    if dev.take_open_turns(reader.rows.len()) {
        reader.view.open_turns(&reader.rows, dev.notes_only());
    }
    if dev.take_rows() {
        use tidewatch_core::transcript::{Entry, Role};
        let now = now_ms();
        for (role, text, ago) in [
            (Role::User, "Add a greeting to the README and run the tests", 240_000),
            (
                Role::Assistant,
                "Done. The README has a greeting section and all 12 tests pass.",
                200_000,
            ),
            (Role::User, "Nice. Now check the totals in the report", 120_000),
            (Role::Assistant, "Working on it: the totals add up to 1,204.", 60_000),
        ] {
            reader.rows.push(Entry {
                role,
                text: text.to_owned(),
                tool: None,
                ts: Some(now - ago),
                images: Vec::new(),
                end_turn: false,
            });
        }
    }
    if dev.take_ask() {
        reader
            .rows
            .push_ask(crate::dev_reader::stand_in_questions(), crate::dev_reader::held_reply());
    }
    let ctx = ui.ctx().clone();
    if let Some(sentence) = dev.take_sentence() {
        reader.view.set_sentence(&ctx, &sentence);
    }
    if dev.holds_box(now) {
        reader.view.request_reply_focus();
    }
    let attached = dev.take_pictures();
    if !attached.is_empty() {
        reader.view.insert_files(&ctx, attached);
    }
    if dev.take_enter(now) {
        ctx.input_mut(|input| {
            input.events.push(egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        });
    }
    for text in dev.take_held() {
        let _ = reader.view.line.hold(&text, now_ms());
    }
    if dev.take_edit_held()
        && let Some(id) = reader.view.line.newest_id()
    {
        reader.view.begin_edit_held(id);
    }
    let has_receipts = support::of_source(reader.source()).receipts.yes();
    if let Some(text) = dev.take_not_seen() {
        if has_receipts {
            reader.rows.track(&text, now_ms(), None);
            reader.rows.entered(0);
            reader.rows.look_for_overdue(now_ms(), true);
        } else {
            reader.rows.queue_user(&text, now_ms() - 3 * 60_000);
        }
    }
    if let Some(text) = dev.take_queued() {
        if has_receipts {
            reader.rows.track(&text, now_ms(), None);
            reader.rows.receipt(&text);
        } else {
            reader.rows.queue_user(&text, now_ms());
        }
    }
    if let Some(pixels) = dev.take_scroll_up(now) {
        reader.view.scroll_up_by(pixels);
    }
    let scope = chat_scope(tab, seated.seat).max_rect(area);
    let mut actions = ui
        .scope_builder(scope, |ui| {
            reader_view::show(ui, area, &reader.rows, &mut reader.view, &facts)
        })
        .inner;
    actions.extend(dev.drive_card(now, reader.view.live_mut()));
    actions.extend(dev.actions(now, facts.prompt));
    actions
}

/// Takes the clicks on pull request cards out of the Reader's actions; the app handles them.
pub(crate) fn take_pr_clicks(actions: &mut Vec<Action>) -> Vec<CardAction> {
    let mut clicks = Vec::new();
    actions.retain(|action| match action {
        Action::Pr(click) => {
            clicks.push(click.clone());
            false
        }
        _ => true,
    });
    clicks
}

/// Takes the clicks on See changes out of the Reader's actions; the window shows them.
pub(crate) fn take_see_changes(actions: &mut Vec<Action>) -> bool {
    let before = actions.len();
    actions.retain(|action| *action != Action::SeeChanges);
    actions.len() < before
}

/// Takes the clicks on the buttons under Tidewatch's rows out of the Reader's actions.
pub(crate) fn take_tidewatch_clicks(
    actions: &mut Vec<Action>,
) -> Vec<crate::tidewatch_view::Click> {
    let mut clicks = Vec::new();
    actions.retain(|action| match action {
        Action::Tidewatch(click) => {
            clicks.push(*click);
            false
        }
        _ => true,
    });
    clicks
}

/// Takes what the owner did with the ledger's question on the card out of the Reader's actions.
pub(crate) fn take_ledger_replies(actions: &mut Vec<Action>) -> Vec<Reply> {
    let mut replies = Vec::new();
    actions.retain(|action| match action {
        Action::Ledger(reply) => {
            replies.push(reply.clone());
            false
        }
        _ => true,
    });
    replies
}

/// Takes the side questions and the clicks on their cards out of the Reader's actions.
pub(crate) fn take_asides(actions: &mut Vec<Action>) -> Vec<reader_view::AsideAction> {
    let mut asides = Vec::new();
    actions.retain(|action| match action {
        Action::Aside(aside) => {
            asides.push(aside.clone());
            false
        }
        _ => true,
    });
    asides
}

/// Takes the clicks on the rows of the running agents list out of the Reader's actions: the ids
/// of the agents whose chat to read.
pub(crate) fn take_agent_reads(actions: &mut Vec<Action>) -> Vec<String> {
    let mut reads = Vec::new();
    actions.retain(|action| match action {
        Action::SubAgent(id) => {
            reads.push(id.clone());
            false
        }
        _ => true,
    });
    reads
}

/// The small note over the terminal that says why it is shown instead of the Reader.
pub(crate) fn note(ui: &mut Ui, area: Rect, note: Note) {
    let text = note.text();
    let galley =
        ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(12.0), brand::muted());
    let size = galley.size() + vec2(2.0 * NOTE_PAD, 0.0);
    let rect = Rect::from_min_size(
        pos2(area.right() - size.x - NOTE_PAD, area.top() + NOTE_PAD),
        vec2(size.x, NOTE_H),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    reader_view::item_frame().inner_margin(egui::Margin::symmetric(8, 4)).show(&mut child, |ui| {
        ui.label(RichText::new(text).size(12.0).color(brand::muted()));
    });
}

const ALWAYS_TOO_LATE: &str = "Claude no longer takes that answer here. Open the terminal.";
const BACK_TO_READER: &str = "Back to Reader";

/// The note over the terminal after a slash command opened a dialog there. True when Back to
/// Reader was clicked.
pub(crate) fn opened_note(ui: &mut Ui, area: Rect, command: &str) -> bool {
    let text = format!("/{command} opened in the terminal");
    let galley =
        ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(12.0), brand::muted());
    let button = button_width(ui, BACK_TO_READER, Size::Compact);
    let width = galley.size().x + ui.spacing().item_spacing.x + button + 2.0 * NOTE_MARGIN_X;
    let rect = Rect::from_min_size(
        pos2(area.right() - width - NOTE_PAD, area.top() + NOTE_PAD),
        vec2(width, Size::Compact.height() + 2.0 * NOTE_MARGIN_Y),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    let mut back = false;
    reader_view::item_frame()
        .inner_margin(egui::Margin::symmetric(NOTE_MARGIN_X as i8, NOTE_MARGIN_Y as i8))
        .show(&mut child, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).size(12.0).color(brand::muted()));
                back = quiet_button(ui, BACK_TO_READER, true, Size::Compact).clicked();
            });
        });
    back
}

/// Does what the Reader asked for in the tab `tab`. Returns a toast when nothing could be done.
pub(crate) fn apply(
    actions: Vec<Action>,
    tabs: &mut Tabs<Pane<PtyTerm>>,
    tab: u64,
    flow: &mut Flow,
    ctx: &Context,
    now: f64,
) -> Option<String> {
    let mut toast = None;
    for action in actions {
        let action = match action {
            Action::Reply(text) => {
                toast = reply(tabs, flow, tab, &text, (ctx, now)).or(toast);
                continue;
            }
            Action::SendAgain { text, forget } => {
                let record = forget.and_then(|id| record_of(tabs, tab, id));
                let not_a_reply = match record {
                    Some(why) => Some(Send::by_hand(&text, why.reason, &why.because)),
                    None => note_paste::parse(&text)
                        .map(|_| Send::untold(&text, crate::outbox::Origin::Hand)),
                };
                let is_resent = not_a_reply.is_some();
                let went = not_a_reply.is_none_or(|send| {
                    box_is_open(tabs, flow, tab)
                        && flow_glue::deliver(tabs, flow, tab, &send, ctx, now)
                });
                if !went {
                    toast = Some(BOX_NOT_FREE.to_owned());
                    continue;
                }
                if let (Some(id), Some(agent)) = (forget, tabs.agent_mut(tab)) {
                    agent.reader.rows.forget_queued(id);
                }
                if is_resent {
                    continue;
                }
                toast = reply(tabs, flow, tab, &text, (ctx, now)).or(toast);
                continue;
            }
            Action::Toast(why) => {
                toast = Some(why.to_owned());
                continue;
            }
            Action::Forget(id) => {
                if let Some(agent) = tabs.agent_mut(tab) {
                    agent.reader.rows.forget_queued(id);
                }
                continue;
            }
            Action::SendNow(id) => {
                toast = send_now(tabs, flow, tab, id, ctx, now).or(toast);
                continue;
            }
            Action::Stop => {
                stop(tabs, flow, tab, now);
                continue;
            }
            Action::TakeBack => {
                toast = take_back(tabs, flow, tab, (ctx, now)).or(toast);
                continue;
            }
            Action::AskAside(question) => {
                ask_in_the_reply_box(tabs, tab, &question, ctx);
                put_long_step_away(tabs, tab, now);
                continue;
            }
            Action::SeeOutput => {
                put_long_step_away(tabs, tab, now);
                Action::SwitchToTerminal
            }
            other => other,
        };
        let Some(found) = tabs.get_mut(tab) else { continue };
        let source = found.pane.agent.as_ref().and_then(|agent| agent.reader.source());
        match action {
            Action::Answer(answer) => {
                if let Some(agent) = found.pane.agent.as_mut()
                    && permission_by_hook(agent, answer, now)
                {
                    continue;
                }
                if answer == reader_keys::Answer::Always {
                    toast = Some(ALWAYS_TOO_LATE.to_owned());
                    continue;
                }
                if support::of_source(source).approvals.yes() {
                    eprintln!(
                        "tidewatch: no held permission request, {} goes as keys",
                        answer.label()
                    );
                }
                match (&mut found.pane.body, reader_keys::bytes(source, answer)) {
                    (Body::Shell(term), Some(keys)) => {
                        term.send(keys);
                        if let Some(agent) = found.pane.agent.as_mut() {
                            agent.reader.mark_answered();
                            agent.run.permission_answered(now);
                        }
                    }
                    _ => toast = Some("That answer is not known for this agent".to_owned()),
                }
            }
            Action::SwitchToTerminal => {
                if let Some(agent) = found.pane.agent.as_mut() {
                    agent.reader.set_wants_reader(false);
                }
            }
            Action::Resume => resume_agent(&mut found.pane, now),
            Action::Review(_)
            | Action::Pr(_)
            | Action::Tidewatch(_)
            | Action::Ledger(_)
            | Action::SubAgent(_)
            | Action::Aside(_)
            | Action::SeeChanges
            | Action::Reply(_)
            | Action::SendAgain { .. }
            | Action::Forget(_)
            | Action::SendNow(_)
            | Action::AskAside(_)
            | Action::SeeOutput
            | Action::MoveOn(_)
            | Action::Toast(_)
            | Action::TakeBack
            | Action::Stop => {}
            Action::Ask(seq, reply) => {
                let words = chat_words(&reply);
                if let Some(why) = answer_question(&mut found.pane, seq, reply, now) {
                    toast = Some(why.to_owned());
                    if let (Some(words), Some(agent)) = (words, found.pane.agent.as_mut()) {
                        agent.reader.view.give_back(&words);
                    }
                }
            }
            Action::GoWithPicks => toast = go_with_picks(&mut found.pane, now),
        }
    }
    toast
}

/// Types one of the owner's messages into the agent through the one send line, and shows it as
/// queued until the transcript has it. False when the tab has no terminal to type into.
fn type_reply(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    (ctx, now): (&Context, f64),
) -> bool {
    if !flow_glue::deliver(tabs, flow, tab, &Send::reply(text), ctx, now) {
        return false;
    }
    if let Some(agent) = tabs.agent_mut(tab) {
        let source = agent.reader.source();
        let has_receipt = support::of_source(source).receipts.yes() && !runs_in_the_cli(text);
        if !is_command(text) && !has_receipt {
            agent.reader.queue_user(text);
        }
        show_dialog_command(agent, source, text);
    }
    true
}

/// Asks the one send line whether the owner's reply may be typed now. Claude Code takes typed text
/// while it works and shows it to the model at its next step, so a Claude reply goes mid-turn,
/// once its input box is free (a pasted message whose Enter has not gone yet counts as not free).
/// Every other CLI gets a reply only when its turn is over. While a menu or permission prompt is on
/// screen the reply waits: typed into it, its Enter would pick an option.
fn offer_reply(
    tabs: &Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    status: &AgentStatus,
    now: f64,
) -> Offer {
    let taking_back = tabs.agent(tab).is_some_and(|agent| agent.reader.next_step_due().is_some());
    if prompt_of(status).is_some() || taking_back {
        return Offer::Wait;
    }
    let mid_turn = tabs
        .get(tab)
        .and_then(|found| found.pane.agent.as_ref())
        .is_some_and(|agent| support::of_source(agent.reader.source()).mid_turn.yes());
    if mid_turn && starts_up(tabs, tab, now) {
        return Offer::Wait;
    }
    let send = if mid_turn { Send::reply(text).mid_turn() } else { Send::reply(text) };
    let screen = match tabs.get(tab) {
        Some(_) if !mid_turn || *status != AgentStatus::Working => Screen::Free,
        Some(_) if flow.enter_pending(tab) => Screen::Typed,
        Some(found) => flow_glue::screen_of(found, Some(status), true),
        None => Screen::Free,
    };
    flow.outbox.offer(tab, &send, Some(status), screen, now)
}

/// Whether the tab's Claude was just started again and its input box does not show yet.
fn starts_up(tabs: &Tabs<Pane<PtyTerm>>, tab: u64, now: f64) -> bool {
    tabs.get(tab).is_some_and(|found| {
        let starting = found.pane.agent.as_ref().is_some_and(|agent| agent.run.is_starting(now));
        starting && flow_glue::screen_of(found, Some(&AgentStatus::Done), true) == Screen::NoBox
    })
}

/// What the owner typed himself in an answer: the words to chat about it.
pub(crate) fn chat_words(reply: &Reply) -> Option<String> {
    match reply {
        Reply::Chat(words) => Some(words.clone()),
        Reply::Answered(_) | Reply::Skipped => None,
    }
}

/// Sends the answer to the report's question as a reply. `Err` says why none of it went, and then
/// the owner's own `words` are given back to him.
pub(crate) fn send_answer(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    (text, words): (&str, Option<&str>),
    at: (&Context, f64),
) -> Result<Option<&'static str>, &'static str> {
    let sent = match tabs.agent(tab).and_then(answer_blocked) {
        Some(why) => Err(why),
        None => match hand_over(tabs, flow, tab, text, at) {
            Some(Handed::Typed) => Ok(None),
            Some(Handed::Held(why)) => Ok(why),
            Some(Handed::LineFull) => Err(ANSWER_LINE_FULL),
            None => Err(crate::outbox::NO_AGENT),
        },
    };
    if sent.is_err()
        && let (Some(words), Some(agent)) = (words, tabs.agent_mut(tab))
    {
        agent.reader.view.give_back(words);
    }
    sent
}

/// What became of one of the owner's messages.
enum Handed {
    Typed,
    Held(Option<&'static str>),
    /// Neither typed nor held: Tidewatch's line for the tab is full.
    LineFull,
}

/// `hand_over`, with a message the full line refused put back in the box.
fn reply(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    at: (&Context, f64),
) -> Option<String> {
    match hand_over(tabs, flow, tab, text, at)? {
        Handed::Typed => None,
        Handed::Held(why) => why.map(str::to_owned),
        Handed::LineFull => {
            tabs.agent_mut(tab)?.reader.view.keep_in_box(text);
            Some(LINE_FULL_TOAST.to_owned())
        }
    }
}

/// A message the owner sent. It goes at once when the agent can take it. Claude Code takes it
/// while it works, once its input box is free; any other CLI, or a Claude whose box holds a draft
/// or a dialog, has it held by Tidewatch in order, to be edited, deleted or sent now, and typed
/// when the agent can take it. The first message of a tab and a slash command always go at once.
fn hand_over(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    (ctx, now): (&Context, f64),
) -> Option<Handed> {
    let agent = tabs.agent_mut(tab)?;
    let first = agent.first_prompt == FirstPrompt::Awaiting;
    if first {
        agent.first_prompt = FirstPrompt::Sent;
    }
    if agent.first_prompt == FirstPrompt::Sent && agent.typed_first.is_none() && !is_command(text) {
        agent.typed_first = Some(text.to_owned());
    }
    let blocked = tabs.get(tab).and_then(|found| blocked_in(&found.pane));
    let agent = tabs.agent_mut(tab)?;
    let status = agent.run.status().clone();
    if agent.reader.view.recall.remember(text) {
        agent.reader.store.save_history(agent.reader.view.recall.entries());
    }
    agent.reader.view.jump_to_latest();
    flow.outbox.user_spoke(tab);
    let offer = if first || (is_command(text) && blocked.is_none() && prompt_of(&status).is_none())
    {
        Offer::Go
    } else {
        offer_reply(tabs, flow, tab, text, &status, now)
    };
    if offer == Offer::Go
        && (blocked.is_none() || first)
        && type_reply(tabs, flow, tab, text, (ctx, now))
    {
        return Some(Handed::Typed);
    }
    let agent = tabs.agent_mut(tab)?;
    ctx.request_repaint_after(Duration::from_secs_f64(0.5));
    if agent.reader.view.line.hold(text, now_ms()).is_err() {
        return Some(Handed::LineFull);
    }
    Some(Handed::Held(blocked.map(Blocked::hint)))
}

/// The owner's one message to each of `targets`, each copy through `reply` exactly as if typed in
/// that tab's own box, then marked in the tab's record as sent to all. Returns how many tabs took
/// it at once and how many hold it in their line: a tab whose line was full gets its copy back in
/// its box and is in neither.
pub(crate) fn reply_all(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    targets: &[u64],
    text: &str,
    at: (&Context, f64),
) -> Went {
    targets.iter().fold(Went::default(), |went, tab| {
        match reply_marked(tabs, flow, *tab, text, at) {
            Some(Took::Typed) => Went { typed: went.typed + 1, ..went },
            Some(Took::Held) => Went { held: went.held + 1, ..went },
            None => went,
        }
    })
}

#[derive(Clone, Copy)]
enum Took {
    Typed,
    Held,
}

fn reply_marked(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    at: (&Context, f64),
) -> Option<Took> {
    let held_before = tabs.agent(tab)?.reader.view.line.len();
    if reply(tabs, flow, tab, text, at).as_deref() == Some(LINE_FULL_TOAST) {
        return None;
    }
    let agent = tabs.agent_mut(tab)?;
    let took = if agent.reader.view.line.len() > held_before { Took::Held } else { Took::Typed };
    let record = Record {
        typed: true,
        hand: true,
        ..Record::new(sent::Reason::Broadcast, because::BROADCAST, text, None)
    };
    if let Some(notes) = &agent.run.notes_file {
        let _ = sent::append(&sent_file_beside(notes), &record);
    }
    agent.reader.tidewatch_said(record);
    Some(took)
}

/// Types the first held message of each tab when the one send line lets it go.
pub(crate) fn release_lines(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    ctx: &Context,
    now: f64,
) -> Vec<String> {
    let mut told = Vec::new();
    let waiting: Vec<u64> = tabs
        .items()
        .iter()
        .filter(|found| {
            found.pane.agent.as_ref().is_some_and(|a| a.reader.view.line.ready(None).is_some())
        })
        .map(|found| found.id)
        .collect();
    for tab in waiting {
        if tabs.get(tab).is_some_and(|found| process_ended(&found.pane)) {
            continue;
        }
        let Some(agent) = tabs.agent_mut(tab) else { continue };
        let status = agent.run.status().clone();
        if crate::dev_reader::pretend_working() {
            continue;
        }
        let view = &agent.reader.view;
        let Some((id, text)) =
            view.line.ready(view.editing_held()).map(|held| (held.id, held.text.clone()))
        else {
            continue;
        };
        if offer_reply(tabs, flow, tab, &text, &status, now) != Offer::Go {
            continue;
        }
        if type_reply(tabs, flow, tab, &text, (ctx, now)) {
            if let Some(agent) = tabs.agent_mut(tab) {
                agent.reader.view.line.delete(id);
            }
        } else {
            told.push("A held message could not be typed: the tab has no terminal".to_owned());
        }
    }
    if tabs.items().iter().any(|found| {
        found.pane.agent.as_ref().is_some_and(|a| a.reader.view.line.ready(None).is_some())
    }) {
        ctx.request_repaint_after(Duration::from_secs_f64(0.5));
    }
    told
}

/// Whether Esc ends something: only a working agent has a turn to end, and Esc anywhere else
/// would answer a menu or do nothing.
fn interrupts(status: &AgentStatus) -> bool {
    *status == AgentStatus::Working
}

/// Ends the agent's turn, as Esc does in its own screen.
fn stop(tabs: &mut Tabs<Pane<PtyTerm>>, flow: &mut Flow, tab: u64, now: f64) {
    let Some(found) = tabs.get_mut(tab) else { return };
    let working = found.pane.agent.as_ref().is_some_and(|a| interrupts(a.run.status()));
    if let Some(agent) = found.pane.agent.as_mut() {
        agent.run.interrupted(now);
    }
    if let (true, Body::Shell(term)) = (working, &mut found.pane.body)
        && !flow.cut_in(tab, reader_keys::INTERRUPT)
    {
        term.send(reader_keys::INTERRUPT);
    }
}

/// Up on messages that wait in Claude's own queue: they come out of it and into the reply box, so an
/// edited one is not sent next to the old one. Their bubbles go once the transcript says they are out.
fn take_back(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    (ctx, now): (&Context, f64),
) -> Option<String> {
    if !box_is_open(tabs, flow, tab) {
        return Some(NOT_TAKEN_BACK.to_owned());
    }
    let agent = tabs.agent_mut(tab)?;
    if !interrupts(agent.run.status()) {
        return None;
    }
    let text = agent.reader.rows.ask_back().join("\n\n");
    let mut steps = vec![(0.0, Step::Keys(reader_keys::TAKE_BACK.to_vec()))];
    steps.extend((0..reader_keys::CLEARS).map(|n| {
        let gap = if n == 0 { TAKE_BACK_GAP_S } else { reader_keys::CLEAR_GAP_S };
        (gap, Step::Keys(reader_keys::CLEAR_BOX.to_vec()))
    }));
    agent.reader.type_steps(steps, now);
    agent.reader.view.load_message(&text);
    ctx.request_repaint();
    None
}

/// A question about what the agent does right now. It waits in the reply box: the owner sends it.
fn ask_in_the_reply_box(tabs: &mut Tabs<Pane<PtyTerm>>, tab: u64, question: &str, ctx: &Context) {
    if let Some(agent) = tabs.agent_mut(tab) {
        agent.reader.view.prefill(ctx, question);
    }
}

pub(crate) fn put_long_step_away(tabs: &mut Tabs<Pane<PtyTerm>>, tab: u64, now: f64) {
    if let Some(agent) = tabs.agent_mut(tab) {
        agent.run.put_long_step_away(now);
    }
}

/// Why Tidewatch wrote message `id`, when it did: sent again, it keeps its reason and stays out of
/// the owner's own history.
fn record_of(tabs: &Tabs<Pane<PtyTerm>>, tab: u64, id: u64) -> Option<Record> {
    let rows = &tabs.agent(tab)?.reader.rows;
    rows.queued().find(|queued| queued.id == id)?.record.clone()
}

/// Whether a message the owner asked for may be typed now: the agent runs, no menu is open and
/// nothing is half typed in its input box.
fn box_is_open(tabs: &Tabs<Pane<PtyTerm>>, flow: &Flow, tab: u64) -> bool {
    let Some(found) = tabs.get(tab) else { return false };
    let Some(agent) = found.pane.agent.as_ref() else { return false };
    let status = agent.run.status();
    matches!(status, AgentStatus::Done | AgentStatus::Working)
        && !flow.enter_pending(tab)
        && flow_glue::screen_of(found, Some(status), true) != Screen::Typed
}

/// Whether "Send now" has to stop the agent's turn: it works and takes no text until the turn ends.
fn ends_the_turn(agent: &AgentTab) -> bool {
    !support::of_source(agent.reader.source()).mid_turn.yes() && interrupts(agent.run.status())
}

/// Why "Send now" may not type into the tab, by the gates a reply goes through. The turn it stops
/// is the one thing it does not wait for.
fn send_now_refusal(
    tabs: &Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    text: &str,
    now: f64,
) -> Option<&'static str> {
    let found = tabs.get(tab)?;
    let agent = found.pane.agent.as_ref()?;
    let status = agent.run.status().clone();
    if let Some(blocked) = blocked_in(&found.pane) {
        return Some(blocked.hint());
    }
    if prompt_of(&status).is_some() {
        return Some(reader_view::REPLY_BLOCKED);
    }
    let goes = if ends_the_turn(agent) {
        agent.reader.next_step_due().is_none() && !flow.enter_pending(tab)
    } else {
        is_command(text) || offer_reply(tabs, flow, tab, text, &status, now) == Offer::Go
    };
    (!goes).then_some(NOT_READY_FOR_IT)
}

/// "Send now" on a held message. Claude takes it at once, mid-turn, without being stopped; any other
/// working agent is stopped and the message follows once it has taken the Esc. An agent that is
/// not working takes it at once. When a reply could not be typed, it stays held.
fn send_now(
    tabs: &mut Tabs<Pane<PtyTerm>>,
    flow: &mut Flow,
    tab: u64,
    id: u64,
    ctx: &Context,
    now: f64,
) -> Option<String> {
    let text = tabs.agent(tab)?.reader.view.line.text_of(id)?.to_owned();
    if let Some(why) = send_now_refusal(tabs, flow, tab, &text, now) {
        return Some(why.to_owned());
    }
    let agent = tabs.agent_mut(tab)?;
    let held = agent.reader.view.line.delete(id)?;
    if !ends_the_turn(agent) {
        if type_reply(tabs, flow, tab, &held.text, (ctx, now)) {
            return None;
        }
        tabs.agent_mut(tab)?.reader.view.keep_in_box(&held.text);
        return Some("The message could not be typed: the tab has no terminal".to_owned());
    }
    if !is_command(&held.text) {
        agent.reader.queue_user(&held.text);
    }
    let steps = vec![
        (0.0, Step::Keys(reader_keys::INTERRUPT.to_vec())),
        (INTERRUPT_GAP_S, Step::Paste(held.text)),
    ];
    agent.reader.type_steps(steps, now);
    ctx.request_repaint();
    None
}

/// Why a reply typed now would not reach the agent: its pane is not at the agent's prompt, so the
/// text would run in a shell. None while the agent can take it, and before its first message.
pub(crate) fn reply_blocked(agent: &AgentTab) -> Option<Blocked> {
    if agent.first_prompt == FirstPrompt::Awaiting {
        return None;
    }
    match agent.run.status() {
        AgentStatus::Stopped => Some(Blocked::Stopped),
        AgentStatus::Failed(_) => Some(Blocked::Failed),
        AgentStatus::SettingUp => Some(Blocked::SettingUp),
        AgentStatus::Shell => Some(Blocked::Shell),
        AgentStatus::Working
        | AgentStatus::Done
        | AgentStatus::NeedsYou(_)
        | AgentStatus::Paused => None,
    }
}

fn blocked_in(pane: &Pane<PtyTerm>) -> Option<Blocked> {
    let agent = pane.agent.as_ref()?;
    reply_blocked(agent).or(process_ended(pane).then_some(Blocked::Stopped))
}

pub(crate) fn process_ended(pane: &Pane<PtyTerm>) -> bool {
    matches!(&pane.body, Body::Shell(term) if term.exited().is_some())
}

pub(crate) fn shown_status(pane: &Pane<PtyTerm>) -> AgentStatus {
    match &pane.agent {
        None => AgentStatus::Shell,
        Some(agent) if *agent.run.status() == AgentStatus::Done && process_ended(pane) => {
            AgentStatus::Stopped
        }
        Some(agent) => agent.run.status().clone(),
    }
}

/// Shows the terminal when `text`, just sent to the agent, opens a dialog in Claude Code's screen.
fn show_dialog_command(agent: &mut AgentTab, source: Option<Source>, text: &str) {
    if source == Some(Source::Claude)
        && let Some(command) = slash::interactive(text)
    {
        agent.reader.open_in_terminal(command);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResumeBy {
    TypingAtTheShell,
    /// The process ended or no shell prompt waits, so the saved session starts again in the tab.
    Restart,
}

pub(crate) fn resume_by(pane: &Pane<PtyTerm>) -> ResumeBy {
    let live = matches!(&pane.body, Body::Shell(term) if term.exited().is_none());
    let line = pane.agent.as_ref().is_some_and(|agent| agent.resume_line.is_some());
    resume_way(live, line)
}

fn resume_way(live_shell: bool, has_line: bool) -> ResumeBy {
    if live_shell && has_line { ResumeBy::TypingAtTheShell } else { ResumeBy::Restart }
}

/// Runs the resume command of a tab whose agent waits at its shell prompt. Ctrl+U first, so a
/// command that was typed there is not run twice.
pub(crate) fn resume_agent(pane: &mut Pane<PtyTerm>, now: f64) {
    if let (Body::Shell(term), Some(agent)) = (&mut pane.body, pane.agent.as_mut()) {
        resume_in(term, agent, now);
    }
}

pub(crate) fn resume_in(term: &mut PtyTerm, agent: &mut AgentTab, now: f64) {
    if let Some(keys) = resume_keys(agent, now) {
        term.send(&keys);
    }
}

fn resume_keys(agent: &mut AgentTab, now: f64) -> Option<Vec<u8>> {
    let line = agent.resume_line.as_deref()?;
    if agent.resume_sent_at.is_some_and(|at| now - at < RESUME_DEBOUNCE_S) {
        return None;
    }
    let keys = format!("\u{15}{line}\r").into_bytes();
    agent.resume_sent_at = Some(now);
    agent.resume_note = None;
    Some(keys)
}

/// Pasted text, `lead` seconds from now; its Enter is queued when it is pasted.
fn reply_steps(text: String, lead: f64) -> Vec<(f64, Step)> {
    vec![(lead, Step::Paste(text))]
}

fn refresh_asking(agent: &mut AgentTab) {
    let next = agent.reader.rows.pending_question().and_then(|row| match &row.kind {
        Kind::Question(q) if matches!(q.origin, Origin::Tidewatch(_)) => {
            q.questions.first().map(|question| question.text.clone())
        }
        _ => None,
    });
    agent.run.set_asking(next);
}

fn close_ended_asks(agent: &mut AgentTab) {
    if agent.run.is_asking() && agent.reader.rows.close_ended_asks() {
        refresh_asking(agent);
    }
}

/// Answers every waiting question that has a pick with it, and says which were answered and which
/// stay open.
fn go_with_picks<T: ShowsScreen>(pane: &mut Pane<T>, now: f64) -> Option<String> {
    let bulk = question_bulk::plan(&pane.agent.as_ref()?.reader.rows);
    let text = question_bulk::toast(&bulk);
    let mut refused = None;
    for answer in bulk.answers {
        refused = answer_question(pane, answer.seq, Reply::Answered(answer.given), now).or(refused);
    }
    Some(match refused {
        Some(why) => format!("{text} {why}"),
        None => text,
    })
}

/// What became of a ready answer offered to the question the agent has open.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// No question of the agent's tool waits: the caller answers the ledger's.
    NotOpen,
    Answered,
    Refused(&'static str),
}

/// Gives `reply`, picked outside the Reader, to the one question the agent has open with its
/// question tool.
pub(crate) fn answer_open<T: ShowsScreen>(pane: &mut Pane<T>, reply: Reply, now: f64) -> Opened {
    let Some(seq) = pane
        .agent
        .as_ref()
        .and_then(|agent| agent.reader.rows.pending_question())
        .map(|row| row.seq)
    else {
        return Opened::NotOpen;
    };
    match answer_question(pane, seq, reply, now) {
        Some(reason) => Opened::Refused(reason),
        None => Opened::Answered,
    }
}

/// Gives the user's answer to the questions in row `seq`. A held `ask_user` call takes it through
/// its channel, or as a typed message when the call already ended. Claude's menu takes key presses,
/// one a gap apart; a skip closes the menu with Esc and then says so. Nothing is typed into a Claude
/// menu the screen shows is gone (an unreadable screen counts as open); the reason comes back.
fn answer_question<T: ShowsScreen>(
    pane: &mut Pane<T>,
    seq: u64,
    reply: Reply,
    now: f64,
) -> Option<&'static str> {
    answer_question_saying(pane, seq, reply, question_words::SKIP_REPLY, now)
}

/// Answers every Claude question whose menu is on screen while the owner is away: Esc closes the
/// menu, then the agent is told to decide itself. A question already answered is never answered
/// again, and one whose menu was not seen on screen is left alone.
pub(crate) fn answer_while_away<T: ShowsScreen>(pane: &mut Pane<T>, now: f64) -> bool {
    let Body::Shell(term) = &pane.body else { return false };
    let Some(agent) = pane.agent.as_ref() else { return false };
    let Some(row) = agent.reader.rows.pending_question() else { return false };
    let Kind::Question(asked) = &row.kind else { return false };
    let by_hook = agent.reader.held_permission().is_some_and(|held| held.asks(&asked.questions));
    if !matches!(asked.origin, Origin::Claude)
        || (!by_hook && menu_look(term, &asked.questions) != Look::Open)
    {
        return false;
    }
    let seq = row.seq;
    answer_question_saying(pane, seq, Reply::Skipped, question::AWAY_TEXT, now).is_none()
}

/// Every agent tab's open Claude question, answered for an owner who is away.
pub(crate) fn answer_all_while_away(tabs: &mut Tabs<Pane<PtyTerm>>, now: f64) -> bool {
    let mut any = false;
    for tab in tabs.items_mut() {
        any |= answer_while_away(&mut tab.pane, now);
    }
    any
}

/// `answer_question`, with `skip_text` as what a skip says to the agent.
fn answer_question_saying<T: ShowsScreen>(
    pane: &mut Pane<T>,
    seq: u64,
    reply: Reply,
    skip_text: &str,
    now: f64,
) -> Option<&'static str> {
    let agent = pane.agent.as_ref()?;
    let asked = agent.reader.rows.question_of(seq).cloned()?;
    let route = Route::of(&asked.origin);
    if matches!(asked.origin, Origin::Claude) && asked.asked != Asked::Pending {
        return Some(ALREADY_ANSWERED);
    }
    if matches!(asked.origin, Origin::Claude) {
        if question_by_hook(pane.agent.as_mut()?, seq, &asked, &reply, skip_text) {
            return None;
        }
        eprintln!("tidewatch: no held permission request for the question, it goes as keys");
    }
    let gone =
        matches!(&pane.body, Body::Shell(term) if menu_look(term, &asked.questions) == Look::Gone);
    if matches!(asked.origin, Origin::Claude) && gone {
        return Some(MENU_GONE);
    }
    let agent = pane.agent.as_mut()?;
    let state = asked_state(&asked.questions, &reply, route);
    let steps = match choice::deliver(route, &asked.questions, reply, skip_text) {
        Delivery::Keys(keys) => keys
            .into_iter()
            .enumerate()
            .map(|(index, keys)| (if index == 0 { 0.0 } else { KEY_GAP_S }, Step::Keys(keys)))
            .collect(),
        Delivery::EscThen(text) => {
            let mut steps = vec![(0.0, Step::Keys(reader_keys::CLAUDE_MENU_ESCAPE.to_vec()))];
            steps.extend(reply_steps(text, MENU_CLOSE_S));
            steps
        }
        Delivery::Held { reply, fallback } => match &asked.origin {
            Origin::Tidewatch(held) if held.send(reply) => Vec::new(),
            Origin::Claude | Origin::Tidewatch(_) if fallback.is_empty() => Vec::new(),
            Origin::Claude | Origin::Tidewatch(_) => reply_steps(fallback, 0.0),
        },
        Delivery::Typed(text) => reply_steps(text, 0.0),
        Delivery::Nothing => Vec::new(),
    };
    agent.reader.rows.set_asked(seq, state);
    if matches!(asked.origin, Origin::Claude) {
        agent.reader.type_menu_steps(steps, asked.questions.clone(), now);
    } else {
        agent.reader.type_steps(steps, now);
    }
    refresh_asking(agent);
    if matches!(asked.origin, Origin::Claude) {
        agent.reader.mark_answered();
    }
    None
}

/// What the card shows once `reply` went along `route`.
fn asked_state(questions: &[question::Question], reply: &Reply, route: Route) -> Asked {
    let answered = match reply {
        Reply::Answered(given) => question::pairs(questions, given),
        Reply::Skipped | Reply::Chat(_) => Vec::new(),
    };
    match (reply, route) {
        (Reply::Skipped, _) => Asked::Declined,
        (Reply::Chat(text), _) => Asked::Answered(choice::chat_pairs(questions, text)),
        (Reply::Answered(_), Route::ClaudeMenu) => Asked::Sent(answered),
        (Reply::Answered(_), Route::HeldCall | Route::Chat) => Asked::Answered(answered),
    }
}

/// Answers a Claude menu through its held `PermissionRequest` hook. False when no request of these
/// questions is held or Claude stopped waiting for it: the keys go instead.
fn question_by_hook(
    agent: &mut AgentTab,
    seq: u64,
    asked: &QuestionRow,
    reply: &Reply,
    skip_text: &str,
) -> bool {
    let sent = agent
        .reader
        .held_permission()
        .filter(|held| held.asks(&asked.questions))
        .is_some_and(|held| held.send(choice::hook_decision(reply.clone(), skip_text)));
    if sent {
        agent.reader.let_go_permission();
        agent.reader.rows.set_asked(seq, asked_state(&asked.questions, reply, Route::ClaudeMenu));
        refresh_asking(agent);
        agent.reader.mark_answered();
    }
    sent
}

/// Answers Claude's permission prompt through its held hook. False when none is held or Claude
/// stopped waiting for it: the keys go instead.
fn permission_by_hook(agent: &mut AgentTab, answer: reader_keys::Answer, now: f64) -> bool {
    let sent = agent
        .reader
        .held_permission()
        .filter(|held| !held.is_question())
        .is_some_and(|held| held.decision(answer).is_some_and(|decision| held.send(decision)));
    if sent {
        agent.reader.let_go_permission();
        agent.reader.mark_answered();
        agent.run.permission_answered(now);
    }
    sent
}

#[cfg(test)]
mod tests {
    mod broadcast_flow;

    use super::*;
    use std::sync::mpsc::channel;
    use tidewatch_core::permission_answer::{Always, DENIED_TEXT, Decision, QUESTION_TOOL};
    use tidewatch_core::question::{AskReply, Given, Held, QuestionOption, Select};

    use crate::agent_run::AgentRun;
    use crate::choice::HeldPermission;

    #[derive(Default)]
    struct Fake(Vec<String>);

    impl ShowsScreen for Fake {
        fn rows(&self) -> Vec<String> {
            self.0.clone()
        }
    }

    fn menu_rows() -> Fake {
        Fake(vec!["Where?".into(), "\u{276f} 1. Stage".into(), "  2. Run".into()])
    }

    #[test]
    fn the_suggestion_is_read_only_while_the_agent_waits_for_the_next_message() {
        let cases = [
            (AgentStatus::Done, true),
            (AgentStatus::NeedsYou(Reason::Input), true),
            (AgentStatus::NeedsYou(Reason::Quiet), true),
            (AgentStatus::NeedsYou(Reason::Attention), true),
            (AgentStatus::Working, false),
            (AgentStatus::NeedsYou(Reason::Permission), false),
            (AgentStatus::NeedsYou(Reason::Question), false),
            (AgentStatus::Stopped, false),
            (AgentStatus::Failed("x".into()), false),
            (AgentStatus::Shell, false),
            (AgentStatus::SettingUp, false),
        ];
        for (status, want) in cases {
            assert_eq!(waits_for_input(&status), want, "{status:?}");
        }
    }
    #[test]
    fn a_ready_answer_is_shut_while_a_prompt_waits_unanswered_and_otherwise_open() {
        let shut = Some(reader_view::REPLY_BLOCKED);
        let cases = [
            (AgentStatus::NeedsYou(Reason::Permission), false, shut),
            (AgentStatus::NeedsYou(Reason::Question), false, shut),
            (AgentStatus::NeedsYou(Reason::Permission), true, None),
            (AgentStatus::NeedsYou(Reason::Input), false, None),
            (AgentStatus::NeedsYou(Reason::Attention), false, None),
            (AgentStatus::Done, false, None),
            (AgentStatus::Working, false, None),
        ];
        for (status, answered, want) in cases {
            assert_eq!(
                blocked_by_prompt(&status, answered),
                want,
                "{status:?} answered {answered}"
            );
        }
    }

    use crate::pane::AgentTab;
    use crate::reader_rows::QuestionRow;

    fn reading(status: AgentStatus, first: FirstPrompt) -> Option<Blocked> {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.first_prompt = first;
        agent.run.hold(Some(status), None);
        agent.run.refresh(1.0);
        reply_blocked(&agent)
    }

    #[test]
    fn resume_restarts_the_agent_unless_a_live_shell_has_its_command() {
        let cases = [
            (true, true, ResumeBy::TypingAtTheShell),
            (true, false, ResumeBy::Restart),
            (false, true, ResumeBy::Restart),
            (false, false, ResumeBy::Restart),
        ];
        for (live, line, want) in cases {
            assert_eq!(resume_way(live, line), want, "live {live} line {line}");
        }
    }

    #[test]
    fn a_second_click_on_resume_right_after_the_first_sends_nothing() {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.resume_line = Some("claude --resume abc".into());
        assert_eq!(resume_keys(&mut agent, 10.0), Some(b"\x15claude --resume abc\r".to_vec()));
        assert_eq!(resume_keys(&mut agent, 10.2), None);
        assert_eq!(resume_keys(&mut agent, 13.5), Some(b"\x15claude --resume abc\r".to_vec()));
    }

    #[test]
    fn a_reply_only_reaches_an_agent_that_is_at_its_prompt_and_never_a_shell() {
        let open = FirstPrompt::NotNeeded;
        let cases = [
            (AgentStatus::Working, None),
            (AgentStatus::Done, None),
            (AgentStatus::NeedsYou(Reason::Input), None),
            (AgentStatus::NeedsYou(Reason::Attention), None),
            (AgentStatus::NeedsYou(Reason::Quiet), None),
            (AgentStatus::NeedsYou(Reason::Permission), None),
            (AgentStatus::Stopped, Some(Blocked::Stopped)),
            (AgentStatus::Failed("x".into()), Some(Blocked::Failed)),
            (AgentStatus::SettingUp, Some(Blocked::SettingUp)),
            (AgentStatus::Shell, Some(Blocked::Shell)),
        ];
        for (status, want) in cases {
            assert_eq!(reading(status.clone(), open), want, "{status:?}");
        }
        assert_eq!(reading(AgentStatus::SettingUp, FirstPrompt::Awaiting), None);
    }

    fn questions() -> Vec<question::Question> {
        let option = |label: &str| QuestionOption::new(label);
        vec![
            question::Question {
                text: "Where?".into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![option("Stage"), option("Run")],
            },
            question::Question {
                text: "Which?".into(),
                header: None,
                decision: None,
                select: Select::Multi,
                options: vec![option("Unit"), option("Lints")],
            },
        ]
    }

    fn answered() -> Vec<Given> {
        vec![Given { picked: vec![1], other: None }, Given { picked: vec![0, 1], other: None }]
    }

    fn pane(origin: Origin) -> (Pane<Fake>, u64) {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        let row = QuestionRow { questions: questions(), asked: Asked::Pending, origin };
        agent.reader.rows.push_all(Vec::new());
        let seq = agent.reader.rows.push_question_row(row);
        let pane = Pane {
            body: crate::pane::Body::Shell(menu_rows()),
            worktree: None,
            agent: Some(agent),
        };
        (pane, seq)
    }

    fn sent(source: Option<Source>, text: &str) -> Option<String> {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        show_dialog_command(&mut agent, source, text);
        agent.reader.opened().map(str::to_owned)
    }

    #[test]
    fn a_sent_interactive_command_opens_the_terminal_and_an_output_command_does_not() {
        let claude = Some(Source::Claude);
        let cases = [
            (claude, "/login", Some("login")),
            (claude, "/usage", Some("usage")),
            (claude, "/theme", Some("theme")),
            (claude, "/model opus", None),
            (claude, "/context", None),
            (claude, "/compact", None),
            (claude, "run the tests", None),
            (Some(Source::Codex), "/login", None),
            (Some(Source::Gemini), "/model", None),
            (None, "/login", None),
        ];
        for (source, text, want) in cases {
            assert_eq!(sent(source, text).as_deref(), want, "{source:?} {text:?}");
        }
    }

    fn typed(pane: &mut Pane<Fake>) -> Vec<(f64, Step)> {
        let reader = &mut pane.agent.as_mut().unwrap().reader;
        let mut out = Vec::new();
        while let Some(due) = reader.next_step_due() {
            out.extend(reader.take_due_step(due).map(|step| (due - 100.0, step)));
        }
        out
    }

    fn keys(bytes: &[&[u8]]) -> Vec<Step> {
        bytes.iter().map(|b| Step::Keys(b.to_vec())).collect()
    }

    fn steps_only(typed: Vec<(f64, Step)>) -> Vec<Step> {
        typed.into_iter().map(|(_, step)| step).collect()
    }

    fn asked_of(pane: &Pane<Fake>, seq: u64) -> Asked {
        pane.agent.as_ref().unwrap().reader.rows.question_of(seq).unwrap().asked.clone()
    }

    #[test]
    fn a_claude_question_is_typed_into_once_and_a_second_answer_is_refused() {
        let (mut pane, seq) = pane(Origin::Claude);
        assert_eq!(answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(typed(&mut pane).len(), 5);
        let again = answer_question(&mut pane, seq, Reply::Answered(answered()), 101.0);
        assert_eq!(again, Some(ALREADY_ANSWERED));
        assert!(typed(&mut pane).is_empty(), "the second answer typed nothing");
    }

    #[test]
    fn menu_keys_are_dropped_when_the_menu_left_the_screen_before_the_first_press() {
        let (mut gone, seq) = pane(Origin::Claude);
        answer_question(&mut gone, seq, Reply::Answered(answered()), 100.0);
        gone.body = crate::pane::Body::Shell(Fake(vec!["\u{276f} ".into()]));
        drop_keys_for_a_gone_menu(&mut gone, 100.0);
        assert!(typed(&mut gone).is_empty(), "no digit lands in the empty input box");

        let (mut open, seq) = pane(Origin::Claude);
        answer_question(&mut open, seq, Reply::Answered(answered()), 100.0);
        drop_keys_for_a_gone_menu(&mut open, 100.0);
        assert_eq!(steps_only(typed(&mut open)), keys(&[b"2", b"1", b"2", b"\x1b[C", b"1"]));
    }

    #[test]
    fn claude_gets_each_key_press_a_gap_apart_and_the_row_waits_for_its_result() {
        let (mut pane, seq) = pane(Origin::Claude);
        answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0);
        let typed = typed(&mut pane);
        assert_eq!(steps_only(typed.clone()), keys(&[b"2", b"1", b"2", b"\x1b[C", b"1"]));
        let times: Vec<f64> = typed.iter().map(|(at, _)| (at * 10.0).round() / 10.0).collect();
        assert_eq!(times, [0.0, 0.3, 0.6, 0.9, 1.2]);
        assert!(matches!(asked_of(&pane, seq), Asked::Sent(pairs) if pairs[0].1 == "Run"));
    }

    #[test]
    fn a_claude_answer_the_menu_cannot_take_closes_the_menu_and_is_typed_as_a_message() {
        let (mut pane, seq) = pane(Origin::Claude);
        let nothing_ticked = vec![answered().remove(0), Given::default()];
        answer_question(&mut pane, seq, Reply::Answered(nothing_ticked), 100.0);
        let steps = steps_only(typed(&mut pane));
        assert_eq!(steps[0], Step::Keys(b"\x1b".to_vec()));
        assert!(
            matches!(&steps[1], Step::Paste(text) if text.starts_with("My answers to your earlier questions"))
        );
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn skipping_a_claude_menu_escapes_then_says_so() {
        let (mut pane, seq) = pane(Origin::Claude);
        answer_question(&mut pane, seq, Reply::Skipped, 100.0);
        let typed = typed(&mut pane);
        assert_eq!(typed[0], (0.0, Step::Keys(b"\x1b".to_vec())));
        assert_eq!(typed[1].1, Step::Paste(question_words::SKIP_REPLY.into()));
        assert!(typed[1].0 >= MENU_CLOSE_S - 0.001);
        assert_eq!(typed.len(), 2);
        assert_eq!(asked_of(&pane, seq), Asked::Declined);
    }

    #[test]
    fn a_claude_question_on_screen_while_away_is_closed_and_told_to_decide_once() {
        let (mut pane, seq) = pane(Origin::Claude);
        assert!(answer_while_away(&mut pane, 100.0));
        let typed = typed(&mut pane);
        assert_eq!(typed[0], (0.0, Step::Keys(b"\x1b".to_vec())));
        assert_eq!(typed[1].1, Step::Paste(question::AWAY_TEXT.into()));
        assert_eq!(typed.len(), 2);
        assert_eq!(asked_of(&pane, seq), Asked::Declined);
        assert!(!answer_while_away(&mut pane, 101.0), "never twice");
        assert!(typed_nothing(&mut pane));
    }

    fn typed_nothing(pane: &mut Pane<Fake>) -> bool {
        typed(pane).is_empty()
    }

    #[test]
    fn nothing_is_typed_while_away_when_the_menu_is_not_on_screen() {
        let screens: [&[&str]; 2] = [
            &["User answered Claude's questions:", "Where? -> Run"],
            &["compiling", "still working"],
        ];
        for rows in screens {
            let (mut pane, seq) = pane(Origin::Claude);
            with_screen(&mut pane, rows);
            assert!(!answer_while_away(&mut pane, 100.0), "{rows:?}");
            assert!(typed_nothing(&mut pane), "{rows:?}");
            assert_eq!(asked_of(&pane, seq), Asked::Pending, "{rows:?}");
        }
    }

    #[test]
    fn a_question_the_agent_holds_through_ask_user_is_not_touched_by_the_away_sweep() {
        let (sender, receiver) = channel();
        let (mut pane, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        assert!(!answer_while_away(&mut pane, 100.0));
        assert!(receiver.try_recv().is_err());
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
    }

    #[test]
    fn a_held_ask_user_call_gets_the_answer_through_its_channel_and_nothing_is_typed() {
        let (sender, receiver) = channel();
        let (mut pane, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0);
        assert_eq!(receiver.recv().unwrap(), Reply::Answered(answered()));
        assert_eq!(typed(&mut pane), Vec::new());
        assert!(matches!(asked_of(&pane, seq), Asked::Answered(_)));
    }

    #[test]
    fn a_late_answer_to_an_ask_user_call_that_ended_is_typed_as_a_message() {
        let (sender, receiver) = channel();
        drop(receiver);
        let (mut pane, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0);
        let steps = steps_only(typed(&mut pane));
        let Step::Paste(text) = &steps[0] else { panic!("{steps:?}") };
        assert!(text.contains("Q: Where?\nA: Run"), "{text}");
        assert_eq!(steps.len(), 1);
        assert!(matches!(asked_of(&pane, seq), Asked::Answered(_)));
    }

    #[test]
    fn skipping_a_held_call_tells_it_and_a_dead_one_gets_a_typed_skip() {
        let (sender, receiver) = channel();
        let (mut live, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut live, seq, Reply::Skipped, 100.0);
        assert_eq!(receiver.recv().unwrap(), Reply::Skipped);
        assert_eq!(typed(&mut live), Vec::new());
        let (sender, receiver) = channel();
        drop(receiver);
        let (mut dead, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut dead, seq, Reply::Skipped, 100.0);
        assert_eq!(steps_only(typed(&mut dead)), [Step::Paste(question_words::SKIP_REPLY.into())]);
        assert_eq!(asked_of(&dead, seq), Asked::Declined);
    }

    #[test]
    fn a_call_that_ended_unanswered_leaves_no_question_and_no_asking() {
        let (sender, _keep) = channel();
        let held = AskReply::new(sender);
        let (mut pane, seq) = pane(Origin::Tidewatch(held.clone()));
        let agent = pane.agent.as_mut().unwrap();
        agent.run.set_asking(Some("Which?".into()));
        close_ended_asks(agent);
        assert_eq!(asked_of(&pane, seq), Asked::Pending, "the call still waits");
        let agent = pane.agent.as_mut().unwrap();
        assert!(agent.run.is_asking());
        held.end_mark().mark();
        close_ended_asks(agent);
        assert!(!agent.run.is_asking());
        assert_eq!(asked_of(&pane, seq), Asked::Ended);
    }

    fn ask(pane: &mut Pane<Fake>, labels: &[&str]) -> std::sync::mpsc::Receiver<Reply> {
        let (sender, receiver) = channel();
        let question = question::Question {
            text: format!("Pick one of {labels:?}?"),
            header: Some(labels[0].to_owned()),
            decision: None,
            select: Select::Single,
            options: labels.iter().map(|label| QuestionOption::new(*label)).collect(),
        };
        pane.agent.as_mut().unwrap().reader.rows.push_ask(vec![question], AskReply::new(sender));
        receiver
    }

    #[test]
    fn go_with_picks_answers_the_rows_that_have_one_and_names_the_others() {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.reader.rows.push_all(Vec::new());
        let mut pane = Pane {
            body: crate::pane::Body::Shell(Fake::default()),
            worktree: None,
            agent: Some(agent),
        };
        let first = ask(&mut pane, &["Stage (Recommended)", "Run"]);
        let open = ask(&mut pane, &["Fast", "Slow"]);
        let last = ask(&mut pane, &["Unit", "Lints (Recommended)"]);
        let toast = go_with_picks(&mut pane, 100.0).unwrap();
        assert_eq!(
            first.recv().unwrap(),
            Reply::Answered(vec![Given { picked: vec![0], other: None }])
        );
        assert_eq!(
            last.recv().unwrap(),
            Reply::Answered(vec![Given { picked: vec![1], other: None }])
        );
        assert!(open.try_recv().is_err());
        assert_eq!(toast, "Went with the picks for 2: Stage, Lints. Still open: Fast.");
        let rows = &pane.agent.as_ref().unwrap().reader.rows;
        assert_eq!(rows.pending_questions().len(), 1);
    }

    #[test]
    fn go_with_picks_when_no_question_has_one_answers_nothing_and_names_them() {
        let (mut pane, seq) = pane(Origin::Claude);
        let toast = go_with_picks(&mut pane, 100.0);
        assert_eq!(
            toast.as_deref(),
            Some("No waiting question has a pick. Still open: Where?, Which?.")
        );
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
        assert_eq!(typed(&mut pane), Vec::new());
    }

    #[test]
    fn answering_a_row_that_is_gone_types_nothing() {
        let (mut pane, seq) = pane(Origin::Claude);
        answer_question(&mut pane, seq + 50, Reply::Skipped, 100.0);
        assert_eq!(typed(&mut pane), Vec::new());
    }

    fn ask_with_recommended(pane: &mut Pane<Fake>) -> (u64, std::sync::mpsc::Receiver<Reply>) {
        let (sender, receiver) = channel();
        let row = QuestionRow {
            questions: vec![question::Question {
                text: "Which?".into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![
                    QuestionOption::new("Stage"),
                    QuestionOption::new("Run (Recommended)"),
                ],
            }],
            asked: Asked::Pending,
            origin: Origin::Tidewatch(AskReply::new(sender)),
        };
        let seq = pane.agent.as_mut().unwrap().reader.rows.push_question_row(row);
        (seq, receiver)
    }

    fn pane_without_questions() -> Pane<Fake> {
        let agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        Pane { body: crate::pane::Body::Shell(Fake::default()), worktree: None, agent: Some(agent) }
    }

    #[test]
    fn a_choice_picked_outside_the_reader_goes_to_the_one_open_question() {
        let run = Reply::Answered(vec![Given { picked: vec![1], other: None }]);
        let mut pane = pane_without_questions();
        let (seq, receiver) = ask_with_recommended(&mut pane);
        assert_eq!(answer_open(&mut pane, run.clone(), 5.0), Opened::Answered);
        assert_eq!(receiver.recv().unwrap(), run);
        assert!(matches!(asked_of(&pane, seq), Asked::Answered(_)));
    }

    #[test]
    fn a_choice_picked_outside_the_reader_is_left_to_the_ledger_when_no_question_is_open() {
        let mut none = pane_without_questions();
        let skip = Reply::Skipped;
        assert_eq!(answer_open(&mut none, skip, 5.0), Opened::NotOpen);
    }

    #[test]
    fn the_chat_button_ends_the_choice_along_each_route() {
        let text = "We'll just test live.".to_owned();
        let (mut menu, seq) = pane(Origin::Claude);
        assert_eq!(answer_question(&mut menu, seq, Reply::Chat(text.clone()), 100.0), None);
        let typed_menu = typed(&mut menu);
        assert_eq!(typed_menu[0], (0.0, Step::Keys(b"\x1b".to_vec())));
        assert_eq!(typed_menu[1].1, Step::Paste(text.clone()));
        assert_eq!(typed_menu.len(), 2);
        assert!(matches!(asked_of(&menu, seq), Asked::Answered(_)));

        let (sender, receiver) = channel();
        let (mut held, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        assert_eq!(answer_question(&mut held, seq, Reply::Chat(text.clone()), 100.0), None);
        assert_eq!(receiver.recv().unwrap(), Reply::Chat(text.clone()));
        assert_eq!(typed(&mut held), Vec::new());
        assert!(matches!(asked_of(&held, seq), Asked::Answered(_)));

        let (sender, receiver) = channel();
        drop(receiver);
        let (mut dead, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut dead, seq, Reply::Chat(text.clone()), 100.0);
        assert_eq!(steps_only(typed(&mut dead)), [Step::Paste(text)]);
    }

    #[test]
    fn the_chat_button_with_no_words_only_closes_the_menu_and_types_nothing() {
        let (mut menu, seq) = pane(Origin::Claude);
        assert_eq!(answer_question(&mut menu, seq, Reply::Chat(String::new()), 100.0), None);
        assert_eq!(steps_only(typed(&mut menu)), [Step::Keys(b"\x1b".to_vec())]);
        assert!(matches!(asked_of(&menu, seq), Asked::Answered(_)));

        let (sender, receiver) = channel();
        let (mut held, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        assert_eq!(answer_question(&mut held, seq, Reply::Chat(String::new()), 100.0), None);
        assert_eq!(
            receiver.recv().unwrap(),
            Reply::Chat(tidewatch_core::question::CHAT_INSTEAD_TEXT.to_owned())
        );
        assert_eq!(typed(&mut held), Vec::new());

        let (sender, receiver) = channel();
        drop(receiver);
        let (mut dead, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        answer_question(&mut dead, seq, Reply::Chat(String::new()), 100.0);
        assert_eq!(typed(&mut dead), Vec::new(), "a closed call types nothing either");
    }

    #[test]
    fn a_chat_is_refused_by_a_claude_menu_the_screen_shows_is_gone() {
        let (mut pane, seq) = pane(Origin::Claude);
        with_screen(&mut pane, &["> ", "Where? is what I asked"]);
        let refused = answer_question(&mut pane, seq, Reply::Chat(String::new()), 100.0);
        assert_eq!(refused, Some(MENU_GONE));
        assert_eq!(typed(&mut pane), Vec::new());
    }

    #[test]
    fn words_a_question_card_refuses_go_back_in_the_box() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::NeedsYou(Reason::Question));
        let (mut asked, seq) = pane(Origin::Claude);
        let agent = tabs.agent_mut(id).unwrap();
        agent.reader.rows = std::mem::take(&mut asked.agent.as_mut().unwrap().reader.rows);
        let term = pty_running("printf '%s\\n' '> ' 'Where?'; sleep 20");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !ShowsScreen::rows(&term).iter().any(|row| row.contains("Where?")) {
            assert!(std::time::Instant::now() < deadline, "the screen never drew");
            std::thread::sleep(Duration::from_millis(10));
        }
        show_screen(&mut tabs, id, term);
        let words = Reply::Chat("which one is cheaper?".into());
        let chat = vec![Action::Ask(seq, words)];
        let said = apply(chat, &mut tabs, id, &mut flow, &Context::default(), 10.0);
        assert_eq!(said.as_deref(), Some(MENU_GONE));
        assert_eq!(tabs.agent_mut(id).unwrap().reader.view.reply, "which one is cheaper?");
    }

    #[test]
    fn an_answer_to_the_reports_question_that_cannot_go_is_not_sent_and_keeps_the_words() {
        let composed = "About your question: go with Run? which one is cheaper?";
        let words = "which one is cheaper?";
        let cases = [
            (AgentStatus::Stopped, 0, "Resume first"),
            (AgentStatus::Failed("x".into()), 0, Blocked::Failed.hint()),
            (AgentStatus::NeedsYou(Reason::Permission), 0, reader_view::REPLY_BLOCKED),
            (AgentStatus::Working, crate::send_line::MAX_HELD, ANSWER_LINE_FULL),
        ];
        for (status, waiting, why) in cases {
            for typed in [Some(words), None] {
                let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
                for n in 0..waiting {
                    say(&mut tabs, &mut flow, id, &format!("m{n}"), 1.0);
                }
                set_status(&mut tabs, id, status.clone());
                let ctx = Context::default();
                let sent = send_answer(&mut tabs, &mut flow, id, (composed, typed), (&ctx, 2.0));
                assert_eq!(sent, Err(why), "{status:?}");
                assert_eq!(held(&mut tabs, id).len(), waiting, "{status:?}");
                let box_holds = &tabs.agent_mut(id).unwrap().reader.view.reply;
                assert_eq!(box_holds, typed.unwrap_or_default(), "{status:?}");
            }
        }
    }

    #[test]
    fn an_answer_to_the_reports_question_that_waits_in_line_counts_as_sent() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        let ctx = Context::default();
        let sent = send_answer(&mut tabs, &mut flow, id, ("Run it", Some("Run it")), (&ctx, 2.0));
        assert_eq!(sent, Ok(None));
        assert_eq!(held(&mut tabs, id), ["Run it"]);
        assert_eq!(tabs.agent_mut(id).unwrap().reader.view.reply, "");
    }

    fn with_screen(pane: &mut Pane<Fake>, rows: &[&str]) {
        pane.body =
            crate::pane::Body::Shell(Fake(rows.iter().map(|row| (*row).to_owned()).collect()));
    }

    #[test]
    fn nothing_is_typed_into_a_claude_menu_the_screen_shows_is_gone() {
        let gone: [(&str, &[&str]); 2] = [
            ("the answer echo", &["User answered Claude's questions:", "Where? -> Run"]),
            ("the input box", &["> ", "Where? is what I asked"]),
        ];
        let replies = [
            ("answers the menu takes by keys", Reply::Answered(answered())),
            (
                "answers it cannot take by keys",
                Reply::Answered(vec![answered().remove(0), Given::default()]),
            ),
            ("a skip", Reply::Skipped),
        ];
        for (screen, rows) in gone {
            for (what, reply) in &replies {
                let (mut pane, seq) = pane(Origin::Claude);
                with_screen(&mut pane, rows);
                let refused = answer_question(&mut pane, seq, reply.clone(), 100.0);
                assert_eq!(refused, Some(MENU_GONE), "{what} on {screen}");
                assert_eq!(typed(&mut pane), Vec::new(), "{what} on {screen}");
                assert_eq!(asked_of(&pane, seq), Asked::Pending, "{what} on {screen}");
            }
        }
    }

    #[test]
    fn an_empty_or_blank_screen_is_no_proof_and_the_answer_is_typed() {
        for rows in [&[][..], &["", "  "][..]] {
            let (mut pane, seq) = pane(Origin::Claude);
            with_screen(&mut pane, rows);
            assert_eq!(answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0), None);
            assert_eq!(typed(&mut pane).len(), 5, "{rows:?}");
        }
    }

    #[test]
    fn a_claude_menu_that_is_on_the_terminal_is_answered_and_nothing_is_refused() {
        let (mut pane, seq) = pane(Origin::Claude);
        assert_eq!(answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(typed(&mut pane).len(), 5);
    }

    #[test]
    fn a_held_ask_user_call_needs_no_menu_on_the_terminal() {
        let (sender, receiver) = channel();
        let (mut pane, seq) = pane(Origin::Tidewatch(AskReply::new(sender)));
        with_screen(&mut pane, &[]);
        assert_eq!(answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(receiver.recv().unwrap(), Reply::Answered(answered()));
    }

    #[test]
    fn go_with_picks_says_when_a_claude_menu_was_gone_and_types_nothing_into_it() {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.reader.rows.push_all(Vec::new());
        let row = QuestionRow {
            questions: vec![question::Question {
                text: "Where?".into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![
                    QuestionOption::new("Stage (Recommended)"),
                    QuestionOption::new("Run"),
                ],
            }],
            asked: Asked::Pending,
            origin: Origin::Claude,
        };
        let seq = agent.reader.rows.push_question_row(row);
        let mut pane = Pane {
            body: crate::pane::Body::Shell(Fake(vec!["> ".into()])),
            worktree: None,
            agent: Some(agent),
        };
        let toast = go_with_picks(&mut pane, 100.0).unwrap();
        assert_eq!(toast, format!("Went with the picks for 1: Stage. {MENU_GONE}"));
        assert_eq!(typed(&mut pane), Vec::new());
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
    }

    fn idle_pty() -> PtyTerm {
        pty_running("sleep 20")
    }

    fn pty_running(script: &str) -> PtyTerm {
        use std::collections::BTreeMap;
        use stdusk_core::repaint::Repaint;
        use stdusk_core::shell::ShellProfile;
        use stdusk_core::terminal::SpawnOpts;
        let opts = SpawnOpts {
            detect_progress: false,
            shell_integration: false,
            autosuggestions: false,
            scrollback_lines: 100,
            word_separators: " ".into(),
            bold_bright: false,
            agent_tracking: None,
            cwd: None,
            profile: Some(ShellProfile {
                shell: Some("/bin/sh".into()),
                args: vec!["-c".into(), script.into()],
                cwd: None,
                env: BTreeMap::new(),
            }),
        };
        PtyTerm::spawn(75, 25, Repaint::none(), &opts)
    }

    #[test]
    fn a_message_typed_for_an_answer_gets_its_enter_from_the_enter_queue_after_the_quiet_wait() {
        let mut tabs = Tabs::new(Pane::creating());
        let agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        let pane = Pane { body: Body::Shell(idle_pty()), worktree: None, agent: Some(agent) };
        let id = tabs.push("agent".into(), pane);
        let mut flow = Flow::new(tidewatch_core::tools::Tools::default());
        let ctx = Context::default();
        let (sender, receiver) = channel();
        drop(receiver);
        let row = QuestionRow {
            questions: questions(),
            asked: Asked::Pending,
            origin: Origin::Tidewatch(AskReply::new(sender)),
        };
        let found = tabs.get_mut(id).unwrap();
        let seq = found.pane.agent.as_mut().unwrap().reader.rows.push_question_row(row);
        answer_question(&mut found.pane, seq, Reply::Answered(answered()), 10.0);
        drain(&mut tabs, &mut flow, &ctx, 10.0);
        let busy = |_: u64| Some(1);
        assert_eq!(flow.due_enters(10.0, busy), Vec::<u64>::new());
        assert_eq!(flow.due_enters(10.0 + ENTER_DELAY_SECS, busy), Vec::<u64>::new());
        let settled = 10.0 + ENTER_DELAY_SECS + crate::note_send::ENTER_QUIET_SECS + 0.01;
        assert_eq!(flow.due_enters(settled, busy), [id]);
    }

    #[test]
    fn a_question_on_a_tab_that_runs_on_its_own_waits_for_the_owner_however_long_it_takes() {
        use tidewatch_core::agents::Level;
        for level in [Level::Yolo, Level::Edits] {
            let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
            let agent = tabs.agent_mut(id).unwrap();
            agent.launched = Some(crate::pane::Launched {
                model: None,
                effort: None,
                level,
                session_id: None,
                dir: None,
                account: None,
            });
            let (sender, receiver) = channel();
            let row = QuestionRow {
                questions: questions(),
                asked: Asked::Pending,
                origin: Origin::Tidewatch(AskReply::new(sender)),
            };
            let seq = agent.reader.rows.push_question_row(row);
            let ctx = Context::default();
            for at in [0.0, 299.0, 300.0, 3_600.0, 400_000.0] {
                drain(&mut tabs, &mut flow, &ctx, at);
            }
            assert!(receiver.try_recv().is_err(), "{level:?}");
            let agent = tabs.agent_mut(id).unwrap();
            assert_eq!(
                agent.reader.rows.question_of(seq).map(|row| row.asked.clone()),
                Some(Asked::Pending)
            );
            assert_eq!(agent.reader.rows.pending_question().map(|row| row.seq), Some(seq));
            assert_eq!(queued(&mut tabs, id), 0, "{level:?}");
        }
    }

    fn agent_in(status: AgentStatus) -> (Tabs<Pane<PtyTerm>>, u64, Flow) {
        agent_of("claude", status)
    }

    fn agent_of(cli: &str, status: AgentStatus) -> (Tabs<Pane<PtyTerm>>, u64, Flow) {
        let mut tabs = Tabs::new(Pane::creating());
        let mut run = AgentRun::setting_up(cli.into(), 0.0);
        run.set_status(status);
        let agent = AgentTab::new("Builder".into(), run);
        let pane = Pane { body: Body::Shell(idle_pty()), worktree: None, agent: Some(agent) };
        let id = tabs.push("agent".into(), pane);
        (tabs, id, Flow::new(tidewatch_core::tools::Tools::default()))
    }

    fn claude_box(draft: &str, want: Screen) -> PtyTerm {
        let rule = "\u{2500}".repeat(40);
        let term = pty_running(&format!(
            "printf '%s\\n' 'Working...' '{rule}' '\u{276f} {draft}' '{rule}'; sleep 20"
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while crate::prompt_ghost::screen_of(&term.grid_snapshot()) != want {
            assert!(std::time::Instant::now() < deadline, "the box never reached {want:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        term
    }

    fn show_screen(tabs: &mut Tabs<Pane<PtyTerm>>, id: u64, term: PtyTerm) {
        tabs.get_mut(id).unwrap().pane.body = Body::Shell(term);
    }

    fn set_status(tabs: &mut Tabs<Pane<PtyTerm>>, id: u64, status: AgentStatus) {
        tabs.agent_mut(id).unwrap().run.set_status(status);
    }

    fn held(tabs: &mut Tabs<Pane<PtyTerm>>, id: u64) -> Vec<String> {
        let agent = tabs.agent_mut(id).unwrap();
        agent.reader.view.line.items().iter().map(|held| held.text.clone()).collect()
    }

    fn queued(tabs: &mut Tabs<Pane<PtyTerm>>, id: u64) -> usize {
        tabs.agent_mut(id).unwrap().reader.rows.queued_len()
    }

    fn say(
        tabs: &mut Tabs<Pane<PtyTerm>>,
        flow: &mut Flow,
        id: u64,
        text: &str,
        now: f64,
    ) -> Option<String> {
        apply(vec![Action::Reply(text.into())], tabs, id, flow, &Context::default(), now)
    }

    fn release(tabs: &mut Tabs<Pane<PtyTerm>>, flow: &mut Flow, now: f64) -> Vec<String> {
        release_lines(tabs, flow, &Context::default(), now)
    }

    fn two_agents(
        first: AgentStatus,
        second: AgentStatus,
    ) -> (Tabs<Pane<PtyTerm>>, [u64; 2], Flow) {
        let (mut tabs, one, flow) = agent_in(first);
        let mut run = AgentRun::setting_up("claude".into(), 0.0);
        run.set_status(second);
        let agent = AgentTab::new("Builder".into(), run);
        let pane = Pane { body: Body::Shell(idle_pty()), worktree: None, agent: Some(agent) };
        let two = tabs.push("agent".into(), pane);
        (tabs, [one, two], flow)
    }

    fn records_of(tabs: &mut Tabs<Pane<PtyTerm>>, id: u64) -> Vec<Record> {
        tabs.agent_mut(id).unwrap().reader.rows.sent_records().to_vec()
    }

    const PICTURED: &str = "match this /tmp/tw/pastes/shot.png and rebase";

    #[test]
    fn a_click_in_the_other_chat_side_by_side_fires_at_once_and_keeps_its_scroll() {
        use crate::bubble_toolbar::{Placed, Tool, placed_id, tool_id};
        use tidewatch_core::transcript::{Entry, Role};
        let (mut tabs, [left, right], _) = two_agents(AgentStatus::Done, AgentStatus::Done);
        for (tab, who) in [(left, "left"), (right, "right")] {
            let rows = &mut tabs.agent_mut(tab).unwrap().reader.rows;
            for n in 0..20 {
                for (role, text) in [(Role::User, "asks"), (Role::Assistant, "answers")] {
                    rows.push(Entry {
                        role,
                        text: format!("{who} {text} {n}"),
                        tool: None,
                        ts: None,
                        images: Vec::new(),
                        end_turn: false,
                    });
                }
            }
        }
        let ctx = crate::fonts::test_context();
        let mut active = left;
        let frame = |tabs: &mut Tabs<Pane<PtyTerm>>, active: u64, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 700.0))),
                events,
                focused: true,
                ..egui::RawInput::default()
            };
            let mut asked = Vec::new();
            let out = ctx.run_ui(raw, |ui| {
                let mut columns = [(left, 0_u8), (right, 1)];
                columns.sort_by_key(|(tab, _)| *tab == active);
                for (tab, place) in columns {
                    let at = pos2(f32::from(place) * 700.0, 0.0);
                    let area = Rect::from_min_size(at, vec2(690.0, 700.0));
                    let pane = &mut tabs.get_mut(tab).unwrap().pane;
                    let leads = tab == active;
                    let seated = Seated {
                        seat: reader_view::Seat::Beside { place, active: leads },
                        move_on: None,
                        keys_free: leads,
                    };
                    let mut chat = |ui: &mut Ui| {
                        let mut dev = DevReader::default();
                        asked.extend(draw(
                            ui,
                            area,
                            tab,
                            pane,
                            &mut dev,
                            1.0,
                            None,
                            None,
                            None,
                            None,
                            &[],
                            None,
                            seated,
                        ));
                    };
                    if leads {
                        chat(ui);
                    } else {
                        ui.push_id(("chat-column", place), chat);
                    }
                }
            });
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                crate::test_support::painted_text_rects(&clipped.shape, &mut texts);
            }
            (asked, texts)
        };
        let shown = |texts: &[(String, Rect)], want: &str| {
            texts.iter().find(|(text, _)| text == want).map(|(_, rect)| *rect)
        };
        for _ in 0..4 {
            frame(&mut tabs, active, vec![]);
        }
        tabs.agent_mut(right).unwrap().reader.view.scroll_up_by(400.0);
        let mut texts = Vec::new();
        for _ in 0..30 {
            texts = frame(&mut tabs, active, vec![]).1;
        }
        let (n, at) = (0..20)
            .filter_map(|n| Some((n, shown(&texts, &format!("right asks {n}"))?)))
            .find(|(_, rect)| rect.top() > 100.0 && rect.bottom() < 450.0)
            .expect("a message of the scrolled chat on screen");
        frame(&mut tabs, active, vec![egui::Event::PointerMoved(at.center())]);
        frame(&mut tabs, active, vec![]);
        let rows = &tabs.agent_mut(right).unwrap().reader.rows;
        let text = format!("right asks {n}");
        let seq = rows.stamped().find(|(row, _)| row.text == text).unwrap().0.seq;
        let placed = ctx.data(|data| data.get_temp::<Placed>(placed_id(seq))).expect("a toolbar");
        let tool = ctx.read_response(tool_id(placed.id, Tool::SendAgain)).unwrap().rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos: tool,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut tabs, active, vec![egui::Event::PointerMoved(tool)]);
        let mut asked = frame(&mut tabs, active, vec![button(true)]).0;
        active = right;
        asked.extend(frame(&mut tabs, active, vec![]).0);
        let (released, texts) = frame(&mut tabs, active, vec![button(false)]);
        asked.extend(released);
        assert_eq!(asked, [Action::SendAgain { text, forget: None }]);
        assert_eq!(shown(&texts, &format!("right asks {n}")), Some(at), "the chat did not jump");
    }

    #[test]
    fn a_broadcast_goes_through_each_ticked_tabs_reply_path_with_the_same_text() {
        let (mut tabs, [idle, busy], mut flow) =
            two_agents(AgentStatus::Done, AgentStatus::Working);
        let ctx = Context::default();
        let went = reply_all(&mut tabs, &mut flow, &[idle, busy], PICTURED, (&ctx, 1.0));
        assert_eq!(went, Went { typed: 1, held: 1 });
        assert_eq!(queued(&mut tabs, idle), 1, "an idle tab is typed into at once");
        assert_eq!(held(&mut tabs, idle), Vec::<String>::new());
        assert_eq!(held(&mut tabs, busy), [PICTURED], "a busy tab waits for its turn to end");
        assert_eq!(queued(&mut tabs, busy), 0, "nothing was pasted into it yet");
        assert!(flow.enter_pending(idle));
        assert!(!flow.enter_pending(busy));
    }

    #[test]
    fn a_broadcast_copy_stops_reading_queued_once_the_transcript_has_it() {
        use tidewatch_core::transcript::{Entry, Role};
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        reply_all(&mut tabs, &mut flow, &[id], "resume", (&Context::default(), 1.0));
        assert_eq!(queued(&mut tabs, id), 1);
        tabs.agent_mut(id).unwrap().reader.rows.push(Entry {
            role: Role::User,
            text: "resume".into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        assert_eq!(queued(&mut tabs, id), 0);
    }

    #[test]
    fn a_broadcast_leaves_a_tab_that_was_not_ticked_alone() {
        let (mut tabs, [first, second], mut flow) =
            two_agents(AgentStatus::Done, AgentStatus::Done);
        let ctx = Context::default();
        assert_eq!(reply_all(&mut tabs, &mut flow, &[first], "go", (&ctx, 1.0)).typed, 1);
        assert_eq!(queued(&mut tabs, second), 0);
        assert_eq!(records_of(&mut tabs, second), []);
        assert_eq!(flow.outbox.spoke(second), 0);
        assert_eq!(flow.outbox.spoke(first), 1, "the owner wrote, so the auto budget resets");
    }

    #[test]
    fn each_copy_is_recorded_as_sent_to_all_in_the_owners_voice() {
        let (mut tabs, [idle, busy], mut flow) =
            two_agents(AgentStatus::Done, AgentStatus::Working);
        let ctx = Context::default();
        reply_all(&mut tabs, &mut flow, &[idle, busy], PICTURED, (&ctx, 1.0));
        for id in [idle, busy] {
            let records = records_of(&mut tabs, id);
            assert_eq!(records.len(), 1);
            let record = &records[0];
            assert_eq!(
                (record.reason, record.text.as_str(), record.hand, record.typed),
                (sent::Reason::Broadcast, PICTURED, true, true)
            );
            assert_eq!(record.footer(), "Because you sent it to all your agents at once");
            assert!(!record.quiet());
            assert_eq!(record.switch(), None);
        }
    }

    #[test]
    fn a_tab_with_a_full_line_gets_its_copy_back_and_is_not_counted_or_recorded() {
        let (mut tabs, [full, open], mut flow) =
            two_agents(AgentStatus::Working, AgentStatus::Working);
        for n in 0..crate::send_line::MAX_HELD {
            say(&mut tabs, &mut flow, full, &format!("m{n}"), 1.0);
        }
        let ctx = Context::default();
        let went = reply_all(&mut tabs, &mut flow, &[full, open], "one for all", (&ctx, 2.0));
        assert_eq!(went, Went { typed: 0, held: 1 });
        assert_eq!(tabs.agent_mut(full).unwrap().reader.view.reply, "one for all");
        assert_eq!(records_of(&mut tabs, full), []);
        assert_eq!(records_of(&mut tabs, open).len(), 1);
    }

    #[test]
    fn a_reply_to_a_working_agent_whose_box_is_not_free_is_held_and_typed_when_the_turn_ends() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        assert_eq!(say(&mut tabs, &mut flow, id, "also check the Android build", 1.0), None);
        assert_eq!(held(&mut tabs, id), ["also check the Android build"]);
        assert_eq!(queued(&mut tabs, id), 0, "the agent has not seen it, so it is not queued");
        assert_eq!(release(&mut tabs, &mut flow, 2.0), Vec::<String>::new());
        assert_eq!(held(&mut tabs, id), ["also check the Android build"]);
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 3.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
        let busy = |_: u64| Some(1);
        assert_eq!(flow.due_enters(3.0, busy), Vec::<u64>::new());
        assert_eq!(flow.due_enters(3.0 + ENTER_DELAY_SECS, busy), Vec::<u64>::new());
        let settled = 3.0 + ENTER_DELAY_SECS + crate::note_send::ENTER_QUIET_SECS + 0.01;
        assert_eq!(flow.due_enters(settled, busy), [id]);
    }

    #[test]
    fn a_reply_or_command_sent_while_a_prompt_shows_is_held_and_typed_once_the_prompt_is_gone() {
        for reason in [Reason::Permission, Reason::Question] {
            for text in ["also check the Android build", "/compact"] {
                let (mut tabs, id, mut flow) = agent_in(AgentStatus::NeedsYou(reason));
                tabs.agent_mut(id).unwrap().first_prompt = FirstPrompt::Sent;
                say(&mut tabs, &mut flow, id, text, 1.0);
                assert_eq!(held(&mut tabs, id), [text], "{reason:?}");
                release(&mut tabs, &mut flow, 2.0);
                assert_eq!(held(&mut tabs, id), [text], "{reason:?}: still up");
                set_status(&mut tabs, id, AgentStatus::Done);
                release(&mut tabs, &mut flow, 3.0);
                assert_eq!(held(&mut tabs, id), Vec::<String>::new(), "{reason:?}");
            }
        }
    }

    #[test]
    fn a_reply_to_a_working_claude_is_typed_at_once_while_its_input_box_is_free() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        assert_eq!(say(&mut tabs, &mut flow, id, "also check the Android build", 1.0), None);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1, "it shows as queued until the transcript has it");
        assert!(flow.enter_pending(id), "the paste gets its Enter");
        let busy = |_: u64| Some(1);
        let settled = 1.0 + ENTER_DELAY_SECS + crate::note_send::ENTER_QUIET_SECS + 0.01;
        assert_eq!(flow.due_enters(settled, busy).len(), 0);
        assert_eq!(flow.due_enters(settled + 3.0, busy), [id]);
    }

    #[test]
    fn a_reply_to_a_working_claude_waits_while_its_box_holds_a_draft_or_a_dialog() {
        for screen in [Screen::Typed, Screen::NoBox] {
            let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
            let term = match screen {
                Screen::NoBox => idle_pty(),
                _ => claude_box("half a thought", screen),
            };
            show_screen(&mut tabs, id, term);
            say(&mut tabs, &mut flow, id, "also check the Android build", 1.0);
            assert_eq!(held(&mut tabs, id), ["also check the Android build"], "{screen:?}");
            assert_eq!(queued(&mut tabs, id), 0, "{screen:?}");
            assert!(!flow.enter_pending(id), "{screen:?}");
        }
    }

    #[test]
    fn a_held_reply_on_a_working_claude_is_typed_once_the_box_is_free_without_waiting_for_done() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("half a thought", Screen::Typed));
        say(&mut tabs, &mut flow, id, "also check the Android build", 1.0);
        assert_eq!(release(&mut tabs, &mut flow, 2.0), Vec::<String>::new());
        assert_eq!(held(&mut tabs, id), ["also check the Android build"]);
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        release(&mut tabs, &mut flow, 3.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
        assert_eq!(*tabs.agent_mut(id).unwrap().run.status(), AgentStatus::Working);
        assert!(flow.enter_pending(id));
    }

    #[test]
    fn a_message_to_a_claude_that_starts_again_waits_for_its_input_box_or_half_a_minute() {
        for (box_shows, at) in [(true, 3.0), (false, 31.5)] {
            let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
            show_screen(&mut tabs, id, idle_pty());
            tabs.agent_mut(id).unwrap().run.waits_for_its_box(1.0);
            say(&mut tabs, &mut flow, id, "go on", 1.5);
            release(&mut tabs, &mut flow, 2.0);
            assert_eq!(held(&mut tabs, id), ["go on"]);
            if box_shows {
                show_screen(&mut tabs, id, claude_box("", Screen::Free));
            }
            release(&mut tabs, &mut flow, at);
            assert_eq!(held(&mut tabs, id), Vec::<String>::new(), "box {box_shows}");
            assert!(flow.enter_pending(id));
        }
    }

    #[test]
    fn a_second_mid_turn_reply_waits_until_the_first_has_its_enter() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        say(&mut tabs, &mut flow, id, "one", 1.0);
        say(&mut tabs, &mut flow, id, "two", 1.1);
        assert_eq!(held(&mut tabs, id), ["two"]);
        assert_eq!(queued(&mut tabs, id), 1);
        flow.due_enters(10.0, |_| None);
        assert!(!flow.enter_pending(id));
        release(&mut tabs, &mut flow, 10.1);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 2);
    }

    #[test]
    fn a_reply_typed_mid_turn_leaves_the_queue_when_the_transcript_shows_it() {
        use tidewatch_core::transcript::{Entry, Role};
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        say(&mut tabs, &mut flow, id, "also check the Android build", 1.0);
        assert_eq!(queued(&mut tabs, id), 1);
        tabs.agent_mut(id).unwrap().reader.rows.push(Entry {
            role: Role::User,
            text: "also check the Android build".into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        assert_eq!(queued(&mut tabs, id), 0);
    }

    #[test]
    fn a_reply_to_a_working_codex_is_held_for_the_turn_even_with_a_free_box() {
        let mut tabs = Tabs::new(Pane::creating());
        let mut run = AgentRun::setting_up("codex".into(), 0.0);
        run.set_status(AgentStatus::Working);
        let pane = Pane {
            body: Body::Shell(claude_box("", Screen::Free)),
            worktree: None,
            agent: Some(AgentTab::new("Builder".into(), run)),
        };
        let id = tabs.push("agent".into(), pane);
        let mut flow = Flow::new(tidewatch_core::tools::Tools::default());
        say(&mut tabs, &mut flow, id, "also check the Android build", 1.0);
        assert_eq!(held(&mut tabs, id), ["also check the Android build"]);
        release(&mut tabs, &mut flow, 2.0);
        assert_eq!(held(&mut tabs, id), ["also check the Android build"]);
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 3.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
    }

    #[test]
    fn a_reply_to_an_agent_that_is_done_is_typed_at_once() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        assert_eq!(say(&mut tabs, &mut flow, id, "next, the docs", 1.0), None);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
    }

    #[test]
    fn two_replies_in_a_row_never_merge_the_second_waits_for_the_agent_to_leave_done() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        say(&mut tabs, &mut flow, id, "one", 1.0);
        say(&mut tabs, &mut flow, id, "two", 1.5);
        assert_eq!(held(&mut tabs, id), ["two"]);
        assert_eq!(release(&mut tabs, &mut flow, 2.0), Vec::<String>::new());
        assert_eq!(held(&mut tabs, id), ["two"]);
        set_status(&mut tabs, id, AgentStatus::Working);
        release(&mut tabs, &mut flow, 3.0);
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 4.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 2);
    }

    #[test]
    fn the_line_keeps_its_order_and_types_one_message_per_idle_moment() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        for text in ["a", "b", "c"] {
            say(&mut tabs, &mut flow, id, text, 1.0);
        }
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 2.0);
        release(&mut tabs, &mut flow, 2.1);
        assert_eq!(held(&mut tabs, id), ["b", "c"]);
        assert_eq!(queued(&mut tabs, id), 1);
    }

    #[test]
    fn a_slash_command_runs_at_once_even_while_the_agent_works() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        say(&mut tabs, &mut flow, id, "/model opus", 1.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 0, "a command has no transcript line to wait for");
    }

    #[test]
    fn the_first_message_of_a_tab_goes_whatever_the_agent_reports() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::SettingUp);
        tabs.agent_mut(id).unwrap().first_prompt = FirstPrompt::Awaiting;
        assert_eq!(say(&mut tabs, &mut flow, id, "build the thing", 1.0), None);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(tabs.agent_mut(id).unwrap().first_prompt, FirstPrompt::Sent);
    }

    #[test]
    fn the_first_typed_message_names_the_tab_at_once_and_a_command_before_it_does_not() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::SettingUp);
        tabs.agent_mut(id).unwrap().first_prompt = FirstPrompt::Awaiting;
        let label = |tabs: &mut Tabs<Pane<PtyTerm>>| {
            crate::tab_title::label(tabs.agent_mut(id).as_deref(), "brave-otter")
        };
        say(&mut tabs, &mut flow, id, "/model opus", 1.0);
        assert_eq!(label(&mut tabs), "brave-otter");
        say(&mut tabs, &mut flow, id, "Fix the login redirect", 2.0);
        assert_eq!(label(&mut tabs), "fix-login-redirect");
        say(&mut tabs, &mut flow, id, "and the logout too", 3.0);
        assert_eq!(label(&mut tabs), "fix-login-redirect");
        tabs.agent_mut(id).unwrap().chosen_name = Some("login-work".into());
        assert_eq!(label(&mut tabs), "login-work");
    }

    #[test]
    fn a_reply_to_an_agent_that_is_not_running_is_kept_and_the_toast_says_why() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Stopped);
        let toast = say(&mut tabs, &mut flow, id, "are you there", 1.0);
        assert_eq!(toast.as_deref(), Some("Resume first"));
        assert_eq!(held(&mut tabs, id), ["are you there"]);
        release(&mut tabs, &mut flow, 2.0);
        assert_eq!(held(&mut tabs, id), ["are you there"], "nothing is typed into a shell");
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 3.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
    }

    #[test]
    fn a_full_line_hands_the_message_back_to_the_box_and_says_so() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        for n in 0..crate::send_line::MAX_HELD {
            say(&mut tabs, &mut flow, id, &format!("m{n}"), 1.0);
        }
        let toast = say(&mut tabs, &mut flow, id, "one too many", 2.0);
        assert_eq!(toast.as_deref(), Some(LINE_FULL_TOAST));
        let agent = tabs.agent_mut(id).unwrap();
        assert_eq!(agent.reader.view.line.len(), crate::send_line::MAX_HELD);
        assert_eq!(agent.reader.view.reply, "one too many");
    }

    #[test]
    fn a_message_being_edited_holds_the_line_until_it_is_saved_or_left() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        say(&mut tabs, &mut flow, id, "first", 1.0);
        say(&mut tabs, &mut flow, id, "second", 1.0);
        let first = tabs.agent_mut(id).unwrap().reader.view.line.items()[0].id;
        tabs.agent_mut(id).unwrap().reader.view.begin_edit_held(first);
        set_status(&mut tabs, id, AgentStatus::Done);
        release(&mut tabs, &mut flow, 2.0);
        assert_eq!(held(&mut tabs, id), ["first", "second"]);
        tabs.agent_mut(id).unwrap().reader.view.line.set_text(first, "first, edited");
        tabs.agent_mut(id)
            .unwrap()
            .reader
            .view
            .apply_held(crate::held_view::Out::Cancel, &mut Vec::new());
        release(&mut tabs, &mut flow, 3.0);
        assert_eq!(held(&mut tabs, id), ["second"]);
    }

    #[test]
    fn taking_a_queued_message_back_empties_claudes_queue_before_the_edit_can_go_out() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        let ctx = Context::default();
        let rows = &mut tabs.agent_mut(id).unwrap().reader.rows;
        for text in ["fix the typo", "and the docs"] {
            rows.track(text, now_ms(), None);
            rows.entered(now_ms());
            rows.receipt(text);
        }
        assert_eq!(apply(vec![Action::TakeBack], &mut tabs, id, &mut flow, &ctx, 10.0), None);
        let agent = tabs.agent_mut(id).unwrap();
        assert_eq!(agent.reader.view.reply, "fix the typo\n\nand the docs");
        assert_eq!(
            agent.reader.take_due_step(10.0),
            Some(Step::Keys(reader_keys::TAKE_BACK.to_vec()))
        );
        assert_eq!(agent.reader.take_due_step(10.1), None, "Claude gets time to fill its box");

        say(&mut tabs, &mut flow, id, "fix both typos", 10.1);
        assert_eq!(held(&mut tabs, id), ["fix both typos"], "nothing is typed while it clears");
        let agent = tabs.agent_mut(id).unwrap();
        for n in 0..reader_keys::CLEARS {
            let clear = Some(Step::Keys(reader_keys::CLEAR_BOX.to_vec()));
            assert_eq!(agent.reader.take_due_step(10.3 + n as f64 * 0.1), clear);
        }
        release(&mut tabs, &mut flow, 12.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert!(flow.enter_pending(id));
    }

    #[test]
    fn a_message_stays_queued_while_claudes_box_holds_a_draft() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("half a thought", Screen::Typed));
        let rows = &mut tabs.agent_mut(id).unwrap().reader.rows;
        rows.track("fix the typo", now_ms(), None);
        rows.entered(now_ms());
        let ctx = Context::default();
        let said = apply(vec![Action::TakeBack], &mut tabs, id, &mut flow, &ctx, 10.0);
        assert_eq!(said.as_deref(), Some(NOT_TAKEN_BACK));
        let agent = tabs.agent_mut(id).unwrap();
        assert_eq!(agent.reader.view.reply, "");
        assert_eq!(agent.reader.take_due_step(99.0), None, "the draft is left alone");
    }

    #[test]
    fn send_now_types_into_a_working_claude_at_once_without_stopping_it() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        say(&mut tabs, &mut flow, id, "also look at the tests", 1.0);
        let held_id = tabs.agent_mut(id).unwrap().reader.view.line.items()[0].id;
        show_screen(&mut tabs, id, claude_box("", Screen::Free));
        let ctx = Context::default();
        apply(vec![Action::SendNow(held_id)], &mut tabs, id, &mut flow, &ctx, 10.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
        assert!(flow.enter_pending(id), "the paste gets its Enter");
        assert_eq!(tabs.agent_mut(id).unwrap().reader.take_due_step(99.0), None, "no Esc");
    }

    #[test]
    fn send_now_stops_a_working_codex_and_types_the_message_after_the_esc() {
        let (mut tabs, id, mut flow) = agent_of("codex", AgentStatus::Working);
        say(&mut tabs, &mut flow, id, "drop everything and do this", 1.0);
        let held_id = tabs.agent_mut(id).unwrap().reader.view.line.items()[0].id;
        let ctx = Context::default();
        assert_eq!(
            apply(vec![Action::SendNow(held_id)], &mut tabs, id, &mut flow, &ctx, 10.0),
            None
        );
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
        let agent = tabs.agent_mut(id).unwrap();
        assert_eq!(
            agent.reader.take_due_step(10.0),
            Some(Step::Keys(reader_keys::INTERRUPT.to_vec()))
        );
        assert_eq!(agent.reader.take_due_step(10.0 + INTERRUPT_GAP_S - 0.1), None);
        assert_eq!(
            agent.reader.take_due_step(10.0 + INTERRUPT_GAP_S),
            Some(Step::Paste("drop everything and do this".into()))
        );
    }

    #[test]
    fn send_now_to_an_agent_that_is_not_working_types_at_once_without_an_esc() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        say(&mut tabs, &mut flow, id, "go", 1.0);
        set_status(&mut tabs, id, AgentStatus::Done);
        let held_id = tabs.agent_mut(id).unwrap().reader.view.line.items()[0].id;
        let ctx = Context::default();
        apply(vec![Action::SendNow(held_id)], &mut tabs, id, &mut flow, &ctx, 10.0);
        assert_eq!(held(&mut tabs, id), Vec::<String>::new());
        assert_eq!(queued(&mut tabs, id), 1);
        assert_eq!(tabs.agent_mut(id).unwrap().reader.take_due_step(99.0), None);
    }

    #[test]
    fn send_now_keeps_the_message_held_and_says_why_when_a_reply_could_not_be_typed() {
        let answer_first = reader_view::REPLY_BLOCKED;
        let cases = [
            (AgentStatus::NeedsYou(Reason::Permission), answer_first),
            (AgentStatus::NeedsYou(Reason::Question), answer_first),
            (AgentStatus::Stopped, "Resume first"),
            (AgentStatus::Failed("x".into()), Blocked::Failed.hint()),
            (AgentStatus::SettingUp, Blocked::SettingUp.hint()),
            (AgentStatus::Shell, Blocked::Shell.hint()),
            (AgentStatus::Paused, NOT_READY_FOR_IT),
        ];
        for cli in ["claude", "codex"] {
            for (status, why) in &cases {
                let (mut tabs, id, mut flow) = agent_of(cli, AgentStatus::Working);
                say(&mut tabs, &mut flow, id, "rm -rf the build folder", 1.0);
                set_status(&mut tabs, id, status.clone());
                assert_send_now_refused(
                    &mut tabs,
                    &mut flow,
                    id,
                    why,
                    &format!("{cli} {status:?}"),
                );
            }
        }
    }

    #[test]
    fn send_now_holds_a_message_while_claudes_box_has_a_draft_or_its_process_ended() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        show_screen(&mut tabs, id, claude_box("half a thought", Screen::Typed));
        say(&mut tabs, &mut flow, id, "and the docs", 1.0);
        assert_send_now_refused(&mut tabs, &mut flow, id, NOT_READY_FOR_IT, "draft");
        show_screen(&mut tabs, id, idle_pty());
        assert_send_now_refused(&mut tabs, &mut flow, id, NOT_READY_FOR_IT, "a dialog, no box");

        let term = pty_running("exit 0");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while term.exited().is_none() {
            assert!(std::time::Instant::now() < deadline, "the shell never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        show_screen(&mut tabs, id, term);
        set_status(&mut tabs, id, AgentStatus::Done);
        assert_send_now_refused(&mut tabs, &mut flow, id, "Resume first", "ended");
    }

    fn assert_send_now_refused(
        tabs: &mut Tabs<Pane<PtyTerm>>,
        flow: &mut Flow,
        id: u64,
        why: &str,
        case: &str,
    ) {
        let before = held(tabs, id);
        let held_id = tabs.agent_mut(id).unwrap().reader.view.line.items()[0].id;
        let said = apply(vec![Action::SendNow(held_id)], tabs, id, flow, &Context::default(), 20.0);
        assert_eq!(said.as_deref(), Some(why), "{case}");
        assert_eq!(held(tabs, id), before, "{case}");
        assert_eq!(queued(tabs, id), 0, "{case}");
        assert!(!flow.enter_pending(id), "{case}");
        assert_eq!(tabs.agent_mut(id).unwrap().reader.take_due_step(99.0), None, "{case}");
    }

    #[test]
    fn asking_about_a_long_step_fills_the_reply_box_and_sends_nothing() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        let ctx = Context::default();
        let run = &mut tabs.agent_mut(id).unwrap().run;
        run.show_long_step("pytest", (860.0, 680.0), 1000.0);
        run.set_status(AgentStatus::Working);
        tabs.agent_mut(id).unwrap().reader.view.reply = "my draft".into();
        let question = tabs.agent(id).unwrap().run.long_step(1000.0).unwrap().question();
        apply(vec![Action::AskAside(question)], &mut tabs, id, &mut flow, &ctx, 1000.0);
        let agent = tabs.agent(id).unwrap();
        let want = "pytest has run for 14 minutes with no new output for 11. What is it doing?";
        assert_eq!(agent.reader.view.reply, format!("my draft\n\n{want}"));
        assert!(!flow.enter_pending(id));
        assert!(!agent.run.long_step(1001.0).unwrap().row, "the row made way");
        assert_eq!((queued(&mut tabs, id), held(&mut tabs, id)), (0, Vec::new()));
    }

    #[test]
    fn stop_means_esc_only_for_a_working_agent() {
        let cases = [
            (AgentStatus::Working, true),
            (AgentStatus::Done, false),
            (AgentStatus::NeedsYou(Reason::Permission), false),
            (AgentStatus::Stopped, false),
            (AgentStatus::Shell, false),
        ];
        for (status, want) in cases {
            assert_eq!(interrupts(&status), want, "{status:?}");
        }
    }

    #[test]
    fn send_again_replaces_the_queued_copy_and_goes_through_the_line() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        tabs.agent_mut(id).unwrap().reader.rows.queue_user("lost one", 0);
        let queued_id = tabs.agent_mut(id).unwrap().reader.rows.queued().next().unwrap().id;
        let again = Action::SendAgain { text: "lost one".into(), forget: Some(queued_id) };
        apply(vec![again], &mut tabs, id, &mut flow, &Context::default(), 5.0);
        assert_eq!(queued(&mut tabs, id), 0);
        assert_eq!(held(&mut tabs, id), ["lost one"], "it waits for the turn like any reply");
    }

    #[test]
    fn dismiss_forgets_a_queued_message_without_sending_it() {
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        tabs.agent_mut(id).unwrap().reader.rows.queue_user("lost one", 0);
        let queued_id = tabs.agent_mut(id).unwrap().reader.rows.queued().next().unwrap().id;
        apply(vec![Action::Forget(queued_id)], &mut tabs, id, &mut flow, &Context::default(), 5.0);
        assert_eq!((queued(&mut tabs, id), held(&mut tabs, id)), (0, Vec::<String>::new()));
    }

    #[test]
    fn a_sent_message_is_remembered_for_up_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("tab").join("notes.json");
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        tabs.agent_mut(id).unwrap().run.notes_file = Some(notes.clone());
        let ctx = Context::default();
        drain(&mut tabs, &mut flow, &ctx, 1.0);
        say(&mut tabs, &mut flow, id, "run the tests", 2.0);
        assert_eq!(tabs.agent_mut(id).unwrap().reader.view.recall.entries(), ["run the tests"]);
        let (mut again, id2, mut flow2) = agent_in(AgentStatus::Done);
        again.agent_mut(id2).unwrap().run.notes_file = Some(notes);
        drain(&mut again, &mut flow2, &ctx, 1.0);
        let recall = &again.agent_mut(id2).unwrap().reader.view.recall;
        assert_eq!(recall.entries(), ["run the tests"]);
    }

    #[test]
    fn a_half_written_reply_is_saved_once_it_stood_still_and_comes_back_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("tab").join("notes.json");
        let ctx = Context::default();
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
        tabs.agent_mut(id).unwrap().run.notes_file = Some(notes.clone());
        drain(&mut tabs, &mut flow, &ctx, 1.0);
        tabs.agent_mut(id).unwrap().reader.view.reply = "check the totals in".into();
        drain(&mut tabs, &mut flow, &ctx, 2.0);
        drain(&mut tabs, &mut flow, &ctx, 2.0 + crate::reply_store::SETTLE_SECS + 0.01);
        let (mut again, id2, mut flow2) = agent_in(AgentStatus::Done);
        again.agent_mut(id2).unwrap().run.notes_file = Some(notes);
        drain(&mut again, &mut flow2, &ctx, 1.0);
        assert_eq!(again.agent_mut(id2).unwrap().reader.view.reply, "check the totals in");
    }

    #[test]
    fn a_message_that_came_back_is_not_typed_until_the_agent_ends_a_turn_or_the_owner_sends_it() {
        use tidewatch_core::status::HookKind;
        for (until, goes) in [(Until::TurnEnds, true), (Until::Owner, false)] {
            let (mut tabs, id, mut flow) = agent_in(AgentStatus::Done);
            let ctx = Context::default();
            let kept = [tidewatch_core::reply_draft::HeldMessage {
                text: "then push".into(),
                at_ms: 7,
                parked: false,
            }];
            tabs.agent_mut(id).unwrap().reader.view.line.bring_back(&kept, until);
            release_lines(&mut tabs, &mut flow, &ctx, 60.0);
            assert_eq!(held(&mut tabs, id), ["then push"], "{until:?}");
            let ended = tidewatch_core::status::HookEvent::bare(HookKind::TurnDone);
            let event = tidewatch_core::events::TabEvent::Hook(ended);
            let message = tidewatch_core::events::TabMessage { tab_id: id, generation: 0, event };
            crate::agent_frame::route(&mut tabs, message, 61.0);
            release_lines(&mut tabs, &mut flow, &ctx, 120.0);
            assert_eq!(held(&mut tabs, id).is_empty(), goes, "{until:?}");
        }
    }

    #[test]
    fn a_held_message_comes_back_after_a_normal_quit() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("tab").join("notes.json");
        let ctx = Context::default();
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::Working);
        tabs.agent_mut(id).unwrap().run.notes_file = Some(notes.clone());
        drain(&mut tabs, &mut flow, &ctx, 1.0);
        tabs.agent_mut(id).unwrap().reader.view.line.hold("then push", 7).unwrap();
        drain(&mut tabs, &mut flow, &ctx, 1.1);
        let (mut again, id2, mut flow2) = agent_in(AgentStatus::Working);
        again.agent_mut(id2).unwrap().run.notes_file = Some(notes);
        drain(&mut again, &mut flow2, &ctx, 1.0);
        let line = &again.agent_mut(id2).unwrap().reader.view.line;
        assert_eq!(
            line.items().iter().map(|held| held.text.as_str()).collect::<Vec<_>>(),
            ["then push"]
        );
    }

    fn question_input() -> serde_json::Value {
        serde_json::json!({"questions": [
            {"question": "Where?", "multiSelect": false,
             "options": [{"label": "Stage"}, {"label": "Run"}]},
            {"question": "Which?", "multiSelect": true,
             "options": [{"label": "Unit"}, {"label": "Lints"}]}
        ]})
    }

    fn offered_rule() -> Option<Always> {
        Always::from_payload(&serde_json::json!({"permission_suggestions": [
            {"type": "addRules", "behavior": "allow", "destination": "localSettings",
             "rules": [{"toolName": "Bash", "ruleContent": "rm *"}]}
        ]}))
    }

    fn hold<T>(
        pane: &mut Pane<T>,
        tool: &str,
        input: &serde_json::Value,
    ) -> std::sync::mpsc::Receiver<Decision> {
        let (sender, receiver) = channel();
        let held = HeldPermission::new(
            format!("{tool}\nkey"),
            (tool, input),
            offered_rule(),
            Held::new(sender),
        );
        pane.agent.as_mut().unwrap().reader.hold_permission(held);
        receiver
    }

    fn still_held<T>(pane: &Pane<T>) -> bool {
        pane.agent.as_ref().unwrap().reader.held_permission().is_some()
    }

    #[test]
    fn a_claude_question_with_a_held_hook_is_answered_through_it_and_nothing_is_typed() {
        let (mut pane, seq) = pane(Origin::Claude);
        let decisions = hold(&mut pane, QUESTION_TOOL, &question_input());
        assert_eq!(answer_question(&mut pane, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(decisions.recv().unwrap(), Decision::Answer(answered()));
        assert!(typed_nothing(&mut pane));
        assert!(matches!(asked_of(&pane, seq), Asked::Sent(pairs) if pairs[0].1 == "Run"));
        assert!(!still_held(&pane));
        let again = answer_question(&mut pane, seq, Reply::Answered(answered()), 101.0);
        assert_eq!(again, Some(ALREADY_ANSWERED));
    }

    #[test]
    fn a_skip_or_a_chat_denies_the_held_hook_with_the_skip_text_or_the_owners_own_words() {
        let deny = |message: &str| Decision::Deny { message: message.into(), interrupt: false };
        let cases = [
            (Reply::Skipped, deny(question_words::SKIP_REPLY), Asked::Declined),
            (
                Reply::Chat("We'll just test live.".into()),
                deny("We'll just test live."),
                Asked::Answered(choice::chat_pairs(&questions(), "We'll just test live.")),
            ),
            (
                Reply::Chat(String::new()),
                deny(question::CHAT_INSTEAD_TEXT),
                Asked::Answered(choice::chat_pairs(&questions(), "")),
            ),
        ];
        for (reply, want, state) in cases {
            let (mut pane, seq) = pane(Origin::Claude);
            with_screen(&mut pane, &["> ", "Where? is what I asked"]);
            let decisions = hold(&mut pane, QUESTION_TOOL, &question_input());
            assert_eq!(answer_question(&mut pane, seq, reply.clone(), 100.0), None, "{reply:?}");
            assert_eq!(decisions.recv().unwrap(), want, "{reply:?}");
            assert!(typed_nothing(&mut pane), "{reply:?}");
            assert_eq!(asked_of(&pane, seq), state, "{reply:?}");
        }
    }

    #[test]
    fn a_hook_claude_stopped_waiting_for_or_one_of_other_questions_leaves_the_keys() {
        let (mut ended, seq) = pane(Origin::Claude);
        drop(hold(&mut ended, QUESTION_TOOL, &question_input()));
        assert_eq!(answer_question(&mut ended, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(typed(&mut ended).len(), 5);

        let (mut other, seq) = pane(Origin::Claude);
        let input = serde_json::json!({"questions": [{"question": "When?",
            "options": [{"label": "Now"}, {"label": "Later"}]}]});
        let decisions = hold(&mut other, QUESTION_TOOL, &input);
        assert_eq!(answer_question(&mut other, seq, Reply::Answered(answered()), 100.0), None);
        assert_eq!(typed(&mut other).len(), 5);
        assert!(decisions.try_recv().is_err());
    }

    #[test]
    fn a_held_question_is_answered_while_away_and_its_card_kept_without_reading_the_screen() {
        let (mut pane, seq) = claude_menu_pane(&["> ", "Where? is what I asked"]);
        let decisions = hold(&mut pane, QUESTION_TOOL, &question_input());
        close_gone_menu(&mut pane, 10.0);
        close_gone_menu(&mut pane, 10.0 + 10.0 * MENU_GONE_AFTER_S);
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
        assert!(answer_while_away(&mut pane, 100.0));
        let away = Decision::Deny { message: question::AWAY_TEXT.into(), interrupt: false };
        assert_eq!(decisions.recv().unwrap(), away);
        assert!(typed_nothing(&mut pane));
        assert_eq!(asked_of(&pane, seq), Asked::Declined);
    }

    #[test]
    fn allow_and_deny_go_to_a_held_permission_hook_and_nothing_else_takes_them() {
        use crate::reader_keys::Answer;
        let bash = serde_json::json!({"command": "rm -rf build"});
        for (answer, want) in [
            (Answer::Allow, Decision::Allow),
            (Answer::Always, offered_rule().unwrap().decision()),
            (Answer::Deny, Decision::Deny { message: DENIED_TEXT.into(), interrupt: true }),
        ] {
            let (mut tabs, id, mut flow) = agent_in(AgentStatus::NeedsYou(Reason::Permission));
            let decisions = hold(&mut tabs.get_mut(id).unwrap().pane, "Bash", &bash);
            let ctx = Context::default();
            assert_eq!(
                apply(vec![Action::Answer(answer)], &mut tabs, id, &mut flow, &ctx, 5.0),
                None
            );
            assert_eq!(decisions.recv().unwrap(), want);
            let agent = tabs.agent_mut(id).unwrap();
            assert!(agent.reader.prompt_answered());
            assert!(agent.reader.held_permission().is_none());
        }
        let (mut tabs, id, _) = agent_in(AgentStatus::NeedsYou(Reason::Permission));
        let pane = &mut tabs.get_mut(id).unwrap().pane;
        assert!(!permission_by_hook(pane.agent.as_mut().unwrap(), Answer::Allow, 5.0));
        let questions = hold(pane, QUESTION_TOOL, &question_input());
        assert!(!permission_by_hook(pane.agent.as_mut().unwrap(), Answer::Allow, 5.0));
        assert!(questions.try_recv().is_err(), "a question is never allowed blind");
        drop(hold(pane, "Bash", &bash));
        assert!(!permission_by_hook(pane.agent.as_mut().unwrap(), Answer::Allow, 5.0));
    }

    #[test]
    fn always_after_claude_stopped_waiting_types_nothing_and_says_so() {
        use crate::reader_keys::Answer;
        let (mut tabs, id, mut flow) = agent_in(AgentStatus::NeedsYou(Reason::Permission));
        drop(hold(&mut tabs.get_mut(id).unwrap().pane, "Bash", &serde_json::json!({})));
        let ctx = Context::default();
        let toast =
            apply(vec![Action::Answer(Answer::Always)], &mut tabs, id, &mut flow, &ctx, 5.0);
        assert_eq!(toast.as_deref(), Some(ALWAYS_TOO_LATE));
        assert!(!tabs.agent_mut(id).unwrap().reader.prompt_answered());
    }

    #[test]
    fn the_held_permission_is_let_go_once_claude_is_past_it() {
        use tidewatch_core::status::HookKind;
        let started = |key: &str| HookKind::ToolStarted { key: key.into(), id: None };
        let finished = |key: &str| HookKind::ToolFinished { key: key.into(), id: None };
        let cases = [
            (started("Bash\nkey"), false),
            (finished("Bash\nkey"), false),
            (finished("Bash\nother"), true),
            (HookKind::TurnDone, false),
            (HookKind::TurnStarted, false),
            (HookKind::TurnFailed("x".into()), false),
            (HookKind::SessionEnd, false),
            (HookKind::ToolPermission("Bash\nkey".into()), true),
            (HookKind::PermissionNeeded, true),
        ];
        for (kind, kept) in cases {
            let (mut pane, _) = pane(Origin::Claude);
            let _decisions = hold(&mut pane, "Bash", &serde_json::json!({}));
            pane.agent.as_mut().unwrap().reader.permission_hook(&kind);
            assert_eq!(still_held(&pane), kept, "{kind:?}");
        }
    }

    fn claude_menu_pane(screen: &[&str]) -> (Pane<Fake>, u64) {
        let (mut pane, seq) = pane(Origin::Claude);
        with_screen(&mut pane, screen);
        (pane, seq)
    }

    #[test]
    fn the_card_of_a_claude_menu_closes_after_the_menu_stayed_off_the_screen() {
        let (mut pane, seq) = claude_menu_pane(&["Where?", "\u{276f} 1. Stage", "  2. Run"]);
        close_gone_menu(&mut pane, 9.0);
        with_screen(&mut pane, &["> ", "Where? is what I asked"]);
        let left = close_gone_menu(&mut pane, 10.0);
        assert_eq!(left, Some(MENU_GONE_AFTER_S), "nothing else redraws a quiet window");
        assert_eq!(asked_of(&pane, seq), Asked::Pending, "a screen can lag for a moment");
        close_gone_menu(&mut pane, 10.0 + MENU_GONE_AFTER_S - 0.1);
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
        assert_eq!(close_gone_menu(&mut pane, 10.0 + MENU_GONE_AFTER_S), None);
        assert_eq!(asked_of(&pane, seq), Asked::Closed);
    }

    #[test]
    fn the_card_stays_while_the_menu_is_on_screen_or_the_screen_cannot_be_read() {
        for screen in [vec!["Where?", "\u{276f} 1. Stage", "  2. Run"], vec![]] {
            let (mut pane, seq) = claude_menu_pane(&screen);
            close_gone_menu(&mut pane, 10.0);
            close_gone_menu(&mut pane, 100.0);
            assert_eq!(asked_of(&pane, seq), Asked::Pending, "{screen:?}");
        }
    }

    #[test]
    fn a_menu_claude_has_not_drawn_yet_keeps_its_card_however_long_the_tool_before_it_runs() {
        let (mut pane, seq) = claude_menu_pane(&["> ", "Running git worktree remove"]);
        close_gone_menu(&mut pane, 10.0);
        close_gone_menu(&mut pane, 50.0);
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
        with_screen(&mut pane, &["Where?", "\u{276f} 1. Stage", "  2. Run"]);
        close_gone_menu(&mut pane, 51.0);
        with_screen(&mut pane, &["> ", "answered"]);
        close_gone_menu(&mut pane, 52.0);
        close_gone_menu(&mut pane, 52.0 + MENU_GONE_AFTER_S);
        assert_eq!(asked_of(&pane, seq), Asked::Closed);
    }

    #[test]
    fn a_permission_prompt_behind_a_claude_question_is_that_question_never_a_tool_to_allow() {
        let needs = AgentStatus::NeedsYou(Reason::Permission);
        let mut plain = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        plain.run.set_status(needs.clone());
        assert_eq!(prompt_waiting(&plain), Some(Prompt::Permission));
        let (mut pane, seq) = pane(Origin::Claude);
        let agent = pane.agent.as_mut().unwrap();
        agent.run.set_status(needs);
        assert_eq!(prompt_waiting(agent), Some(Prompt::Question));
        agent.reader.rows.set_asked(seq, Asked::Closed);
        assert_eq!(prompt_waiting(agent), Some(Prompt::Question), "a card closed too early");
    }

    #[test]
    fn a_menu_that_comes_back_restarts_the_wait() {
        let (mut pane, seq) = claude_menu_pane(&["Where?", "\u{276f} 1. Stage", "  2. Run"]);
        close_gone_menu(&mut pane, 9.0);
        with_screen(&mut pane, &["> ", "nothing"]);
        close_gone_menu(&mut pane, 10.0);
        with_screen(&mut pane, &["Where?", "\u{276f} 1. Stage", "  2. Run"]);
        close_gone_menu(&mut pane, 11.0);
        with_screen(&mut pane, &["> ", "nothing"]);
        close_gone_menu(&mut pane, 12.5);
        assert_eq!(asked_of(&pane, seq), Asked::Pending);
        close_gone_menu(&mut pane, 12.5 + MENU_GONE_AFTER_S);
        assert_eq!(asked_of(&pane, seq), Asked::Closed);
    }
}
