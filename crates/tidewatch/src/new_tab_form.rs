//! Draws the New agent sheet over whatever the window shows and reads its keys: what it starts from,
//! the message, what the agent may do alone, one line of what starts, and the other fields behind
//! More options.

use std::sync::Arc;

use egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Color32, Galley, Id, Key, Layout, Modifiers, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use tidewatch_core::agents::Level;

use crate::brand;
use crate::catalog::Catalog;
use crate::closed_state::Row as ClosedRow;
use crate::closed_view::{self, Picked};
use crate::level_tiles;
use crate::light::{self, Lift};
use crate::new_tab::source::{Rows, Side};
use crate::new_tab::{Kind, NameCheck, NewTab, Picker, Request, level_refusal};
use crate::new_tab_fields::{self, NameEdit, text_box};
use crate::new_tab_lane;
use crate::new_tab_layout::{self as layout, Blocks, LABEL_GAP, LABEL_H, SECTION_GAP};
use crate::new_tab_pickers::{self, ModelEdit};
use crate::new_tab_source_view;
use crate::repo_base::RepoFacts;
use crate::screen_kit::TEXT_SECONDARY;
use crate::screen_kit::{
    Size, body, confirm_key, esc_left_a_widget, field_label, heading, mono, primary_button_keyed,
    quiet_button, remember_focus,
};
use crate::segmented;

const PLACED: &str = "new-tab-placed";
const CAPTION_GAP: f32 = 8.0;
const NOTE_GAP: f32 = 4.0;
const HINTS_H: f32 = 16.0;
const RESUME_HINT_H: f32 = 32.0;
const BUTTON_GAP: f32 = 8.0;
const MESSAGE_HINT: &str = "What should it do? Leave it empty to start it idle.";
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
    pub(crate) sheet: Option<Rect>,
    pub(crate) sides: [Option<Rect>; Side::ALL.len()],
    pub(crate) list: Option<Rect>,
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

/// The keys of the sheet. Cmd+Enter starts from anywhere in it; the bare keys (A, S, R, P, I, B, M, E,
/// 1-9, Up, Down, Left, Right, Esc) are only read while no text field has the keyboard. Enter and `/`
/// then hand the keyboard to the message box. A key for a field behind More options opens those
/// fields first. The open list of pull requests, issues or branches has the keys unless the message
/// box has the keyboard. Esc that folds that list, closes a dropdown or takes the keyboard from a
/// widget does only that, and an Esc with none of these to do closes the sheet.
fn keys(
    ctx: &egui::Context,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
) -> Option<Out> {
    if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter)) {
        return start(state, catalog, facts);
    }
    let in_the_message =
        ctx.memory(|memory| memory.has_focus(new_tab_fields::text_id())) || state.focus_message;
    if state.source.is_open()
        && !in_the_message
        && new_tab_source_view::keys(ctx, state, &state.source_rows(facts))
    {
        return None;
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
        if kind == Kind::Agent && state.source.side() != Side::Blank {
            state.show_side(Side::Blank);
        }
        return state.choose(kind).map(Out::Start);
    }
    if let Some((_, side)) = SIDE_KEYS.into_iter().find(|(key, _)| pressed(ctx, *key)) {
        state.show_side(side);
        return None;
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

const SIDE_KEYS: [(Key, Side); 3] =
    [(Key::P, Side::Pull), (Key::I, Side::Issue), (Key::B, Side::Branch)];

fn kind_key(ctx: &egui::Context) -> Option<Kind> {
    KIND_KEYS.into_iter().find(|(key, _)| pressed(ctx, *key)).map(|(_, kind)| kind)
}

/// The keys of the Resume list: a kind's letter, Up and Down move the pick, Enter resumes it and
/// Esc closes the sheet.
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
    (" closes", false),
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
            ("P I B", true),
            (" PR, issue, branch \u{b7} ", false),
            ("1-9 Up Down", true),
            (" agent \u{b7} ", false),
            ("Left Right", true),
            (" level \u{b7} ", false),
            ("Enter", true),
            (" type \u{b7} ", false),
            ("Esc", true),
            (" closes", false),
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

fn wrapped(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> Arc<Galley> {
    ui.painter().layout(text.to_owned(), body(size), color, width.max(1.0))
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
    /// How many agents the list behind More options has, while those fields show.
    details: Option<usize>,
    name_problem: bool,
    rows: Option<Rows>,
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
            rows: state.source.is_open().then(|| state.source_rows(facts)),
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
            level_tiles::height(ui, width)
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
            list: if self.rows.is_some() { layout::LIST_H } else { 0.0 },
            message: new_tab_fields::whole_text_height(ui, state, width),
            permission,
            warnings,
            hints: if self.details.is_some() { HINTS_H } else { 0.0 },
            details,
        }
    }
}

/// Where the sheet's top left corner goes in `window`, which no content moves.
pub(crate) fn corner(window: Rect) -> egui::Pos2 {
    layout::sheet_room(window).min
}

