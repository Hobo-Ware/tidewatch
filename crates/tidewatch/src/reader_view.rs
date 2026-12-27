//! Draws the Reader: the transcript as rows (markdown for the agent, a small card for the user and
//! for each tool call), the permission strip and the reply box. Only rows near the viewport are
//! drawn; the others take their measured or estimated height. It also holds the small card and
//! field looks the other inline items of the left column share.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::epaint::text::{LayoutJob, TextWrapping};
use egui::style::ScrollAnimation;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Galley, Id, IdSet, Layout, Margin,
    Painter, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2,
    vec2,
};
use jiff::tz::TimeZone;
use tidewatch_core::clock::now_ms;
use tidewatch_core::note_paste;
use tidewatch_core::question::Reply;
use tidewatch_core::transcript::Source;

use crate::agent_avatar::Face;
use crate::agent_ready::{self, Ready};
use crate::aside_view;
use crate::ask_model::{self, Ask};
use crate::at_files;
use crate::brand;
use crate::bubble_toolbar::BubbleAction;
use crate::choice::HeldPermission;
use crate::choice::Route;
use crate::composer::{self, Draft, Outcome, Spec};
use crate::held_view;
use crate::job_model::clock_label;
use crate::left_off::{self, LastLook};
use crate::light::{self, Lift};
use crate::long_step::LongStep;
use crate::long_step_view;
use crate::move_on::{self, MoveOn};
use crate::permission_card::{self, PermissionClick};
use crate::pictures;
use crate::pr_card_model::CardAction;
use crate::pr_cards_view::{self, Data as PrData, Heights as PrHeights};
use crate::pr_timeline::{self, Place};
use crate::prompt_ghost::Ghost;
use crate::question_bulk;
use crate::question_card::{Card, Effect};
use crate::question_view::{self, Live};
use crate::quiet_notes::{self, Entry};
use crate::reader_chat_view::{self, Parent, Scene};
use crate::reader_keys::{self, Answer};
use crate::reader_rows::{Kind, Origin, Row, Rows, ToolKind};
use crate::reader_scroll::{self, Autoscroll, Heights};
use crate::reader_sent::Standing;
use crate::reader_turns::{self, Slot};
use crate::ready_card::Finds;
use crate::recall::Recall;
use crate::reply_reason;
use crate::review::ReviewFacts;
use crate::review_row_view;
use crate::review_view::{self, ReviewAction};
use crate::screen_kit::{Size, body, primary_button, quiet_button};
use crate::send_line::{SendLine, Until, is_command};
use crate::slash::Entry as SlashEntry;
use crate::subagents_view;
use crate::tidewatch_view::{self, Click, Clicked};
use crate::tokens;
use crate::turn_view;
use tidewatch_core::sent::Record;
use tidewatch_core::support;

/// The side inset every inline item of the left column keeps.
pub(crate) const INSET: f32 = 14.0;
const CARD_RADIUS: u8 = 10;
const OVERSCAN: f32 = 600.0;
const QUEUED_FRAME: std::time::Duration = std::time::Duration::from_millis(33);
const STRIP_H: f32 = 48.0;
const AGENTS_SHARE: f32 = 0.4;
const JUMP_W: f32 = 140.0;
/// How far the last request's bottom may stay in view before the pinned copy of it comes.
const PIN_FROM: f32 = 4.0;
const PIN_TOP: f32 = 8.0;
const PIN_MIN_VIEW: f32 = 240.0;
const JUMP_H: f32 = Size::Compact.height();
const JUMP_STRIP: f32 = JUMP_H + 12.0;
const SCROLLBAR_GRAB_W: f32 = 16.0;
const OUTPUT_MAX_LINES: usize = 40;

#[allow(clippy::struct_excessive_bools)] // independent marks of one tab's view, not a mode
pub(crate) struct ViewState {
    pub(crate) scroll: Autoscroll,
    pub(crate) heights: Heights,
    pr_heights: PrHeights,
    pub(crate) reply: String,
    pub(crate) asides: crate::aside_model::Asides,
    /// The message box is set to Just ask. It goes back after each question.
    aside_on: bool,
    pub(crate) files: Arc<Vec<String>>,
    pub(crate) files_root: PathBuf,
    composing: bool,
    seat: Seat,
    /// egui keeps a text box's cursor and undo under its id, so each tab's view has its own.
    own_box: Id,
    /// When the permission card came up, in egui's seconds.
    permission_at: Option<f64>,
    pub(crate) recall: Recall,
    pub(crate) line: SendLine,
    held_edit: Option<(u64, String)>,
    focus_held_edit: bool,
    pub(crate) pastes: Option<PathBuf>,
    pub(crate) ghost: Ghost,
    review: review_view::CardState,
    agents_folded: bool,
    agents_opened: bool,
    focus_reply: bool,
    pub(crate) commands: Arc<Vec<SlashEntry>>,
    content_h: f32,
    dev_up: Option<f32>,
    dev_hold: bool,
    strip_h: f32,
    strip_shift: f32,
    scroll_id: Option<Id>,
    body_h: f32,
    seen_rows: u64,
    pub(crate) fresh_after_ms: Option<i64>,
    /// The call that has run for long, as of this frame.
    pub(crate) long_step: Option<LongStep>,
    stick_pending: bool,
    last_pass: Option<u64>,
    pub(crate) last_look: LastLook,
    #[cfg(test)]
    settled_at: (f32, f32),
    live: Option<Live>,
    /// The turns whose work lines the owner opened or closed.
    folds: HashMap<u64, bool>,
    /// What the tab has to open, for the end of the newest turn.
    pub(crate) finds: Finds,
    tidewatch_open: HashSet<u64>,
    turns: Option<(u64, usize, reader_turns::Layout)>,
    /// Whether the agent worked when `turns` was laid out.
    turns_run: reader_turns::Run,
    zone: TimeZone,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            scroll: Autoscroll::default(),
            heights: Heights::default(),
            pr_heights: PrHeights::default(),
            reply: String::new(),
            asides: crate::aside_model::Asides::default(),
            aside_on: false,
            files: Arc::default(),
            files_root: PathBuf::new(),
            composing: false,
            seat: Seat::Main,
            own_box: new_box_id(),
            permission_at: None,
            recall: Recall::default(),
            line: SendLine::default(),
            held_edit: None,
            focus_held_edit: false,
            pastes: None,
            long_step: None,
            ghost: Ghost::default(),
            review: review_view::CardState::default(),
            agents_folded: crate::subagents_glue::fake_folded(),
            agents_opened: false,
            focus_reply: true,
            commands: Arc::default(),
            content_h: 0.0,
            dev_up: None,
            dev_hold: false,
            strip_h: 0.0,
            strip_shift: 0.0,
            scroll_id: None,
            body_h: 0.0,
            seen_rows: 0,
            fresh_after_ms: None,
            stick_pending: true,
            last_pass: None,
            last_look: LastLook::default(),
            #[cfg(test)]
            settled_at: (0.0, 0.0),
            live: None,
            folds: HashMap::new(),
            finds: Finds::default(),
            tidewatch_open: HashSet::new(),
            turns: None,
            turns_run: reader_turns::Run::Idle,
            zone: TimeZone::system(),
        }
    }
}

impl ViewState {
    /// A view of a tab that started at `started_ms`: what arrives later is new to it.
    pub(crate) fn started_at(started_ms: i64) -> Self {
        Self { fresh_after_ms: Some(started_ms), ..Self::default() }
    }

    pub(crate) fn live_mut(&mut self) -> Option<&mut Live> {
        self.live.as_mut()
    }

    fn box_id(&self) -> Id {
        if self.composing {
            self.seat.composer_id(self.own_box)
        } else {
            self.seat.reply_id(self.own_box)
        }
    }

    /// Groups the rows into turns again when they or the agent's run changed since the last frame.
    fn refresh_turns(&mut self, rows: &Rows, run: reader_turns::Run) {
        let stamp = (rows.revision(), rows.len());
        if self.turns.as_ref().map(|(revision, len, _)| (*revision, *len)) == Some(stamp)
            && self.turns_run == run
        {
            return;
        }
        self.turns_run = run;
        self.turns = Some((stamp.0, stamp.1, reader_turns::layout_while(rows, run)));
        let first = rows.iter().next().map_or(0, |row| row.seq);
        self.folds.retain(|key, _| *key >= first);
    }

    /// Opens the work lines of every turn that has some, as a click on them does, and every
    /// Tidewatch message unless `notes_only`.
    pub(crate) fn open_turns(&mut self, rows: &Rows, notes_only: bool) {
        self.refresh_turns(rows, self.turns_run);
        if let Some((_, _, layout)) = &self.turns {
            let keys = layout.groups.iter().filter(|group| !group.calls.is_empty());
            self.folds.extend(keys.map(|group| (group.key, true)));
        }
        if !notes_only {
            self.tidewatch_open.extend(rows.told_ids());
        }
    }

    /// Scrolls up from the bottom by `pixels` at the next draw, for captures.
    pub(crate) fn scroll_up_by(&mut self, pixels: f32) {
        self.dev_up = Some(pixels);
    }

    /// The reply box takes the keyboard the next time it is drawn.
    pub(crate) fn request_reply_focus(&mut self) {
        self.focus_reply = true;
    }

    /// Puts `text` in the box with the cursor at its `|`, for a capture.
    pub(crate) fn set_sentence(&mut self, ctx: &egui::Context, text: &str) {
        let (before, after) = text.split_once('|').unwrap_or((text, ""));
        self.reply = format!("{before}{after}");
        self.put_cursor(ctx, before.chars().count());
    }

    fn put_cursor(&mut self, ctx: &egui::Context, at: usize) {
        let id = self.box_id();
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let at = egui::text::CCursor::new(at);
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(at)));
        state.store(ctx, id);
        self.focus_reply = true;
    }

    fn append_and_focus(&mut self, ctx: &egui::Context, text: &str) {
        self.reply.push_str(text);
        self.put_cursor(ctx, self.reply.chars().count());
    }

    /// Adds `text` to the box on a line of its own, the cursor behind it, and asks for the keyboard.
    pub(crate) fn prefill(&mut self, ctx: &egui::Context, text: &str) {
        self.reply = crate::plan_asks::prefilled(&self.reply, text);
        self.put_cursor(ctx, self.reply.chars().count());
        ctx.request_repaint();
    }

    /// Puts files into the sentence at the box's cursor, or at its end when the box is not the one typed in.
    pub(crate) fn insert_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let id = self.box_id();
        let targets: Vec<tokens::Target> = paths.into_iter().map(tokens::Target::File).collect();
        composer::insert_targets(ctx, id, &mut self.reply, &targets);
        self.focus_reply = true;
    }

    /// The held message whose row is open for editing.
    pub(crate) fn editing_held(&self) -> Option<u64> {
        self.held_edit.as_ref().map(|(id, _)| *id)
    }

    /// Follows the newest message again, as after the owner sends one.
    pub(crate) fn jump_to_latest(&mut self) {
        self.scroll.jump_to_latest();
        self.stick_pending = true;
    }

    /// Gives `text` back to the owner's box, ahead of what is already typed there.
    pub(crate) fn keep_in_box(&mut self, text: &str) {
        if self.reply.trim().is_empty() {
            text.clone_into(&mut self.reply);
        } else {
            self.reply = format!("{text}\n\n{}", self.reply);
        }
        self.focus_reply = true;
    }

    /// Words a question card refused go back in the box, unless the card's own field holds them.
    pub(crate) fn give_back(&mut self, words: &str) {
        let chat = Effect::Chat(words.to_owned());
        let in_the_card = self.live.as_ref().is_some_and(|live| live.card.chat() == chat);
        if !words.trim().is_empty() && !in_the_card {
            self.keep_in_box(words);
        }
    }

    /// Gives a held review's message back to the review's field, ahead of what was typed there since.
    pub(crate) fn return_review_message(&mut self, message: &str) {
        let typed = &mut self.review.message;
        if typed.trim().is_empty() {
            message.clone_into(typed);
        } else {
            *typed = format!("{message}\n\n{typed}");
        }
    }

    #[cfg(test)]
    pub(crate) fn type_review(&mut self, text: &str) {
        text.clone_into(&mut self.review.message);
    }

    #[cfg(test)]
    pub(crate) fn review_message(&self) -> &str {
        &self.review.message
    }

    /// Puts `message` into the box to be edited; the draft it replaces comes back after the send.
    pub(crate) fn load_message(&mut self, message: &str) {
        self.recall.load_message(message, &mut self.reply);
        self.focus_reply = true;
    }

    pub(crate) fn begin_edit_held(&mut self, id: u64) {
        if let Some(text) = self.line.text_of(id) {
            self.held_edit = Some((id, text.to_owned()));
            self.focus_held_edit = true;
        }
    }

    pub(crate) fn apply_held(&mut self, out: held_view::Out, actions: &mut Vec<Action>) {
        match out {
            held_view::Out::Edit(id) => self.begin_edit_held(id),
            held_view::Out::Save(id, text) => {
                self.line.set_text(id, &text);
                self.held_edit = None;
                self.focus_reply = true;
            }
            held_view::Out::Cancel => {
                self.held_edit = None;
                self.focus_reply = true;
            }
            held_view::Out::Delete(id) => {
                self.line.delete(id);
            }
            held_view::Out::Shift(id, way) => {
                self.line.shift(id, way);
            }
            held_view::Out::SendNow(id) => actions.push(Action::SendNow(id)),
        }
    }

    fn apply_bubble(
        &mut self,
        click: (BubbleAction, String, Option<u64>),
        actions: &mut Vec<Action>,
    ) {
        match click {
            (BubbleAction::SendAgain | BubbleAction::EditAndSend, text, _) if text.is_empty() => {}
            (BubbleAction::SendAgain, text, forget) => {
                actions.push(Action::SendAgain { text, forget });
            }
            (BubbleAction::Dismiss, _, Some(id)) => actions.push(Action::Forget(id)),
            (BubbleAction::EditAndSend, text, _) => {
                self.load_message(&text);
            }
            (BubbleAction::Dismiss, _, None) => {}
        }
    }
}

/// Whether the agent is in the middle of a turn, so a menu may be open, or has finished it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    Running,
    Finished,
}

/// What the agent is stuck on, when it waits for something typed into a menu rather than a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prompt {
    /// A tool call waits for approval.
    Permission,
    /// The agent asked a question.
    Question,
}

/// What the Reader needs to know about the tab beyond its rows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts<'a> {
    /// The tab's stable id: each tab keeps its own scroll position.
    pub(crate) tab: u64,
    pub(crate) source: Option<Source>,
    pub(crate) prompt: Option<Prompt>,
    /// Claude's held permission request: the whole call and the rule it offers to save.
    pub(crate) held: Option<&'a HeldPermission>,
    /// Set while the tab waits for its first message: the empty state and the composer show.
    pub(crate) ready: Option<Ready<'a>>,
    /// The folder the agent works in: tool lines show paths relative to it.
    pub(crate) root: Option<&'a Path>,
    /// The tab's review: its draft above the chat box and the sent ones in the transcript.
    pub(crate) review: Option<ReviewFacts<'a>>,
    /// The tab's pull request cards, drawn between the rows by time.
    pub(crate) pr: Option<PrData<'a>>,
    /// The ledger's question waiting for the owner, drawn right above the reply box.
    pub(crate) ask: Option<&'a Ask>,
    /// The profile's name, for "<LaunchSpec> asks".
    pub(crate) profile: &'a str,
    /// The tab's face, shown beside each of the agent's turns.
    pub(crate) face: Option<&'a Face>,
    pub(crate) turn: Turn,
    /// The agent is in the middle of a turn that Stop can end.
    pub(crate) working: bool,
    /// Why the reply box is shut because the agent is not at its prompt.
    pub(crate) reply_blocked: Option<Blocked>,
    /// The agents this session runs, listed above the reply box.
    pub(crate) agents: Option<&'a crate::subagents_model::List>,
    /// The CLI and account the tab runs on, as a chip in the reply box: `Claude Code \u{b7} Work`.
    pub(crate) account: Option<&'a str>,
    /// A copy of this chat can answer a side question.
    pub(crate) aside: bool,
    pub(crate) seat: Seat,
    /// Set after the owner answered: who waits next.
    pub(crate) move_on: Option<&'a MoveOn>,
    /// No dialog is open over the chat, so a card may take number keys.
    pub(crate) keys_free: bool,
}

/// Where a chat is drawn. Several can be on screen at once, so each seat has its own reply box, and
/// only the main one answers to the number keys and Enter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Seat {
    #[default]
    Main,
    /// One of several chats side by side, counted from the left. One of them is the active tab.
    Beside {
        place: u8,
        active: bool,
    },
    Peek,
}

impl Seat {
    /// Whether this is the active tab's chat, the one the keys go to.
    pub(crate) fn leads(self) -> bool {
        matches!(self, Self::Main | Self::Beside { active: true, .. })
    }

    fn composer_id(self, own_box: Id) -> Id {
        agent_ready::composer_id().with(self.reply_id(own_box))
    }

