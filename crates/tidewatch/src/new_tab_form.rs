//! Draws the new-tab form in the left column of a draft tab and reads its keys.

use std::sync::Arc;

use egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Align2, Color32, Galley, Id, Key, Layout, Modifiers, Rect, ScrollArea, Sense, Stroke,
    Ui, UiBuilder, pos2, vec2,
};
use tidewatch_core::agents::Level;

use crate::brand;
use crate::catalog::Catalog;
use crate::closed_state::Row as ClosedRow;
use crate::closed_view::{self, Picked};
use crate::commands::Command;
use crate::new_tab::{Kind, NameCheck, NewTab, RemoteOffer, Request, level_hint, level_refusal};
use crate::new_tab_done;
use crate::new_tab_fields::{self, NameEdit, text_box};
use crate::new_tab_lane;
use crate::new_tab_layout::{self as layout, Above, LABEL_GAP, LABEL_H, SECTION_GAP};
use crate::new_tab_meeseeks::{self, TestsOffer, Tick};
use crate::new_tab_remote;
use crate::repo_base::RepoFacts;
use crate::screen_kit::TEXT_SECONDARY;
use crate::screen_kit::{
    Size, body, confirm_key, esc_left_a_widget, field_label, heading, keyed_button_width, mono,
    primary_button_keyed, remember_focus,
};
use crate::segmented;

const PLACED: &str = "new-tab-placed";
const CAPTION_GAP: f32 = 8.0;
const DESCRIPTION_GAP: f32 = 6.0;
const NOTE_GAP: f32 = 4.0;
const HINT_GAP: f32 = 6.0;
const WARNING_GAP: f32 = 2.0;
const FOOTER_HINT_GAP: f32 = 14.0;

#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    Start(Request),
    Resume(String),
    Close,
}

/// Where the form put its main parts in the last frame, for a headless test to read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Placed {
    pub(crate) lane: Option<Rect>,
    pub(crate) permission: Option<Rect>,
    pub(crate) level_note: Option<Rect>,
    pub(crate) yolo_line: Option<Rect>,
    pub(crate) remote: Option<Rect>,
    pub(crate) remote_switch: Option<Rect>,
    pub(crate) name: Option<Rect>,
    pub(crate) base: Option<Rect>,
    pub(crate) message: Option<Rect>,
    pub(crate) kinds: [Option<Rect>; 4],
    pub(crate) ticks: [Option<Rect>; 3],
    pub(crate) selected_row: Option<Rect>,
    pub(crate) hints: Option<Rect>,
    pub(crate) start: Option<Rect>,
}

pub(crate) fn placed_id() -> Id {
    Id::new(PLACED)
}

fn pressed(ctx: &egui::Context, key: Key) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}
const NUMBERS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

fn start(state: &mut NewTab, catalog: &Catalog, facts: Option<&RepoFacts>) -> Option<Out> {
    match state.start_request(catalog, facts) {
        Ok(request) => Some(Out::Start(request)),
        Err(reason) => {
            state.error = Some(reason);
            None
        }
    }
}

/// The keys of the form. Cmd+Enter starts from anywhere in it; the bare keys (A, M, S, 1-9, Up, Down,
/// Left, Right, Esc) are only read while no text field has the keyboard. Enter and `/` then hand
/// the keyboard to the message box. Esc that closes a dropdown or takes the keyboard from a widget does
/// only that, and an Esc with neither to do closes the draft.
fn keys(
    ctx: &egui::Context,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
) -> Option<Out> {
    if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter)) {
        return start(state, catalog, facts);
    }
    let keyboard_free = ctx.memory(|memory| memory.focused().is_none());
    if (keyboard_free && esc_left_a_widget(ctx, true)) || ctx.text_edit_focused() {
        return None;
    }
    let nothing_focused = ctx.memory(|memory| memory.focused().is_none());
    let to_message = pressed(ctx, Key::Slash) || (nothing_focused && pressed(ctx, Key::Enter));
    if to_message && state.kind() != Kind::Shell {
        state.focus_message = true;
        return None;
    }
    if let Some(kind) = kind_key(ctx) {
        return state.choose(kind).map(Out::Start);
    }
    for (index, key) in NUMBERS.into_iter().enumerate() {
        if pressed(ctx, key) {
            state.select(index, catalog);
        }
    }
    let popup_open = egui::Popup::is_any_open(ctx);
    if !popup_open {
        if pressed(ctx, Key::ArrowUp) {
            state.select(state.selected().saturating_sub(1), catalog);
        }
        if pressed(ctx, Key::ArrowDown) {
            state.select(state.selected() + 1, catalog);
        }
    }
    if state.kind() == Kind::Agent {
        if pressed(ctx, Key::ArrowLeft) {
            state.step_level(false, catalog);
        }
        if pressed(ctx, Key::ArrowRight) {
            state.step_level(true, catalog);
        }
    }
    (!popup_open && pressed(ctx, Key::Escape)).then_some(Out::Close)
}