/// Draws the sheet over `window` from [`corner`] down, as tall as what it holds.
pub(crate) fn show(
    ui: &mut Ui,
    window: Rect,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    resumable: &[ClosedRow],
    keys_free: bool,
) -> Option<Out> {
    state.settle(catalog);
    let ctx = ui.ctx().clone();
    let mut out = match (keys_free, state.kind()) {
        (false, _) => None,
        (true, Kind::Resume) => resume_keys(&ctx, state, resumable),
        (true, _) => keys(&ctx, state, catalog, facts),
    };
    if state.open_picker.is_some() {
        state.open_details();
    }
    let resuming = state.kind() == Kind::Resume;
    let room = layout::sheet_room(window);
    let (title, sides_row, body) = layout::header_and_body(room, state.has_sources());
    let content = Content::gather(state, catalog, facts);
    let plan = layout::pane(body, |width| content.blocks(ui, state, catalog, width));
    let bottom = if resuming {
        let list = (closed_view::height(resumable.len()) + RESUME_HINT_H).min(layout::RESUME_H);
        body.bottom().min(body.top() + list)
    } else {
        plan.footer.bottom()
    };
    let sheet = Rect::from_min_max(room.min, pos2(room.right(), bottom + layout::PAD));
    ui.allocate_rect(sheet, Sense::hover());
    let ground = (brand::card(), brand::card_line());
    light::raised(ui.painter(), sheet, layout::RADIUS, ground, Lift::Sheet);
    ui.painter().add(light::lit(sheet, f32::from(layout::RADIUS)));
    let mut placed = Placed { sheet: Some(sheet), ..Placed::default() };
    let more = resuming || content.details.is_some();
    out = out.or(title_row(ui, title, state, (resumable.len(), more), &mut placed));
    if let Some(row) = sides_row {
        sides(ui, row, state, &mut placed);
    }
    let shown = if resuming {
        let list = Rect::from_min_max(body.min, pos2(body.right(), bottom));
        resume_list(ui, list, state, resumable)
    } else {
        pane(ui, body, &plan, &content, state, catalog, facts, &mut placed)
    };
    out = out.or(shown);
    ctx.data_mut(|data| data.insert_temp(placed_id(), placed));
    remember_focus(&ctx);
    out
}

fn resume_list(ui: &mut Ui, body: Rect, state: &mut NewTab, rows: &[ClosedRow]) -> Option<Out> {
    let list = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - RESUME_HINT_H));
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

/// The repo the agent works in and, while more than the basics shows, whether it is an agent, a plain
/// shell or a closed session brought back.
fn title_row(
    ui: &mut Ui,
    rect: Rect,
    state: &mut NewTab,
    (resumable, more): (usize, bool),
    placed: &mut Placed,
) -> Option<Out> {
    let title = format!("{} in {}", state.title(), state.label());
    let resume = resume_label(resumable);
    let choices: [(&str, &str, Kind); 3] = [
        ("Agent", "A", Kind::Agent),
        ("Shell", "S", Kind::Shell),
        (resume.as_str(), "R", Kind::Resume),
    ];
    let mut left = rect.right();
    let mut clicked = None;
    if more {
        let labels: Vec<(&str, &str)> =
            choices.iter().map(|(label, key, _)| (*label, *key)).collect();
        let active = choices.iter().position(|(_, _, kind)| *kind == state.kind()).unwrap_or(0);
        let id = Id::new("new-tab-kind");
        let shown = segmented::show_keyed(ui, id, rect.right(), rect.center().y, &labels, active);
        for (slot, rect) in placed.kinds.iter_mut().zip(&shown.segments) {
            *slot = Some(*rect);
        }
        left = shown.left - FOOTER_HINT_GAP;
        clicked = shown.clicked.map(|index| choices[index].2);
    }
    let room = (left - rect.left()).max(1.0);
    let font = heading(crate::screen_kit::TEXT_PAGE);
    let galley = crate::reader_view::ellipsized(ui.painter(), &title, font, brand::text(), room);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, brand::text());
    state.choose(clicked?).map(Out::Start)
}

/// Blank, PR, Issue and Branch. A click on the one that is on opens its list again.
fn sides(ui: &mut Ui, rect: Rect, state: &mut NewTab, placed: &mut Placed) {
    let labels = Side::ALL.map(Side::label);
    let active = Side::ALL.iter().position(|side| *side == state.source.side()).unwrap_or(0);
    let right = rect.left() + segmented::inline_width(ui, &labels);
    let id = Id::new("new-tab-sides");
    let shown = segmented::show(ui, id, right, rect.center().y, &labels, active);
    for (slot, rect) in placed.sides.iter_mut().zip(&shown.segments) {
        *slot = Some(*rect);
    }
    let again = shown.segments.get(active).is_some_and(|on| {
        !state.source.is_open()
            && active > 0
            && ui.interact(*on, id.with("again"), Sense::click()).clicked()
    });
    if let Some(index) = shown.clicked.or(again.then_some(active)) {
        state.show_side(Side::ALL[index]);
    }
}