    /// The peek card may show a tab whose chat is also on screen behind it.
    fn reply_id(self, own_box: Id) -> Id {
        match self {
            Self::Main | Self::Beside { .. } => own_box,
            Self::Peek => own_box.with("peek"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blocked {
    Stopped,
    Failed,
    SettingUp,
    Shell,
}

impl Blocked {
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Stopped => "Resume first",
            Self::Failed => "The agent failed, resume first",
            Self::SettingUp => "The agent is starting up",
            Self::Shell => "No agent is running here",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Type this into the agent, then press Enter.
    Reply(String),
    /// Type the keys of this answer into the agent's prompt.
    Answer(Answer),
    SwitchToTerminal,
    /// Show the terminal with the output of the call that has run for long.
    SeeOutput,
    /// Gets the owner's messages back out of the agent's own queue, into the reply box.
    TakeBack,
    /// Put this question about the running call in the reply box.
    AskAside(String),
    Review(ReviewAction),
    /// A click on a pull request card.
    Pr(CardAction),
    /// A button under a row Tidewatch said: its workflow, or the setting that stops its kind.
    Tidewatch(Click),
    /// The user answered, or skipped, the questions in row `seq`.
    Ask(u64, Reply),
    /// Answer every waiting question that has a pick with it.
    GoWithPicks,
    /// The owner answered, skipped or chose to chat about the ledger's question on the card.
    Ledger(Reply),
    Resume,
    /// Stop the agent's turn.
    Stop,
    /// Stop the turn and type the held message `id` now.
    SendNow(u64),
    /// Send `text` again; `forget` is the queued message it replaces.
    SendAgain {
        text: String,
        forget: Option<u64>,
    },
    /// Stop showing the queued message `id`.
    Forget(u64),
    /// Show the changed files in the right pane.
    SeeChanges,
    /// Read the chat of the sub-agent whose id this is.
    SubAgent(String),
    /// A side question or a click on its card; the app handles them and the agent sees neither.
    Aside(AsideAction),
    /// A click on the line that says who waits next.
    MoveOn(move_on::Click),
    Toast(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AsideAction {
    Ask(String),
    Card(crate::aside_model::Click),
}

const PICTURE_LOST: &str = "A picture of this message could not be found. It was left out";

/// The look of an inline item: a card on the window ground.
pub(crate) fn item_frame() -> Frame {
    Frame::new()
        .fill(brand::item())
        .stroke(Stroke::new(1.0, brand::item_line()))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
}

/// Paints `rect` as an inline item; a hot one (hovered) takes the stronger line.
pub(crate) fn paint_item(painter: &Painter, rect: Rect, hot: bool) {
    let (line, lift) =
        if hot { (brand::field_line(), Lift::Hover) } else { (brand::item_line(), Lift::Card) };
    light::raised(painter, rect, CARD_RADIUS, (brand::item(), line), lift);
}

/// One line of `text` cut with an ellipsis to fit `max_w`.
pub(crate) fn ellipsized(
    painter: &Painter,
    text: &str,
    font: FontId,
    ink: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    painter.layout_job(job)
}

/// A text input in the field look on `fill`: 1 px line, teal while it has the keyboard, and with
/// `ring` a faint teal ring around it.
pub(crate) fn field_frame_on(
    ui: &mut Ui,
    fill: Color32,
    ring: bool,
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    field_frame_shaped(ui, (fill, CARD_RADIUS, Margin::symmetric(10, 5)), ring, add)
}

/// The field look with its own fill, corner radius and inner margin.
pub(crate) fn field_frame_shaped(
    ui: &mut Ui,
    (fill, radius, margin): (Color32, u8, Margin),
    ring: bool,
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let mut prepared = Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(margin)
        .begin(ui);
    prepared.content_ui.set_width(prepared.content_ui.available_width());
    let response = add(&mut prepared.content_ui);
    let focused = response.has_focus();
    let line = if focused { brand::teal() } else { brand::field_line() };
    prepared.frame.stroke = Stroke::new(1.0, line);
    let frame = prepared.end(ui);
    if ring && focused {
        ui.painter().rect_stroke(
            frame.rect.expand(1.5),
            CornerRadius::same(radius + 1),
            Stroke::new(3.0, brand::teal().gamma_multiply(0.10)),
            StrokeKind::Middle,
        );
    }
    response
}

/// The live card to show, if any: the oldest question waiting for an answer. Claude's own menu
/// counts only while the agent is mid-turn; a held `ask_user` call keeps its card at any time, so a
/// late answer can still be typed.
fn live_row(rows: &Rows, turn: Turn) -> Option<&Row> {
    rows.pending_question().filter(|row| match &row.kind {
        Kind::Question(q) => matches!(q.origin, Origin::Tidewatch(_)) || turn == Turn::Running,
        _ => false,
    })
}

/// The key of the live card for the ledger's question: apart from every row's `seq` by its top bit.
fn ledger_key(ask: &Ask) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (ask.entry.text.trim(), ask.index, ask.total).hash(&mut hasher);
    hasher.finish() | (1 << 63)
}

/// Keeps `state.live` on the question being shown: a new card for a new question, none when there
/// is nothing to answer (the reply box then asks for the keyboard). A row's question comes first;
/// the ledger's waits behind it.
fn sync_live(state: &mut ViewState, shown: Option<&Row>, ledger: Option<&Ask>) {
    let seq = shown.map(|row| row.seq).or_else(|| ledger.map(ledger_key));
    if state.live.as_ref().map(|live| live.seq) == seq {
        return;
    }
    let had_open = state.live.as_ref().is_some_and(|live| !live.is_folded());
    state.live = match (shown, ledger) {
        (Some(row), _) => match &row.kind {
            Kind::Question(q) => Some(
                Live::new(row.seq, Card::new(q.questions.clone())).routed(Route::of(&q.origin)),
            ),
            _ => None,
        },
        (None, Some(ask)) => Some(
            Live::new(ledger_key(ask), Card::new(vec![ask_model::question_of(&ask.entry)]))
                .routed(Route::Chat)
                .asked_with(
                    ask.read.clone(),
                    ask.entry.why.as_deref().map(ask_model::sentence).filter(|why| !why.is_empty()),
                ),
        ),
        (None, None) => None,
    };
    if let Some(live) = state.live.as_mut() {
        live.recall = Recall::with_entries(state.recall.entries().to_vec());
    }
    if had_open && state.live.is_none() {
        state.focus_reply = true;
    }
}

/// What the Reader reports for what the owner did on the live card, along the card's route.
fn action_for(live: &Live, effect: Effect) -> Option<Action> {
    let ledger = live.route == Route::Chat;
    let reply = match effect {
        Effect::Nothing | Effect::TypeOther => return None,
        Effect::Send(given) => Reply::Answered(given),
        Effect::Skip => Reply::Skipped,
        Effect::Chat(text) => Reply::Chat(text),
        Effect::GoWithPicks if ledger => Reply::Answered(vec![live.card.question().pick_given()?]),
        Effect::GoWithPicks => return Some(Action::GoWithPicks),
    };
    Some(if ledger { Action::Ledger(reply) } else { Action::Ask(live.seq, reply) })
}

/// The tool call waiting for permission as (tool, what it does), when the newest row is one.
fn permission_tool(rows: &Rows, root: Option<&Path>) -> Option<(String, String)> {
    let tool = rows.waiting_tool()?;
    let line = split_label(&tool.label, root);
    Some((line.name.to_owned(), format!("{}{}", line.dir, line.leaf)))
}

fn agents_facts<'a>(
    list: &'a crate::subagents_model::List,
    state: &ViewState,
) -> subagents_view::Facts<'a> {
    subagents_view::Facts { list, folded: state.agents_folded, opened: state.agents_opened }
}

/// The call the card asks about. The held request has it uncut; a CLI without one gives the short
/// line of its transcript. A file is shown from the tab's folder.
fn permission_call(
    rows: &Rows,
    root: Option<&Path>,
    held: Option<&HeldPermission>,
) -> Option<(String, String)> {
    let Some((tool, argument)) = held.and_then(HeldPermission::call) else {
        return permission_tool(rows, root);
    };
    let is_file = matches!(ToolKind::of(tool), ToolKind::Edit | ToolKind::Read);
    let shown = if is_file {
        let label = format!("{tool}  {argument}");
        let line = split_label(&label, root);
        format!("{}{}", line.dir, line.leaf)
    } else {
        argument.to_owned()
    };
    Some((tool.to_owned(), shown))
}

fn permission_answers(source: Option<Source>) -> Vec<Answer> {
    reader_keys::answers(source).iter().map(|(answer, _)| *answer).collect()
}

fn permission_height(ui: &Ui, width: f32, facts: &Facts<'_>, rows: &Rows) -> f32 {
    let tool = permission_call(rows, facts.root, facts.held);
    let ask = permission_card::Ask {
        tool: tool.as_ref().map(|(name, argument)| (name.as_str(), argument.as_str())),
        time: None,
        answers: &permission_answers(facts.source),
        always: facts.held.and_then(HeldPermission::always),
        keys: facts.seat.leads(),
    };
    permission_card::plan(ui, width, &ask).height
}

fn dock_height(ui: &Ui, width: f32, facts: &Facts<'_>, rows: &Rows, live: Option<&Live>) -> f32 {
    match (facts.prompt, live) {
        (_, Some(live)) => live.height(),
        (Some(Prompt::Permission), None) => permission_height(ui, width, facts, rows),
        (Some(Prompt::Question), None) => STRIP_H,
        (None, None) if facts.move_on.is_some() => move_on::HEIGHT,
        (None, None) => 0.0,
    }
}

pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    rows: &Rows,
    state: &mut ViewState,
    facts: &Facts<'_>,
) -> Vec<Action> {
    let mut actions = Vec::new();
    if state.seat != facts.seat && state.scroll.following() {
        state.stick_pending = true;
    }
    state.seat = facts.seat;
    let composing = facts.ready.filter(|_| rows.len() == 0 && facts.prompt.is_none());
    state.composing = composing.is_some();
    if facts.seat.leads() {
        keep_keyboard(ui.ctx(), state.box_id());
    }
    if facts.seat != Seat::Peek {
        ui.painter().rect_filled(rect, 0.0, brand::ground());
    }
    take_permission_keys(ui, state, facts);
    let pass = ui.ctx().cumulative_pass_nr();
    if reader_scroll::returned(state.last_pass, pass) && state.scroll.following() {
        state.stick_pending = true;
    }
    let focused = ui.input(|i| i.viewport().focused.unwrap_or(false));
    state.last_look.frame(focused, reader_scroll::returned(state.last_pass, pass), now_ms());
    state.last_pass = Some(pass);
    let shown = live_row(rows, facts.turn);
    let ledger_ask = facts.ask.filter(|_| shown.is_none() && facts.prompt.is_none());
    sync_live(state, shown, ledger_ask);
    let live_seq = state.live.as_ref().map(|live| live.seq);
    let card_open = state.live.as_ref().is_some_and(|live| !live.is_folded());
    let input_h = if composing.is_some() {
        composer::height(ui, state.box_id(), &state.reply, rect)
    } else {
        let mode = reply_mode(facts, state);
        let beside = (mode, facts.working, facts.account);
        composer::height_beside(ui, state.box_id(), &state.reply, rect, beside)
    };
    let input = Rect::from_min_max(pos2(rect.left(), rect.bottom() - input_h), rect.max);
    let reason = facts.reply_blocked.filter(|_| composing.is_none());
    let reason_h = if reason.is_some() { reply_reason::HEIGHT } else { 0.0 };
    let above = input.top() - reason_h;
    let dock_h = dock_height(ui, rect.width(), facts, rows, state.live.as_ref());
    let strip = Rect::from_min_max(pos2(rect.left(), above - dock_h), pos2(rect.right(), above));
    let review_h = facts.review.as_ref().map_or(0.0, |review| {
        review_view::height(review.draft, rect.height() - input_h - reason_h - dock_h)
    });
    let review_band = Rect::from_min_max(
        pos2(rect.left(), strip.top() - review_h),
        pos2(rect.right(), strip.top()),
    );
    if state.held_edit.as_ref().is_some_and(|(id, _)| state.line.text_of(*id).is_none()) {
        state.held_edit = None;
    }
    let free_h = rect.height() - input_h - reason_h - dock_h - review_h;
    let held_h = held_view::height(ui, rect.width(), (state.line.len(), state.held_edit.is_some()))
        .min((free_h / 2.0).max(0.0));
    let held_band = Rect::from_min_max(
        pos2(rect.left(), review_band.top() - held_h),
        pos2(rect.right(), review_band.top()),
    );
    let agents_h = facts.agents.filter(|_| composing.is_none()).map_or(0.0, |list| {
        let room = (free_h - held_h).max(0.0) * AGENTS_SHARE;
        subagents_view::height(agents_facts(list, state), room)
    });
    let agents_band = Rect::from_min_max(
        pos2(rect.left(), held_band.top() - agents_h),
        pos2(rect.right(), held_band.top()),
    );
    let body = Rect::from_min_max(rect.min, pos2(rect.right(), agents_band.top()));
    if let Some(blocked) = reason {
        let band = Rect::from_min_max(pos2(rect.left(), above), pos2(rect.right(), input.top()));
        if reply_reason::show(ui, band, blocked) {
            actions.push(Action::Resume);
        }
    }
    if held_h > 0.0 {
        let note = if facts.working && support::of_source(facts.source).mid_turn.yes() {
            "Held by Tidewatch \u{b7} sent when Claude's input box is free"
        } else if facts.working {
            "Held by Tidewatch \u{b7} sent when the agent finishes its turn"
        } else if reason.is_some() {
            "Held by Tidewatch \u{b7} sent when the agent is running again"
        } else {
            match state.line.items()[0].until {
                Until::Free => "Held by Tidewatch \u{b7} sent as soon as the agent is free",
                Until::TurnEnds => "Held by Tidewatch \u{b7} sent when the agent's turn ends",
                Until::Owner => "Kept from before the restart \u{b7} sent when you press Send now",
            }
        };
        let shown = held_view::Shown {
            items: state.line.items(),
            editing: state.held_edit.as_mut().map(|(id, buffer)| (*id, buffer)),
            focus_edit: &mut state.focus_held_edit,
            note,
        };
        for out in held_view::show(ui, held_band, shown) {
            state.apply_held(out, &mut actions);
        }
    }
    if let Some(list) = facts.agents.filter(|_| agents_h > 0.0) {
        for out in subagents_view::show(ui, agents_band, agents_facts(list, state)) {
            match out {
                subagents_view::Out::Fold => state.agents_folded = !state.agents_folded,
                subagents_view::Out::Open => state.agents_opened = !state.agents_opened,
                subagents_view::Out::Read(index) => {
                    actions.push(Action::SubAgent(list.rows[index].id.clone()));
                }
            }
        }
    }
    if let Some(review) = facts.review.as_ref().filter(|_| review_h > 0.0) {
        let asked = review_view::show(ui, review_band, &mut state.review, review);
        actions.extend(asked.into_iter().map(Action::Review));
    }
    let box_id = state.box_id();
    if let Some(ready) = composing {
        note_box(ui.ctx(), COMPOSERS, box_id);
        agent_ready::empty_state(ui, body, ready);
        let draft = Draft { text: &mut state.reply, focus: &mut state.focus_reply, recall: None };
        let files = (!state.files_root.as_os_str().is_empty())
            .then_some(at_files::Source { root: &state.files_root, paths: &state.files });
        if let Some(text) = agent_ready::composer(ui, input, draft, (ready, files, box_id)) {
            actions.push(Action::Reply(text));
            state.jump_to_latest();
        }
        return actions;
    }
    transcript(
        ui,
        body,
        rows,
        state,
        (facts.tab, facts.root, facts.pr),
        facts.review.as_ref(),
        (live_seq, facts.profile),
        (facts.face, facts.turn == Turn::Running, facts.prompt == Some(Prompt::Permission)),
        None,
        &mut actions,
    );
    let enter_free = enter_is_free(ui, state, facts);
    if let Some(live) = state.live.as_mut() {
        let grab = if card_open { facts.seat.leads() } else { enter_free };
        live.picks = match live.route {
            Route::Chat => usize::from(live.card.question().pick_given().is_some()),
            Route::ClaudeMenu | Route::HeldCall => question_bulk::plan(rows).count(),
        };
        let dock = Rect::from_min_max(rect.min, pos2(rect.right(), above));
        let effect = question_view::live_card(ui, dock, live, facts.profile, grab);
        actions.extend(action_for(live, effect));
    } else if let Some(prompt) = facts.prompt {
        actions.extend(prompt_strip(
            ui,
            strip,
            prompt,
            facts.source,
            rows,
            (facts.root, &state.zone, facts.held),
            permission_keys(state.permission_at, facts, ui.input(|input| input.time)),
        ));
    } else if let Some(line) = facts.move_on {
        actions.extend(move_on::show(ui, strip, line, enter_free).map(Action::MoveOn));
    }
    let mut input_ui =
        ui.new_child(UiBuilder::new().max_rect(input.shrink2(vec2(INSET, composer::GAP_Y))));
    let mode = reply_mode(facts, state);
    let draft = Draft {
        text: &mut state.reply,
        focus: &mut state.focus_reply,
        recall: Some(&mut state.recall),
    };
    let files = (!state.files_root.as_os_str().is_empty())
        .then_some(at_files::Source { root: &state.files_root, paths: &state.files });
    let up = if state.line.len() > 0 {
        Some(composer::Up::EditHeld)
    } else {
        (facts.working && rows.can_take_back()).then_some(composer::Up::TakeBack)
    };
    let outcome = reply_box(
        &mut input_ui,
        box_id,
        draft,
        facts.reply_blocked,
        (&state.commands, state.ghost.text(), files),
        (facts.working, up, facts.account, mode),
    );
    if outcome.switched {
        state.aside_on = !state.aside_on;
        state.focus_reply = true;
    }
    if let Some(question) = outcome.asked {
        state.aside_on = false;
        actions.push(Action::Aside(AsideAction::Ask(question)));
        state.jump_to_latest();
    }
    if let Some(text) = outcome.sent {
        let card = state.live.as_ref().filter(|_| !is_command(&text));
        let answer = card.and_then(|live| action_for(live, Effect::Chat(text.clone())));
        actions.push(answer.unwrap_or(Action::Reply(text)));
        state.jump_to_latest();
    }
    if outcome.stop {
        actions.push(Action::Stop);
    }
    match outcome.up {
        Some(composer::Up::EditHeld) => {
            if let Some(id) = state.line.newest_id() {
                state.begin_edit_held(id);
            }
        }
        Some(composer::Up::TakeBack) => actions.push(Action::TakeBack),
        None => {}
    }
    actions
}

/// What a sub-agent's chat is drawn with.
pub(crate) struct ChatFacts<'a> {
    /// Keeps this chat's scroll place apart from every tab's Reader.
    pub(crate) key: u64,
    /// What the sub-agent's own turns are signed with.
    pub(crate) agent: &'a str,
    /// The agent that wrote the sub-agent's prompt.
    pub(crate) parent: Parent<'a>,
    pub(crate) running: bool,
}

/// The rows of a transcript alone, in `body`: the Reader's own bubbles, tool chips and markdown,
/// with no reply box, question card or review card, and nothing a click on them could send.
pub(crate) fn show_chat(
    ui: &mut Ui,
    body: Rect,
    rows: &Rows,
    state: &mut ViewState,
    facts: &ChatFacts<'_>,
) {
    ui.painter().rect_filled(body, 0.0, brand::ground());
    let pass = ui.ctx().cumulative_pass_nr();
    if reader_scroll::returned(state.last_pass, pass) && state.scroll.following() {
        state.stick_pending = true;
    }
    state.last_pass = Some(pass);
    let face = Face::of(facts.agent, "claude", None);
    let mut unsent = Vec::new();
    transcript(
        ui,
        body,
        rows,
        state,
        (facts.key, None, None),
        None,
        (None, facts.agent),
        (Some(&face), facts.running, false),
        Some(facts.parent),
        &mut unsent,
    );
}

/// The part of `body` the rows scroll in and, while the view is not following, the slot of the
/// "Jump to latest" pill. The pill gets a strip of its own under the rows, so it never covers the
/// last row; a body too short to spare the strip lets the pill float over it.
fn jump_split(body: Rect, following: bool) -> (Rect, Option<Rect>) {
    if following {
        return (body, None);
    }
    let strip = if body.height() >= 4.0 * JUMP_STRIP { JUMP_STRIP } else { JUMP_H };
    let slot = Rect::from_center_size(
        pos2(body.center().x, body.bottom() - strip / 2.0),
        vec2(JUMP_W, JUMP_H),
    );
    let rows = if strip == JUMP_STRIP {
        Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - strip))
    } else {
        body
    };
    (rows, Some(slot))
}

/// Apart from the ids of pull request cards and sent records, which share the height store.
fn aside_height_key(at_ms: i64) -> u64 {
    at_ms.unsigned_abs() | 1 << 62
}

#[allow(clippy::too_many_arguments)]
fn transcript(
    ui: &mut Ui,
    body: Rect,
    rows: &Rows,
    state: &mut ViewState,
    (tab, root, pr): (u64, Option<&Path>, Option<PrData<'_>>),
    review: Option<&ReviewFacts<'_>>,
    (live_seq, profile): (Option<u64>, &str),
    (face, running, waiting): (Option<&Face>, bool, bool),
    parent: Option<Parent<'_>>,
    actions: &mut Vec<Action>,
) {
    if rows.len() == 0 {
        ui.painter().text(
            body.center(),
            Align2::CENTER_CENTER,
            "Waiting for the agent's first message...",
            FontId::proportional(14.0),
            brand::muted(),
        );
        return;
    }
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let scrolled_up =
        ui.input(|i| i.smooth_scroll_delta.y > 0.0) && pointer.is_some_and(|p| body.contains(p));
    let grabbing_bar = ui.input(|i| i.pointer.primary_down())
        && pointer.is_some_and(|p| body.contains(p) && p.x > body.right() - SCROLLBAR_GRAB_W);
    if scrolled_up || grabbing_bar {
        state.scroll.release();
    }
    let dev_up = if state.content_h > 0.0 { state.dev_up.take() } else { None };
    state.dev_hold |= dev_up.is_some();
    if state.dev_hold {
        state.scroll.release();
    }
    let (view, jump) = jump_split(body, state.scroll.following());
    let strip_h = body.height() - view.height();
    let shift = std::mem::take(&mut state.strip_shift);
    if std::mem::replace(&mut state.strip_h, strip_h) < strip_h {
        state.strip_shift = strip_h;
    }
    let width = view.width() - 2.0 * INSET;
    state.heights.for_width(width);
    state.pr_heights.for_width(width);
    let newest = rows.newest_seq().map_or(0, |seq| seq + 1) + rows.queued_len() as u64;
    if newest != state.seen_rows {
        state.seen_rows = newest;
        state.stick_pending = true;
    }
    if (view.height() - state.body_h).abs() > 0.5 {
        state.body_h = view.height();
        state.stick_pending = true;
    }
    let follow = state.scroll.following();
    let scroll_down = follow && std::mem::take(&mut state.stick_pending);
    let run = if running { reader_turns::Run::Working } else { reader_turns::Run::Idle };
    state.refresh_turns(rows, run);
    let ViewState {
        heights,
        pr_heights,
        folds,
        finds,
        tidewatch_open,
        turns,
        zone,
        pastes,
        fresh_after_ms,
        asides,
        long_step,
        last_look,
        ..
    } = state;
    let Some((_, _, layout)) = turns.as_ref() else { return };
    let left_ms = last_look.line(rows.stamped().map(|(row, at)| (&row.kind, at)));
    let scene = Scene {
        left_ms,
        root,
        pastes: pastes.as_deref(),
        profile,
        face,
        zone,
        now_ms: now_ms(),
        fresh_after_ms: *fresh_after_ms,
        waiting,
        long_step: long_step.as_ref().filter(|_| !waiting),
        parent,
    };
    let mut line_due = left_ms;
    let ready_card = !running && live_seq.is_none() && !waiting && parent.is_none();
    let footer_key = layout
        .groups
        .last()
        .filter(|group| !group.live && !group.texts.is_empty())
        .map(|group| group.key);
    let last_request =
        rows.stamped().enumerate().filter(|(_, (row, _))| row.kind == Kind::User).last();
    let mut request_at: Option<(f32, f32)> = None;
    let mut bubbles: Vec<(BubbleAction, String, Option<u64>)> = Vec::new();
    let mut picture_lost = false;
    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(view));
    if let Some(id) = state.scroll_id.filter(|_| shift > 0.0)
        && let Some(mut saved) = egui::scroll_area::State::load(ui.ctx(), id)
    {
        saved.offset.y += shift;
        saved.store(ui.ctx(), id);
    }
    let out = ScrollArea::vertical()
        .id_salt(("reader-scroll", tab))
        .auto_shrink([false, false])
        .show(&mut body_ui, |ui| {
            if let Some(pixels) = dev_up {
                ui.scroll_with_delta(vec2(0.0, pixels));
            }
            ui.add_space(8.0);
            if rows.dropped() > 0 {
                let text = format!("{} earlier entries are not shown", rows.dropped());
                ui.horizontal(|ui| {
                    ui.add_space(INSET);
                    ui.label(RichText::new(text).size(12.0).color(brand::muted()));
                });
            }
            let clip = ui.clip_rect();
            let (list, stamps): (Vec<&Row>, Vec<Option<i64>>) = rows.stamped().unzip();
            let cards = pr.map_or(&[][..], |pr| pr.cards());
            let told = rows.timed();
            let in_timeline = |index: usize| {
                layout.asides.get(&index).is_some_and(|group| {
                    turn_view::in_timeline(list[index], &layout.groups[*group])
                })
            };
            let gone = |place: &Place| match *place {
                Place::Row(index) => {
                    layout.slots[index] == Slot::Hidden
                        || in_timeline(index)
                        || (matches!(list[index].kind, Kind::Tidewatch(_))
                            && rows.said_for(list[index].seq).is_some_and(Record::dropped))
                }
                Place::Said(n) => told[n].dropped(),
                Place::Card(_) | Place::Aside(_) => false,
            };
            let shown = pr_timeline::places(rows, cards, &asides.times())
                .into_iter()
                .filter(|place| !gone(place));
            let quiet_of = |place: Place| match place {
                Place::Said(n) => Some(told[n]).filter(|record| record.quiet()),
                Place::Row(index) if matches!(list[index].kind, Kind::Tidewatch(_)) => {
                    rows.said_for(list[index].seq).filter(|record| record.quiet())
                }
                _ => None,
            };
            for (n, entry) in quiet_notes::fold(shown, quiet_of).into_iter().enumerate() {
                if let Some(left) = line_due {
                    let (from, inside) = match &entry {
                        Entry::Quiet(run) => (run.first().map(|record| record.at_ms), false),
                        Entry::Place(Place::Row(index)) => match layout.slots[*index] {
                            Slot::Group(n) => {
                                let group = &layout.groups[n];
                                let newer =
                                    |beat: &reader_turns::Beat| beat.at.is_some_and(|at| at > left);
                                (group.started_ms, group.beats.iter().any(newer))
                            }
                            _ => (stamps[*index], false),
                        },
                        Entry::Place(Place::Card(index)) => (Some(cards[*index].at_ms), false),
                        Entry::Place(Place::Said(index)) => (Some(told[*index].at_ms), false),
                        Entry::Place(Place::Aside(index)) => {
                            (Some(asides.items()[*index].at_ms), false)
                        }
                    };
                    let after = from.is_some_and(|at| at > left);
                    if after && n > 0 {
                        ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            left_off::line(ui, width, left, scene.zone);
                        });
                    }
                    if after || inside {
                        line_due = None;
                    }
                }
                let top = ui.next_widget_position().y;
                let place = match entry {
                    Entry::Quiet(run) => {
                        let id = quiet_notes::key(&run);
                        let height = pr_heights.height_or(id, tidewatch_view::QUIET_GUESS_H);
                        if top + height < clip.top() - OVERSCAN || top > clip.bottom() + OVERSCAN {
                            ui.allocate_space(vec2(width, height));
                            continue;
                        }
                        let drawn = ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                let shown = tidewatch_view::Quiet {
                                    run: &run,
                                    zone: scene.zone,
                                    open: tidewatch_open.contains(&id),
                                };
                                tidewatch_view::quiet(ui, &shown)
                            })
                        });
                        pr_heights.record(id, drawn.response.rect.height());
                        let Clicked { toggled, click } = drawn.inner.inner;
                        if toggled {
                            reader_turns::toggle(tidewatch_open, id);
                        }
                        actions.extend(click.map(Action::Tidewatch));
                        continue;
                    }
                    Entry::Place(place) => place,
                };
                let (key, height) = match place {
                    Place::Row(index) => match layout.slots[index] {
                        Slot::Group(n) => {
                            let group = &layout.groups[n];
                            (
                                None,
                                heights.height_with(group.key, |w| {
                                    turn_guess(
                                        &list,
                                        group,
                                        reader_turns::fold_open(folds, group),
                                        w,
                                    )
                                }),
                            )
                        }
                        _ => (None, heights.height(list[index])),
                    },
                    Place::Card(index) => {
                        (Some(cards[index].id), pr_heights.height(cards[index].id))
                    }
                    Place::Said(index) => (Some(told[index].id), pr_heights.height(told[index].id)),
                    Place::Aside(index) => {
                        let id = aside_height_key(asides.items()[index].at_ms);
                        (Some(id), pr_heights.height(id))
                    }
                };
                if let (Place::Row(index), Some((last, _))) = (place, last_request)
                    && index == last
                {
                    request_at = Some((top - clip.top(), height));
                }
                if top + height < clip.top() - OVERSCAN || top > clip.bottom() + OVERSCAN {
                    ui.allocate_space(vec2(width, height));
                    continue;
                }
                match (place, pr) {
                    (Place::Row(index), _) => {
                        let row = list[index];
                        let slot = layout.slots[index];
                        let drawn = ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                match slot {
                                    Slot::Group(n) => {
                                        let group = &layout.groups[n];
                                        let shows_footer = footer_key == Some(group.key);
                                        let end = shows_footer
                                            .then_some(turn_view::End { finds, card: ready_card });
                                        if turn_view::turn(
                                            ui,
                                            &scene,
                                            &list,
                                            group,
                                            folds,
                                            (width, end),
                                        ) {
                                            actions.push(Action::SeeChanges);
                                        }
                                    }
                                    _ if matches!(row.kind, Kind::Tidewatch(_)) => {
                                        if let Some(record) = rows.said_for(row.seq) {
                                            let fresh = reader_chat_view::is_fresh(
                                                stamps[index],
                                                scene.fresh_after_ms,
                                            );
                                            let click = reader_chat_view::told(
                                                ui,
                                                row,
                                                record,
                                                stamps[index],
                                                scene.zone,
                                                (width, scene.pastes),
                                                fresh,
                                            );
                                            actions.extend(click.map(Action::Tidewatch));
                                        }
                                    }
                                    _ if row.kind == Kind::User => {
                                        let fresh = reader_chat_view::is_fresh(
                                            stamps[index],
                                            scene.fresh_after_ms,
                                        );
                                        let shown = (width, scene.pastes);
                                        let click = reader_chat_view::user(
                                            ui,
                                            row,
                                            stamps[index],
                                            scene.zone,
                                            shown,
                                            fresh,
                                            scene.parent,
                                        );
                                        if let Some(click) = click {
                                            let (text, lost) = pictures::with_picture_paths(
                                                &row.text,
                                                &row.pictures,
                                                scene.pastes,
                                            );
                                            bubbles.push((click, text, None));
                                            picture_lost |= lost;
                                        }
                                    }
                                    _ => {
                                        let asked = draw_row(
                                            ui,
                                            row,
                                            review,
                                            live_seq,
                                            (profile, stamps[index], scene.zone),
                                        );
                                        actions.extend(asked.into_iter().map(Action::Review));
                                    }
                                }
                            })
                        });
                        let key = match slot {
                            Slot::Group(n) => layout.groups[n].key,
                            _ => row.seq,
                        };
                        heights.record(key, drawn.response.rect.height());
                    }
                    (Place::Card(index), Some(pr)) => {
                        let drawn = ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.add_space(6.0);
                                let clicked = pr_cards_view::card(ui, &pr, index);
                                ui.add_space(6.0);
                                clicked
                            })
                        });
                        if let Some(id) = key {
                            pr_heights.record(id, drawn.response.rect.height());
                        }
                        actions.extend(drawn.inner.inner.map(Action::Pr));
                    }
                    (Place::Card(_), None) => {}
                    (Place::Aside(index), _) => {
                        let drawn = ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                let item = &asides.items()[index];
                                aside_view::show(ui, item, (width, scene.pastes), scene.zone)
                            })
                        });
                        if let Some(id) = key {
                            pr_heights.record(id, drawn.response.rect.height());
                        }
                        let click = drawn.inner.inner;
                        actions.extend(click.map(|c| Action::Aside(AsideAction::Card(c))));
                    }
                    (Place::Said(index), _) => {
                        let record = told[index];
                        let drawn = ui.horizontal(|ui| {
                            ui.add_space(INSET);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                let row = Row {
                                    seq: record.id,
                                    kind: Kind::Tidewatch(record.reason),
                                    text: record.text.clone(),
                                    pictures: Vec::new(),
                                    end_turn: false,
                                };
                                let fresh = reader_chat_view::is_fresh(
                                    Some(record.at_ms),
                                    scene.fresh_after_ms,
                                );
                                reader_chat_view::told(
                                    ui,
                                    &row,
                                    record,
                                    Some(record.at_ms),
                                    scene.zone,
                                    (width, scene.pastes),
                                    fresh,
                                )
                            })
                        });
                        if let Some(id) = key {
                            pr_heights.record(id, drawn.response.rect.height());
                        }
                        actions.extend(drawn.inner.inner.map(Action::Tidewatch));
                    }
                }
            }
            let time = ui.input(|i| i.time);
            if let Some(long) = scene.long_step.filter(|long| long.row) {
                let drawn = ui.horizontal(|ui| {
                    ui.add_space(INSET + reader_chat_view::TEXT_LEFT);
                    ui.vertical(|ui| {
                        ui.set_width(reader_chat_view::agent_width(width));
                        long_step_view::row(ui, long)
                    })
                });
                actions.extend(drawn.inner.inner);
            }
            for (n, queued) in rows.queued().enumerate() {
                let standing = queued.standing(now_ms());
                if queued.record.as_ref().is_some_and(Record::quiet) && !standing.needs_the_owner()
                {
                    continue;
                }
                let review = note_paste::parse(&queued.text).map(|review| review.label());
                let words = review.as_deref().unwrap_or(&queued.text);
                let drawn = ui.horizontal(|ui| {
                    ui.add_space(INSET);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        reader_chat_view::queued(
                            ui,
                            (words, queued.record.as_ref()),
                            u64::MAX - n as u64,
                            (standing, time),
                            width,
                        )
                    })
                });
                if let Some(click) = drawn.inner.inner {
                    bubbles.push((click, queued.text.clone(), Some(queued.id)));
                }
                if standing == Standing::Waiting {
                    ui.ctx().request_repaint_after(QUEUED_FRAME);
                }
            }
            if rows.auto_paused() {
                tidewatch_view::paused_line(ui, width);
            }
            if running && layout.awaiting {
                ui.horizontal(|ui| {
                    ui.add_space(INSET);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        reader_chat_view::pending(ui, &scene, width);
                    });
                });
            }
            if let Some(pr) = pr {
                let tail = ui.horizontal(|ui| {
                    ui.add_space(INSET);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        pr_cards_view::tail(ui, &pr)
                    })
                });
                actions.extend(tail.inner.inner.map(Action::Pr));
            }
            ui.add_space(12.0);
            if scroll_down {
                ui.scroll_to_cursor_animation(Some(Align::BOTTOM), ScrollAnimation::none());
            }
        });
    for click in bubbles {
        state.apply_bubble(click, actions);
    }
    if picture_lost {
        actions.push(Action::Toast(PICTURE_LOST));
    }
    let max_offset = (out.content_size.y - out.inner_rect.height()).max(0.0);
    state.scroll.settle(out.state.offset.y, max_offset);
    state.scroll_id = Some(out.id);
    if state.dev_hold {
        state.scroll.release();
    }
    #[cfg(test)]
    {
        state.settled_at = (out.state.offset.y, max_offset);
    }
    if (out.content_size.y - state.content_h).abs() > 0.5 {
        state.content_h = out.content_size.y;
        state.stick_pending = true;
        ui.ctx().request_repaint();
    }
    if let Some((top, _)) = request_at.filter(|(top, height)| top + height < PIN_FROM)
        && parent.is_none()
        && view.height() >= PIN_MIN_VIEW
        && let Some((_, (row, at))) = last_request
    {
        let pin = Rect::from_min_size(
            pos2(view.left() + INSET, view.top() + PIN_TOP),
            vec2(width, left_off::PIN_H),
        );
        let time = at.and_then(|at| crate::job_model::clock_label(at, &state.zone));
        if left_off::pin(ui, pin, &row.text, time.as_deref()).clicked()
            && let Some(mut saved) = egui::scroll_area::State::load(ui.ctx(), out.id)
        {
            saved.offset.y = (saved.offset.y + top).max(0.0);
            saved.store(ui.ctx(), out.id);
            state.scroll.release();
            state.stick_pending = false;
            ui.ctx().request_repaint();
        }
    }
    if let Some(slot) = jump.filter(|_| !state.scroll.following())
        && reader_chat_view::jump_pill(ui, slot, "Jump to latest").clicked()
    {
        state.scroll.jump_to_latest();
        state.stick_pending = true;
        ui.ctx().request_repaint();
    }
}