const KIND_KEYS: [(Key, Kind); 4] = [
    (Key::A, Kind::Agent),
    (Key::M, Kind::Meeseeks),
    (Key::S, Kind::Shell),
    (Key::R, Kind::Resume),
];

fn kind_key(ctx: &egui::Context) -> Option<Kind> {
    KIND_KEYS.into_iter().find(|(key, _)| pressed(ctx, *key)).map(|(_, kind)| kind)
}

/// The keys of the Resume list: a kind's letter, Up and Down move the pick, Enter resumes it and
/// Esc closes the draft.
fn resume_keys(ctx: &egui::Context, state: &mut NewTab, rows: &[ClosedRow]) -> Option<Out> {
    if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
        return None;
    }
    if let Some(kind) = kind_key(ctx) {
        return state.choose(kind).map(Out::Start);
    }
    let picked = state.selected();
    if pressed(ctx, Key::ArrowUp) {
        state.pick_resume(picked.saturating_sub(1), rows.len());
    }
    if pressed(ctx, Key::ArrowDown) {
        state.pick_resume(picked + 1, rows.len());
    }
    let enter = pressed(ctx, Key::Enter)
        || ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
    if enter && let Some(row) = rows.get(state.selected()).filter(|row| !row.busy) {
        return Some(Out::Resume(row.session_id.clone()));
    }
    pressed(ctx, Key::Escape).then_some(Out::Close)
}

const RESUME_HINT: Hint = &[
    ("Up Down", true),
    (" pick \u{b7} ", false),
    ("Enter", true),
    (" resume \u{b7} ", false),
    ("Esc", true),
    (" closes the tab", false),
];

fn hint_job(parts: &[(&str, bool)]) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (text, key) in parts {
        let (font, color) =
            if *key { (mono(12.0), brand::soft()) } else { (body(TEXT_SECONDARY), brand::faint()) };
        job.append(text, 0.0, TextFormat::simple(font, color));
    }
    job
}

type Hint = &'static [(&'static str, bool)];

/// The key hints of the footer, longest first: the first that fits beside Start is shown.
fn footer_hints(kind: Kind) -> [Hint; 3] {
    match kind {
        Kind::Meeseeks => [
            &[
                ("1-4 Up Down", true),
                (" agent \u{b7} ", false),
                ("Enter", true),
                (" type \u{b7} ", false),
                ("Esc", true),
                (" closes the tab", false),
            ],
            &[
                ("1-4", true),
                (" agent \u{b7} ", false),
                ("Enter", true),
                (" type \u{b7} ", false),
                ("Esc", true),
                (" closes", false),
            ],
            &[("Enter", true), (" type \u{b7} ", false), ("Esc", true), (" closes", false)],
        ],
        Kind::Agent | Kind::Shell | Kind::Resume => [
            &[
                ("1-9 Up Down", true),
                (" agent \u{b7} ", false),
                ("Left Right", true),
                (" level \u{b7} ", false),
                ("Enter", true),
                (" type \u{b7} ", false),
                ("Esc", true),
                (" closes the tab", false),
            ],
            &[
                ("1-9", true),
                (" agent \u{b7} ", false),
                ("Left Right", true),
                (" level \u{b7} ", false),
                ("Enter", true),
                (" type \u{b7} ", false),
                ("Esc", true),
                (" closes", false),
            ],
            &[("Enter", true), (" type \u{b7} ", false), ("Esc", true), (" closes", false)],
        ],
    }
}

