//! Draws the new-tab form in the left column of a draft tab and reads its keys: the message, what the
//! agent may do alone, one line of what starts, and the other fields behind Change.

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
use crate::level_tiles;
use crate::new_tab::{Kind, NameCheck, NewTab, Picker, Request, level_refusal};
use crate::new_tab_fields::{self, NameEdit, text_box};
use crate::new_tab_lane;
use crate::new_tab_layout::{self as layout, Blocks, LABEL_GAP, LABEL_H, SECTION_GAP};
use crate::new_tab_pickers::{self, ModelEdit};
use crate::repo_base::RepoFacts;
use crate::screen_kit::TEXT_SECONDARY;
use crate::screen_kit::{
    Size, body, confirm_key, esc_left_a_widget, field_label, heading, keyed_button_width, mono,
    primary_button_keyed, quiet_button, remember_focus,
};
use crate::segmented;

const PLACED: &str = "new-tab-placed";
const CAPTION_GAP: f32 = 8.0;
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
    pub(crate) body: Option<Rect>,
    pub(crate) summary: Option<Rect>,
    pub(crate) change: Option<Rect>,
    pub(crate) tiles: [Option<Rect>; Level::ALL.len()],
    pub(crate) lane: Option<Rect>,
    pub(crate) model: Option<Rect>,
    pub(crate) effort: Option<Rect>,
    pub(crate) permission: Option<Rect>,
    pub(crate) level_note: Option<Rect>,
    pub(crate) name: Option<Rect>,
    pub(crate) base: Option<Rect>,
    pub(crate) message: Option<Rect>,
    pub(crate) kinds: [Option<Rect>; 3],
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

/// Picks an agent by key, with the list it picks from in view.
fn pick_agent(state: &mut NewTab, index: usize, catalog: &Catalog) {
    state.open_details();
    state.select(index, catalog);
}