fn draw_row(
    ui: &mut Ui,
    row: &Row,
    review: Option<&ReviewFacts<'_>>,
    live_seq: Option<u64>,
    (profile, stamp, zone): (&str, Option<i64>, &TimeZone),
) -> Vec<ReviewAction> {
    match &row.kind {
        Kind::Review(ids) => return review_row_view::show(ui, ids, &row.text, review),
        Kind::Question(question) => {
            if live_seq != Some(row.seq) {
                let time = stamp.and_then(|at| clock_label(at, zone));
                question_view::summary(ui, question, profile, time.as_deref());
            }
        }
        Kind::User | Kind::Tidewatch(_) | Kind::Assistant | Kind::Tool(_) => {}
        Kind::Compacted => {
            let time = stamp.and_then(|at| clock_label(at, zone));
            draw_compaction(ui, time.as_deref());
        }
        Kind::SlashCommand => {
            let time = stamp.and_then(|at| clock_label(at, zone));
            reader_chat_view::slash_command(ui, &row.text, time.as_deref());
        }
        Kind::CommandOutput => reader_chat_view::command_output(ui, &row.text),
        Kind::Notice => {
            Frame::new()
                .fill(brand::red_fill())
                .stroke(Stroke::new(1.0, brand::red_line()))
                .corner_radius(CornerRadius::same(CARD_RADIUS))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&row.text).color(brand::red()));
                });
        }
    }
    Vec::new()
}

fn turn_guess(list: &[&Row], group: &reader_turns::Group, open: bool, width: f32) -> f32 {
    let texts: Vec<&str> = group.texts.iter().map(|index| list[*index].text.as_str()).collect();
    reader_scroll::estimate_turn(&texts, group.calls.len(), (group.live, open), width)
}

fn draw_compaction(ui: &mut Ui, time: Option<&str>) {
    ui.add_space(10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let painter = ui.painter();
    let text = match time {
        Some(time) => format!("Earlier messages summarised to free up room \u{b7} {time}"),
        None => "Earlier messages summarised to free up room".to_owned(),
    };
    let galley = painter.layout_no_wrap(text, body(12.0), brand::muted());
    let width = 13.0 + 8.0 + galley.size().x;
    let left = rect.center().x - width / 2.0;
    let mid = rect.center().y;
    let line = Stroke::new(1.0, brand::item_line());
    painter.hline(rect.left()..=(left - 14.0).max(rect.left()), mid, line);
    painter.hline((left + width + 14.0).min(rect.right())..=rect.right(), mid, line);
    let icon = Stroke::new(1.3, brand::muted());
    for (y, from, to) in [(-4.5, 0.0, 13.0), (0.0, 2.0, 11.0), (4.5, 4.0, 9.0)] {
        painter.line_segment([pos2(left + from, mid + y), pos2(left + to, mid + y)], icon);
    }
    painter.galley(pos2(left + 21.0, mid - galley.size().y / 2.0), galley, brand::muted());
    ui.add_space(10.0);
}

/// A tool row's label split for drawing: the tool, then the folder and leaf of its path.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ToolLine<'a> {
    pub(crate) name: &'a str,
    pub(crate) dir: String,
    pub(crate) leaf: String,
}

/// Splits a `Name  argument` label, with the worktree's own folder taken off every path.
pub(crate) fn split_label<'a>(label: &'a str, root: Option<&Path>) -> ToolLine<'a> {
    let (name, argument) = label.split_once("  ").unwrap_or((label, ""));
    let argument = root.and_then(Path::to_str).map_or_else(
        || argument.to_owned(),
        |root| {
            root_forms(root).iter().fold(argument.to_owned(), |text, root| {
                if text == *root { ".".to_owned() } else { text.replace(&format!("{root}/"), "") }
            })
        },
    );
    let is_path = argument.contains('/') && !argument.contains(char::is_whitespace);
    match argument.rfind('/').filter(|_| is_path) {
        Some(at) => {
            ToolLine { name, dir: argument[..=at].to_owned(), leaf: argument[at + 1..].to_owned() }
        }
        None => ToolLine { name, dir: String::new(), leaf: argument },
    }
}

/// A folder as written with and without macOS's `/private` in front, which `/tmp` and `/var` hide.
fn root_forms(root: &str) -> Vec<String> {
    let root = root.trim_end_matches('/');
    let other = match root.strip_prefix("/private") {
        Some(rest) if rest.starts_with('/') => rest.to_owned(),
        _ => format!("/private{root}"),
    };
    let mut forms = vec![root.to_owned(), other];
    forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
    forms
}

/// The first lines of a tool's output, with a count of what was cut.
pub(crate) fn output_preview(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= OUTPUT_MAX_LINES {
        return output.to_owned();
    }
    let text = lines[..OUTPUT_MAX_LINES].join("\n");
    let hidden = lines.len() - OUTPUT_MAX_LINES;
    format!("{text}\n... {hidden} more lines")
}

fn prompt_strip(
    ui: &mut Ui,
    strip: Rect,
    prompt: Prompt,
    source: Option<Source>,
    rows: &Rows,
    (root, zone, held): (Option<&Path>, &TimeZone, Option<&HeldPermission>),
    keys: bool,
) -> Vec<Action> {
    let mut actions = Vec::new();
    if prompt == Prompt::Permission {
        let tool = permission_call(rows, root, held);
        let strip = strip.shrink2(vec2(0.0, 4.0));
        let time = rows.stamped().last().and_then(|(_, at)| clock_label(at?, zone));
        let ask = permission_card::Ask {
            tool: tool.as_ref().map(|(name, argument)| (name.as_str(), argument.as_str())),
            time: time.as_deref(),
            answers: &permission_answers(source),
            always: held.and_then(HeldPermission::always),
            keys,
        };
        match permission_card::show(ui, strip, &ask) {
            Some(PermissionClick::Answer(answer)) => actions.push(Action::Answer(answer)),
            Some(PermissionClick::SwitchToTerminal) => actions.push(Action::SwitchToTerminal),
            None => {}
        }
        return actions;
    }
    let card = strip.shrink2(vec2(INSET, 4.0));
    paint_item(ui.painter(), card, false);
    light::wash(ui.painter(), card, CARD_RADIUS, brand::orange());
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .max_rect(card.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = 6.0;
    let answers = match prompt {
        Prompt::Permission => reader_keys::answers(source),
        Prompt::Question => &[],
    };
    if quiet_button(&mut buttons, "Switch to terminal", true, Size::Compact).clicked() {
        actions.push(Action::SwitchToTerminal);
    }
    for (answer, _) in answers.iter().rev() {
        let clicked = if *answer == Answer::Allow {
            primary_button(&mut buttons, answer.label(), true, Size::Compact)
        } else {
            quiet_button(&mut buttons, answer.label(), true, Size::Compact)
        }
        .clicked();
        if clicked {
            actions.push(Action::Answer(*answer));
        }
    }
    let left = card.left() + 16.0;
    let galley = ellipsized(
        ui.painter(),
        prompt_text(prompt, !answers.is_empty()),
        body(13.0),
        brand::text(),
        buttons.min_rect().left() - 12.0 - left,
    );
    ui.painter().galley(pos2(left, card.center().y - galley.size().y / 2.0), galley, brand::text());
    actions
}

/// What the strip above the reply box says. A reply sent while it shows waits in the line until the
/// prompt is answered.
pub(crate) fn prompt_text(prompt: Prompt, has_buttons: bool) -> &'static str {
    match (prompt, has_buttons) {
        (Prompt::Permission, true) => "The agent is asking for permission",
        (Prompt::Permission, false) => {
            "The agent is asking for permission. Answer it in the terminal."
        }
        (Prompt::Question, _) => "The agent asked a question. Answer it in the terminal.",
    }
}

fn new_box_id() -> Id {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Id::new(("reply-box", NEXT.fetch_add(1, Ordering::Relaxed)))
}

const COMPOSERS: &str = "composer-boxes";
const REPLY_BOXES: &str = "reply-boxes";

fn note_box(ctx: &egui::Context, kind: &str, id: Id) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<IdSet>(Id::new(kind)).insert(id));
}

fn box_has_focus(ctx: &egui::Context, kind: &str) -> bool {
    let Some(focused) = ctx.memory(egui::Memory::focused) else { return false };
    ctx.data_mut(|data| data.get_temp_mut_or_default::<IdSet>(Id::new(kind)).contains(&focused))
}

pub(crate) fn composer_has_focus(ctx: &egui::Context) -> bool {
    box_has_focus(ctx, COMPOSERS)
}

pub(crate) fn reply_has_focus(ctx: &egui::Context) -> bool {
    box_has_focus(ctx, REPLY_BOXES)
}

const LEADING_BOX: &str = "leading-box";

/// The field that takes over from `held`: itself while it is still drawn, else the leading chat's
/// box when `held` was the box of a chat that is no longer on screen.
pub(crate) fn heir_of(ctx: &egui::Context, held: Id) -> Id {
    let boxes = [COMPOSERS, REPLY_BOXES];
    let was_a_box = ctx.data_mut(|data| {
        boxes
            .iter()
            .any(|kind| data.get_temp_mut_or_default::<IdSet>(Id::new(*kind)).contains(&held))
    });
    if !was_a_box || ctx.read_response(held).is_some() {
        return held;
    }
    ctx.data(|data| data.get_temp::<Id>(Id::new(LEADING_BOX))).unwrap_or(held)
}

/// The keyboard stays in the leading chat's box when that chat turns into another tab's.
fn keep_keyboard(ctx: &egui::Context, id: Id) {
    let key = Id::new(LEADING_BOX);
    let before = ctx.data(|data| data.get_temp::<Id>(key));
    ctx.data_mut(|data| data.insert_temp(key, id));
    if before.is_some_and(|before| before != id && ctx.memory(|memory| memory.has_focus(before))) {
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
}

/// How long a permission card is up before a number key answers it, so a digit that was on its way
/// to the reply box allows nothing.
const KEYS_AFTER: f64 = 0.6;

fn permission_keys(since: Option<f64>, facts: &Facts<'_>, now: f64) -> bool {
    facts.seat.leads() && facts.keys_free && since.is_some_and(|at| now - at >= KEYS_AFTER)
}

/// A permission card that comes up over an empty reply box takes the keyboard, so its number keys
/// work. Any other typing goes straight back to the box, with what was typed.
fn take_permission_keys(ui: &Ui, state: &mut ViewState, facts: &Facts<'_>) {
    let shown = facts.prompt == Some(Prompt::Permission) && facts.seat.leads();
    if !shown {
        if state.permission_at.take().is_some() && ui.memory(|m| m.focused().is_none()) {
            state.focus_reply = true;
        }
        return;
    }
    let now = ui.input(|input| input.time);
    if state.permission_at.is_none() {
        state.permission_at = Some(now);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(KEYS_AFTER));
        if state.reply.trim().is_empty() && !state.focus_reply {
            ui.memory_mut(|memory| memory.surrender_focus(state.box_id()));
        }
        return;
    }
    if !facts.keys_free || ui.memory(|memory| memory.focused().is_some()) {
        return;
    }
    let typed = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Text(text) if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        })
    });
    let is_key = |text: &str| matches!(text, "1" | "2" | "3");
    if let Some(text) = typed.filter(|text| !is_key(text)) {
        state.append_and_focus(ui.ctx(), &text);
    }
}

/// Whether Enter is the chat's to take: the leading chat, no dialog over it, and nothing but its
/// own empty reply box holding the keyboard.
fn enter_is_free(ui: &Ui, state: &ViewState, facts: &Facts<'_>) -> bool {
    let box_id = state.box_id();
    let keyboard_free = ui.memory(|memory| memory.focused().is_none_or(|id| id == box_id));
    facts.seat.leads() && facts.keys_free && keyboard_free && state.reply.trim().is_empty()
}

pub(crate) const REPLY_BLOCKED: &str = "Answer the prompt above first";

/// The reply box: the shared composer with the Reader's hint.
fn reply_mode(facts: &Facts<'_>, state: &ViewState) -> composer::Mode {
    if facts.aside { composer::Mode::ReplyOrAsk(state.aside_on) } else { composer::Mode::Reply }
}