/// What a list with no entries says: where to add one, that it is loading, or that nothing matches.
fn empty_text(filter: &str, loaded: bool, noun: &str) -> String {
    if !filter.is_empty() {
        format!("No {noun} matches \"{filter}\".")
    } else if loaded {
        format!("No {noun}s yet. Add one in Settings ({}).", Command::Settings.keys())
    } else {
        format!("The {noun}s are still loading...")
    }
}

fn start_label(state: &NewTab, catalog: &Catalog) -> String {
    match state.kind() {
        Kind::Meeseeks => new_tab_meeseeks::summon_label(state.tasks().len()),
        Kind::Agent | Kind::Shell | Kind::Resume => state
            .selected_entry(catalog)
            .map_or_else(|| "Start".to_owned(), |(profile, _)| format!("Start {}", profile.name)),
    }
}

fn wrapped(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> Arc<Galley> {
    ui.painter().layout(text.to_owned(), body(size), color, width.max(1.0))
}

fn message_hint(state: &NewTab) -> &'static str {
    match (state.makes_a_worktree(), state.kind()) {
        (true, _) => "The worktree name follows your message until you edit it.",
        (false, _) => "Leave the message empty to start the agent idle.",
    }
}

fn any_level_refused(state: &NewTab, catalog: &Catalog) -> bool {
    state.selected_entry(catalog).is_some_and(|(_, agent)| {
        Level::ALL.iter().any(|level| level_refusal(state.group(), agent, *level).is_some())
    })
}

fn note_height(ui: &Ui, note: Option<&str>, reserved: bool, width: f32) -> f32 {
    if note.is_none() && !reserved {
        return 0.0;
    }
    let line = wrapped(ui, "M", 12.0, brand::muted(), width).size().y;
    let shown = note.map_or(0.0, |note| wrapped(ui, note, 12.0, brand::muted(), width).size().y);
    NOTE_GAP + shown.max(line)
}

/// Whether the line under the permission control has room kept for a reason.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteRoom {
    None,
    OneLine,
}

/// What the pane shows this frame, gathered once so that measuring and drawing agree.
struct Content<'a> {
    kind: Kind,
    warnings: Vec<String>,
    level_note: Option<String>,
    level_room: NoteRoom,
    problem: bool,
    has_permission: bool,
    yolo_line: bool,
    remote: Option<RemoteOffer>,
    state: &'a NewTab,
}

impl<'a> Content<'a> {
    fn gather(state: &'a NewTab, catalog: &Catalog, facts: Option<&RepoFacts>) -> Self {
        Self {
            kind: state.kind(),
            warnings: state.warnings(catalog),
            level_note: state.level_note().map(str::to_owned),
            level_room: if any_level_refused(state, catalog) {
                NoteRoom::OneLine
            } else {
                NoteRoom::None
            },
            problem: !state.name_check(facts).is_fine(),
            has_permission: state.selected_entry(catalog).is_some(),
            yolo_line: state.kind() == Kind::Meeseeks,
            remote: (state.kind() == Kind::Agent)
                .then(|| state.selected_entry(catalog).map(|(_, agent)| RemoteOffer::of(agent)))
                .flatten(),
            state,
        }
    }