/// The keys of the form. Cmd+Enter starts from anywhere in it; the bare keys (A, S, R, M, E, 1-9, Up, Down,
/// Left, Right, Esc) are only read while no text field has the keyboard. Enter and `/` then hand
/// the keyboard to the message box. A key for a field behind Change opens those fields first. Esc that closes a dropdown or takes the keyboard from a widget does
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
            pick_agent(state, index, catalog);
        }
    }
    let popup_open = egui::Popup::is_any_open(ctx);
    if state.kind() == Kind::Agent && !popup_open {
        if pressed(ctx, Key::M) {
            state.open_picker = Some(Picker::Model);
        }
        if pressed(ctx, Key::E) {
            state.open_picker = Some(Picker::Effort);
        }
    }
    if !popup_open {
        if pressed(ctx, Key::ArrowUp) {
            pick_agent(state, state.selected().saturating_sub(1), catalog);
        }
        if pressed(ctx, Key::ArrowDown) {
            pick_agent(state, state.selected() + 1, catalog);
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

const KIND_KEYS: [(Key, Kind); 3] =
    [(Key::A, Kind::Agent), (Key::S, Kind::Shell), (Key::R, Kind::Resume)];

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

/// The key hints of the footer, longest first: the first that fits beside Start is shown. While a
/// text field has the keyboard they say how to reach the keys that are letters.
fn footer_hints(typing: bool) -> &'static [Hint] {
    if typing {
        return &[
            &[
                ("Esc", true),
                (" then ", false),
                ("M", true),
                (" model \u{b7} ", false),
                ("E", true),
                (" effort \u{b7} ", false),
                ("1-9", true),
                (" agent \u{b7} ", false),
                ("Left Right", true),
                (" level", false),
            ],
            &[("Esc", true), (" then ", false), ("M E 1-9", true), (" change the agent", false)],
            &[("Esc", true), (" for the keys", false)],
        ];
    }
    &[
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
    ]
}

/// What the list with no agents says: that it is loading, that none was found, or that nothing matches.
fn empty_text(filter: &str, loaded: bool) -> String {
    if !filter.is_empty() {
        format!("No agent matches \"{filter}\".")
    } else if loaded {
        "No agent CLI found on PATH. Install Claude Code, Codex or another one.".to_owned()
    } else {
        "The agents are still loading...".to_owned()
    }
}

fn start_label(state: &NewTab, catalog: &Catalog) -> String {
    match state.kind() {
        Kind::Agent | Kind::Shell | Kind::Resume => state
            .selected_agent(catalog)
            .map_or_else(|| "Start".to_owned(), |agent| format!("Start {}", agent.name)),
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
    state.selected_agent(catalog).is_some_and(|agent| {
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
struct Content {
    warnings: Vec<String>,
    level_note: Option<String>,
    level_room: NoteRoom,
    has_permission: bool,
    /// How many agents the list behind Change has, while those fields show.
    details: Option<usize>,
    name_problem: bool,
}

impl Content {
    fn gather(state: &NewTab, catalog: &Catalog, facts: Option<&RepoFacts>) -> Self {
        Self {
            warnings: state.warnings(catalog),
            level_note: state.level_note().map(str::to_owned),
            level_room: if any_level_refused(state, catalog) {
                NoteRoom::OneLine
            } else {
                NoteRoom::None
            },
            has_permission: state.selected_agent(catalog).is_some(),
            details: state.shows_details(catalog, facts).then(|| state.visible(catalog).len()),
            name_problem: !state.name_check(facts).is_fine(),
        }
    }

    fn fields_height(&self, ui: &Ui, state: &NewTab, catalog: &Catalog, width: f32) -> f32 {
        let choices = state.account_choices(catalog);
        let account = || {
            let labels: Vec<&str> = choices.iter().map(|(_, name)| name.as_str()).collect();
            LABEL_H + CAPTION_GAP + segmented::inline_or_chips_height(ui, &labels, width)
        };
        let blocks = [
            self.has_permission.then(|| layout::pair_height(width)),
            (!choices.is_empty()).then(account),
            state.shows_name_fields().then(|| layout::fields_height(width, self.name_problem)),
        ];
        let shown = blocks.iter().flatten().count();
        blocks.iter().flatten().sum::<f32>() + SECTION_GAP * shown.saturating_sub(1) as f32
    }

    fn blocks(&self, ui: &Ui, state: &NewTab, catalog: &Catalog, width: f32) -> Blocks {
        let permission = if self.has_permission {
            let reserved = self.level_room == NoteRoom::OneLine;
            LABEL_H
                + CAPTION_GAP
                + level_tiles::height(ui, width)
                + note_height(ui, self.level_note.as_deref(), reserved, width)
        } else {
            0.0
        };
        let warnings = self
            .warnings
            .iter()
            .map(|warning| {
                wrapped(ui, warning, 12.0, brand::orange(), width).size().y + WARNING_GAP
            })
            .sum();
        let details = self.details.map_or((0.0, 0.0), |agents| {
            let fields = layout::details_fields_width(width);
            layout::details_heights(self.fields_height(ui, state, catalog, fields), agents)
        });
        Blocks {
            hint: HINT_GAP + wrapped(ui, message_hint(state), 12.0, brand::faint(), width).size().y,
            message: new_tab_fields::whole_text_height(ui, state, width),
            permission,
            warnings,
            summary: Size::Compact.height(),
            details,
        }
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
    let (header_rect, body) = layout::header_and_body(layout::form_rect(area));
    let mut header_ui = ui.new_child(UiBuilder::new().max_rect(header_rect));
    let mut placed = Placed::default();
    out = out.or(header(&mut header_ui, state, resumable.len(), &mut placed));
    if state.kind() == Kind::Resume {
        out = out.or(resume_list(ui, body, state, resumable));
        ctx.data_mut(|data| data.insert_temp(placed_id(), placed));
        remember_focus(&ctx);
        return out;
    }
    if state.open_picker.is_some() {
        state.open_details();
    }
    out = out.or(pane(ui, body, state, catalog, facts, &mut placed));
    ctx.data_mut(|data| data.insert_temp(placed_id(), placed));
    remember_focus(&ctx);
    out
}

fn resume_list(ui: &mut Ui, body: Rect, state: &mut NewTab, rows: &[ClosedRow]) -> Option<Out> {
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
    let empty = empty_text(state.filter(), catalog.is_loaded());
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
    painter.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        "New tab",
        heading(crate::screen_kit::TEXT_PAGE),
        brand::text(),
    );
    let mut job = LayoutJob::default();
    let faint = |color: Color32| TextFormat::simple(body(13.0), color);
    job.append("in ", 0.0, faint(brand::muted()));
    job.append(state.label(), 0.0, faint(brand::teal_text()));
    let tail = if state.kind() == Kind::Resume {
        ", a closed session back where it ran"
    } else if state.makes_a_worktree() {
        ", a fresh worktree"
    } else {
        ", no worktree, runs in the folder itself"
    };
    job.append(tail, 0.0, faint(brand::muted()));
    painter.galley(rect.left_top() + vec2(0.0, 27.0), painter.layout_job(job), brand::muted());
    let resume = resume_label(resumable);
    let choices: [(&str, &str, Kind); 3] = [
        ("Agent", "A", Kind::Agent),
        ("Shell", "S", Kind::Shell),
        (resume.as_str(), "R", Kind::Resume),
    ];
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
    let plan = layout::pane(rect, |width| content.blocks(ui, state, catalog, width));
    placed.body = Some(plan.body);
    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(plan.body));
    ScrollArea::vertical().id_salt("new-tab-pane").auto_shrink([false, false]).show(
        &mut body_ui,
        |ui| {
            ui.set_width(plan.content_w);
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            placed.message = Some(message(ui, state, plan.message_h));
            ui.add_space(SECTION_GAP);
            if content.has_permission {
                permission(ui, state, catalog, &content, placed);
                ui.add_space(SECTION_GAP);
            }
            if !content.warnings.is_empty() {
                warnings(ui, &content.warnings);
                ui.add_space(SECTION_GAP);
            }
            summary(ui, state, catalog, facts, placed);
            if content.details.is_some() {
                ui.add_space(SECTION_GAP);
                details(ui, plan.details_h, state, catalog, facts, placed);
            }
            if plan.scrolls {
                ui.add_space(SECTION_GAP);
            }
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

fn warnings(ui: &mut Ui, warnings: &[String]) {
    let width = ui.available_width();
    for warning in warnings {
        let galley = wrapped(ui, warning, 12.0, brand::orange(), width);
        let (rect, _) =
            ui.allocate_exact_size(vec2(width, galley.size().y + WARNING_GAP), Sense::hover());
        ui.painter().galley(rect.min, galley, brand::orange());
    }
}

/// The branch and where it starts in `room` points: the name gives way first, so the start stays.
fn branch_text(ui: &Ui, name: &str, base: &str, room: f32) -> String {
    let width = |text: String| {
        ui.painter().layout_no_wrap(text, body(TEXT_SECONDARY), brand::soft()).size().x
    };
    let whole = format!("agent/{name} from {base}");
    if width(whole.clone()) <= room {
        return whole;
    }
    let mut kept: String = name.to_owned();
    while kept.chars().count() > 6 {
        kept.pop();
        let short = format!("agent/{kept}\u{2026} from {base}");
        if width(short.clone()) <= room {
            return short;
        }
    }
    whole
}

/// One line of what Start starts, and the button that opens the fields that change it.
fn summary(
    ui: &mut Ui,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    placed: &mut Placed,
) {
    let open = state.shows_details(catalog, facts);
    let problem = state.details_problem(catalog, facts);
    let label = if open { "Less" } else { "Change" };
    let height = Size::Compact.height();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut right =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    let button = quiet_button(&mut right, label, problem.is_none(), Size::Compact);
    placed.change = Some(button.rect);
    let button = match problem {
        Some(problem) => button.on_disabled_hover_text(problem),
        None if open => button.on_hover_text("Fold the fields away"),
        None => {
            button.on_hover_text("Agent, model, effort, account, worktree name and start branch")
        }
    };
    if button.clicked() {
        if open { state.close_details() } else { state.open_details() }
    }
    let line = state.summary(catalog, facts);
    let room = (button.rect.left() - FOOTER_HINT_GAP - rect.left()).max(1.0);
    let head = match &line.branch {
        Some(_) => format!("{} \u{b7} ", line.agent),
        None => line.agent.clone(),
    };
    let font = body(TEXT_SECONDARY);
    let head_w = ui.painter().layout_no_wrap(head.clone(), font.clone(), brand::soft()).size().x;
    let (shown, whole) = match &line.branch {
        Some((name, base)) => (
            format!("{head}{}", branch_text(ui, name, base, room - head_w)),
            format!("{head}agent/{name} from {base}"),
        ),
        None => (head.clone(), head),
    };
    let galley = crate::reader_view::ellipsized(ui.painter(), &shown, font, brand::soft(), room);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let text = Rect::from_min_size(at, galley.size());
    ui.painter().galley(at, galley, brand::soft());
    ui.interact(text, Id::new("new-tab-summary"), Sense::hover()).on_hover_text(whole);
    placed.summary = Some(text);
}

/// The fields behind Change: the agents at the left, model, effort, account, worktree name and start
/// branch at the right.
fn details(
    ui: &mut Ui,
    height: f32,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    placed: &mut Placed,
) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let (agents, fields_rect) = layout::details_rects(area);
    let mut left = ui.new_child(UiBuilder::new().max_rect(agents));
    field_label(&mut left, "Agent");
    let list =
        Rect::from_min_max(pos2(agents.left(), agents.top() + LABEL_H + LABEL_GAP), agents.max);
    placed.selected_row = lane(&mut left, list, state, catalog);
    placed.lane = Some(list);
    let mut right = ui.new_child(UiBuilder::new().max_rect(fields_rect));
    right.spacing_mut().item_spacing = vec2(8.0, 0.0);
    if state.selected_agent(catalog).is_some() {
        let (model, effort) = pickers(&mut right, state, catalog);
        placed.model = Some(model);
        placed.effort = Some(effort);
        right.add_space(SECTION_GAP);
        if account(&mut right, state, catalog) {
            right.add_space(SECTION_GAP);
        }
    }
    if let Some((name, base)) = fields(&mut right, state, facts) {
        placed.name = Some(name);
        placed.base = Some(base);
    }
    if state.take_just_opened() {
        ui.scroll_to_rect(area, None);
    }
}

fn message(ui: &mut Ui, state: &mut NewTab, height: f32) -> Rect {
    let (title, hint) = ("What should it do?", "Optional. Leave it empty to start the agent idle.");
    field_label(ui, title);
    ui.add_space(LABEL_GAP);
    let (rect, text) = text_box(ui, state, height, hint);
    if let Some(text) = text {
        state.set_text(&text);
    }
    ui.add_space(HINT_GAP);
    let width = ui.available_width();
    let galley = wrapped(ui, message_hint(state), 12.0, brand::faint(), width);
    let (hint_rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(hint_rect.min, galley, brand::faint());
    rect
}

/// The Model and Effort dropdowns side by side, or one over the other in a narrow pane.
fn pickers(ui: &mut Ui, state: &mut NewTab, catalog: &Catalog) -> (Rect, Rect) {
    let width = ui.available_width();
    let area = Rect::from_min_size(ui.cursor().min, vec2(width, layout::pair_height(width)));
    let (model_rect, effort_rect) = layout::pair_rects(area);
    let mut left = ui.new_child(UiBuilder::new().max_rect(model_rect));
    let mut right = ui.new_child(UiBuilder::new().max_rect(effort_rect));
    left.spacing_mut().item_spacing = vec2(8.0, 0.0);
    right.spacing_mut().item_spacing = vec2(8.0, 0.0);
    let open = state.open_picker.take();
    let menu = state.model_menu(catalog);
    let (model_at, model) =
        new_tab_pickers::model_field(&mut left, &menu, open == Some(Picker::Model));
    let (effort_at, effort) = new_tab_pickers::effort_field(
        &mut right,
        state.supports_effort(catalog),
        &state.effort(catalog),
        state.effort_default(catalog).as_deref(),
        open == Some(Picker::Effort),
    );
    match model {
        Some(ModelEdit::Default) => state.reset_model(),
        Some(ModelEdit::Named(name)) => state.set_model(&name, catalog),
        None => {}
    }
    if let Some(effort) = effort {
        state.set_effort(&effort, catalog);
    }
    ui.allocate_rect(area, Sense::hover());
    (model_at, effort_at)
}

/// The Account row, shown only when the agent has an account to pick. Whether it drew.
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
    content: &Content,
    placed: &mut Placed,
) {
    let Some(agent) = state.selected_agent(catalog) else { return };
    let width = ui.available_width();
    field_label(ui, "How much may it do alone?");
    ui.add_space(CAPTION_GAP);
    let refusals = Level::ALL.map(|level| level_refusal(state.group(), agent, level));
    let flags = agent.level_args(state.level()).map_or_default(|args| args.join(" "));
    let tip = if flags.is_empty() { flags } else { format!("Adds {flags}") };
    let shown = level_tiles::show(ui, Id::new("new_tab_level"), state.level(), &refusals, &tip);
    placed.tiles = shown.tiles.map(Some);
    placed.permission = shown.tiles.into_iter().reduce(Rect::union);
    let note = content.level_note.as_deref();
    let height = note_height(ui, note, content.level_room == NoteRoom::OneLine, width);
    if height > 0.0 {
        ui.add_space(NOTE_GAP);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height - NOTE_GAP), Sense::hover());
        if let Some(note) = note {
            let galley = wrapped(ui, note, 12.0, brand::muted(), width);
            ui.painter().galley(rect.min, galley, brand::muted());
            placed.level_note = Some(rect);
        }
    }
    if let Some(level) = shown.clicked {
        state.set_level(level, catalog);
    }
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
        let hints = footer_hints(ui.ctx().text_edit_focused());
        let mut job = hints
            .iter()
            .map(|parts| hint_job(parts))
            .find(|job| painter.layout_job(job.clone()).size().x <= room)
            .unwrap_or_else(|| hint_job(hints[hints.len() - 1]));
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