pub(crate) fn reply_box(
    ui: &mut Ui,
    id: Id,
    draft: Draft<'_>,
    blocked: Option<Blocked>,
    (commands, ghost, files): (&[SlashEntry], Option<&str>, Option<at_files::Source<'_>>),
    (working, up, account, mode): (bool, Option<composer::Up>, Option<&str>, composer::Mode),
) -> Outcome {
    let hint = match mode {
        composer::Mode::ReplyOrAsk(true) => "Ask a copy of this chat",
        _ => blocked.map_or("Reply to the agent", Blocked::hint),
    };
    let spec =
        Spec { id, hint, enabled: true, commands, ghost, mode, stop: working, up, account, files };
    note_box(ui.ctx(), REPLY_BOXES, id);
    composer::show(ui, draft, &spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bubble_toolbar::{Placed, Tool, placed_id, tool_id};
    use crate::test_support::{painted_strings, painted_text_rects};
    use egui::{Event, Key, Modifiers, RawInput, TextEdit};

    const INPUT_H: f32 = composer::BOX_H + 2.0 * composer::GAP_Y;
    const REPLY_GAP_Y: f32 = composer::GAP_Y;
    const SEND: &str = crate::icons::Icon::Send.glyph();
    const STOP: &str = crate::icons::Icon::Stop.glyph();
    const EDIT: &str = crate::icons::Icon::Edit.glyph();
    const DELETE: &str = crate::icons::Icon::Remove.glyph();

    fn reply_box(
        ui: &mut Ui,
        text: &mut String,
        focus: &mut bool,
        commands: &[SlashEntry],
        ghost: Option<&str>,
    ) -> Option<String> {
        let draft = Draft { text, focus, recall: None };
        super::reply_box(
            ui,
            reply_id(),
            draft,
            None,
            (commands, ghost, None),
            (false, None, None, composer::Mode::Reply),
        )
        .sent
    }

    fn frame(
        ctx: &egui::Context,
        events: Vec<Event>,
        text: &mut String,
        focus: &mut bool,
    ) -> Option<String> {
        frame_with(ctx, events, text, focus, &[])
    }

    fn frame_with(
        ctx: &egui::Context,
        events: Vec<Event>,
        text: &mut String,
        focus: &mut bool,
        commands: &[SlashEntry],
    ) -> Option<String> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut sent = None;
        let _ = ctx.run_ui(raw, |ui| {
            sent = reply_box(ui, text, focus, commands, None);
        });
        sent
    }

    #[test]
    fn just_ask_reaches_the_copy_once_and_the_next_message_goes_to_the_agent() {
        let ctx = crate::fonts::test_context();
        let mut rows = Rows::default();
        rows.push(said("Hello"));
        let mut state =
            ViewState { reply: "why zod?".into(), aside_on: true, ..Default::default() };
        let run = |state: &mut ViewState, events: Vec<Event>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut actions = Vec::new();
            let _ = ctx.run_ui(raw, |ui| {
                let facts = Facts { aside: true, ..facts(None, Turn::Finished) };
                actions = show(ui, ui.max_rect(), &rows, state, &facts);
            });
            actions
        };
        run(&mut state, vec![]);
        run(&mut state, vec![]);
        let asked = run(&mut state, vec![enter()]);
        assert_eq!(asked, [Action::Aside(AsideAction::Ask("why zod?".into()))]);
        assert!(state.reply.is_empty() && !state.aside_on);
        state.reply = "use zod 4".into();
        run(&mut state, vec![]);
        assert_eq!(run(&mut state, vec![enter()]), [Action::Reply("use zod 4".into())]);
    }

    fn reply_id() -> Id {
        Id::new("reply-box")
    }

    fn said(text: &str) -> tidewatch_core::transcript::Entry {
        tidewatch_core::transcript::Entry {
            role: tidewatch_core::transcript::Role::Assistant,
            text: text.into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: true,
        }
    }

    fn enter() -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn enter_in_the_reply_box_sends_the_text_and_clears_it() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        assert_eq!(frame(&ctx, vec![], &mut text, &mut focus), None);
        assert_eq!(
            frame(&ctx, vec![Event::Text("run the tests".into())], &mut text, &mut focus),
            None
        );
        assert_eq!(text, "run the tests");
        let sent = frame(&ctx, vec![enter()], &mut text, &mut focus);
        assert_eq!(sent.as_deref(), Some("run the tests"));
        assert_eq!(text, "");
    }

    #[test]
    fn the_reply_box_types_and_sends_whatever_the_agent_shows() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut focus = true;
        let step = |events: Vec<Event>, text: &mut String, focus: &mut bool| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut sent = None;
            let _ = ctx.run_ui(raw, |ui| sent = reply_box(ui, text, focus, &[], None));
            sent
        };
        step(vec![], &mut text, &mut focus);
        step(vec![Event::Text("hello".into())], &mut text, &mut focus);
        assert!(reply_has_focus(&ctx));
        assert_eq!(step(vec![enter()], &mut text, &mut focus).as_deref(), Some("hello"));
    }

    #[test]
    fn a_folded_question_going_away_leaves_the_keyboard_where_it_is() {
        let rows = question_turn();
        let row = rows.iter().find(|row| matches!(row.kind, Kind::Question(_)));
        let mut state = ViewState { focus_reply: false, ..ViewState::default() };
        sync_live(&mut state, row, None);
        assert!(state.live.is_some());
        sync_live(&mut state, None, None);
        assert!(state.live.is_none());
        assert!(!state.focus_reply, "a card the owner never opened does not move the keyboard");
    }

    fn flat(shape: &egui::Shape, out: &mut Vec<egui::Shape>) {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().for_each(|shape| flat(shape, out)),
            other => out.push(other.clone()),
        }
    }

    struct Painted {
        boxed: Rect,
        text: Rect,
        send: Rect,
    }

    fn painted_reply(text: &mut String, height: f32) -> Painted {
        let ctx = egui::Context::default();
        let mut focus = true;
        let mut shapes = Vec::new();
        for events in [vec![], vec![]] {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, height));
                ui.scope_builder(UiBuilder::new().max_rect(room), |ui| {
                    reply_box(ui, text, &mut focus, &[], None);
                });
            });
            shapes.clear();
            out.shapes.iter().for_each(|clipped| flat(&clipped.shape, &mut shapes));
        }
        let rect_of = |wanted: &dyn Fn(&egui::Shape) -> Option<Rect>| {
            shapes.iter().find_map(wanted).expect("the shape was painted")
        };
        let text_rect = |shown: &str| {
            rect_of(&|shape| match shape {
                egui::Shape::Text(t) if t.galley.text() == shown => {
                    Some(t.galley.rows[0].rect().translate(t.pos.to_vec2()))
                }
                _ => None,
            })
        };
        Painted {
            boxed: rect_of(&|shape| match shape {
                egui::Shape::Rect(r) if r.fill == brand::card() => Some(r.rect),
                _ => None,
            }),
            text: text_rect(text),
            send: text_rect(SEND),
        }
    }

    #[test]
    fn one_line_of_text_is_centred_in_the_box_like_the_send_button() {
        let mut text = "/login".to_owned();
        let painted = painted_reply(&mut text, INPUT_H);
        let middle = painted.boxed.center().y;
        assert!(
            (painted.text.center().y - middle).abs() < 0.6,
            "text {painted:?}",
            painted = (painted.text, painted.boxed)
        );
        assert!((painted.send.center().y - middle).abs() < 0.6, "send");
    }

    #[test]
    fn one_line_is_centred_in_the_row_the_reader_gives_the_box() {
        let mut text = "/login".to_owned();
        let painted = painted_reply(&mut text, INPUT_H - 2.0 * REPLY_GAP_Y);
        let middle = painted.boxed.center().y;
        assert!((painted.text.center().y - middle).abs() < 0.6);
        assert!((painted.send.center().y - middle).abs() < 0.6);
    }

    #[test]
    fn several_lines_keep_growing_from_the_top() {
        let mut text = "one\ntwo\nthree".to_owned();
        let painted = painted_reply(&mut text, INPUT_H + 40.0);
        let first_row_gap = painted.text.top() - painted.boxed.top();
        assert!(first_row_gap < 16.0, "the first row sits at the top, not at {first_row_gap}");
    }

    fn typed_into(ctx: &egui::Context, typed: &str) -> (String, bool) {
        let (mut text, mut focus) = (String::new(), true);
        frame(ctx, vec![], &mut text, &mut focus);
        frame(ctx, vec![Event::Text(typed.into())], &mut text, &mut focus);
        (text, focus)
    }

    #[test]
    fn enter_on_a_bullet_line_continues_the_list_and_sends_nothing() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = typed_into(&ctx, "- one");
        assert_eq!(frame(&ctx, vec![enter()], &mut text, &mut focus), None);
        assert_eq!(text, "- one\n- ");
        frame(&ctx, vec![Event::Text("two".into())], &mut text, &mut focus);
        assert_eq!(text, "- one\n- two");
    }

    #[test]
    fn enter_on_an_empty_bullet_ends_the_list_and_the_next_enter_sends_what_was_typed() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = typed_into(&ctx, "- one");
        frame(&ctx, vec![enter()], &mut text, &mut focus);
        assert_eq!(frame(&ctx, vec![enter()], &mut text, &mut focus), None);
        assert_eq!(text, "- one\n");
        let sent = frame(&ctx, vec![enter()], &mut text, &mut focus);
        assert_eq!(sent.as_deref(), Some("- one\n"));
        assert_eq!(text, "");
    }

    #[test]
    fn shift_enter_on_a_bullet_line_is_a_plain_new_line() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = typed_into(&ctx, "* one");
        assert_eq!(frame(&ctx, vec![shift_enter()], &mut text, &mut focus), None);
        assert_eq!(text, "* one\n");
    }

    #[test]
    fn the_text_sent_with_the_send_button_is_the_typed_markers_untouched() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = typed_into(&ctx, "* a\n- b\nplain");
        let sent = frame(&ctx, vec![enter()], &mut text, &mut focus);
        assert_eq!(sent.as_deref(), Some("* a\n- b\nplain"));
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn slash_box(typed: &str) -> (egui::Context, String, bool) {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        let commands = crate::slash::builtins();
        frame_with(&ctx, vec![], &mut text, &mut focus, &commands);
        frame_with(&ctx, vec![Event::Text(typed.into())], &mut text, &mut focus, &commands);
        frame_with(&ctx, vec![], &mut text, &mut focus, &commands);
        (ctx, text, focus)
    }

    fn press(ctx: &egui::Context, text: &mut String, keys: &[Key]) -> Option<String> {
        let commands = crate::slash::builtins();
        let mut focus = false;
        let mut sent = None;
        for pressed in keys {
            sent = frame_with(ctx, vec![key(*pressed)], text, &mut focus, &commands);
        }
        sent
    }

    #[test]
    fn tab_completes_the_picked_command_and_down_moves_the_pick() {
        let (ctx, mut text, _) = slash_box("/lo");
        assert_eq!(press(&ctx, &mut text, &[Key::Tab]), None);
        assert_eq!(text, "/login ");
        let (ctx, mut text, _) = slash_box("/lo");
        press(&ctx, &mut text, &[Key::ArrowDown, Key::Tab]);
        assert_eq!(text, "/logout ");
    }

    #[test]
    fn enter_completes_part_of_a_command_name_but_sends_a_whole_one() {
        let (ctx, mut text, _) = slash_box("/lo");
        assert_eq!(press(&ctx, &mut text, &[Key::Enter]), None);
        assert_eq!(text, "/login ");
        let (ctx, mut text, _) = slash_box("/login");
        assert_eq!(press(&ctx, &mut text, &[Key::Enter]).as_deref(), Some("/login"));
    }

    #[test]
    fn esc_closes_the_list_and_keeps_the_text_and_the_keyboard() {
        let (ctx, mut text, _) = slash_box("/lo");
        press(&ctx, &mut text, &[Key::Escape]);
        assert_eq!(text, "/lo");
        assert!(ctx.memory(|memory| memory.has_focus(reply_id())));
        assert_eq!(press(&ctx, &mut text, &[Key::Tab]), None);
        assert_eq!(text, "/lo");
    }

    #[test]
    fn a_box_that_does_not_start_with_a_slash_has_no_list_and_keeps_its_keys() {
        let (ctx, mut text, _) = slash_box("fix /lo");
        assert_eq!(press(&ctx, &mut text, &[Key::Enter]).as_deref(), Some("fix /lo"));
    }

    #[test]
    fn enter_on_an_empty_or_blank_reply_sends_nothing() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        frame(&ctx, vec![], &mut text, &mut focus);
        frame(&ctx, vec![Event::Text("   ".into())], &mut text, &mut focus);
        assert_eq!(frame(&ctx, vec![enter()], &mut text, &mut focus), None);
    }

    const GHOST: &str = "run the whole test suite";

    fn ghost_frame(
        ctx: &egui::Context,
        events: Vec<Event>,
        text: &mut String,
        focus: &mut bool,
        ghost: Option<&str>,
    ) -> (Option<String>, Vec<(String, Color32)>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut sent = None;
        let out = ctx.run_ui(raw, |ui| {
            sent = reply_box(ui, text, focus, &[], ghost);
        });
        let mut shapes = Vec::new();
        out.shapes.iter().for_each(|clipped| flat(&clipped.shape, &mut shapes));
        let painted = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.galley.job.sections.first().map_or(Color32::TRANSPARENT, |s| s.format.color),
                )),
                _ => None,
            })
            .collect();
        (sent, painted)
    }

    fn ghost_box() -> (egui::Context, String, bool) {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        ghost_frame(&ctx, vec![], &mut text, &mut focus, Some(GHOST));
        ghost_frame(&ctx, vec![], &mut text, &mut focus, Some(GHOST));
        (ctx, text, focus)
    }

    #[test]
    fn the_suggestion_shows_grey_in_an_empty_box_and_not_in_a_typed_one() {
        let (ctx, mut text, mut focus) = ghost_box();
        let (_, painted) = ghost_frame(&ctx, vec![], &mut text, &mut focus, Some(GHOST));
        assert_eq!(
            painted.iter().find(|(shown, _)| shown == GHOST).map(|(_, ink)| *ink),
            Some(brand::muted())
        );
        let (_, none) = ghost_frame(&ctx, vec![], &mut text, &mut focus, None);
        assert_eq!(none.iter().filter(|(shown, _)| shown == GHOST).count(), 0);
        ghost_frame(&ctx, vec![Event::Text("x".into())], &mut text, &mut focus, Some(GHOST));
        let (_, typed) = ghost_frame(&ctx, vec![], &mut text, &mut focus, Some(GHOST));
        assert_eq!(text, "x");
        assert_eq!(typed.iter().filter(|(shown, _)| shown == GHOST).count(), 0);
    }

    #[test]
    fn tab_turns_the_suggestion_into_real_text_and_sends_nothing() {
        let (ctx, mut text, mut focus) = ghost_box();
        let (sent, _) = ghost_frame(&ctx, vec![key(Key::Tab)], &mut text, &mut focus, Some(GHOST));
        assert_eq!((sent, text.as_str()), (None, GHOST));
        let (_, painted) = ghost_frame(&ctx, vec![], &mut text, &mut focus, Some(GHOST));
        assert_eq!(painted.iter().filter(|(shown, _)| shown == GHOST).count(), 1);
        let at = TextEdit::load_state(&ctx, reply_id()).and_then(|s| s.cursor.char_range());
        assert_eq!(at.map(|range| range.primary.index.0), Some(GHOST.chars().count()));
    }

    #[test]
    fn typing_then_tab_keeps_the_typed_text() {
        let (ctx, mut text, mut focus) = ghost_box();
        ghost_frame(&ctx, vec![Event::Text("go".into())], &mut text, &mut focus, Some(GHOST));
        ghost_frame(&ctx, vec![key(Key::Tab)], &mut text, &mut focus, Some(GHOST));
        assert_eq!(text, "go");
    }

    #[test]
    fn enter_on_an_empty_box_never_sends_the_suggestion() {
        let (ctx, mut text, mut focus) = ghost_box();
        let (sent, _) = ghost_frame(&ctx, vec![enter()], &mut text, &mut focus, Some(GHOST));
        assert_eq!((sent, text.as_str()), (None, ""));
    }

    #[test]
    fn tab_without_a_suggestion_moves_focus_as_before() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        ghost_frame(&ctx, vec![], &mut text, &mut focus, None);
        ghost_frame(&ctx, vec![], &mut text, &mut focus, None);
        ghost_frame(&ctx, vec![key(Key::Tab)], &mut text, &mut focus, None);
        assert_eq!(text, "");
    }

    #[test]
    fn focus_is_asked_for_once_and_again_after_a_send() {
        let ctx = egui::Context::default();
        let (mut text, mut focus) = (String::new(), true);
        frame(&ctx, vec![], &mut text, &mut focus);
        assert!(!focus);
        frame(&ctx, vec![Event::Text("hi".into())], &mut text, &mut focus);
        frame(&ctx, vec![enter()], &mut text, &mut focus);
        assert!(focus);
    }

    fn line(name: &'static str, dir: &str, leaf: &str) -> ToolLine<'static> {
        ToolLine { name, dir: dir.into(), leaf: leaf.into() }
    }

    #[test]
    fn a_tool_path_is_shown_from_the_worktree_with_its_folder_split_off() {
        let root = Path::new("/h/.tidewatch/acme/upbeat-harbor");
        let label = "Edit  /h/.tidewatch/acme/upbeat-harbor/src/auth.rs";
        assert_eq!(split_label(label, Some(root)), line("Edit", "src/", "auth.rs"));
        assert_eq!(split_label(label, None).dir, "/h/.tidewatch/acme/upbeat-harbor/src/");
        assert_eq!(split_label("Read  src/a/b.rs", Some(root)), line("Read", "src/a/", "b.rs"));
        assert_eq!(split_label("Read  Cargo.toml", Some(root)), line("Read", "", "Cargo.toml"));
    }

    #[test]
    fn a_worktree_is_found_with_or_without_the_private_prefix() {
        for (root, label) in [
            ("/tmp/w/tree", "Grep  /private/tmp/w/tree"),
            ("/private/tmp/w/tree", "Grep  /tmp/w/tree"),
            ("/private/tmp/w/tree", "Grep  /private/tmp/w/tree"),
        ] {
            assert_eq!(split_label(label, Some(Path::new(root))), line("Grep", "", "."), "{root}");
        }
        let root = Some(Path::new("/tmp/w/tree"));
        assert_eq!(
            split_label("Edit  /private/tmp/w/tree/src/a.rs", root),
            line("Edit", "src/", "a.rs")
        );
        assert_eq!(
            split_label("Edit  /private/tmp/w/other/a.rs", root).dir,
            "/private/tmp/w/other/"
        );
    }

    #[test]
    fn a_command_stays_whole_and_loses_only_the_worktree_prefix() {
        let root = Path::new("/w/tree");
        assert_eq!(split_label("Bash  git status", Some(root)), line("Bash", "", "git status"));
        assert_eq!(
            split_label("Bash  cat /w/tree/src/a.rs | wc", Some(root)),
            line("Bash", "", "cat src/a.rs | wc")
        );
        assert_eq!(split_label("TodoWrite", Some(root)), line("TodoWrite", "", ""));
    }

    #[test]
    fn long_output_is_cut_with_a_count() {
        let output = (0..60).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let preview = output_preview(&output);
        assert_eq!(preview.lines().count(), OUTPUT_MAX_LINES + 1);
        assert!(preview.ends_with("... 20 more lines"));
        assert_eq!(output_preview("a\nb"), "a\nb");
    }

    fn repaint_delays(rows: &Rows, frames: usize) -> Vec<std::time::Duration> {
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let mut delays = Vec::new();
        for frame in 0..frames {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0))),
                focused: true,
                time: Some(frame as f64 * 0.016),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                show(
                    ui,
                    rect,
                    rows,
                    &mut state,
                    &Facts {
                        tab: 1,
                        source: None,
                        prompt: None,
                        held: None,
                        ready: None,
                        root: None,
                        review: None,
                        pr: None,
                        ask: None,
                        profile: "Builder",
                        face: None,
                        turn: Turn::Finished,
                        working: false,
                        reply_blocked: None,
                        agents: None,
                        account: None,
                        aside: false,
                        seat: Seat::Main,
                        move_on: None,
                        keys_free: true,
                    },
                );
            });
            delays.extend(out.viewport_output.values().map(|v| v.repaint_delay));
        }
        delays
    }

    #[test]
    fn a_settled_reader_asks_for_no_more_frames_than_the_cursor_blink() {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        for n in 0..60 {
            let text = format!("# Title {n}\n\n- a\n- b\n\n```rust\nfn x() {{}}\n```\n\nwords");
            rows.push(Entry {
                role: Role::Assistant,
                text,
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            });
        }
        let delays = repaint_delays(&rows, 24);
        let busy = delays.iter().rev().take(8).filter(|d| d.is_zero()).count();
        assert_eq!(busy, 0, "{delays:?}");
    }

    #[test]
    fn the_reader_view_draws_every_kind_of_row_headless() {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        rows.push_all(vec![
            Entry {
                role: Role::User,
                text: "hi".into(),
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            },
            Entry {
                role: Role::Assistant,
                text: "# Title\n\n- a\n- b\n\n```rust\nfn x() {}\n```".into(),
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            },
            Entry {
                role: Role::System,
                text: "boom".into(),
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            },
        ]);
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0))),
            focused: true,
            ..RawInput::default()
        };
        for _ in 0..2 {
            let _ = ctx.run_ui(raw.clone(), |ui| {
                let rect = ui.max_rect();
                let facts = Facts {
                    tab: 1,
                    source: Some(Source::Claude),
                    prompt: Some(Prompt::Permission),
                    held: None,
                    ready: None,
                    root: None,
                    review: None,
                    pr: None,
                    ask: None,
                    profile: "Builder",
                    face: None,
                    turn: Turn::Running,
                    working: false,
                    reply_blocked: None,
                    agents: None,
                    account: None,
                    aside: false,
                    seat: Seat::Main,
                    move_on: None,
                    keys_free: true,
                };
                let actions = show(ui, rect, &rows, &mut state, &facts);
                assert_eq!(actions, Vec::<Action>::new());
            });
        }
        assert_eq!(state.heights.measured_count(), 3);
    }

    fn cmd_enter() -> egui::Event {
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }
    }

    #[test]
    fn the_review_card_sits_above_the_reply_box_and_the_composer_and_command_enter_sends_it() {
        use kelp_core::review::{Anchor, Comment, Side};
        use tidewatch_core::notes::Notes;
        use tidewatch_core::transcript::{Entry, Role};

        let mut notes = Notes::default();
        let anchor = Anchor {
            side: Side::New,
            line_hint: 4,
            text: "x".into(),
            before: vec![],
            after: vec![],
            span: 0,
            block: vec![],
        };
        notes.add("a.rs", None, anchor, Comment { author: "v".into(), time: 1, body: "n".into() });
        let draft = crate::review::Draft::of(&notes, "claude", "v");
        let mut populated = Rows::default();
        populated.push(Entry {
            role: Role::User,
            text: "hi".into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        let cases = [
            (&populated, None),
            (&Rows::default(), Some(Ready { profile: "Builder", agent_id: "claude" })),
        ];
        for (rows, ready) in cases {
            let ctx = egui::Context::default();
            crate::fonts::install(&ctx);
            let mut state = ViewState::default();
            state.review.message = "go".into();
            let mut run = |events: Vec<egui::Event>| {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                    events,
                    focused: true,
                    ..RawInput::default()
                };
                let mut actions = Vec::new();
                let _ = ctx.run_ui(raw, |ui| {
                    let review = ReviewFacts {
                        draft: &draft,
                        send: crate::review::SendState::Ready,
                        notes: &notes,
                        agent_id: "claude",
                        profile: "Builder",
                        working: false,
                        keys_free: true,
                    };
                    let facts = Facts {
                        tab: 1,
                        source: None,
                        prompt: None,
                        held: None,
                        ready,
                        root: None,
                        review: Some(review),
                        pr: None,
                        ask: None,
                        profile: "Builder",
                        face: None,
                        turn: Turn::Finished,
                        working: false,
                        reply_blocked: None,
                        agents: None,
                        account: None,
                        aside: false,
                        seat: Seat::Main,
                        move_on: None,
                        keys_free: true,
                    };
                    let rect = ui.max_rect();
                    actions = show(ui, rect, rows, &mut state, &facts);
                });
                actions
            };
            run(vec![]);
            run(vec![]);
            let sent = run(vec![cmd_enter()]);
            assert_eq!(sent, vec![Action::Review(ReviewAction::Send("go".into()))]);
            assert_eq!(run(vec![]), vec![]);
        }
    }

    #[test]
    fn a_reply_box_of_an_agent_that_is_not_at_its_prompt_says_why_and_takes_no_text() {
        use tidewatch_core::transcript::{Entry, Role};

        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "old question".into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let mut hint = |blocked: Option<Blocked>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
                focused: true,
                ..RawInput::default()
            };
            let output = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                let mut facts = facts(None, Turn::Finished);
                facts.reply_blocked = blocked;
                show(ui, rect, &rows, &mut state, &facts);
            });
            let mut found = Vec::new();
            output.shapes.iter().for_each(|clipped| painted_strings(&clipped.shape, &mut found));
            found
        };
        hint(None);
        assert!(hint(None).contains(&"Reply to the agent".to_owned()));
        hint(Some(Blocked::Stopped));
        let blocked = hint(Some(Blocked::Stopped));
        assert!(blocked.contains(&"Resume first".to_owned()));
        assert!(!blocked.contains(&"Reply to the agent".to_owned()));
    }

    #[test]
    fn a_stopped_agent_gets_a_line_above_the_box_also_while_it_holds_text_and_resume_reaches_the_caller()
     {
        use tidewatch_core::transcript::{Entry, Role};

        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "old question".into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        let ctx = crate::fonts::test_context();
        let mut state = ViewState { reply: "half a thought".into(), ..ViewState::default() };
        let mut run = |stopped: bool, events: Vec<egui::Event>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut actions = Vec::new();
            let output = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                let mut facts = facts(None, Turn::Finished);
                facts.reply_blocked = stopped.then_some(Blocked::Stopped);
                actions = show(ui, rect, &rows, &mut state, &facts);
            });
            let mut found = Vec::new();
            output.shapes.iter().for_each(|clipped| painted_text_rects(&clipped.shape, &mut found));
            (actions, found)
        };
        run(false, vec![]);
        let (_, running) = run(false, vec![]);
        assert!(!running.iter().any(|(text, _)| text == "Agent is not running"));
        run(true, vec![]);
        let (_, found) = run(true, vec![]);
        let at = |text: &str| found.iter().find(|(drawn, _)| drawn == text).unwrap().1;
        assert!(at("Agent is not running").top() > at("old question").bottom());
        assert!(
            found.iter().any(|(text, _)| text == "half a thought"),
            "the draft stays in the box next to the reason"
        );
        let resume = at("Resume").center();
        let button = |pressed| egui::Event::PointerButton {
            pos: resume,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(true, vec![egui::Event::PointerMoved(resume)]);
        run(true, vec![button(true)]);
        let (actions, _) = run(true, vec![button(false)]);
        assert_eq!(actions, vec![Action::Resume]);
    }

    #[test]
    fn a_pasted_review_is_drawn_as_a_card_and_its_raw_text_never_reaches_the_screen() {
        use kelp_core::review::{Anchor, Comment, Side};
        use tidewatch_core::notes::Notes;
        use tidewatch_core::transcript::{Entry, Role};

        let mut notes = Notes::default();
        let anchor = Anchor {
            side: Side::New,
            line_hint: 4,
            text: "x".into(),
            before: vec![],
            after: vec![],
            span: 0,
            block: vec![],
        };
        let id = notes.add(
            "src/a.rs",
            None,
            anchor,
            Comment { author: "v".into(), time: 1, body: "rename it".into() },
        );
        notes.mark_sent(&[id], 5);
        let pasted = tidewatch_core::note_paste::format_review(
            &[&notes.threads[0]],
            "Start here",
            tidewatch_core::workflow_profile::Workflow::default(),
        );
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: pasted,
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        let draft = crate::review::Draft::default();
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let mut state = ViewState::default();
        let mut shapes = String::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0))),
                focused: true,
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let review = ReviewFacts {
                    draft: &draft,
                    send: crate::review::SendState::Ready,
                    notes: &notes,
                    agent_id: "claude",
                    profile: "Builder",
                    working: false,
                    keys_free: true,
                };
                let facts = Facts {
                    tab: 1,
                    source: None,
                    prompt: None,
                    held: None,
                    ready: None,
                    root: None,
                    review: Some(review),
                    pr: None,
                    ask: None,
                    profile: "Builder",
                    face: None,
                    turn: Turn::Finished,
                    working: false,
                    reply_blocked: None,
                    agents: None,
                    account: None,
                    aside: false,
                    seat: Seat::Main,
                    move_on: None,
                    keys_free: true,
                };
                let rect = ui.max_rect();
                show(ui, rect, &rows, &mut state, &facts);
            });
            shapes = format!("{:?}", out.shapes);
        }
        assert!(shapes.contains("Review"));
        assert!(shapes.contains("rename it"));
        assert!(!shapes.contains("Review from you"));
        assert_eq!(state.heights.measured_count(), 1);
    }

    fn facts<'a>(prompt: Option<Prompt>, turn: Turn) -> Facts<'a> {
        Facts {
            tab: 1,
            source: Some(Source::Claude),
            prompt,
            held: None,
            ready: None,
            root: None,
            review: None,
            pr: None,
            ask: None,
            profile: "Builder",
            face: None,
            turn,
            working: false,
            reply_blocked: None,
            agents: None,
            account: None,
            aside: false,
            seat: Seat::Main,
            move_on: None,
            keys_free: true,
        }
    }

    fn draw(rows: &Rows, state: &mut ViewState, facts: &Facts<'_>) -> Vec<Action> {
        let ctx = crate::fonts::test_context();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
            focused: true,
            ..RawInput::default()
        };
        let mut actions = Vec::new();
        for _ in 0..3 {
            let _ = ctx.run_ui(raw.clone(), |ui| {
                let rect = ui.max_rect();
                actions = show(ui, rect, rows, state, facts);
            });
        }
        actions
    }

    fn question_entry(
        phase: tidewatch_core::transcript::ToolPhase,
    ) -> tidewatch_core::transcript::Entry {
        use tidewatch_core::question::{Question, QuestionOption, Select};
        use tidewatch_core::transcript::{AskPart, Entry, ToolCall};
        Entry {
            role: tidewatch_core::transcript::Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "AskUserQuestion".into(),
                summary: String::new(),
                id: Some("q1".into()),
                phase,
                ask: Some(AskPart::Asked(vec![Question {
                    text: "Where?".into(),
                    header: None,
                    decision: None,
                    select: Select::Single,
                    options: vec![QuestionOption::new("Stage"), QuestionOption::new("Run")],
                }])),
            }),
            ts: None,
            images: Vec::new(),
            end_turn: false,
        }
    }

    #[test]
    fn a_waiting_claude_question_shows_a_live_card_only_while_the_agent_is_mid_turn() {
        use tidewatch_core::transcript::ToolPhase;
        let mut rows = Rows::default();
        rows.push(question_entry(ToolPhase::Call));
        let mut state = ViewState::default();
        draw(&rows, &mut state, &facts(Some(Prompt::Question), Turn::Running));
        assert_eq!(state.live.as_ref().map(|live| live.seq), Some(0));
        let mut finished = ViewState::default();
        draw(&rows, &mut finished, &facts(None, Turn::Finished));
        assert!(finished.live.is_none(), "a finished agent has no menu open");
    }

    #[test]
    fn a_question_opens_folded_stays_as_the_owner_left_it_and_the_next_one_opens_folded_again() {
        use crate::reader_rows::Asked;
        use tidewatch_core::transcript::ToolPhase;
        let mut rows = Rows::default();
        rows.push(question_entry(ToolPhase::Call));
        let mut state = ViewState::default();
        let running = facts(Some(Prompt::Question), Turn::Running);
        draw(&rows, &mut state, &running);
        draw(&rows, &mut state, &running);
        let folded = state.live.as_ref().expect("the card");
        assert!(folded.is_folded());
        assert_eq!(folded.height(), question_view::FOLDED_H + 8.0);
        state.live.as_mut().expect("the card").open();
        draw(&rows, &mut state, &running);
        draw(&rows, &mut state, &running);
        let open = state.live.as_ref().expect("the card");
        assert!(!open.is_folded());
        assert!(open.height() > question_view::FOLDED_H + 8.0);
        rows.set_asked(0, Asked::Declined);
        let mut second = question_entry(ToolPhase::Call);
        second.tool.as_mut().expect("a tool call").id = Some("q2".into());
        rows.push(second);
        draw(&rows, &mut state, &running);
        let next = state.live.as_ref().expect("the next card");
        assert_eq!(next.seq, 1);
        assert!(next.is_folded());
    }

    #[test]
    fn the_reply_box_stays_under_an_open_question_card_and_its_text_answers_the_card() {
        let mut rows = Rows::default();
        rows.push(question_entry(tidewatch_core::transcript::ToolPhase::Call));
        let mut frames = Frames::new();
        frames.state.reply = "my draft".into();
        settle(&mut frames, &rows);
        assert!(frames.at("my draft").is_some(), "a folded card leaves the reply box");
        frames.state.live.as_mut().expect("the card").open();
        settle(&mut frames, &rows);
        assert!(frames.at("my draft").is_some(), "an open card keeps the reply box");
        assert!(frames.at(SEND).is_some());
        let seq = frames.state.live.as_ref().expect("the card").seq;
        frames.state.focus_reply = true;
        settle(&mut frames, &rows);
        frames.actions.clear();
        frames.run(&rows, Turn::Running, vec![enter()]);
        assert!(
            frames.actions.contains(&Action::Ask(seq, Reply::Chat("my draft".into()))),
            "{:?}",
            frames.actions
        );
    }

    #[test]
    fn the_keyboard_goes_to_the_new_tabs_box_after_the_palette_switched_tabs() {
        let rows = Rows::default();
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let first = frames.state.box_id();
        assert_eq!(heir_of(&frames.ctx, first), first, "its box is still on screen");
        frames.state = ViewState { focus_reply: false, ..ViewState::default() };
        settle(&mut frames, &rows);
        assert_eq!(heir_of(&frames.ctx, first), frames.state.box_id());
        let elsewhere = Id::new("a-search-field");
        assert_eq!(heir_of(&frames.ctx, elsewhere), elsewhere);
    }

    #[test]
    fn a_folded_question_card_leaves_enter_to_a_popup_field_and_to_an_open_dialog() {
        let mut rows = Rows::default();
        rows.push(question_entry(tidewatch_core::transcript::ToolPhase::Call));
        let ctx = crate::fonts::test_context();
        let mut state = ViewState { focus_reply: false, ..ViewState::default() };
        let palette = Id::new("palette-field");
        let mut typed = String::new();
        let mut run = |events: Vec<Event>, keys_free: bool, popup: bool| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut entered = false;
            let _ = ctx.run_ui(raw, |ui| {
                let running = facts(Some(Prompt::Question), Turn::Running);
                let facts = Facts { keys_free, ..running };
                let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
                show(ui, rect, &rows, &mut state, &facts);
                if popup {
                    let at = Rect::from_min_size(pos2(0.0, 640.0), vec2(300.0, 24.0));
                    ui.put(at, TextEdit::singleline(&mut typed).id(palette)).request_focus();
                    entered = ui.input(|input| input.key_pressed(Key::Enter))
                        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                }
            });
            (state.live.as_ref().is_some_and(Live::is_folded), entered)
        };
        for _ in 0..3 {
            run(vec![], true, true);
        }
        assert_eq!(run(vec![enter()], true, true), (true, true), "the popup gets its Enter");
        ctx.memory_mut(|memory| memory.surrender_focus(palette));
        run(vec![], false, false);
        assert!(run(vec![enter()], false, false).0, "a dialog is open");
        assert!(!run(vec![enter()], true, false).0, "nothing else wants Enter");
    }

    #[test]
    fn typing_under_a_permission_card_goes_to_the_end_of_a_draft_that_holds_a_bar() {
        let rows = Rows::default();
        let ctx = crate::fonts::test_context();
        let mut state =
            ViewState { reply: "cat a | wc".into(), focus_reply: false, ..ViewState::default() };
        let mut run = |events: Vec<Event>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let _ = ctx.run_ui(raw, |ui| {
                let facts = facts(Some(Prompt::Permission), Turn::Running);
                show(ui, ui.max_rect(), &rows, &mut state, &facts);
            });
            state.reply.clone()
        };
        run(vec![]);
        run(vec![]);
        assert_eq!(run(vec![Event::Text("!".into())]), "cat a | wc!");
        assert_eq!(run(vec![Event::Text("?".into())]), "cat a | wc!?", "the cursor follows");
    }

    #[test]
    fn a_slash_command_typed_under_a_question_card_runs_instead_of_answering_it() {
        let mut rows = Rows::default();
        rows.push(question_entry(tidewatch_core::transcript::ToolPhase::Call));
        let mut frames = Frames::new();
        frames.state.reply = "/model opus".into();
        settle(&mut frames, &rows);
        frames.state.focus_reply = true;
        settle(&mut frames, &rows);
        frames.actions.clear();
        frames.run(&rows, Turn::Running, vec![enter()]);
        assert_eq!(frames.actions, [Action::Reply("/model opus".into())]);
    }

    #[test]
    fn another_tabs_box_has_its_own_undo_and_keeps_the_keyboard() {
        let rows = Rows::default();
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![Event::Text("alpha".into())]);
        settle(&mut frames, &rows);
        let mut first = std::mem::take(&mut frames.state);
        frames.state.reply = "beta".into();
        frames.state.focus_reply = false;
        settle(&mut frames, &rows);
        let undo = Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frames.run(&rows, Turn::Running, vec![undo.clone()]);
        assert_eq!(frames.state.reply, "beta");
        frames.run(&rows, Turn::Running, vec![Event::Text("!".into())]);
        assert_eq!(frames.state.reply, "beta!", "typing goes on at the end of this tab's draft");
        std::mem::swap(&mut frames.state, &mut first);
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![undo]);
        assert_eq!(frames.state.reply, "", "the first tab still undoes its own typing");
    }

    #[test]
    fn the_card_goes_away_when_the_question_is_answered_and_the_reply_box_asks_for_the_keyboard() {
        use crate::reader_rows::Asked;
        let mut rows = Rows::default();
        rows.push(question_entry(tidewatch_core::transcript::ToolPhase::Call));
        let mut state = ViewState::default();
        draw(&rows, &mut state, &facts(None, Turn::Running));
        state.focus_reply = false;
        rows.set_asked(0, Asked::Declined);
        draw(&rows, &mut state, &facts(None, Turn::Running));
        assert!(state.live.is_none());
    }

    struct CardRun {
        ctx: egui::Context,
        state: ViewState,
        texts: Vec<(String, Rect)>,
        actions: Vec<Action>,
    }

    impl CardRun {
        fn new() -> Self {
            Self {
                ctx: crate::fonts::test_context(),
                state: ViewState::default(),
                texts: Vec::new(),
                actions: Vec::new(),
            }
        }

        fn frame(&mut self, rows: &Rows, facts: &Facts<'_>, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 800.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let state = &mut self.state;
            let mut asked = Vec::new();
            let output = self.ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                asked = show(ui, rect, rows, state, facts);
            });
            self.actions.extend(asked);
            self.texts.clear();
            for clipped in &output.shapes {
                crate::test_support::painted_text_rects_nonblank(&clipped.shape, &mut self.texts);
            }
        }

        fn settle(&mut self, rows: &Rows, facts: &Facts<'_>) {
            for _ in 0..4 {
                self.frame(rows, facts, vec![]);
            }
        }

        fn has(&self, text: &str) -> bool {
            self.texts.iter().any(|(shown, _)| shown.contains(text))
        }

        fn click(&mut self, rows: &Rows, facts: &Facts<'_>, text: &str) {
            let Some((_, found)) = self.texts.iter().find(|(shown, _)| shown == text) else {
                panic!("{text:?} is not drawn: {:?}", self.texts);
            };
            let at = found.center();
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(rows, facts, vec![Event::PointerMoved(at)]);
            self.frame(rows, facts, vec![button(true)]);
            self.frame(rows, facts, vec![button(false)]);
        }
    }

    fn said_rows() -> Rows {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::Assistant,
            text: "Done with the first part.".into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        rows
    }

    fn report_question() -> Ask {
        use tidewatch_core::progress::{Choice, Entry};
        Ask {
            entry: Entry {
                text: "Post the follow-up?".into(),
                why: Some("the owner wanted it out today".into()),
                options: vec![
                    Choice { text: "Post it".into(), recommended: true },
                    Choice { text: "Draft only".into(), recommended: false },
                ],
            },
            index: 0,
            total: 1,
            read: Vec::new(),
        }
    }

    use tidewatch_core::question::Given;

    const CHAT: &str = "Let's chat about this";

    #[test]
    fn the_reports_question_is_drawn_as_the_one_card_and_never_as_a_second_kind() {
        let (rows, ask) = (said_rows(), report_question());
        let facts = Facts { ask: Some(&ask), ..facts(None, Turn::Finished) };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        let live = card.state.live.as_ref().expect("the report's question gets the one card");
        assert_eq!(live.route, Route::Chat);
        assert!(live.is_folded());
        assert!(card.has("Builder asks:"), "{:?}", card.texts);
        assert!(!card.has("NEEDS YOU"), "no second card kind: {:?}", card.texts);
        card.state.live.as_mut().expect("the card").open();
        card.settle(&rows, &facts);
        for want in ["Post it", "Draft only", "Something else", CHAT] {
            assert!(card.has(want), "{want:?} in {:?}", card.texts);
        }
        assert!(card.has("The owner wanted it out today"), "the why line is the card's detail");
        assert!(!card.has("NEEDS YOU"));
    }

    #[test]
    fn chatting_about_the_reports_question_with_no_words_asks_the_app_to_close_it_and_say_nothing()
    {
        let (rows, ask) = (said_rows(), report_question());
        let facts = Facts { ask: Some(&ask), ..facts(None, Turn::Finished) };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        card.state.live.as_mut().expect("the card").open();
        card.settle(&rows, &facts);
        card.click(&rows, &facts, CHAT);
        assert_eq!(card.actions, [Action::Ledger(Reply::Chat(String::new()))]);
    }

    #[test]
    fn picking_an_option_of_the_reports_question_goes_to_the_ledger_route_not_a_menu() {
        let (rows, ask) = (said_rows(), report_question());
        let facts = Facts { ask: Some(&ask), ..facts(None, Turn::Finished) };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        card.state.live.as_mut().expect("the card").open();
        card.settle(&rows, &facts);
        card.click(&rows, &facts, "Draft only");
        card.click(&rows, &facts, "Send answer");
        let given = Given { picked: vec![1], other: None };
        assert_eq!(card.actions, [Action::Ledger(Reply::Answered(vec![given]))]);
    }

    #[test]
    fn a_claude_question_is_the_same_card_and_chatting_closes_its_menu_row() {
        use tidewatch_core::transcript::ToolPhase;
        let mut rows = Rows::default();
        rows.push(question_entry(ToolPhase::Call));
        let ask = report_question();
        let facts = Facts { ask: Some(&ask), ..facts(Some(Prompt::Question), Turn::Running) };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        let live = card.state.live.as_ref().expect("the menu's card");
        assert_eq!((live.seq, live.route), (0, Route::ClaudeMenu), "a row wins over the report");
        card.state.live.as_mut().expect("the card").open();
        card.settle(&rows, &facts);
        assert!(card.has("Where?") && !card.has("Post the follow-up?"), "{:?}", card.texts);
        card.click(&rows, &facts, CHAT);
        assert_eq!(card.actions, [Action::Ask(0, Reply::Chat(String::new()))]);
    }

    #[test]
    fn a_held_ask_user_call_chats_through_its_row_too() {
        use tidewatch_core::question::{AskReply, Question, QuestionOption, Select};
        let mut rows = Rows::default();
        let (sender, _keep) = std::sync::mpsc::channel();
        rows.push_ask(
            vec![Question {
                text: "Which base?".into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![QuestionOption::new("main"), QuestionOption::new("dev")],
            }],
            AskReply::new(sender),
        );
        let facts = facts(None, Turn::Finished);
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        assert_eq!(card.state.live.as_ref().map(|live| live.route), Some(Route::HeldCall));
        card.state.live.as_mut().expect("the card").open();
        card.settle(&rows, &facts);
        card.click(&rows, &facts, CHAT);
        assert_eq!(card.actions, [Action::Ask(0, Reply::Chat(String::new()))]);
    }

    #[test]
    fn a_permission_prompt_has_the_card_look_with_allow_and_deny_and_no_chat_button() {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "Bash".into(),
                summary: "cargo test".into(),
                id: Some("b1".into()),
                phase: ToolPhase::Call,
                ask: None,
            }),
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        let ask = report_question();
        let facts = Facts { ask: Some(&ask), ..facts(Some(Prompt::Permission), Turn::Running) };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        assert!(card.state.live.is_none(), "a prompt is not a choice");
        assert!(card.has("Needs your OK") && card.has("Allow once") && card.has("Deny"));
        assert!(!card.has(CHAT) && !card.has("Post the follow-up?"), "{:?}", card.texts);
    }

    #[test]
    fn a_report_question_waits_while_a_prompt_shows_and_comes_back_after() {
        let (rows, ask) = (said_rows(), report_question());
        let mut card = CardRun::new();
        let prompt = Facts { ask: Some(&ask), ..facts(Some(Prompt::Question), Turn::Running) };
        card.settle(&rows, &prompt);
        assert!(card.state.live.is_none());
        let clear = Facts { ask: Some(&ask), ..facts(None, Turn::Finished) };
        card.settle(&rows, &clear);
        assert!(card.state.live.is_some());
    }

    #[test]
    fn what_the_owner_did_on_the_card_goes_to_its_route() {
        let given = vec![Given { picked: vec![0], other: None }];
        let question = ask_model::question_of(&report_question().entry);
        let row_live = Live::new(4, Card::new(vec![question.clone()]));
        let ledger_live = Live::new(1 << 63, Card::new(vec![question])).routed(Route::Chat);
        let cases = [
            (
                &row_live,
                Effect::Send(given.clone()),
                Some(Action::Ask(4, Reply::Answered(given.clone()))),
            ),
            (&row_live, Effect::Skip, Some(Action::Ask(4, Reply::Skipped))),
            (&row_live, Effect::Chat("c".into()), Some(Action::Ask(4, Reply::Chat("c".into())))),
            (&row_live, Effect::GoWithPicks, Some(Action::GoWithPicks)),
            (&row_live, Effect::Nothing, None),
            (
                &ledger_live,
                Effect::Send(given.clone()),
                Some(Action::Ledger(Reply::Answered(given.clone()))),
            ),
            (&ledger_live, Effect::Skip, Some(Action::Ledger(Reply::Skipped))),
            (
                &ledger_live,
                Effect::GoWithPicks,
                Some(Action::Ledger(Reply::Answered(given.clone()))),
            ),
            (&ledger_live, Effect::Chat("c".into()), Some(Action::Ledger(Reply::Chat("c".into())))),
        ];
        for (live, effect, want) in cases {
            assert_eq!(action_for(live, effect.clone()), want, "{:?} {effect:?}", live.route);
        }
    }

    struct Frames {
        ctx: egui::Context,
        state: ViewState,
        shapes: Vec<(String, Rect)>,
        actions: Vec<Action>,
        working: bool,
        source: Option<Source>,
        blocked: Option<Blocked>,
        width: f32,
        copied: Vec<String>,
        time: Option<f64>,
        top: f32,
    }

    impl Frames {
        fn new() -> Self {
            Self {
                ctx: crate::fonts::test_context(),
                state: ViewState::default(),
                shapes: Vec::new(),
                actions: Vec::new(),
                working: false,
                source: Some(Source::Claude),
                blocked: None,
                width: 1000.0,
                copied: Vec::new(),
                time: None,
                top: 0.0,
            }
        }

        fn run(&mut self, rows: &Rows, turn: Turn, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width, 800.0))),
                events,
                focused: true,
                time: self.time,
                ..RawInput::default()
            };
            let state = &mut self.state;
            let (working, blocked, source, top) =
                (self.working, self.blocked, self.source, self.top);
            let mut asked = Vec::new();
            let output = self.ctx.run_ui(raw, |ui| {
                let mut rect = ui.max_rect();
                rect.min.y += top;
                let facts = Facts { working, source, reply_blocked: blocked, ..facts(None, turn) };
                asked = show(ui, rect, rows, state, &facts);
            });
            self.actions.extend(asked);
            self.copied.extend(output.platform_output.commands.iter().filter_map(|command| {
                match command {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                }
            }));
            self.shapes.clear();
            output
                .shapes
                .iter()
                .for_each(|clipped| painted_text_rects(&clipped.shape, &mut self.shapes));
        }

        fn at(&self, text: &str) -> Option<egui::Pos2> {
            self.shapes.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| rect.center())
        }

        fn tool(&self, seq: u64, tool: Tool) -> Option<egui::Pos2> {
            let toolbar = self.toolbar(seq)?.id;
            self.ctx.read_response(tool_id(toolbar, tool)).map(|response| response.rect.center())
        }

        fn toolbar(&self, seq: u64) -> Option<Placed> {
            self.ctx.data(|data| data.get_temp::<Placed>(placed_id(seq)))
        }

        fn click(&mut self, rows: &Rows, at: egui::Pos2) {
            self.click_during(rows, Turn::Finished, at);
        }

        fn click_during(&mut self, rows: &Rows, turn: Turn, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.run(rows, turn, vec![Event::PointerMoved(at)]);
            self.run(rows, turn, vec![button(true)]);
            self.run(rows, turn, vec![button(false)]);
            self.run(rows, turn, vec![]);
        }
    }

    fn turn_rows() -> Rows {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let call = |id: &str, name: &str, summary: &str, phase| Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: name.into(),
                summary: summary.into(),
                id: Some(id.into()),
                phase,
                ask: None,
            }),
            ts: Some(1_700_000_000_000),
            images: Vec::new(),
            end_turn: false,
        };
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "tidy up".into(),
            tool: None,
            ts: Some(1_700_000_000_000),
            images: Vec::new(),
            end_turn: false,
        });
        for (id, name, summary, error) in [
            ("a", "Bash", "git status", false),
            ("b", "Bash", "bun test", true),
            ("c", "Read", "src/auth.rs", false),
        ] {
            rows.push(call(id, name, summary, ToolPhase::Call));
            rows.push(call(id, name, summary, ToolPhase::Result { error }));
        }
        rows.push(Entry {
            role: Role::Assistant,
            text: "All tidy.".into(),
            tool: None,
            ts: Some(1_700_000_060_000),
            images: Vec::new(),
            end_turn: false,
        });
        rows
    }

    fn drawn(frames: &Frames, part: &str) -> bool {
        frames.shapes.iter().any(|(text, _)| text.contains(part))
    }

    fn top_of(frames: &Frames, part: &str) -> Option<f32> {
        frames.shapes.iter().find(|(text, _)| text.contains(part)).map(|(_, rect)| rect.top())
    }

    fn show_turn(frames: &mut Frames, rows: &Rows, turn: Turn) {
        frames.run(rows, turn, vec![]);
        frames.run(rows, turn, vec![]);
    }

    #[test]
    fn a_finished_turn_is_its_text_and_one_quiet_line_of_counts_with_no_line_per_call() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        for want in ["All tidy.", " \u{b7} 1 failed", "ran 2 commands, 1 other step"] {
            assert!(frames.at(want).is_some(), "{want}: {:?}", frames.shapes);
        }
        assert!(!drawn(&frames, "git status") && !drawn(&frames, "Bash"));
        assert!(!drawn(&frames, "steps") && !drawn(&frames, "update"), "{:?}", frames.shapes);
        assert_eq!(frames.state.heights.measured_count(), 2);
    }

    #[test]
    fn a_click_on_the_work_line_names_the_steps_and_a_second_click_folds_them() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        let line = frames.at("ran 2 commands, 1 other step").unwrap();
        frames.click(&rows, line);
        for step in ["git status", "bun test", "read auth.rs"] {
            assert!(drawn(&frames, step), "{step}: {:?}", frames.shapes);
        }
        assert!(frames.at("All tidy.").is_some(), "the text stays");
        let again = frames.at("ran 2 commands, 1 other step").unwrap();
        frames.click(&rows, again);
        assert!(!drawn(&frames, "git status"), "{:?}", frames.shapes);
    }

    fn notes_turn(notes: &[&str], answer: &str, running: bool) -> Rows {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let at = Some(1_700_000_000_000);
        let say = |role, text: &str| Entry {
            role,
            text: text.into(),
            tool: None,
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let call = |id: &str, phase| Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "Read".into(),
                summary: "src/auth.rs".into(),
                id: Some(id.into()),
                phase,
                ask: None,
            }),
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let mut rows = Rows::default();
        rows.push(say(Role::User, "tidy up"));
        rows.push(call("start", ToolPhase::Call));
        rows.push(call("start", ToolPhase::Result { error: false }));
        for (n, note) in notes.iter().enumerate() {
            rows.push(say(Role::Assistant, note));
            rows.push(call(&format!("n{n}"), ToolPhase::Call));
            rows.push(call(&format!("n{n}"), ToolPhase::Result { error: false }));
        }
        if running {
            rows.push(call("last", ToolPhase::Call));
        }
        rows.push(say(Role::Assistant, answer));
        if !running {
            rows.push(say(Role::User, "thanks"));
        }
        rows
    }

    #[test]
    fn every_text_of_a_turn_draws_in_full_and_in_order_with_a_work_line_between() {
        let notes = ["Reading the page.", "Wiring the table in now.", "Tests pass (154)."];
        let rows = notes_turn(&notes, "All tidy.", false);
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        let order = [notes[0], notes[1], notes[2], "All tidy."];
        let ys: Vec<f32> = order
            .iter()
            .map(|text| frames.at(text).unwrap_or_else(|| panic!("{text}")).y)
            .collect();
        assert!(ys.windows(2).all(|pair| pair[0] < pair[1]), "{ys:?}");
        let work: Vec<f32> = frames
            .shapes
            .iter()
            .filter(|(text, _)| text == "1 step")
            .map(|(_, rect)| rect.center().y)
            .collect();
        assert_eq!(work.len(), 4, "{:?}", frames.shapes);
        assert!(work[0] < ys[0] && ys[0] < work[1] && work[1] < ys[1] && ys[1] < work[2]);
        assert!(work[2] < ys[2] && ys[2] < work[3] && work[3] < ys[3]);
    }

    /// One turn with four texts, each after real work, and a `**bold**` word in the second.
    fn three_replies() -> Rows {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let at = Some(1_700_000_000_000);
        let say = |role, text: &str| Entry {
            role,
            text: text.into(),
            tool: None,
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let call = |id: &str, phase| Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "Bash".into(),
                summary: "cargo test".into(),
                id: Some(id.into()),
                phase,
                ask: None,
            }),
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let mut rows = Rows::default();
        rows.push(say(Role::User, "build it"));
        let steps = ["First reply.", "Checking **the** build.", "Second reply.", "Nothing new."];
        for (n, text) in steps.iter().enumerate() {
            if n > 0 {
                rows.push(call(&format!("c{n}"), ToolPhase::Call));
                rows.push(call(&format!("c{n}"), ToolPhase::Result { error: false }));
            }
            rows.push(say(Role::Assistant, text));
        }
        rows
    }

    #[test]
    fn texts_render_as_markdown_with_no_literal_asterisks() {
        let rows = three_replies();
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        let drawn: Vec<&str> = frames.shapes.iter().map(|(text, _)| text.as_str()).collect();
        assert!(drawn.iter().any(|text| text.contains("build.")), "{drawn:?}");
        assert!(drawn.iter().all(|text| !text.contains("**")), "{drawn:?}");
    }

    #[test]
    fn the_dev_switch_opens_the_work_lines_of_every_turn_that_has_some() {
        let rows = three_replies();
        let mut state = ViewState::default();
        state.open_turns(&rows, true);
        let (_, _, layout) = state.turns.as_ref().unwrap();
        assert_eq!(state.folds.get(&layout.groups[0].key), Some(&true));
    }

    #[test]
    fn a_turn_in_progress_shows_every_text_so_far_and_a_live_pill_for_the_call_it_is_on() {
        let rows =
            notes_turn(&["Reading the page.", "Wiring the table in now."], "Tests pass.", true);
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Running);
        for text in ["Reading the page.", "Wiring the table in now.", "Tests pass."] {
            assert!(frames.at(text).is_some(), "{text}: {:?}", frames.shapes);
        }
        assert!(frames.at("src/auth.rs").is_some(), "the call it is on");
        assert!(drawn(&frames, "\u{b7} working"));
    }

    #[test]
    fn a_long_step_times_its_command_on_the_pill_and_offers_three_ways_on() {
        use crate::long_step_view::{ASK, OUTPUT, STOP};
        let long = LongStep {
            what: "pytest tests/import".into(),
            short: "pytest".into(),
            is_command: true,
            ran_secs: 860.0,
            silent_secs: Some(680.0),
            row: true,
        };
        let rows = notes_turn(&["Running the tests."], "Started.", true);
        let mut frames = Frames::new();
        frames.state.long_step = Some(long.clone());
        show_turn(&mut frames, &rows, Turn::Running);
        for text in [&long.sentence(), "Running", "pytest tests/import", "this command 14m 20s"] {
            assert!(frames.at(text).is_some(), "{text}: {:?}", frames.shapes);
        }
        let cases = [
            (ASK, Action::AskAside(long.question())),
            (OUTPUT, Action::SeeOutput),
            (STOP, Action::Stop),
        ];
        for (label, want) in cases {
            frames.actions.clear();
            let at = frames.at(label).expect(label);
            frames.click_during(&rows, Turn::Running, at);
            assert_eq!(frames.actions, [want], "{label}");
        }
        frames.state.long_step = Some(LongStep { row: false, ..long });
        show_turn(&mut frames, &rows, Turn::Running);
        assert!(frames.at(ASK).is_none() && frames.at("this command 14m 20s").is_some());
        frames.state.long_step = None;
        show_turn(&mut frames, &rows, Turn::Running);
        assert!(frames.at("this command 14m 20s").is_none());
    }

    #[test]
    fn a_turn_in_progress_shows_a_live_pill_and_no_bubble_until_text_arrives() {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "run it".into(),
            tool: None,
            ts: Some(1_700_000_000_000),
            images: Vec::new(),
            end_turn: false,
        });
        rows.push(Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "Bash".into(),
                summary: "bun test e2e/auth".into(),
                id: Some("t".into()),
                phase: ToolPhase::Call,
                ask: None,
            }),
            ts: Some(1_700_000_000_000),
            images: Vec::new(),
            end_turn: false,
        });
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Running);
        assert!(frames.at("Running").is_some(), "{:?}", frames.shapes);
        assert!(frames.at("bun test e2e/auth").is_some());
        assert!(
            frames
                .state
                .turns
                .as_ref()
                .is_some_and(|(_, _, layout)| layout.groups[0].texts.is_empty())
        );
    }

    fn report_turn(finished: bool, later: Option<&str>) -> Rows {
        use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};
        let at = Some(1_700_000_000_000);
        let say = |role, text: &str| Entry {
            role,
            text: text.into(),
            tool: None,
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let call = |id: &str, phase| Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "Bash".into(),
                summary: "cargo test".into(),
                id: Some(id.into()),
                phase,
                ask: None,
            }),
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let mut rows = Rows::default();
        rows.push(say(Role::User, "ship it"));
        rows.push(say(Role::Assistant, "Running the tests first."));
        rows.push(call("a", ToolPhase::Call));
        rows.push(call("a", ToolPhase::Result { error: false }));
        rows.push(say(Role::Assistant, "Shipped."));
        if let Some(later) = later {
            rows.push(call("b", ToolPhase::Call));
            rows.push(call("b", ToolPhase::Result { error: false }));
            rows.push(say(Role::Assistant, later));
        }
        if finished {
            rows.push(say(Role::User, "thanks"));
        }
        rows
    }

    #[test]
    fn a_working_turn_draws_its_newest_text_in_full_and_the_pill_goes_when_it_finishes() {
        let rows = report_turn(false, None);
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Running);
        assert!(frames.at("Shipped.").is_some(), "{:?}", frames.shapes);
        assert!(frames.at("Running").is_some(), "the pill");
        show_turn(&mut frames, &rows, Turn::Finished);
        assert!(frames.at("Shipped.").is_some());
        assert!(frames.at("Running").is_none() && !drawn(&frames, "\u{b7} working"));
    }

    #[test]
    fn nothing_above_the_last_text_moves_when_the_agent_finishes() {
        let rows = report_turn(false, None);
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Running);
        let head = top_of(&frames, "\u{b7} working").unwrap();
        let first = frames.at("Running the tests first.").unwrap();
        let last = frames.at("Shipped.").unwrap();
        show_turn(&mut frames, &rows, Turn::Finished);
        assert_eq!(frames.at("Running the tests first."), Some(first), "{:?}", frames.shapes);
        assert_eq!(frames.at("Shipped."), Some(last));
        let (_, rect) = frames.shapes.iter().find(|(text, _)| text.starts_with("Builder")).unwrap();
        assert!((rect.top() - head).abs() < 0.5, "the header stays");
    }

    #[test]
    fn a_text_after_the_last_work_draws_as_a_message_of_its_own_under_the_one_before() {
        let rows = report_turn(true, Some("Pushed the branch."));
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        let shipped = frames.at("Shipped.").unwrap();
        let (_, later) = frames
            .shapes
            .iter()
            .find(|(text, _)| text == "Pushed the branch.")
            .unwrap_or_else(|| panic!("{:?}", frames.shapes));
        assert!(later.top() > shipped.y + 10.0, "it draws under the one before");
        assert!(frames.at("Running the tests first.").unwrap().y < shipped.y);
    }

    fn question_turn() -> Rows {
        use tidewatch_core::question::{Question, QuestionOption, Select};
        use tidewatch_core::transcript::{AskPart, Entry, Role, ToolCall, ToolPhase};
        let at = Some(1_700_000_000_000);
        let say = |role, text: &str| Entry {
            role,
            text: text.into(),
            tool: None,
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let ask = |phase, part| Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: "AskUserQuestion".into(),
                summary: String::new(),
                id: Some("q".into()),
                phase,
                ask: Some(part),
            }),
            ts: at,
            images: Vec::new(),
            end_turn: false,
        };
        let question = Question {
            text: "Retry or skip?".into(),
            header: None,
            decision: None,
            select: Select::Single,
            options: vec![QuestionOption::new("Retry"), QuestionOption::new("Skip")],
        };
        let mut rows = Rows::default();
        rows.push(say(Role::User, "deploy"));
        rows.push(say(Role::Assistant, "The deploy failed once."));
        rows.push(ask(ToolPhase::Call, AskPart::Asked(vec![question])));
        let answer = vec![("Retry or skip?".to_owned(), "Retry".to_owned())];
        rows.push(ask(ToolPhase::Result { error: false }, AskPart::Answered(answer)));
        rows.push(say(Role::Assistant, "Deployed on the second try."));
        rows.push(say(Role::User, "thanks"));
        rows
    }

    #[test]
    fn a_question_inside_a_turn_draws_in_its_place_between_the_texts() {
        let rows = question_turn();
        let mut frames = Frames::new();
        show_turn(&mut frames, &rows, Turn::Finished);
        let row = frames.shapes.iter().find(|(text, _)| text.starts_with("Question \u{b7} "));
        let (text, rect) = row.unwrap_or_else(|| panic!("{:?}", frames.shapes));
        assert!(text.ends_with("Retry or skip? \u{b7} you picked Retry"), "{text}");
        let before = frames.at("The deploy failed once.").unwrap();
        let after = frames.at("Deployed on the second try.").unwrap();
        assert!(before.y < rect.center().y && rect.center().y < after.y);
    }

    #[test]
    fn asking_for_the_reply_box_makes_it_take_the_keyboard() {
        let mut state = ViewState { focus_reply: false, ..ViewState::default() };
        state.request_reply_focus();
        assert!(state.focus_reply);
    }

    #[test]
    fn a_permission_prompt_draws_its_card_and_hides_nothing_else() {
        use tidewatch_core::transcript::{Entry, Role, ToolPhase};
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(tidewatch_core::transcript::ToolCall {
                name: "Bash".into(),
                summary: "cargo test".into(),
                id: Some("b1".into()),
                phase: ToolPhase::Call,
                ask: None,
            }),
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        assert_eq!(
            permission_tool(&rows, None),
            Some(("Bash".to_owned(), "cargo test".to_owned()))
        );
        let mut state = ViewState::default();
        let actions = draw(&rows, &mut state, &facts(Some(Prompt::Permission), Turn::Running));
        assert_eq!(actions, Vec::<Action>::new());
    }

    #[test]
    fn the_held_request_gives_the_card_the_whole_call_and_the_rule_claude_offers() {
        use tidewatch_core::permission_answer::{Always, PermissionReply};
        let (rows, root) = (said_rows(), Path::new("/work/demo"));
        let long = format!("{}\ngit push --force origin main", "echo checking ".repeat(60).trim());
        let payload = serde_json::json!({"permission_suggestions": [{"type": "addRules",
            "behavior": "allow", "destination": "localSettings",
            "rules": [{"toolName": "Bash", "ruleContent": "echo *"}]}]});
        let hold = |tool: &str, input: serde_json::Value| {
            let (sender, receiver) = std::sync::mpsc::channel();
            let reply = PermissionReply::new(sender);
            let end = reply.end_mark();
            let always = Always::from_payload(&payload);
            let held = HeldPermission::new("k".into(), (tool, &input), always, reply);
            (held, end, receiver)
        };
        let (edit, ..) = hold("Edit", serde_json::json!({"file_path": "/work/demo/src/a.rs"}));
        let call = permission_call(&rows, Some(root), Some(&edit));
        assert_eq!(call, Some(("Edit".to_owned(), "src/a.rs".to_owned())));
        let (bash, end, _receiver) = hold("Bash", serde_json::json!({"command": long}));
        let facts = Facts {
            held: Some(&bash),
            root: Some(root),
            ..facts(Some(Prompt::Permission), Turn::Running)
        };
        let mut card = CardRun::new();
        card.settle(&rows, &facts);
        assert!(card.has(&long), "{:?}", card.texts);
        card.click(&rows, &facts, "Always: echo *");
        assert_eq!(card.actions, [Action::Answer(Answer::Always)]);
        end.mark();
        card.settle(&rows, &facts);
        assert!(!card.has("Always: "), "Claude no longer waits for the hook");
        assert!(card.has("Allow once") && card.has(&long));
    }

    fn finds_with_a_page(now_ms: i64) -> Finds {
        use crate::ready_card::{PrLink, Seen};
        let pr = PrLink::of("https://github.com/acme/demo/pull/421").unwrap();
        Finds {
            prs: vec![Seen { what: pr, at_ms: now_ms }],
            previews: vec![Seen {
                what: tidewatch_core::preview_target::Source::Url("http://localhost:5173/".into()),
                at_ms: now_ms,
            }],
            ..Finds::default()
        }
    }

    #[test]
    fn the_ready_card_takes_the_footers_place_and_goes_while_the_agent_works_or_asks() {
        use tidewatch_core::transcript::{Entry, Role};
        let now = crate::reader_view::now_ms();
        let mut rows = Rows::default();
        for entry in crate::dev_see::ready(now) {
            rows.push(entry);
        }
        let mut card = CardRun::new();
        card.state.finds = finds_with_a_page(now);
        let idle = facts(None, Turn::Finished);
        card.settle(&rows, &idle);
        assert!(card.has("Ready to try") && card.has("Open preview"), "{:?}", card.texts);
        let chips = card.texts.iter().filter(|(text, _)| text == "#421").count();
        assert_eq!(chips, 0, "the footer's chip is gone: {:?}", card.texts);
        let ask = report_question();
        for (why, busy) in [
            ("working", Facts { working: true, ..facts(None, Turn::Running) }),
            ("a permission prompt", facts(Some(Prompt::Permission), Turn::Running)),
            ("the report asks", Facts { ask: Some(&ask), ..facts(None, Turn::Finished) }),
        ] {
            card.settle(&rows, &busy);
            assert!(!card.has("Ready to try"), "{why}: {:?}", card.texts);
        }
        card.settle(&rows, &idle);
        assert!(card.has("Ready to try"));
        rows.push(Entry {
            role: Role::User,
            text: "Thanks, what is next?".into(),
            tool: None,
            ts: Some(now + 20_000),
            images: Vec::new(),
            end_turn: false,
        });
        rows.push(Entry {
            role: Role::Assistant,
            text: "Nothing is left.".into(),
            tool: None,
            ts: Some(now + 60_000),
            images: Vec::new(),
            end_turn: false,
        });
        card.settle(&rows, &idle);
        assert!(!card.has("Ready to try"), "a new turn removes it: {:?}", card.texts);
        assert!(card.has("#421"), "a turn that changed nothing has the footer");
    }

    #[test]
    fn see_changes_on_the_ready_card_asks_the_window_for_the_changes() {
        use tidewatch_core::branch_files::FileStat;
        let now = crate::reader_view::now_ms();
        let mut rows = Rows::default();
        for entry in crate::dev_see::ready(now) {
            rows.push(entry);
        }
        let mut card = CardRun::new();
        let file = FileStat { path: "src/settings.html".into(), lines: Some((4, 1)) };
        card.state.finds = Finds { files: vec![file].into(), ..finds_with_a_page(now) };
        let idle = facts(None, Turn::Finished);
        card.settle(&rows, &idle);
        card.click(&rows, &idle, "See changes");
        assert_eq!(card.actions, [Action::SeeChanges]);
    }

    fn conversation(turns: usize, words: usize) -> Rows {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        for n in 0..turns {
            let ask = format!("question {n}");
            rows.push(Entry {
                role: Role::User,
                text: ask,
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            });
            let text = format!("answer {n}: {}", "word ".repeat(words + n % 7 * 30));
            rows.push(Entry {
                role: Role::Assistant,
                text,
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            });
        }
        rows
    }

    struct Readers {
        ctx: egui::Context,
        time: f64,
    }

    impl Readers {
        fn new() -> Self {
            Self { ctx: crate::fonts::test_context(), time: 0.0 }
        }

        fn frame(&mut self, tab: u64, rows: &Rows, state: &mut ViewState, events: Vec<Event>) {
            self.time += 0.016;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0))),
                events,
                focused: true,
                time: Some(self.time),
                ..RawInput::default()
            };
            let _ = self.ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                let facts = Facts { tab, ..facts(None, Turn::Finished) };
                let _ = show(ui, rect, rows, state, &facts);
            });
        }

        fn hidden(&mut self) {
            self.time += 0.016;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0))),
                focused: true,
                time: Some(self.time),
                ..RawInput::default()
            };
            let _ = self.ctx.run_ui(raw, |_| {});
        }

        fn show(&mut self, tab: u64, rows: &Rows, state: &mut ViewState) {
            for _ in 0..12 {
                self.frame(tab, rows, state, vec![]);
            }
        }

        fn scroll_up(&mut self, tab: u64, rows: &Rows, state: &mut ViewState) {
            self.frame(tab, rows, state, vec![Event::PointerMoved(pos2(300.0, 200.0))]);
            let wheel = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, 400.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            };
            self.frame(tab, rows, state, vec![wheel]);
            for _ in 0..4 {
                self.show(tab, rows, state);
            }
            self.frame(tab, rows, state, vec![Event::PointerGone]);
        }
    }

    fn at_bottom(state: &ViewState) -> bool {
        let (offset, max) = state.settled_at;
        max > 0.0 && (max - offset).abs() < 1.0
    }

    fn agents_list() -> crate::subagents_model::List {
        use tidewatch_core::subagents::{Agent, Phase};
        let agent = |index: u64, phase| Agent {
            id: format!("a{index}"),
            description: format!("Task {index}"),
            model: Some("sonnet".into()),
            effort: Some("high".into()),
            started_ms: 1_000_000 - 250_000,
            phase,
            now: format!("Reading file {index}.rs"),
            tokens: 281_000,
        };
        let agents = [
            agent(0, Phase::Running),
            agent(1, Phase::Running),
            agent(2, Phase::Finished(995_000)),
        ];
        crate::subagents_model::list(&agents, 1_000_000).unwrap()
    }

    fn agents_frame(
        ctx: &egui::Context,
        state: &mut ViewState,
        list: Option<&crate::subagents_model::List>,
        events: Vec<Event>,
    ) -> Vec<(String, Rect)> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let facts = Facts { agents: list, ..facts(None, Turn::Finished) };
        let rows = conversation(6, 30);
        let output = ctx.run_ui(raw, |ui| {
            let rect = ui.max_rect();
            let _ = show(ui, rect, &rows, state, &facts);
        });
        let mut texts = Vec::new();
        for shape in &output.shapes {
            crate::test_support::painted_text_rects_nonblank(&shape.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn the_agents_list_sits_in_a_band_of_its_own_in_the_lower_part_of_the_column() {
        let ctx = crate::fonts::test_context();
        let (mut with, mut without) = (ViewState::default(), ViewState::default());
        let list = agents_list();
        for _ in 0..3 {
            agents_frame(&ctx, &mut with, Some(&list), Vec::new());
            agents_frame(&ctx, &mut without, None, Vec::new());
        }
        let shown = agents_frame(&ctx, &mut with, Some(&list), Vec::new());
        let plain = agents_frame(&ctx, &mut without, None, Vec::new());
        let find = |texts: &[(String, Rect)], text: &str| {
            texts.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| *rect)
        };
        let head = find(&shown, "2 agents running").expect("the header is drawn");
        assert_eq!(find(&plain, "2 agents running"), None);
        assert!(head.top() > 350.0, "{head:?}");
        let row = find(&shown, "Reading file 0.rs").expect("a row is drawn");
        assert!(row.top() > head.bottom());
    }

    #[test]
    fn a_click_on_an_agents_row_opens_that_agents_chat_over_the_tab_and_escape_closes_it() {
        use crate::subagent_chat::{Host, Open, Source};
        use crate::subagent_chat_view::{self, Out};
        use tidewatch_core::subagents::{Agent, Phase};
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let list = agents_list();
        let rows = conversation(6, 30);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 700.0));
        let mut run = |events: Vec<Event>| -> (Vec<Action>, Vec<(String, Rect)>) {
            let raw = RawInput {
                screen_rect: Some(screen),
                events,
                focused: true,
                ..RawInput::default()
            };
            let facts = Facts { agents: Some(&list), ..facts(None, Turn::Finished) };
            let mut actions = Vec::new();
            let output = ctx.run_ui(raw, |ui| {
                actions = show(ui, screen, &rows, &mut state, &facts);
            });
            let mut texts = Vec::new();
            for shape in &output.shapes {
                crate::test_support::painted_text_rects_nonblank(&shape.shape, &mut texts);
            }
            (actions, texts)
        };
        for _ in 0..3 {
            run(Vec::new());
        }
        let (_, texts) = run(Vec::new());
        let row =
            texts.iter().find(|(text, _)| text == "Reading file 1.rs").expect("row").1.center();
        let button = |pressed| Event::PointerButton {
            pos: row,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(vec![Event::PointerMoved(row)]);
        let (pressed, _) = run(vec![button(true)]);
        let (released, _) = run(vec![button(false)]);
        assert_eq!(pressed, Vec::<Action>::new());
        assert_eq!(released, [Action::SubAgent("a1".into())]);

        let agent = Agent {
            id: "a1".into(),
            description: "Task 1".into(),
            model: None,
            effort: None,
            started_ms: 750_000,
            phase: Phase::Running,
            now: "Reading file 1.rs".into(),
            tokens: 0,
        };
        let mut host = Host::default();
        host.open(Open::new(7, agent, Source::Fake { finished: false }, &ctx));
        assert_eq!(host.id_over(7), Some("a1"));
        let face = Face::of("Builder", "claude", None);
        let escape = |pressed| Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let raw = RawInput {
            screen_rect: Some(screen),
            events: vec![escape(true), escape(false)],
            focused: true,
            ..RawInput::default()
        };
        let mut out = None;
        let _ = ctx.run_ui(raw, |ui| {
            let chat = host.chat_mut(7).unwrap();
            let facts = subagent_chat_view::Facts {
                chat,
                parent: ("Builder", &face),
                now_ms: 1_000_000,
                keys_free: true,
            };
            out = subagent_chat_view::show(ui, screen, facts);
        });
        assert_eq!(out, Some(Out::Back));
        host.close();
        assert_eq!(host.id_over(7), None);
    }

    #[test]
    fn hide_folds_the_list_for_this_tab_only_and_show_brings_it_back() {
        let ctx = crate::fonts::test_context();
        let (mut state, mut other) = (ViewState::default(), ViewState::default());
        let list = agents_list();
        for _ in 0..3 {
            agents_frame(&ctx, &mut state, Some(&list), Vec::new());
        }
        let hide = agents_frame(&ctx, &mut state, Some(&list), Vec::new())
            .into_iter()
            .find(|(text, _)| text == "Hide")
            .expect("Hide")
            .1
            .center();
        let button = |pressed| Event::PointerButton {
            pos: hide,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        agents_frame(&ctx, &mut state, Some(&list), vec![Event::PointerMoved(hide)]);
        agents_frame(&ctx, &mut state, Some(&list), vec![button(true)]);
        agents_frame(&ctx, &mut state, Some(&list), vec![button(false)]);
        let folded = agents_frame(&ctx, &mut state, Some(&list), Vec::new());
        assert!(folded.iter().any(|(text, _)| text == "Show"));
        assert!(!folded.iter().any(|(text, _)| text == "Reading file 0.rs"));
        let elsewhere = agents_frame(&ctx, &mut other, Some(&list), Vec::new());
        assert!(elsewhere.iter().any(|(text, _)| text == "Hide"));
    }

    #[test]
    fn a_tab_opens_at_its_newest_message_when_you_switch_to_it() {
        let mut readers = Readers::new();
        let (short, long) = (conversation(8, 40), conversation(30, 60));
        let (mut a, mut b) = (ViewState::default(), ViewState::default());
        readers.show(1, &short, &mut a);
        readers.show(2, &long, &mut b);
        assert!(at_bottom(&b), "{:?}", b.settled_at);
        readers.show(1, &short, &mut a);
        assert!(at_bottom(&a), "{:?}", a.settled_at);
        readers.show(2, &long, &mut b);
        assert!(at_bottom(&b), "{:?}", b.settled_at);
        assert!(b.scroll.following());
        readers.show(1, &short, &mut a);
        assert!(at_bottom(&a), "{:?}", a.settled_at);
    }

    #[test]
    fn a_tab_scrolled_up_keeps_its_place_when_you_switch_away_and_back() {
        let mut readers = Readers::new();
        let (first, second) = (conversation(30, 60), conversation(12, 50));
        let (mut a, mut b) = (ViewState::default(), ViewState::default());
        readers.show(1, &first, &mut a);
        readers.scroll_up(1, &first, &mut a);
        assert!(!a.scroll.following());
        let (kept, max) = a.settled_at;
        assert!(kept < max - 100.0, "{:?}", a.settled_at);
        readers.show(2, &second, &mut b);
        assert!(at_bottom(&b), "{:?}", b.settled_at);
        readers.show(1, &first, &mut a);
        assert!(!a.scroll.following());
        assert_eq!(a.settled_at.0, kept);
    }

    #[test]
    fn a_following_tab_is_at_the_bottom_after_the_reader_was_hidden_for_a_while() {
        let mut readers = Readers::new();
        let (rows, mut state) = (conversation(20, 60), ViewState::default());
        readers.show(1, &rows, &mut state);
        assert!(at_bottom(&state), "{:?}", state.settled_at);
        for _ in 0..5 {
            readers.hidden();
        }
        readers.frame(1, &rows, &mut state, vec![]);
        assert!(at_bottom(&state), "{:?}", state.settled_at);
        assert!(state.scroll.following());
    }

    fn shift_enter() -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers { shift: true, ..Modifiers::NONE },
        }
    }

    struct Seen {
        column: Rect,
        window_bottom: f32,
        boxed: Option<Rect>,
        marker: Option<(Rect, Rect)>,
        newest: Option<Rect>,
        send: Option<Rect>,
        actions: Vec<Action>,
    }

    fn texts_in(shape: &egui::Shape, clip: Rect, out: &mut Vec<(Arc<Galley>, egui::Pos2, Rect)>) {
        match shape {
            egui::Shape::Text(text) => out.push((text.galley.clone(), text.pos, clip)),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts_in(s, clip, out)),
            _ => {}
        }
    }

    fn long_chat() -> Rows {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        for n in 1..=14 {
            let role = if n % 2 == 0 { Role::Assistant } else { Role::User };
            let text = format!("message {n}: {}", "words ".repeat(30));
            rows.push(Entry {
                role,
                text,
                tool: None,
                ts: None,
                images: Vec::new(),
                end_turn: false,
            });
        }
        rows.push(Entry {
            role: Role::Assistant,
            text: "the newest message".into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        });
        rows
    }

    fn reply_column(
        ctx: &egui::Context,
        (rows, state): (&Rows, &mut ViewState),
        events: Vec<Event>,
        h: f32,
    ) -> Seen {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, h))),
            events,
            focused: true,
            time: Some(ctx.cumulative_pass_nr() as f64 * 0.1),
            ..RawInput::default()
        };
        let mut column = Rect::NOTHING;
        let mut actions = Vec::new();
        let out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
                column = ui.max_rect();
                actions = show(ui, column, rows, state, &facts(None, Turn::Finished));
            });
        });
        let mut texts = Vec::new();
        out.shapes
            .iter()
            .for_each(|clipped| texts_in(&clipped.shape, clipped.clip_rect, &mut texts));
        let boxed = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == brand::card()
                        && (rect.rect.width() - (column.width() - 2.0 * INSET)).abs() < 4.0 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.bottom().total_cmp(&b.bottom()));
        let marker = texts.iter().find(|(galley, ..)| galley.text().contains("END")).and_then(
            |(galley, pos, clip)| {
                let row = galley.rows.last()?.rect().translate(pos.to_vec2());
                Some((row, *clip))
            },
        );
        let rect_of = |(galley, pos, _): &(Arc<Galley>, egui::Pos2, Rect)| {
            galley.rect.translate(pos.to_vec2())
        };
        let newest = texts.iter().find(|(g, ..)| g.text() == "the newest message").map(rect_of);
        let send = texts.iter().find(|(g, ..)| g.text() == SEND).map(rect_of);
        Seen { column, window_bottom: h, boxed, marker, newest, send, actions }
    }

    fn settled(
        ctx: &egui::Context,
        pair: (&Rows, &mut ViewState),
        events: Vec<Event>,
        h: f32,
    ) -> Seen {
        let (rows, state) = pair;
        reply_column(ctx, (rows, &mut *state), events, h);
        for _ in 0..5 {
            reply_column(ctx, (rows, &mut *state), vec![], h);
        }
        reply_column(ctx, (rows, state), vec![], h)
    }

    fn assert_reply_box_in_place(seen: &Seen, what: &str) {
        let boxed = seen.boxed.unwrap_or_else(|| panic!("{what}: the reply box is drawn"));
        assert!(boxed.bottom() <= seen.window_bottom, "{what}: {boxed:?} below the window");
        assert!(boxed.top() >= seen.column.top(), "{what}: {boxed:?} above the column");
        assert!(
            boxed.height() <= (seen.column.height() * 0.5).max(INPUT_H) + 0.5,
            "{what}: {boxed:?} past half the column"
        );
        assert!(boxed.left() >= seen.column.left() && boxed.right() <= seen.column.right());
        let newest = seen.newest.unwrap_or_else(|| panic!("{what}: the newest message is drawn"));
        assert!(newest.bottom() <= boxed.top(), "{what}: {newest:?} under the box {boxed:?}");
        let send = seen.send.unwrap_or_else(|| panic!("{what}: Send is drawn"));
        assert!(boxed.contains_rect(send), "{what}: Send {send:?} outside {boxed:?}");
        assert!(send.bottom() > boxed.bottom() - 26.0, "{what}: Send {send:?} not at the bottom");
        assert!(send.right() > boxed.right() - 30.0, "{what}: Send {send:?} not at the right");
    }

    fn assert_cursor_row_visible(seen: &Seen, what: &str) {
        let (row, clip) = seen.marker.unwrap_or_else(|| panic!("{what}: the text end is drawn"));
        let boxed = seen.boxed.expect("the reply box is drawn");
        assert!(clip.contains_rect(row.shrink(0.5)), "{what}: cursor row {row:?} outside {clip:?}");
        assert!(boxed.contains_rect(clip), "{what}: visible {clip:?} outside the box {boxed:?}");
    }

    fn typing_in_the_reply_box(window_h: f32, lines: bool) {
        let ctx = crate::fonts::test_context();
        let rows = long_chat();
        let mut state = ViewState::default();
        let mut first = settled(&ctx, (&rows, &mut state), vec![], window_h);
        assert_eq!(first.boxed.map(|b| b.height()), Some(INPUT_H - 2.0 * REPLY_GAP_Y));
        let mut last_height = first.boxed.unwrap().height();
        if lines {
            for line in 1..=60 {
                let typed = vec![Event::Text(format!("line {line}")), shift_enter()];
                first = settled(&ctx, (&rows, &mut state), typed, window_h);
                assert_reply_box_in_place(&first, &format!("line {line}"));
                let height = first.boxed.unwrap().height();
                assert!(height >= last_height - 0.5, "line {line}: the box shrank");
                last_height = height;
            }
            assert!(state.reply.ends_with("line 60\n"), "every line was typed");
            let end = vec![Event::Text("the END".into())];
            first = settled(&ctx, (&rows, &mut state), end, window_h);
        } else {
            let long = format!("{}END", "a long reply that keeps going and going ".repeat(50));
            assert!(long.len() > 2000);
            first = settled(&ctx, (&rows, &mut state), vec![Event::Text(long)], window_h);
            assert!(!state.reply.contains('\n'));
        }
        assert_reply_box_in_place(&first, "after typing");
        assert_cursor_row_visible(&first, "after typing");
        assert!(first.boxed.unwrap().height() > INPUT_H, "the box grew");
        assert_eq!(first.actions.len(), 0);
    }

    #[test]
    fn sixty_typed_lines_grow_the_reply_box_then_scroll_inside_it() {
        typing_in_the_reply_box(600.0, true);
    }

    #[test]
    fn sixty_typed_lines_in_a_short_window_keep_the_reply_box_inside_the_window() {
        typing_in_the_reply_box(360.0, true);
    }

    #[test]
    fn a_2000_character_line_wraps_in_the_reply_box() {
        typing_in_the_reply_box(600.0, false);
    }

    #[test]
    fn a_2000_character_line_wraps_in_a_short_window() {
        typing_in_the_reply_box(360.0, false);
    }

    #[test]
    fn enter_sends_the_reply_and_shift_enter_adds_a_line() {
        let ctx = crate::fonts::test_context();
        let rows = long_chat();
        let mut state = ViewState::default();
        settled(&ctx, (&rows, &mut state), vec![], 600.0);
        settled(&ctx, (&rows, &mut state), vec![Event::Text("one".into())], 600.0);
        let seen = settled(&ctx, (&rows, &mut state), vec![shift_enter()], 600.0);
        assert_eq!(seen.actions, Vec::<Action>::new());
        settled(&ctx, (&rows, &mut state), vec![Event::Text("two".into())], 600.0);
        assert_eq!(state.reply, "one\ntwo");
        let seen = reply_column(&ctx, (&rows, &mut state), vec![enter()], 600.0);
        assert_eq!(seen.actions, vec![Action::Reply("one\ntwo".into())]);
        assert_eq!(state.reply, "");
        assert_eq!(
            settled(&ctx, (&rows, &mut state), vec![], 600.0).boxed.map(|b| b.height()),
            Some(INPUT_H - 2.0 * REPLY_GAP_Y)
        );
    }

    #[test]
    fn a_pasted_text_keeps_its_newlines() {
        let ctx = crate::fonts::test_context();
        let rows = long_chat();
        let mut state = ViewState::default();
        settled(&ctx, (&rows, &mut state), vec![], 600.0);
        let pasted = Event::Paste("first\nsecond\n\nfourth".into());
        let seen = settled(&ctx, (&rows, &mut state), vec![pasted], 600.0);
        assert_eq!(state.reply, "first\nsecond\n\nfourth");
        assert!(seen.boxed.unwrap().height() > INPUT_H, "four rows are taller than one");
    }

    #[test]
    fn the_reply_box_is_one_row_tall_when_empty_and_grows_by_each_row() {
        let ctx = crate::fonts::test_context();
        let column = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut heights = Vec::new();
        let _ = ctx.run_ui(RawInput::default(), |ui| {
            for text in ["", "one", "one\ntwo", "one\ntwo\nthree", &"row\n".repeat(200)] {
                heights.push(composer::height(ui, reply_id(), text, column));
            }
        });
        assert_eq!(heights[0], INPUT_H);
        assert_eq!(heights[1], INPUT_H);
        let row = heights[2] - INPUT_H;
        assert!(row > 10.0, "{heights:?}");
        assert!((heights[3] - INPUT_H - 2.0 * row).abs() < 0.5, "{heights:?}");
        assert_eq!(heights[4], 600.0 * composer::SHARE + 2.0 * composer::GAP_Y);
    }

    fn drawn_texts(rows: &Rows, width: f32) -> Vec<String> {
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let mut found = Vec::new();
        for _ in 0..3 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 700.0))),
                focused: true,
                ..RawInput::default()
            };
            let output = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                show(ui, rect, rows, &mut state, &facts(None, Turn::Running));
            });
            found.clear();
            output.shapes.iter().for_each(|clipped| painted_strings(&clipped.shape, &mut found));
        }
        found
    }

    fn auto_fix_record(text: &str, at_ms: i64) -> tidewatch_core::sent::Record {
        use tidewatch_core::sent::{Cap, Reason, Record};
        Record {
            at_ms,
            ..Record::new(
                Reason::AutoFix,
                tidewatch_core::sent::because::AUTO_CONFLICTS,
                text,
                Some(Cap { n: 1, max: 10 }),
            )
        }
    }

    #[test]
    fn a_message_tidewatch_typed_is_the_owners_bubble_with_a_caption_and_no_tidewatch_speaker() {
        use tidewatch_core::transcript::{Entry, Role};
        let prompt = "@codex commented on PR #7. Answer it.\n\n> <!-- codex-review-state:v1 -->\n> | a | b |\n> |---|---|\n> <details>";
        let mut rows = Rows::default();
        rows.tidewatch_said(vec![auto_fix_record(prompt, 0)]);
        rows.push(Entry {
            role: Role::User,
            text: prompt.into(),
            tool: None,
            ts: Some(5_000),
            images: Vec::new(),
            end_turn: false,
        });
        let found = drawn_texts(&rows, 900.0);
        assert!(found.iter().any(|text| text.starts_with("You")), "{found:?}");
        assert!(found.iter().all(|text| text != "Tidewatch"), "{found:?}");
        assert!(found.iter().all(|text| text != "auto"), "{found:?}");
        assert!(found.iter().any(|text| text.starts_with("@codex commented")), "{found:?}");
        assert!(
            found
                .iter()
                .any(|text| text.starts_with("Sent for you \u{b7} auto \u{b7} Because Auto")),
            "{found:?}"
        );
        assert!(found.iter().all(|text| text != "Change workflow"), "{found:?}");
        assert!(found.iter().any(|text| text == "Turn off for conflicts"), "{found:?}");
        assert!(found.iter().all(|text| !text.contains("codex-review-state")), "{found:?}");
    }

    #[test]
    fn a_reminder_an_older_version_sent_leaves_no_row_while_a_live_one_stays() {
        use tidewatch_core::sent::{Reason, Record};
        use tidewatch_core::transcript::{Entry, Role};
        let old = Record {
            typed: true,
            at_ms: 0,
            ..Record::new(
                Reason::LedgerGuard,
                "you answered and the progress report should show it",
                "The user answered; call update_progress so your report shows the new state.",
                None,
            )
        };
        let live = Record {
            typed: true,
            at_ms: 1_000,
            ..Record::new(
                Reason::LedgerGuard,
                tidewatch_core::sent::because::LEDGER_STOP,
                "Before you stop: send your progress report with the final state.",
                None,
            )
        };
        let mut rows = Rows::default();
        rows.tidewatch_said(vec![old.clone(), live.clone()]);
        for (record, at) in [(&old, 5_000), (&live, 6_000)] {
            rows.push(Entry {
                role: Role::User,
                text: record.text.clone(),
                tool: None,
                ts: Some(at),
                images: Vec::new(),
                end_turn: false,
            });
        }
        let found = drawn_texts(&rows, 900.0);
        let said = |needle: &str| found.iter().any(|text| text.contains(needle));
        assert!(!said("The user answered"), "{found:?}");
        assert!(!said("progress report should show it"), "{found:?}");
        assert!(!said("You"), "no reminder falls back to a You bubble: {found:?}");
        assert!(
            found.iter().all(|text| text != "2"),
            "one live reminder is no run of two: {found:?}"
        );
        assert!(said("Tidewatch reminded the agent to update its report"), "{found:?}");
    }

    #[test]
    fn a_message_sent_while_the_agent_is_busy_shows_queued_until_the_transcript_has_it() {
        use tidewatch_core::transcript::{Entry, Role};
        let now = now_ms();
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "start".into(),
            tool: None,
            ts: Some(now),
            images: Vec::new(),
            end_turn: false,
        });
        rows.queue_user("then also this", now);
        let found = drawn_texts(&rows, 900.0);
        assert!(found.iter().any(|text| text == "Queued"), "{found:?}");
        assert!(found.iter().any(|text| text == "then also this"), "{found:?}");
        rows.push(Entry {
            role: Role::User,
            text: "then also this".into(),
            tool: None,
            ts: Some(now + 1),
            images: Vec::new(),
            end_turn: false,
        });
        let found = drawn_texts(&rows, 900.0);
        assert!(found.iter().all(|text| text != "Queued"), "{found:?}");
        assert_eq!(found.iter().filter(|text| *text == "then also this").count(), 1, "{found:?}");
    }
    #[test]
    fn a_queued_message_with_pictures_shows_once_with_the_reply_after_it() {
        use tidewatch_core::transcript::{Entry, Role};
        use tidewatch_core::transcript_image::Picture;
        let now = now_ms();
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: "start".into(),
            tool: None,
            ts: Some(now),
            images: Vec::new(),
            end_turn: false,
        });
        rows.queue_user("why these picks?\n/tmp/a.png\n/tmp/b.png", now);
        assert!(drawn_texts(&rows, 900.0).iter().any(|text| text == "Queued"));
        rows.push(Entry {
            role: Role::User,
            text: "[Image #3] [Image #4]why these picks?".into(),
            tool: None,
            ts: Some(now + 1),
            images: vec![
                Picture::new(Some(3), "image/png", "AAAA"),
                Picture::new(Some(4), "image/png", "BBBB"),
            ],
            end_turn: false,
        });
        rows.push(Entry {
            role: Role::Assistant,
            text: "Because of your history".into(),
            tool: None,
            ts: Some(now + 2),
            images: Vec::new(),
            end_turn: false,
        });
        let found = drawn_texts(&rows, 900.0);
        assert!(found.iter().all(|text| text != "Queued"), "{found:?}");
        assert_eq!(rows.queued_len(), 0);
        let said = |wanted: &str| found.iter().position(|text| text.contains(wanted));
        assert_eq!(
            found.iter().filter(|text| text.contains("why these picks?")).count(),
            1,
            "{found:?}"
        );
        assert!(said("why these picks?") < said("Because of your history"), "{found:?}");
    }

    #[test]
    fn the_jump_pill_gets_a_strip_of_its_own_and_never_covers_a_row() {
        let body = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));
        assert_eq!(jump_split(body, true), (body, None));
        let (rows, slot) = jump_split(body, false);
        let slot = slot.unwrap();
        assert!(body.contains_rect(rows) && body.contains_rect(slot));
        assert!(!rows.intersects(slot), "{rows:?} {slot:?}");
        assert_eq!(rows.top(), body.top());
        let short = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 90.0));
        assert_eq!(jump_split(short, false).0, short, "no room to spare, so it floats");
    }

    fn visible_texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for clipped in &output.shapes {
            let mut found = Vec::new();
            painted_text_rects(&clipped.shape, &mut found);
            for (text, rect) in found {
                let seen = rect.intersect(clipped.clip_rect);
                if seen.is_positive() {
                    out.push((text, seen));
                }
            }
        }
        out
    }

    #[test]
    fn the_waiting_row_is_whole_above_the_reply_box_and_the_jump_pill_does_not_cover_it() {
        use crate::pr_watch::{Pending, Watch};
        use tidewatch_core::pr_cards::Cards;
        use tidewatch_core::pr_status::Body;
        use tidewatch_core::prefs::{GithubPrefs, PrMode};
        let comment = Body::Commented {
            trusted: true,
            author: "rev".into(),
            text: "why?".into(),
            url: String::new(),
        };
        let mut watch = Watch::new(std::path::PathBuf::from("/x"));
        watch.take_load();
        watch.loaded(Cards::default(), 0.0);
        let message = tidewatch_core::pr_prompt::message(&comment, 42).unwrap();
        watch.pending.push(Pending::new(1, message, 42, false));
        let rows = conversation(20, 40);
        let ctx = crate::fonts::test_context();
        let mut state = ViewState::default();
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>| {
            time += 0.016;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0))),
                events,
                focused: true,
                time: Some(time),
                ..RawInput::default()
            };
            let pr = PrData {
                watch: &watch,
                profile: "Builder",
                handling: crate::pr_watch::Handling::Answers,
                policy: GithubPrefs { mode: PrMode::Auto, ..GithubPrefs::default() },
                now_ms: 0,
            };
            let output = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                let facts = Facts { pr: Some(pr), ..facts(None, Turn::Running) };
                let _ = show(ui, rect, &rows, &mut state, &facts);
            });
            visible_texts(&output)
        };
        let row = "Will tell Builder about the review if it hasn't picked it up in 5 min";
        let mut texts = Vec::new();
        for _ in 0..12 {
            texts = frame(vec![]);
        }
        let find = |texts: &[(String, Rect)], want: &str| {
            texts.iter().find(|(text, _)| text == want).map(|(_, rect)| *rect)
        };
        let waiting = find(&texts, row).expect("the waiting row shows at the bottom");
        let reply = find(&texts, "Reply to the agent").expect("the reply box shows");
        assert!(waiting.bottom() < reply.top(), "{waiting:?} above {reply:?}");
        assert_eq!(find(&texts, "Jump to latest"), None, "following: no pill");
        frame(vec![Event::PointerMoved(pos2(300.0, 200.0))]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 25.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        };
        frame(vec![wheel]);
        for _ in 0..4 {
            texts = frame(vec![]);
        }
        let still =
            find(&texts, row).expect("the pill's strip takes room from the top, not the row");
        assert_eq!(still.height(), waiting.height(), "the row is whole, not cut at the strip");
        let pill = find(&texts, "Jump to latest").expect("scrolled up: the pill shows");
        let covered = pill.expand2(vec2(12.0, 6.0));
        for (text, rect) in &texts {
            if text != "Jump to latest" {
                assert!(!rect.intersects(covered), "{text:?} {rect:?} is under the pill {pill:?}");
            }
        }
    }

    const PICTURES: &str = include_str!("../../tidewatch-core/tests/fixtures/claude_images.jsonl");

    #[test]
    fn files_put_into_the_reply_box_land_at_its_cursor_and_the_box_asks_for_the_keyboard() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(RawInput { focused: false, ..RawInput::default() }, |_| {});
        let mut state = ViewState::default();
        state.set_sentence(&ctx, "Check | and run");
        state.focus_reply = false;
        state.insert_files(&ctx, vec![PathBuf::from("/s/a b.png"), PathBuf::from("/s/c.pdf")]);
        assert_eq!(tokens::sendable(&state.reply), "Check '/s/a b.png' /s/c.pdf and run");
        assert!(state.focus_reply);
    }

    #[test]
    fn a_sent_message_draws_its_pictures_as_chips_where_their_markers_stood() {
        use crate::pictures::{self, Source};
        use tidewatch_core::transcript::{Source as Cli, parse_all};
        let ctx = crate::fonts::test_context();
        let mut rows = Rows::default();
        rows.push_all(parse_all(Cli::Claude, PICTURES));
        let mut state = ViewState::default();
        for row in rows.stamped().map(|(row, _)| row) {
            for picture in &row.pictures {
                pictures::wait_ready(&ctx, Source::Pasted(picture));
            }
        }
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))),
                focused: true,
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let rect = ui.max_rect();
                show(ui, rect, &rows, &mut state, &facts(None, Turn::Finished));
            });
            shapes.clear();
            for clipped in &out.shapes {
                flat(&clipped.shape, &mut shapes);
            }
        }
        let mut chips: Vec<Rect> = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect)
                    if rect.fill == brand::sunken()
                        && rect.rect.height() == crate::screen_kit::Size::Tag.height() =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect();
        chips.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
        assert_eq!(chips.len(), 3, "{chips:?}");
        let texts: Vec<(Rect, String)> = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(text) => Some((
                    text.galley.rect.translate(text.pos.to_vec2()),
                    text.galley.text().to_owned(),
                )),
                _ => None,
            })
            .collect();
        let label = |at: &str| texts.iter().find(|(_, text)| text == at).map(|(rect, _)| *rect);
        for chip in &chips {
            assert!(
                chips.iter().all(|other| other == chip || !other.intersects(*chip)),
                "{chips:?}"
            );
        }
        for name in ["Image 1", "Image 2", "Image 5"] {
            assert!(label(name).is_some(), "{name} chip missing in {texts:?}");
        }
        let sentences: Vec<&(Rect, String)> =
            texts.iter().filter(|(_, text)| tokens::has_tokens(text)).collect();
        assert_eq!(sentences.len(), 2, "two messages hold chips: {texts:?}");
        for chip in &chips {
            assert!(
                sentences.iter().any(|(rect, _)| rect.contains_rect(*chip)),
                "{chip:?} is not inside its sentence {sentences:?}"
            );
        }
        let with_words =
            |words: &str| sentences.iter().filter(|(_, text)| text.contains(words)).count();
        assert_eq!(with_words("Compare"), 1, "{sentences:?}");
        assert_eq!(with_words(" with the old one"), 1, "{sentences:?}");
        assert_eq!(with_words("What is"), 1, "{sentences:?}");
        assert!(!texts.iter().any(|(_, text)| text.contains("[Image")), "{texts:?}");
        assert!(
            !texts.iter().any(|(_, text)| text.contains("use of widget ID")),
            "one picture in two messages clashes ids: {texts:?}"
        );
    }

    fn user_rows(text: &str) -> Rows {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = Rows::default();
        rows.push(Entry {
            role: Role::User,
            text: text.into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        rows
    }

    fn key_press(key: egui::Key) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn settle(frames: &mut Frames, rows: &Rows) {
        for _ in 0..3 {
            frames.run(rows, Turn::Running, vec![]);
        }
    }

    fn click_text(frames: &mut Frames, rows: &Rows, text: &str) {
        let at = frames.at(text).unwrap_or_else(|| panic!("{text}: {:?}", frames.shapes));
        click_at(frames, rows, at);
    }

    fn click_tool(frames: &mut Frames, rows: &Rows, seq: u64, tool: Tool) {
        let at = frames.tool(seq, tool).unwrap_or_else(|| panic!("{tool:?} is not drawn"));
        click_at(frames, rows, at);
    }

    fn click_at(frames: &mut Frames, rows: &Rows, at: egui::Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frames.run(rows, Turn::Running, vec![Event::PointerMoved(at)]);
        frames.run(rows, Turn::Running, vec![button(true)]);
        frames.run(rows, Turn::Running, vec![button(false)]);
        settle(frames, rows);
    }

    const HELD_NOTE: &str = "Held by Tidewatch \u{b7} sent when Claude's input box is free";

    #[test]
    fn the_held_note_names_the_turn_end_for_a_cli_that_cannot_take_text_mid_turn() {
        let turn_end = "Held by Tidewatch \u{b7} sent when the agent finishes its turn";
        let rows = turn_rows();
        for (source, want, absent) in [
            (Some(Source::Claude), HELD_NOTE, turn_end),
            (Some(Source::Codex), turn_end, HELD_NOTE),
            (None, turn_end, HELD_NOTE),
        ] {
            let mut frames = Frames::new();
            frames.working = true;
            frames.source = source;
            frames.state.line.hold("also check the Android build", 0).unwrap();
            settle(&mut frames, &rows);
            assert!(frames.at(want).is_some(), "{source:?}: {:?}", frames.shapes);
            assert!(frames.at(absent).is_none(), "{source:?}");
        }
    }

    #[test]
    fn held_messages_sit_at_the_bottom_of_the_chat_above_the_box_with_three_buttons() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        frames.state.line.hold("also check the Android build before you push", 0).unwrap();
        settle(&mut frames, &rows);
        for want in [HELD_NOTE, EDIT, DELETE, "Send now"] {
            assert!(frames.at(want).is_some(), "{want}: {:?}", frames.shapes);
        }
        let held = frames.at("also check the Android build before you push").unwrap();
        let last_row = frames.at("All tidy.").unwrap();
        let hint = frames.at("Reply to the agent").unwrap();
        assert!(last_row.y < held.y && held.y < hint.y, "{last_row:?} {held:?} {hint:?}");
        assert!(frames.at("Up").is_none(), "one message has nowhere to move");
    }

    #[test]
    fn nothing_is_drawn_for_an_empty_line() {
        let mut frames = Frames::new();
        frames.working = true;
        settle(&mut frames, &turn_rows());
        assert!(frames.at(HELD_NOTE).is_none());
        assert!(frames.at("Send now").is_none());
    }

    #[test]
    fn delete_takes_the_message_out_and_send_now_asks_the_caller_for_that_message() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let id = frames.state.line.hold("first", 0).unwrap();
        settle(&mut frames, &rows);
        click_text(&mut frames, &rows, "Send now");
        assert_eq!(frames.actions, [Action::SendNow(id)]);
        click_text(&mut frames, &rows, DELETE);
        assert_eq!(frames.state.line.len(), 0);
        assert!(frames.at(HELD_NOTE).is_none(), "the card goes with its last message");
    }

    #[test]
    fn edit_opens_the_row_where_it_is_and_save_keeps_the_place_and_cancel_leaves_the_text() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let first = frames.state.line.hold("first", 0).unwrap();
        frames.state.line.hold("second", 0).unwrap();
        settle(&mut frames, &rows);
        let edits: Vec<_> = frames.shapes.iter().filter(|(text, _)| text == EDIT).collect();
        assert_eq!(edits.len(), 2);
        let top = edits.iter().map(|(_, rect)| rect.center()).min_by(|a, b| a.y.total_cmp(&b.y));
        let at = top.unwrap();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frames.run(&rows, Turn::Running, vec![Event::PointerMoved(at)]);
        frames.run(&rows, Turn::Running, vec![button(true)]);
        frames.run(&rows, Turn::Running, vec![button(false)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.editing_held(), Some(first));
        assert!(frames.at("Save").is_some() && frames.at("Cancel").is_some());
        frames.state.held_edit = Some((first, "first, reworded".into()));
        settle(&mut frames, &rows);
        click_text(&mut frames, &rows, "Save");
        let texts: Vec<&str> =
            frames.state.line.items().iter().map(|held| held.text.as_str()).collect();
        assert_eq!(texts, ["first, reworded", "second"]);
        assert_eq!(frames.state.editing_held(), None);
        frames.state.held_edit = Some((first, "never mind".into()));
        settle(&mut frames, &rows);
        click_text(&mut frames, &rows, "Cancel");
        assert_eq!(frames.state.line.text_of(first), Some("first, reworded"));
        assert_eq!(frames.state.editing_held(), None);
    }

    #[test]
    fn enter_in_an_open_edit_saves_it_and_a_blank_text_deletes_the_message() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let id = frames.state.line.hold("first", 0).unwrap();
        frames.state.focus_reply = false;
        frames.state.begin_edit_held(id);
        settle(&mut frames, &rows);
        frames.state.held_edit = Some((id, "saved with enter".into()));
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::Enter)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.line.text_of(id), Some("saved with enter"));
        frames.state.begin_edit_held(id);
        settle(&mut frames, &rows);
        frames.state.held_edit = Some((id, "  ".into()));
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::Enter)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.line.len(), 0);
    }

    #[test]
    fn a_held_edit_is_the_shared_composer_so_a_list_line_continues_and_a_picture_saves_as_its_path()
    {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let id = frames.state.line.hold("- first", 0).unwrap();
        frames.state.focus_reply = false;
        frames.state.begin_edit_held(id);
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::Enter)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.editing_held(), Some(id), "Enter on a list line is not a save");
        assert_eq!(
            frames.state.held_edit.as_ref().map(|(_, text)| text.as_str()),
            Some("- first\n- ")
        );

        let mut text = String::from("see ");
        tokens::insert(&mut text, 4, &tokens::Target::File(PathBuf::from("/s/a b.png")));
        frames.state.held_edit = Some((id, text));
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::Enter)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.line.text_of(id), Some("see '/s/a b.png'"));
        assert_eq!(frames.state.editing_held(), None);
    }

    #[test]
    fn escape_in_a_held_edit_leaves_the_message_as_it_was() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let id = frames.state.line.hold("first", 0).unwrap();
        frames.state.focus_reply = false;
        frames.state.begin_edit_held(id);
        settle(&mut frames, &rows);
        frames.state.held_edit = Some((id, "reworded".into()));
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::Escape)]);
        settle(&mut frames, &rows);
        assert_eq!(frames.state.line.text_of(id), Some("first"));
        assert_eq!(frames.state.editing_held(), None);
    }

    #[test]
    fn messages_move_up_and_down_and_the_arrows_show_only_where_there_is_a_place_to_go() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        let ids: Vec<u64> =
            ["a", "b", "c"].iter().map(|text| frames.state.line.hold(text, 0).unwrap()).collect();
        let mut actions = Vec::new();
        frames.state.apply_held(
            held_view::Out::Shift(ids[2], crate::send_line::Way::Earlier),
            &mut actions,
        );
        let order: Vec<&str> =
            frames.state.line.items().iter().map(|held| held.text.as_str()).collect();
        assert_eq!(order, ["a", "c", "b"]);
        assert_eq!(actions, Vec::new());
        settle(&mut frames, &rows);
        assert!(frames.at("Send now").is_some());
    }

    #[test]
    fn up_in_the_empty_box_edits_the_newest_held_message_and_otherwise_recalls_history() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        frames.working = true;
        frames.state.line.hold("older", 0).unwrap();
        let newest = frames.state.line.hold("newest", 0).unwrap();
        frames.state.recall = Recall::with_entries(vec!["sent before".into()]);
        settle(&mut frames, &rows);
        frames.run(&rows, Turn::Running, vec![key_press(egui::Key::ArrowUp)]);
        assert_eq!(frames.state.editing_held(), Some(newest));
        assert_eq!(frames.state.reply, "");
        let mut plain = Frames::new();
        plain.state.recall = Recall::with_entries(vec!["sent before".into()]);
        settle(&mut plain, &rows);
        plain.run(&rows, Turn::Running, vec![key_press(egui::Key::ArrowUp)]);
        assert_eq!(plain.state.reply, "sent before");
    }

    #[test]
    fn up_asks_for_a_message_back_only_while_it_waits_in_the_queue_of_a_working_agent() {
        for (working, entered) in [(true, true), (true, false), (false, true)] {
            let mut rows = turn_rows();
            rows.track("also the docs", now_ms(), None);
            if entered {
                rows.entered(now_ms());
            }
            let mut frames = Frames::new();
            frames.working = working;
            frames.state.recall = Recall::with_entries(vec!["sent before".into()]);
            settle(&mut frames, &rows);
            frames.actions.clear();
            frames.run(&rows, Turn::Running, vec![key_press(egui::Key::ArrowUp)]);
            let asked = frames.actions.contains(&Action::TakeBack);
            assert_eq!(asked, working && entered, "{working} {entered}");
        }
    }

    #[test]
    fn the_stop_button_and_esc_in_an_empty_box_ask_for_a_stop_only_while_the_agent_works() {
        let rows = turn_rows();
        let mut idle = Frames::new();
        settle(&mut idle, &rows);
        assert!(idle.at(STOP).is_none());
        let mut working = Frames::new();
        working.working = true;
        settle(&mut working, &rows);
        working.run(&rows, Turn::Running, vec![key_press(egui::Key::Escape)]);
        assert_eq!(working.actions, [Action::Stop]);
        working.actions.clear();
        click_text(&mut working, &rows, STOP);
        assert_eq!(working.actions, [Action::Stop]);
    }

    #[test]
    fn sending_follows_the_newest_message_again_even_after_scrolling_up() {
        let rows = turn_rows();
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        frames.state.scroll.release();
        assert!(!frames.state.scroll.following());
        frames.run(&rows, Turn::Finished, vec![Event::Text("hello".into())]);
        frames.run(&rows, Turn::Finished, vec![key_press(egui::Key::Enter)]);
        assert_eq!(frames.actions, [Action::Reply("hello".into())]);
        assert!(frames.state.scroll.following());
    }

    const NOT_SEEN_SEQ: u64 = u64::MAX;

    fn first_seq(rows: &Rows) -> u64 {
        rows.stamped().next().expect("a row").0.seq
    }

    fn point_at(frames: &mut Frames, rows: &Rows, at: egui::Pos2) {
        frames.run(rows, Turn::Finished, vec![Event::PointerMoved(at)]);
        settle(frames, rows);
    }

    #[test]
    fn a_message_the_agent_never_showed_reads_not_seen_and_can_be_sent_again_or_dismissed() {
        let mut rows = user_rows("start");
        rows.queue_user("lost one", now_ms() - 3 * 60_000);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        assert!(frames.at("Not seen by the agent").is_some(), "{:?}", frames.shapes);
        assert!(frames.at("Queued").is_none());
        for tool in [Tool::SendAgain, Tool::Dismiss] {
            assert!(frames.tool(NOT_SEEN_SEQ, tool).is_some(), "{tool:?} is always shown");
        }
        click_tool(&mut frames, &rows, NOT_SEEN_SEQ, Tool::SendAgain);
        let id = rows.queued().next().unwrap().id;
        assert_eq!(
            frames.actions,
            [Action::SendAgain { text: "lost one".into(), forget: Some(id) }]
        );
        frames.actions.clear();
        click_tool(&mut frames, &rows, NOT_SEEN_SEQ, Tool::Dismiss);
        assert_eq!(frames.actions, [Action::Forget(id)]);
    }

    #[test]
    fn a_message_claude_never_took_reads_not_received_with_a_resend_button() {
        let mut rows = user_rows("start");
        rows.track("lost one", now_ms(), None);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        assert!(frames.at("Sent").is_some());
        assert!(frames.tool(NOT_SEEN_SEQ, Tool::Resend).is_none());
        rows.entered(0);
        rows.look_for_overdue(now_ms(), true);
        settle(&mut frames, &rows);
        assert!(frames.at("Not received").is_some(), "{:?}", frames.shapes);
        click_tool(&mut frames, &rows, NOT_SEEN_SEQ, Tool::Resend);
        let id = rows.queued().next().unwrap().id;
        assert_eq!(
            frames.actions,
            [Action::SendAgain { text: "lost one".into(), forget: Some(id) }]
        );
        rows.receipt("lost one");
        settle(&mut frames, &rows);
        assert!(frames.at("Received").is_some() && frames.at("Not received").is_none());
        assert!(frames.tool(NOT_SEEN_SEQ, Tool::Dismiss).is_none());
    }

    #[test]
    fn a_lost_message_at_the_end_of_a_long_chat_shows_resend_and_dismiss_without_moving() {
        let long_chat_with_a_message_sent_at = |at_ms: i64| {
            let mut rows = user_rows("start");
            for n in 0..30 {
                rows.push(said(&format!("reply {n}")));
            }
            rows.queue_user("lost one", at_ms);
            rows
        };
        let mut frames = Frames::new();
        settle(&mut frames, &long_chat_with_a_message_sent_at(now_ms()));
        let queued_at = frames.at("lost one").expect("the queued bubble");
        let mut rows = long_chat_with_a_message_sent_at(now_ms() - 3 * 60_000);
        rows.entered(0);
        rows.look_for_overdue(now_ms(), true);
        settle(&mut frames, &rows);
        assert!(frames.at("Not seen by the agent").is_some(), "{:?}", frames.shapes);
        assert_eq!(frames.at("lost one"), Some(queued_at), "no jump when it turns out lost");
        for tool in [Tool::SendAgain, Tool::Dismiss] {
            assert!(frames.tool(NOT_SEEN_SEQ, tool).is_some(), "{tool:?} is cut off");
        }
    }

    #[test]
    fn a_message_that_is_still_fresh_reads_queued_with_no_buttons() {
        let mut rows = user_rows("start");
        rows.queue_user("just sent", now_ms());
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        assert!(frames.at("Queued").is_some());
        assert_eq!(frames.toolbar(NOT_SEEN_SEQ).map(|placed| placed.toolbar), None);
        assert!(frames.tool(NOT_SEEN_SEQ, Tool::SendAgain).is_none());
        assert!(frames.tool(NOT_SEEN_SEQ, Tool::Dismiss).is_none());
    }

    #[test]
    fn pointing_at_your_own_bubble_offers_edit_copy_and_send_again_as_icons() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        for tool in [Tool::EditAndSend, Tool::Copy, Tool::SendAgain] {
            assert!(frames.tool(seq, tool).is_none(), "{tool:?} hidden until the pointer is near");
        }
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        let drawn: Vec<Tool> = [Tool::EditAndSend, Tool::Copy, Tool::SendAgain]
            .into_iter()
            .filter(|tool| frames.tool(seq, *tool).is_some())
            .collect();
        assert_eq!(drawn, [Tool::EditAndSend, Tool::Copy, Tool::SendAgain]);
        for label in ["Send again", "Copy", "Edit and send"] {
            assert!(frames.at(label).is_none(), "{label} is an icon, not a printed label");
        }
        click_tool(&mut frames, &rows, seq, Tool::SendAgain);
        assert_eq!(
            frames.actions,
            [Action::SendAgain { text: "run the tests again".into(), forget: None }]
        );
    }

    fn pictured_rows(text: &str, images: Vec<tidewatch_core::transcript_image::Picture>) -> Rows {
        let mut rows = Rows::default();
        rows.push(tidewatch_core::transcript::Entry {
            role: tidewatch_core::transcript::Role::User,
            images,
            ..said(text)
        });
        rows
    }

    fn shown_at(frames: &Frames, part: &str) -> egui::Pos2 {
        let found = frames.shapes.iter().find(|(text, _)| text.contains(part));
        found.unwrap_or_else(|| panic!("{part}: {:?}", frames.shapes)).1.center()
    }

    #[test]
    fn send_again_and_edit_and_send_carry_the_picture_of_a_message_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let picture =
            tidewatch_core::transcript_image::Picture::new(Some(3), "image/png", "iVBORw0KGgo=");
        let path = dir.path().join(picture.file_name());
        let rows = pictured_rows("why [Image #3] here", vec![picture]);
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        frames.state.pastes = Some(dir.path().to_path_buf());
        settle(&mut frames, &rows);
        let over = shown_at(&frames, "why");
        point_at(&mut frames, &rows, over);
        click_tool(&mut frames, &rows, seq, Tool::SendAgain);
        let sent = format!("why {} here", tokens::quoted(&path));
        assert_eq!(frames.actions, [Action::SendAgain { text: sent, forget: None }]);
        assert!(path.exists());
        point_at(&mut frames, &rows, over);
        click_tool(&mut frames, &rows, seq, Tool::EditAndSend);
        assert_eq!(tokens::targets(&frames.state.reply), [tokens::Target::File(path)]);
    }

    #[test]
    fn send_again_leaves_out_a_picture_that_is_gone_and_says_so() {
        let cases =
            [("look [Image #3] now", "look", Some("look now")), ("[Image #3]", "Image", None)];
        for (text, shown, left) in cases {
            let rows = pictured_rows(text, Vec::new());
            let seq = first_seq(&rows);
            let mut frames = Frames::new();
            frames.state.reply = "my draft".into();
            settle(&mut frames, &rows);
            let over = shown_at(&frames, shown);
            point_at(&mut frames, &rows, over);
            if left.is_none() {
                click_tool(&mut frames, &rows, seq, Tool::EditAndSend);
                assert_eq!(frames.state.reply, "my draft", "an empty message replaces no draft");
                assert_eq!(std::mem::take(&mut frames.actions), [Action::Toast(PICTURE_LOST)]);
                point_at(&mut frames, &rows, over);
            }
            click_tool(&mut frames, &rows, seq, Tool::SendAgain);
            let again = left.map(|text| Action::SendAgain { text: text.into(), forget: None });
            let told = Action::Toast(PICTURE_LOST);
            assert_eq!(frames.actions, again.into_iter().chain([told]).collect::<Vec<_>>());
        }
    }

    #[test]
    fn each_icon_names_itself_in_a_tooltip() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        let mut clock = 0.0;
        frames.time = Some(clock);
        settle(&mut frames, &rows);
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        for (tool, name) in [
            (Tool::EditAndSend, "Edit and send"),
            (Tool::Copy, "Copy"),
            (Tool::SendAgain, "Send again"),
        ] {
            let at = frames.tool(seq, tool).unwrap();
            point_at(&mut frames, &rows, at);
            for _ in 0..12 {
                clock += 1.0;
                frames.time = Some(clock);
                frames.run(&rows, Turn::Finished, vec![]);
            }
            assert!(frames.at(name).is_some(), "{name}: {:?}", frames.shapes);
        }
    }

    #[test]
    fn the_toolbar_sits_under_the_bubble_and_stops_short_of_the_next_message() {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = user_rows("first message");
        rows.push(Entry {
            role: Role::User,
            text: "second message".into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let over = frames.at("first message").unwrap();
        point_at(&mut frames, &rows, over);
        let placed = frames.toolbar(seq).expect("the toolbar is drawn while the pointer is on it");
        let next = frames
            .shapes
            .iter()
            .find(|(text, _)| text == "second message")
            .map(|(_, rect)| *rect)
            .expect("the next message is drawn");
        assert_eq!(placed.toolbar.right(), placed.bubble.right());
        assert!(placed.toolbar.top() >= placed.bubble.bottom(), "{placed:?} over the bubble");
        assert!(placed.toolbar.top() - placed.bubble.bottom() <= 4.0, "{placed:?} far under it");
        assert!(placed.toolbar.bottom() <= next.top(), "{placed:?} over the next message {next:?}");
    }

    #[test]
    fn the_toolbar_never_covers_the_next_messages_you_line() {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = user_rows("first message");
        rows.push(Entry {
            role: Role::User,
            text: "second message".into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let over = frames.at("first message").unwrap();
        point_at(&mut frames, &rows, over);
        let placed = frames.toolbar(seq).expect("the toolbar is drawn");
        let lines: Vec<Rect> = frames
            .shapes
            .iter()
            .filter(|(text, _)| text.starts_with("You"))
            .map(|(_, rect)| *rect)
            .collect();
        assert_eq!(lines.len(), 2, "{:?}", frames.shapes);
        let next = lines.iter().max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
        assert!(
            placed.toolbar.bottom() <= next.top(),
            "{:?} over the next You line {next:?}",
            placed.toolbar
        );
    }

    #[test]
    fn the_toolbar_of_the_last_message_ends_above_the_reply_box() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        let placed = frames.toolbar(seq).expect("the toolbar is drawn");
        let reply = frames.shapes.iter().find(|(text, _)| text == "Reply to the agent").unwrap().1;
        assert!(placed.toolbar.bottom() <= reply.top(), "{:?} over {reply:?}", placed.toolbar);
    }

    #[test]
    fn the_part_of_a_bubble_scrolled_under_the_tab_bar_shows_no_toolbar() {
        use tidewatch_core::transcript::{Entry, Role};
        let mut rows = user_rows(&"a long message from the owner ".repeat(400));
        rows.push(Entry {
            role: Role::Assistant,
            text: "done".into(),
            tool: None,
            ts: Some(now_ms()),
            images: Vec::new(),
            end_turn: false,
        });
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        frames.top = 100.0;
        settle(&mut frames, &rows);
        let x = frames.width - 60.0;
        point_at(&mut frames, &rows, pos2(x, 50.0));
        assert!(frames.tool(seq, Tool::Copy).is_none(), "shown over the tab bar");
        point_at(&mut frames, &rows, pos2(x, 300.0));
        assert!(frames.tool(seq, Tool::Copy).is_some(), "the visible part still shows it");
    }

    #[test]
    fn moving_from_the_bubble_down_to_the_toolbar_keeps_it_shown_and_leaving_hides_it() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        let placed = frames.toolbar(seq).unwrap();
        let halfway = pos2(placed.toolbar.center().x, placed.bubble.bottom() + 1.0);
        point_at(&mut frames, &rows, halfway);
        assert!(frames.tool(seq, Tool::Copy).is_some(), "still shown in the gap");
        let on_it = frames.tool(seq, Tool::Copy).unwrap();
        point_at(&mut frames, &rows, on_it);
        assert!(frames.tool(seq, Tool::EditAndSend).is_some(), "still shown on the toolbar");
        point_at(&mut frames, &rows, pos2(20.0, 700.0));
        assert!(frames.tool(seq, Tool::Copy).is_none(), "hidden once the pointer is away");
    }

    #[test]
    fn copy_puts_the_message_text_on_the_clipboard_and_asks_the_agent_for_nothing() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        settle(&mut frames, &rows);
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        click_tool(&mut frames, &rows, seq, Tool::Copy);
        assert_eq!(frames.copied, ["run the tests again"]);
        assert_eq!(frames.actions, Vec::<Action>::new());
    }

    #[test]
    fn edit_and_send_puts_the_message_in_the_box_and_keeps_the_draft_for_after() {
        let rows = user_rows("run the tests again");
        let seq = first_seq(&rows);
        let mut frames = Frames::new();
        frames.state.reply = "my draft".into();
        settle(&mut frames, &rows);
        let over = frames.at("run the tests again").unwrap();
        point_at(&mut frames, &rows, over);
        click_tool(&mut frames, &rows, seq, Tool::EditAndSend);
        assert_eq!(frames.state.reply, "run the tests again");
        frames.run(&rows, Turn::Finished, vec![key_press(egui::Key::Enter)]);
        assert_eq!(frames.actions, [Action::Reply("run the tests again".into())]);
        assert_eq!(frames.state.reply, "my draft");
    }

    #[test]
    fn the_reason_line_names_each_blocked_state_and_only_a_stopped_or_failed_agent_offers_resume() {
        let rows = turn_rows();
        let cases = [
            (Blocked::Stopped, "Agent is not running", true),
            (Blocked::Failed, "The agent failed", true),
            (Blocked::SettingUp, "The agent is starting up", false),
            (Blocked::Shell, "No agent is running here", false),
        ];
        for (blocked, line, resume) in cases {
            let mut frames = Frames::new();
            frames.blocked = Some(blocked);
            settle(&mut frames, &rows);
            assert!(frames.at(line).is_some(), "{line}: {:?}", frames.shapes);
            assert_eq!(frames.at("Resume").is_some(), resume, "{line}");
        }
    }

    #[test]
    fn a_narrow_column_keeps_each_held_row_inside_the_card_with_its_text_clear_of_the_buttons() {
        let rows = turn_rows();
        for width in [260.0, 340.0, 600.0] {
            let mut frames = Frames::new();
            frames.width = width;
            frames.working = true;
            frames.state.line.hold("also check the Android build before you push", 0).unwrap();
            frames.state.line.hold("then update the changelog", 0).unwrap();
            settle(&mut frames, &rows);
            let rect_of =
                |text: &str| frames.shapes.iter().find(|(drawn, _)| drawn == text).map(|(_, r)| *r);
            let note = rect_of(HELD_NOTE).expect("the card is drawn");
            for button in ["Send now", DELETE, EDIT] {
                let rect = frames
                    .shapes
                    .iter()
                    .filter(|(drawn, _)| drawn == button)
                    .map(|(_, rect)| *rect)
                    .next()
                    .unwrap_or_else(|| panic!("{button} at {width}: {:?}", frames.shapes));
                assert!(rect.right() <= width, "{button} at {width}: {rect:?}");
                assert!(rect.top() > note.bottom(), "{button} under the note at {width}");
            }
            let texts: Vec<Rect> = frames
                .shapes
                .iter()
                .filter(|(text, _)| text.starts_with("also check") || text.starts_with("then"))
                .map(|(_, rect)| *rect)
                .collect();
            let buttons: Vec<Rect> = frames
                .shapes
                .iter()
                .filter(|(text, _)| [EDIT, DELETE, "Send now"].contains(&text.as_str()))
                .map(|(_, rect)| *rect)
                .collect();
            for rect in texts {
                for button in &buttons {
                    assert!(!rect.intersects(*button), "{rect:?} over {button:?} at {width}");
                }
            }
        }
    }
}