    fn above(&self, ui: &Ui, width: f32) -> Above {
        let mut above = Above::default();
        if self.has_permission {
            let control =
                segmented::inline_or_chips_height(ui, &Level::ALL.map(Level::label), width);
            let description =
                wrapped(ui, level_hint(self.state.level()), 13.0, brand::soft(), width);
            let note = note_height(
                ui,
                self.level_note.as_deref(),
                self.level_room == NoteRoom::OneLine,
                width,
            );
            above.permission =
                LABEL_H + CAPTION_GAP + control + DESCRIPTION_GAP + description.size().y + note;
        }
        if self.yolo_line {
            above.permission =
                wrapped(ui, new_tab_meeseeks::YOLO_LINE, 12.0, brand::muted(), width).size().y;
        }
        if self.remote.is_some() {
            above.remote = new_tab_remote::ROW_H;
        }
        above.warnings = self
            .warnings
            .iter()
            .map(|warning| {
                wrapped(ui, warning, 12.0, brand::orange(), width).size().y + WARNING_GAP
            })
            .sum();
        if self.state.shows_name_fields() {
            above.fields = layout::fields_height(width, self.problem);
        }
        above
    }

    fn hint_height(&self, ui: &Ui, width: f32) -> f32 {
        if self.kind == Kind::Meeseeks {
            return HINT_GAP + new_tab_done::height(Tick::ALL.len());
        }
        HINT_GAP + wrapped(ui, message_hint(self.state), 12.0, brand::faint(), width).size().y
    }
}

pub(crate) fn show(
    ui: &mut Ui,
    area: Rect,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    resumable: &[ClosedRow],
    keys_free: bool,
) -> Option<Out> {
    state.settle(catalog);
    let ctx = ui.ctx().clone();
    let resuming = state.kind() == Kind::Resume;
    let mut out = match (keys_free, resuming) {
        (false, _) => None,
        (true, true) => resume_keys(&ctx, state, resumable),
        (true, false) => keys(&ctx, state, catalog, facts),
    };
    let columns = layout::columns(layout::form_rect(area));
    let mut header_ui = ui.new_child(UiBuilder::new().max_rect(columns.header));
    let mut placed = Placed::default();
    out = out.or(header(&mut header_ui, state, resumable.len(), &mut placed));
    if state.kind() == Kind::Resume {
        out = out.or(resume_list(ui, &columns, state, resumable));
        ctx.data_mut(|data| data.insert_temp(placed_id(), placed));
        remember_focus(&ctx);
        return out;
    }
    placed.selected_row = lane(ui, columns.lane, state, catalog);
    placed.lane = Some(columns.lane);
    out = out.or(pane(ui, columns.pane, state, catalog, facts, &mut placed));
    ctx.data_mut(|data| data.insert_temp(placed_id(), placed));
    remember_focus(&ctx);
    out
}

fn resume_list(
    ui: &mut Ui,
    columns: &layout::Columns,
    state: &mut NewTab,
    rows: &[ClosedRow],
) -> Option<Out> {
    let body = columns.lane.union(columns.pane);
    let hint_h = 24.0;
    let list = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - hint_h));
    let picked = closed_view::show(ui, list, rows, state.selected());
    let galley = ui.painter().layout_job(hint_job(RESUME_HINT));
    let at = pos2(body.left(), body.bottom() - galley.size().y);
    ui.painter().galley(at, galley, brand::faint());
    match picked? {
        Picked::Select(index) => {
            state.pick_resume(index, rows.len());
            None
        }
        Picked::Resume(session_id) => Some(Out::Resume(session_id)),
    }
}

fn lane(ui: &mut Ui, rect: Rect, state: &mut NewTab, catalog: &Catalog) -> Option<Rect> {
    let entries = new_tab_lane::entries(state, catalog);
    let noun = match state.kind() {
        Kind::Meeseeks => "agent",
        Kind::Agent | Kind::Shell | Kind::Resume => "profile",
    };
    let empty = empty_text(state.filter(), catalog.is_loaded(), noun);
    let scroll = std::mem::take(&mut state.scroll_to_selected);
    let out = new_tab_lane::show(ui, rect, state, &entries, &empty, scroll);
    if let Some(text) = out.filter {
        state.set_filter(&text, catalog);
    }
    if let Some(index) = out.picked {
        state.select(index, catalog);
    }
    out.selected
}