fn resume_label(count: usize) -> String {
    if count == 0 { "Resume".to_owned() } else { format!("Resume {count}") }
}

#[expect(clippy::too_many_arguments, reason = "one call site; each is read by a different block")]
fn pane(
    ui: &mut Ui,
    rect: Rect,
    plan: &layout::Pane,
    content: &Content,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
    placed: &mut Placed,
) -> Option<Out> {
    placed.body = Some(plan.body);
    let mut body_ui = ui.new_child(UiBuilder::new().max_rect(plan.body));
    ScrollArea::vertical().id_salt("new-tab-pane").auto_shrink([false, false]).show(
        &mut body_ui,
        |ui| {
            ui.set_width(plan.content_w);
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            if let Some(rows) = &content.rows {
                placed.list = Some(new_tab_source_view::show(ui, state, rows));
                ui.add_space(SECTION_GAP);
            }
            placed.message = Some(message(ui, state, plan.message_h));
            if content.has_permission {
                ui.add_space(SECTION_GAP);
                permission(ui, state, catalog, content, placed);
            }
            if !content.warnings.is_empty() {
                ui.add_space(SECTION_GAP);
                warnings(ui, &content.warnings);
            }
            if content.details.is_some() {
                ui.add_space(SECTION_GAP);
                details(ui, plan.details_h, state, catalog, facts, placed);
                ui.add_space(SECTION_GAP);
                placed.hints = Some(hints(ui));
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

/// The keys of the sheet, for the person who opened every field.
fn hints(ui: &mut Ui) -> Rect {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, HINTS_H), Sense::hover());
    let hints = footer_hints(ui.ctx().text_edit_focused());
    let painter = ui.painter();
    let mut job = hints
        .iter()
        .map(|parts| hint_job(parts))
        .find(|job| painter.layout_job(job.clone()).size().x <= width)
        .unwrap_or_else(|| hint_job(hints[hints.len() - 1]));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    let galley = painter.layout_job(job);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, brand::faint());
    rect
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

/// What Start starts in `room` points, with the worktree's name on hover.
fn summary(
    ui: &Ui,
    rect: Rect,
    state: &NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
) -> Rect {
    let line = state.summary(catalog, facts);
    let (shown, whole) = if let Some((name, base)) = &line.branch {
        (
            format!("{} \u{b7} from {base}", line.agent),
            format!("{} \u{b7} agent/{name} from {base}", line.agent),
        )
    } else {
        let text = format!("{} \u{b7} in the folder itself", line.agent);
        (text.clone(), text)
    };
    let font = body(TEXT_SECONDARY);
    let room = rect.width().max(1.0);
    let galley = crate::reader_view::ellipsized(ui.painter(), &shown, font, brand::soft(), room);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let text = Rect::from_min_size(at, galley.size());
    ui.painter().galley(at, galley, brand::soft());
    ui.interact(text, Id::new("new-tab-summary"), Sense::hover()).on_hover_text(whole);
    text
}

/// The button that opens and folds the fields behind More options.
fn more_options(
    ui: &mut Ui,
    state: &mut NewTab,
    catalog: &Catalog,
    facts: Option<&RepoFacts>,
) -> Rect {
    let open = state.shows_details(catalog, facts);
    let problem = state.details_problem(catalog, facts);
    let label = if open { "Less" } else { "More options" };
    let button = quiet_button(ui, label, problem.is_none(), Size::Regular);
    let rect = button.rect;
    let button = match problem {
        Some(problem) => button.on_disabled_hover_text(problem),
        None if open => button.on_hover_text("Fold the fields away"),
        None => button.on_hover_text(
            "Agent, model, effort, account, worktree name, start branch, Shell and Resume",
        ),
    };
    if button.clicked() {
        if open { state.close_details() } else { state.open_details() }
    }
    rect
}

/// The fields behind More options: the agents at the left, model, effort, account, worktree name and start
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
    let (rect, text) = text_box(ui, state, height, MESSAGE_HINT);
    if let Some(text) = text {
        state.set_text(&text);
    }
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
    let mut right =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = BUTTON_GAP;
    let button =
        primary_button_keyed(&mut right, "Start", confirm_key(), blocked.is_none(), Size::Regular);
    placed.start = Some(button.rect);
    let change = more_options(&mut right, state, catalog, facts);
    placed.change = Some(change);
    let text = Rect::from_min_max(rect.min, pos2(change.left() - FOOTER_HINT_GAP, rect.bottom()));
    if let Some(error) = &state.error {
        let font = body(TEXT_SECONDARY);
        let room = text.width().max(1.0);
        let painter = ui.painter();
        let galley = crate::reader_view::ellipsized(painter, error, font, brand::red(), room);
        let at = pos2(text.left(), text.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, brand::red());
    } else {
        placed.summary = Some(summary(ui, text, state, catalog, facts));
    }
    let button = match &blocked {
        Some(reason) => button.on_hover_text(reason),
        None => button,
    };
    if button.clicked() { start(state, catalog, facts) } else { None }
}

#[cfg(test)]
mod tests;