fn header(ui: &mut Ui, state: &mut NewTab, resumable: usize, placed: &mut Placed) -> Option<Out> {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), layout::HEADER_H), Sense::hover());
    let painter = ui.painter();
    painter.text(rect.left_top(), Align2::LEFT_TOP, "New tab", heading(20.0), brand::text());
    let mut job = LayoutJob::default();
    let faint = |color: Color32| TextFormat::simple(body(13.0), color);
    job.append("in ", 0.0, faint(brand::muted()));
    job.append(state.label(), 0.0, faint(brand::teal_text()));
    let tail = if state.kind() == Kind::Resume {
        ", a closed session back in its worktree"
    } else if state.kind() == Kind::Meeseeks {
        ", a fresh worktree for each task"
    } else if state.makes_a_worktree() {
        ", a fresh worktree"
    } else {
        ", no worktree, runs in the folder itself"
    };
    job.append(tail, 0.0, faint(brand::muted()));
    painter.galley(rect.left_top() + vec2(0.0, 27.0), painter.layout_job(job), brand::muted());
    let resume = resume_label(resumable);
    let choices: Vec<(&str, &str, Kind)> = [
        ("Agent", "A", Kind::Agent),
        ("Meeseeks", "M", Kind::Meeseeks),
        ("Shell", "S", Kind::Shell),
        (resume.as_str(), "R", Kind::Resume),
    ]
    .into_iter()
    .filter(|(_, _, kind)| state.offers(*kind))
    .collect();
    let labels: Vec<(&str, &str)> = choices.iter().map(|(label, key, _)| (*label, *key)).collect();
    let active = choices.iter().position(|(_, _, kind)| *kind == state.kind()).unwrap_or(0);
    let shown = segmented::show_keyed(
        ui,
        Id::new("new-tab-kind"),
        rect.right(),
        rect.center().y,
        &labels,
        active,
    );
    for (slot, rect) in placed.kinds.iter_mut().zip(&shown.segments) {
        *slot = Some(*rect);
    }
    let kind = shown.clicked.map(|index| choices[index].2)?;
    state.choose(kind).map(Out::Start)
}

fn resume_label(count: usize) -> String {
    if count == 0 { "Resume".to_owned() } else { format!("Resume {count}") }
}

fn pane(
    ui: &mut Ui,
    rect: Rect,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    placed: &mut Placed,
) -> Option<Out> {
    let content = Content::gather(state, catalog, facts);
    let plan =
        layout::pane(rect, |width| (content.above(ui, width), content.hint_height(ui, width)));
    let warnings = content.warnings.clone();
    let level_note = content.level_note.clone();
    let level_reserved = content.level_room == NoteRoom::OneLine;
    let has_permission = content.has_permission;
    let yolo_line = content.yolo_line;
    let remote = content.remote.clone();
    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(plan.body));
    ScrollArea::vertical().id_salt("new-tab-pane").auto_shrink([false, false]).show(
        &mut body_ui,
        |ui| {
            ui.set_width(plan.content_w);
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            let width = plan.content_w;
            if has_permission {
                let (control, note) =
                    permission(ui, state, catalog, level_note.as_deref(), level_reserved);
                placed.permission = control;
                placed.level_note = note;
                ui.add_space(SECTION_GAP);
                if account(ui, state, catalog) {
                    ui.add_space(SECTION_GAP);
                }
            }
            if yolo_line {
                placed.yolo_line = Some(muted_line(ui, new_tab_meeseeks::YOLO_LINE, width));
                ui.add_space(SECTION_GAP);
            }
            if let Some(offer) = &remote {
                let row = new_tab_remote::show(ui, offer, state.remote());
                placed.remote = Some(row.rect);
                placed.remote_switch = Some(row.switch);
                if let Some(on) = row.toggled {
                    state.set_remote(on);
                }
                ui.add_space(SECTION_GAP);
            }
            if !warnings.is_empty() {
                for warning in &warnings {
                    let galley = wrapped(ui, warning, 12.0, brand::orange(), width);
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(width, galley.size().y + WARNING_GAP),
                        Sense::hover(),
                    );
                    ui.painter().galley(rect.min, galley, brand::orange());
                }
                ui.add_space(SECTION_GAP);
            }
            if let Some((name, base)) = fields(ui, state, facts) {
                placed.name = Some(name);
                placed.base = Some(base);
                ui.add_space(SECTION_GAP);
            }
            placed.message = Some(message(ui, state, facts, plan.message_h, &mut placed.ticks));
        },
    );
    if plan.scrolls {
        ui.painter().hline(
            rect.x_range(),
            plan.footer.top() - 6.0,
            Stroke::new(1.0, brand::item_line()),
        );
    }
    footer(ui, plan.footer, state, catalog, facts, placed)
}

fn muted_line(ui: &mut Ui, text: &str, width: f32) -> Rect {
    let galley = wrapped(ui, text, 12.0, brand::muted(), width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, brand::muted());
    rect
}

fn message(
    ui: &mut Ui,
    state: &mut NewTab,
    facts: Option<&RepoFacts>,
    height: f32,
    ticks: &mut [Option<Rect>; 3],
) -> Rect {
    let (title, hint) = match state.kind() {
        Kind::Meeseeks => (
            "One task, one line each",
            "Bump vite to 6.3 and fix the build\nAdd a test for expired promo codes",
        ),
        Kind::Agent | Kind::Shell | Kind::Resume => {
            ("First message", "Optional. Leave it empty to start the agent idle.")
        }
    };
    field_label(ui, title);
    ui.add_space(LABEL_GAP);
    let (rect, text) = text_box(ui, state, height, hint);
    if let Some(text) = text {
        state.set_text(&text);
    }
    ui.add_space(HINT_GAP);
    if state.kind() == Kind::Meeseeks {
        let offer = TestsOffer::of(facts);
        let rows = new_tab_meeseeks::rows(state.ticks(), &offer);
        let pr_label = new_tab_meeseeks::pr_label(&state.tasks());
        let tests_tip = new_tab_meeseeks::tests_tip(facts);
        let shown = new_tab_done::show(ui, &rows, tests_tip.as_deref(), &pr_label);
        *ticks = shown.rects;
        if let Some(tick) = shown.clicked {
            state.toggle_tick(tick, facts);
        }
        return rect;
    }
    let width = ui.available_width();
    let galley = wrapped(ui, message_hint(state), 12.0, brand::faint(), width);
    let (hint_rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(hint_rect.min, galley, brand::faint());
    rect
}

/// The Account row, shown only when the profile's agent has an account to pick. Whether it drew.
fn account(ui: &mut Ui, state: &mut NewTab, catalog: &Catalog) -> bool {
    let choices = state.account_choices(catalog);
    if choices.is_empty() {
        return false;
    }
    field_label(ui, "Account");
    ui.add_space(CAPTION_GAP);
    let labels: Vec<&str> = choices.iter().map(|(_, name)| name.as_str()).collect();
    let current = state.account(catalog);
    let active = choices.iter().position(|(id, _)| *id == current).unwrap_or(0);
    let picked =
        segmented::inline_or_chips(ui, Id::new("new_tab_account"), &labels, &[], &[], active);
    if let Some(index) = picked {
        state.set_account(choices[index].0.clone(), catalog);
    }
    true
}

fn permission(
    ui: &mut Ui,
    state: &mut NewTab,
    catalog: &Catalog,
    note: Option<&str>,
    reserved: bool,
) -> (Option<Rect>, Option<Rect>) {
    let Some((_, agent)) = state.selected_entry(catalog) else { return (None, None) };
    let width = ui.available_width();
    field_label(ui, "Permission");
    ui.add_space(CAPTION_GAP);
    let labels = Level::ALL.map(Level::label);
    let tones = Level::ALL.map(|level| (level == Level::Yolo).then_some(brand::red()));
    let active = Level::ALL.iter().position(|level| *level == state.level()).unwrap_or(0);
    let refusals = Level::ALL.map(|level| level_refusal(state.group(), agent, level));
    let top = ui.cursor().top();
    let picked = segmented::inline_or_chips(
        ui,
        Id::new("new_tab_level"),
        &labels,
        &tones,
        &refusals,
        active,
    );
    let control = Rect::from_min_max(
        pos2(ui.min_rect().left(), top),
        pos2(ui.min_rect().left() + width, ui.cursor().top()),
    );
    ui.add_space(DESCRIPTION_GAP);
    let text = level_hint(state.level());
    let galley = wrapped(ui, text, 13.0, brand::soft(), width);
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, brand::soft());
    let flags = agent.level_args(state.level()).map_or_default(|args| args.join(" "));
    let tip = if flags.is_empty() { text.to_owned() } else { format!("{text}\nAdds {flags}") };
    response.on_hover_text(tip);
    let mut note_rect = None;
    let height = note_height(ui, note, reserved, width);
    if height > 0.0 {
        ui.add_space(NOTE_GAP);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height - NOTE_GAP), Sense::hover());
        if let Some(note) = note {
            let galley = wrapped(ui, note, 12.0, brand::muted(), width);
            ui.painter().galley(rect.min, galley, brand::muted());
            note_rect = Some(rect);
        }
    }
    if let Some(index) = picked {
        state.set_level(Level::ALL[index], catalog);
    }
    (Some(control), note_rect)
}

fn fields(ui: &mut Ui, state: &mut NewTab, facts: Option<&RepoFacts>) -> Option<(Rect, Rect)> {
    if !state.shows_name_fields() {
        return None;
    }
    let problem = !state.name_check(facts).is_fine();
    let width = ui.available_width();
    let area =
        Rect::from_min_size(ui.cursor().min, vec2(width, layout::fields_height(width, problem)));
    let (name_rect, base_rect) = layout::field_rects(area, problem);
    let mut left = ui.new_child(UiBuilder::new().max_rect(name_rect));
    let mut right = ui.new_child(UiBuilder::new().max_rect(base_rect));
    left.spacing_mut().item_spacing = vec2(8.0, 0.0);
    right.spacing_mut().item_spacing = vec2(8.0, 0.0);
    let edit = new_tab_fields::name_field(&mut left, state, facts);
    let base = new_tab_fields::base_field(&mut right, state, facts);
    match edit {
        NameEdit::Untouched => {}
        NameEdit::Typed(name) => state.type_name(&name),
        NameEdit::UseSuggestion => {
            if let NameCheck::Taken { suggestion } = state.name_check(facts) {
                state.type_name(&suggestion);
            }
        }
    }
    if let Some(branch) = base {
        state.pick_base(&branch);
    }
    ui.allocate_rect(area, Sense::hover());
    Some((name_rect, base_rect))
}

fn footer(
    ui: &mut Ui,
    rect: Rect,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    placed: &mut Placed,
) -> Option<Out> {
    let blocked = state.start_request(catalog, facts).err();
    let label = start_label(state, catalog);
    let key = confirm_key();
    let button_w = keyed_button_width(ui, &label, key, Size::Regular);
    let room = (rect.width() - button_w - FOOTER_HINT_GAP).max(0.0);
    placed.hints = Some(Rect::from_min_size(rect.min, vec2(room, rect.height())));
    let painter = ui.painter();
    if let Some(error) = &state.error {
        let galley = crate::reader_view::ellipsized(
            painter,
            error,
            body(TEXT_SECONDARY),
            brand::red(),
            room,
        );
        let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, brand::red());
    } else {
        let hints = footer_hints(state.kind());
        let mut job = hints
            .iter()
            .map(|parts| hint_job(parts))
            .find(|job| painter.layout_job(job.clone()).size().x <= room)
            .unwrap_or_else(|| hint_job(hints[2]));
        job.wrap = TextWrapping::truncate_at_width(room.max(1.0));
        let galley = painter.layout_job(job);
        let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, brand::faint());
    }
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    let button = primary_button_keyed(&mut child, &label, key, blocked.is_none(), Size::Regular);
    placed.start = Some(button.rect);
    let button = match &blocked {
        Some(reason) => button.on_hover_text(reason),
        None => button,
    };
    if button.clicked() { start(state, catalog, facts) } else { None }
}

#[cfg(test)]
mod tests;
