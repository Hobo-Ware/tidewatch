//! Draws what the Reader shows for choices: the one live card (radio rows, checkbox tiles, a
//! "Something else" field, Next, Back, Send answers, Let the agent pick, Let's chat about this), the
//! compact summary after the answer, and the permission card, which shares the card's frame and
//! header. The state is `question_card`; this file reads keys and clicks and reports an effect.

use std::sync::Arc;

use egui::epaint::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, Frame, Galley, Id, Key, Layout, Margin, Modifiers, Painter, Pos2,
    Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use tidewatch_core::link_board::Link;
use tidewatch_core::question::{Question, QuestionOption, Select};

use crate::brand;
use crate::choice::{CHAT_LABEL, Route};
use crate::composer::{self, Draft, Mode, Spec};
use crate::question_card::{Card, CardKey, Effect, MAX_KEYED, Row};
use crate::reader_keys::Answer;
use crate::reader_rows::{Asked, QuestionRow, ToolKind};
use crate::reader_turns;
use crate::reader_view::{INSET, ellipsized};
use crate::recall::Recall;
use crate::screen_kit::TEXT_SECONDARY;
use crate::screen_kit::{
    Size, TEXT_TAG, body, heading, icon_button, key_font, mono, primary_button, quiet_button,
};
use crate::screen_kit::{TEXT_BODY, TEXT_TITLE};

const CARD_RADIUS: u8 = 14;
const CARD_PAD_X: i8 = 22;
const ROW_RADIUS: u8 = 10;
const ROW_GAP: f32 = 8.0;
const ROW_PAD_X: f32 = 14.0;
const ROW_PAD_Y: f32 = 12.0;
const MARK_W: f32 = 28.0;
const NUMBER_W: f32 = 36.0;
const HEADER_H: f32 = 16.0;
const BLOCK_GAP: f32 = 16.0;
const OTHER_H: f32 = 40.0;
const OTHER_BOX_PAD: f32 = 8.0;
const ESTIMATED_H: f32 = 300.0;
const MIN_LIST_H: f32 = 120.0;
const CHROME_H: f32 = 200.0;
pub(crate) const PERMISSION_H: f32 = 80.0 + Size::Compact.height();
pub(crate) const PERMISSION_COMMAND_H: f32 = 57.0;
const SECTION_GAP: f32 = 14.0;
const DOT: f32 = 7.0;
const ANSWER_ROW_PAD_X: i8 = 14;
const ANSWER_ROW_PAD_Y: i8 = 12;
pub(crate) const FOLDED_H: f32 = 44.0;
const FOLDED_RADIUS: u8 = 12;
const FOLDED_BAR: f32 = 3.0;
const FOLDED_PAD: f32 = 14.0;
const FOLDED_GAP: f32 = 12.0;
const FOLDED_MIN_TEXT: f32 = 96.0;
const GO_WITH_CHARS: usize = 28;
const FOLD_W: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fold {
    Folded,
    Open,
}

/// A live card: the state of the questions in row `seq`, and what the last frame measured.
pub(crate) struct Live {
    pub(crate) seq: u64,
    pub(crate) card: Card,
    /// How the answer gets to the agent.
    pub(crate) route: Route,
    /// The links sent for the question, drawn as `Read first` lines.
    pub(crate) read: Vec<Link>,
    /// Why the agent asks, a muted line under the question.
    pub(crate) why: Option<String>,
    /// How many waiting questions of the tab the agent's picks answer, set before each draw.
    pub(crate) picks: usize,
    /// The sent messages the Something else box walks with Up and Down, apart from the reply box's.
    pub(crate) recall: Recall,
    fold: Fold,
    height: f32,
    focus_other: bool,
    focused_once: bool,
    /// A press landed on the card: egui drops the focus on a press, so it is asked for again.
    reclaim: bool,
    #[cfg(test)]
    rects: std::cell::RefCell<Vec<Rect>>,
    #[cfg(test)]
    fold_at: std::cell::Cell<Option<Rect>>,
}

impl Live {
    pub(crate) fn new(seq: u64, card: Card) -> Self {
        Self {
            seq,
            card,
            route: Route::ClaudeMenu,
            read: Vec::new(),
            why: None,
            picks: 0,
            recall: Recall::default(),
            fold: Fold::Folded,
            height: ESTIMATED_H,
            focus_other: false,
            focused_once: false,
            reclaim: false,
            #[cfg(test)]
            rects: std::cell::RefCell::default(),
            #[cfg(test)]
            fold_at: std::cell::Cell::default(),
        }
    }

    pub(crate) fn routed(self, route: Route) -> Self {
        Self { route, ..self }
    }

    pub(crate) fn asked_with(self, read: Vec<Link>, why: Option<String>) -> Self {
        Self { read, why, ..self }
    }

    /// How much room the card took last frame, with the gap above the reply box.
    pub(crate) fn height(&self) -> f32 {
        let own = if self.is_folded() { FOLDED_H } else { self.height };
        own + ROW_GAP
    }

    pub(crate) fn is_folded(&self) -> bool {
        self.fold == Fold::Folded
    }

    pub(crate) fn open(&mut self) {
        self.fold = Fold::Open;
        self.reclaim = true;
    }

    pub(crate) fn fold(&mut self) {
        self.fold = Fold::Folded;
    }
}

fn command_label() -> &'static str {
    if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" }
}

fn card_frame(top: i8, bottom: i8) -> Frame {
    Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::field_line()))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(Margin { left: CARD_PAD_X, right: CARD_PAD_X, top, bottom })
}

fn paint_dot(painter: &Painter, at: Pos2, color: Color32) {
    painter.circle_filled(at, DOT / 2.0, color);
}

fn paint_key_badge(painter: &Painter, right_top: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), mono(12.0), brand::faint());
    let rect = Rect::from_min_size(
        pos2(right_top.x - galley.size().x - 12.0, right_top.y),
        galley.size() + vec2(12.0, 2.0),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, brand::item_line()),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(6.0, 1.0), galley, brand::faint());
}

fn paint_tick(painter: &Painter, center: Pos2, ink: Color32) {
    let stroke = Stroke::new(2.0, ink);
    painter.line_segment([center + vec2(-4.5, 0.2), center + vec2(-1.4, 3.4)], stroke);
    painter.line_segment([center + vec2(-1.4, 3.4), center + vec2(4.6, -3.6)], stroke);
}

fn read_keys(ui: &mut Ui, plain: bool) -> Vec<CardKey> {
    ui.input_mut(|input| {
        let mut keys = Vec::new();
        if input.consume_key(Modifiers::COMMAND, Key::Enter) {
            keys.push(CardKey::CmdEnter);
        }
        if !plain {
            return keys;
        }
        for (key, mapped) in [
            (Key::Enter, CardKey::Enter),
            (Key::Space, CardKey::Space),
            (Key::ArrowUp, CardKey::Up),
            (Key::ArrowDown, CardKey::Down),
            (Key::G, CardKey::Picks),
        ] {
            if input.consume_key(Modifiers::NONE, key) {
                keys.push(mapped);
            }
        }
        for (key, number) in [
            (Key::Num1, 1),
            (Key::Num2, 2),
            (Key::Num3, 3),
            (Key::Num4, 4),
            (Key::Num5, 5),
            (Key::Num6, 6),
            (Key::Num7, 7),
            (Key::Num8, 8),
            (Key::Num9, 9),
        ] {
            if input.consume_key(Modifiers::NONE, key) {
                keys.push(CardKey::Digit(number));
            }
        }
        keys
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Radio,
    Check,
}

struct OptionLayout {
    label: Arc<Galley>,
    description: Option<Arc<Galley>>,
    tradeoff: Option<Arc<Galley>>,
    recommended: Option<Arc<Galley>>,
    height: f32,
}

fn layout_option(painter: &Painter, option: &QuestionOption, text_w: f32) -> OptionLayout {
    let recommended = option
        .recommended()
        .then(|| painter.layout_no_wrap("Recommended".to_owned(), body(12.0), brand::teal_text()));
    let label_room = text_w - recommended.as_ref().map_or(0.0, |tag| tag.size().x + 6.0);
    let label = painter.layout(
        option.shown().to_owned(),
        body(TEXT_BODY),
        brand::text(),
        label_room.max(40.0),
    );
    let description = option
        .description
        .as_ref()
        .map(|text| painter.layout(text.clone(), body(13.0), brand::muted(), text_w));
    let tradeoff = option
        .tradeoff
        .as_ref()
        .map(|text| painter.layout(text.clone(), body(TEXT_SECONDARY), brand::muted(), text_w));
    let height = ROW_PAD_Y * 2.0
        + label.size().y.max(20.0)
        + description.as_ref().map_or(0.0, |text| 3.0 + text.size().y)
        + tradeoff.as_ref().map_or(0.0, |text| 3.0 + text.size().y)
        + 2.0;
    OptionLayout { label, description, tradeoff, recommended, height }
}

fn paint_mark(painter: &Painter, at: Pos2, mark: Mark, selected: bool) {
    let line = if selected { brand::teal() } else { brand::row_ink() };
    match mark {
        Mark::Radio => {
            painter.circle_stroke(at, 7.75, Stroke::new(1.5, line));
            if selected {
                painter.circle_filled(at, 4.0, brand::teal());
            }
        }
        Mark::Check => {
            let rect = Rect::from_center_size(at, vec2(15.0, 15.0));
            let radius = CornerRadius::same(4);
            if selected {
                painter.rect_filled(rect, radius, brand::teal());
                let ink = Stroke::new(1.8, brand::ground());
                painter.line_segment([at + vec2(-3.6, 0.2), at + vec2(-1.0, 2.9)], ink);
                painter.line_segment([at + vec2(-1.0, 2.9), at + vec2(3.8, -2.8)], ink);
            } else {
                painter.rect_stroke(rect, radius, Stroke::new(1.5, line), StrokeKind::Inside);
            }
        }
    }
}

fn paint_row_box(painter: &Painter, rect: Rect, selected: bool, cursor: bool) {
    let line = match (selected, cursor) {
        (true, _) => brand::teal(),
        (false, true) => brand::soft().gamma_multiply(0.5),
        (false, false) => brand::item_line(),
    };
    painter.rect_stroke(
        rect,
        CornerRadius::same(ROW_RADIUS),
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
}

struct Pick {
    selected: bool,
    cursor: bool,
    number: usize,
}

/// One option as a row (radio or checkbox) of `rect`'s width and height.
fn paint_option(
    ui: &Ui,
    rect: Rect,
    layout: &OptionLayout,
    mark: Mark,
    pick: &Pick,
    hovered: bool,
) {
    let painter = ui.painter();
    paint_row_box(painter, rect, pick.selected, pick.cursor || hovered);
    let top = rect.top() + ROW_PAD_Y + 1.0;
    paint_mark(painter, pos2(rect.left() + ROW_PAD_X + 8.0, top + 10.0), mark, pick.selected);
    let text_x = rect.left() + ROW_PAD_X + MARK_W;
    painter.galley(pos2(text_x, top), layout.label.clone(), brand::text());
    if let Some(tag) = &layout.recommended {
        let at = pos2(
            text_x + layout.label.size().x + 6.0,
            top + (layout.label.size().y - tag.size().y) / 2.0 + 1.0,
        );
        painter.galley(at, tag.clone(), brand::teal_text());
    }
    let mut below = top + layout.label.size().y.max(20.0);
    if let Some(text) = &layout.description {
        painter.galley(pos2(text_x, below + 3.0), text.clone(), brand::muted());
        below += 3.0 + text.size().y;
    }
    if let Some(text) = &layout.tradeoff {
        painter.galley(pos2(text_x, below + 3.0), text.clone(), brand::muted());
    }
    if pick.number <= MAX_KEYED {
        paint_key_badge(painter, pos2(rect.right() - ROW_PAD_X, top), &pick.number.to_string());
    }
}

fn option_text_width(row_w: f32) -> f32 {
    (row_w - 2.0 * ROW_PAD_X - MARK_W - NUMBER_W).max(60.0)
}

struct Drawn {
    clicked: Option<Row>,
    field: Option<Rect>,
    /// The text the Something else box sent: Enter or Cmd+Enter in it, or its Send button.
    sent: Option<String>,
}

fn draw_single(ui: &mut Ui, live: &mut Live, id: Id, cap: f32) -> Drawn {
    let width = ui.available_width();
    let mut drawn = Drawn { clicked: None, field: None, sent: None };
    let question = live.card.question().clone();
    let rows = live.card.rows();
    let cursor = live.card.cursor();
    for (index, row) in rows.iter().enumerate() {
        match row {
            Row::Option(option) => {
                let layout = layout_option(
                    ui.painter(),
                    &question.options[*option],
                    option_text_width(width),
                );
                let (rect, response) =
                    ui.allocate_exact_size(vec2(width, layout.height), Sense::click());
                let pick = Pick {
                    selected: live.card.is_picked(*option),
                    cursor: cursor == index,
                    number: index + 1,
                };
                paint_option(ui, rect, &layout, Mark::Radio, &pick, response.hovered());
                #[cfg(test)]
                live.rects.borrow_mut().push(rect);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    drawn.clicked = Some(*row);
                }
            }
            Row::Other => {
                let on = live.card.other_is_on();
                let inner_w = width - 2.0 * ROW_PAD_X;
                let box_h = if on {
                    composer::answer_box_height(
                        ui,
                        id.with("other"),
                        live.card.typed_mut(),
                        (inner_w, cap),
                    )
                } else {
                    0.0
                };
                let height = if on { OTHER_H + box_h + OTHER_BOX_PAD } else { OTHER_H };
                let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
                paint_other_box(ui.painter(), rect, on, cursor == index || response.hovered());
                let mid = rect.top() + OTHER_H / 2.0;
                let label = ui.painter().layout_no_wrap(
                    "Something else".to_owned(),
                    body(14.0),
                    if on { brand::text() } else { brand::muted() },
                );
                let text_x = rect.left() + ROW_PAD_X;
                ui.painter().galley(
                    pos2(text_x, mid - label.size().y / 2.0),
                    label.clone(),
                    brand::muted(),
                );
                if index < MAX_KEYED {
                    paint_key_badge(
                        ui.painter(),
                        pos2(rect.right() - ROW_PAD_X, mid - 9.0),
                        &(index + 1).to_string(),
                    );
                }
                if on {
                    let box_rect = Rect::from_min_size(
                        pos2(text_x, rect.top() + OTHER_H - 4.0),
                        vec2(inner_w, box_h),
                    );
                    drawn.field = Some(box_rect);
                    drawn.sent = other_composer(ui, live, id, box_rect);
                } else {
                    paint_other_preview(ui, live, rect, text_x + label.size().x + 12.0, mid);
                }
                if response.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                    drawn.clicked = Some(*row);
                }
            }
        }
        ui.add_space(ROW_GAP);
    }
    drawn
}

fn rounded_path(rect: Rect, radius: f32) -> Vec<Pos2> {
    let mut points = Vec::new();
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -90.0_f32),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (pos2(rect.left() + radius, rect.bottom() - radius), 90.0),
        (pos2(rect.left() + radius, rect.top() + radius), 180.0),
    ];
    for (center, start) in corners {
        for step in 0..=6 {
            let angle = (start + 15.0 * step as f32).to_radians();
            points.push(center + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    points.push(points[0]);
    points
}

fn paint_other_box(painter: &Painter, rect: Rect, on: bool, hot: bool) {
    if on {
        paint_row_box(painter, rect, true, false);
        return;
    }
    let line = if hot { brand::soft().gamma_multiply(0.5) } else { brand::field_line() };
    painter.extend(Shape::dashed_line(
        &rounded_path(rect.shrink(0.5), f32::from(ROW_RADIUS)),
        Stroke::new(1.0, line),
        5.0,
        4.0,
    ));
}

fn paint_other_preview(ui: &Ui, live: &mut Live, rect: Rect, from: f32, mid: f32) {
    let typed = live.card.typed_mut().trim().lines().next().unwrap_or_default().to_owned();
    let (text, ink) = if typed.is_empty() {
        ("Type your own answer".to_owned(), brand::faint())
    } else {
        (crate::tokens::plain(&typed), brand::muted())
    };
    let room = rect.right() - ROW_PAD_X - NUMBER_W - from;
    let galley = ellipsized(ui.painter(), &text, body(14.0), ink, room);
    ui.painter().galley(pos2(from, mid - galley.size().y / 2.0), galley, ink);
}

/// The Something else box: the shared composer over the card's typed answer. What it sent comes
/// back, and the typed answer keeps it.
fn other_composer(ui: &mut Ui, live: &mut Live, id: Id, at: Rect) -> Option<String> {
    let mut child = ui.new_child(UiBuilder::new().max_rect(at));
    let draft = Draft {
        text: live.card.typed_mut(),
        focus: &mut live.focus_other,
        recall: Some(&mut live.recall),
    };
    let spec = Spec {
        id: id.with("other"),
        hint: "Type your own answer",
        enabled: true,
        commands: &[],
        ghost: None,
        mode: Mode::Answer,
        stop: false,
        held: 0,
        account: None,
        files: None,
    };
    let sent = composer::show(&mut child, draft, &spec).sent;
    if let Some(text) = &sent {
        live.card.typed_mut().clone_from(text);
    }
    sent
}

fn draw_multi(ui: &mut Ui, live: &Live) -> Option<Row> {
    let width = ui.available_width();
    let card = &live.card;
    let any_description = card
        .question()
        .options
        .iter()
        .any(|option| option.description.is_some() || option.tradeoff.is_some());
    let columns = if any_description { 1 } else { 2 };
    let tile_w = (width - ROW_GAP * (columns as f32 - 1.0)) / columns as f32;
    let mut clicked = None;
    let options = &card.question().options;
    for (chunk_start, chunk) in options.chunks(columns).enumerate().map(|(i, c)| (i * columns, c)) {
        let layouts: Vec<OptionLayout> = chunk
            .iter()
            .map(|option| layout_option(ui.painter(), option, option_text_width(tile_w)))
            .collect();
        let height = layouts.iter().map(|layout| layout.height).fold(0.0, f32::max);
        let (band, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for (offset, layout) in layouts.iter().enumerate() {
            let index = chunk_start + offset;
            let rect = Rect::from_min_size(
                pos2(band.left() + offset as f32 * (tile_w + ROW_GAP), band.top()),
                vec2(tile_w, height),
            );
            let response = ui.interact(rect, ui.id().with(("tile", index)), Sense::click());
            let pick = Pick {
                selected: card.is_picked(index),
                cursor: card.cursor() == index,
                number: index + 1,
            };
            paint_option(ui, rect, layout, Mark::Check, &pick, response.hovered());
            #[cfg(test)]
            live.rects.borrow_mut().push(rect);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                clicked = Some(Row::Option(index));
            }
        }
        ui.add_space(ROW_GAP);
    }
    clicked
}

/// The big line of the card and the smaller one under it: the agent's decision sentence over its
/// question, or the question alone.
fn headlines(question: &Question, why: Option<&str>) -> (String, Option<String>) {
    match &question.decision {
        Some(decision) if *decision != question.text => {
            (decision.clone(), Some(question.text.clone()))
        }
        Some(decision) => (decision.clone(), None),
        None => (question.text.clone(), why.map(str::to_owned)),
    }
}

/// The first line of every card, question or permission: the orange dot and its label. Returns the
/// line and where the label ends.
fn card_header(ui: &mut Ui, label: &str, ink: Color32) -> (Rect, f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
    let painter = ui.painter();
    paint_dot(painter, pos2(rect.left() + DOT / 2.0, rect.center().y), brand::orange());
    let galley = painter.layout_no_wrap(label.to_owned(), body(12.0), ink);
    let left = rect.left() + DOT + 8.0;
    painter.galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley.clone(), ink);
    (rect, left + galley.size().x)
}

fn header_row(ui: &mut Ui, live: &Live, profile: &str) {
    let text = match &live.card.question().header {
        Some(topic) => format!("{profile} asks \u{b7} {topic}"),
        None => format!("{profile} asks"),
    };
    let (rect, _) = card_header(ui, &text, brand::muted());
    let painter = ui.painter();
    let count = live.card.count();
    let multi = live.card.question().select == Select::Multi;
    let text = match (count, multi) {
        (1, false) => String::new(),
        (1, true) => "pick any".to_owned(),
        (n, false) => format!("{} of {n}", live.card.step() + 1),
        (n, true) => format!("{} of {n} \u{b7} pick any", live.card.step() + 1),
    };
    let mut right = rect.right() - FOLD_W - 10.0;
    if !text.is_empty() {
        let galley = painter.layout_no_wrap(text, body(12.0), brand::faint());
        right -= galley.size().x;
        painter.galley(
            pos2(right, rect.center().y - galley.size().y / 2.0),
            galley,
            brand::faint(),
        );
        right -= 10.0;
    }
    if count > 1 {
        for index in (0..count).rev() {
            right -= 18.0;
            let color = if index <= live.card.step() { brand::teal() } else { brand::item_line() };
            painter.rect_filled(
                Rect::from_min_size(pos2(right, rect.center().y - 2.0), vec2(18.0, 4.0)),
                CornerRadius::same(4),
                color,
            );
            right -= 4.0;
        }
    }
}

fn hint_job(live: &Live) -> LayoutJob {
    let card = &live.card;
    let keys = TextFormat::simple(key_font(12.0), brand::soft());
    let words = TextFormat::simple(body(12.0), brand::faint());
    let mut job = LayoutJob::default();
    let pick = match card.question().select {
        Select::Single => format!("1-{}", card.rows().len().min(MAX_KEYED)),
        Select::Multi => "Space".to_owned(),
    };
    let verb = if card.question().select == Select::Single { " pick" } else { " tick" };
    job.append(&pick, 0.0, keys.clone());
    job.append(verb, 0.0, words.clone());
    job.append(" \u{b7} ", 0.0, words.clone());
    if live.picks > 0 {
        job.append("G", 0.0, keys.clone());
        job.append(" picks \u{b7} ", 0.0, words.clone());
    }
    if card.is_last() {
        job.append(&format!("{}+Enter", command_label()), 0.0, keys);
        job.append(" send", 0.0, words);
    } else {
        job.append("Enter", 0.0, keys);
        job.append(" next", 0.0, words);
    }
    job
}

fn footer(ui: &mut Ui, live: &mut Live, profile: &str) -> Effect {
    let mut effect = Effect::Nothing;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        let last = live.card.is_last();
        let (label, ready) = if last {
            (
                if live.card.count() > 1 { "Send answers" } else { "Send answer" },
                live.card.can_send(),
            )
        } else {
            ("Next", live.card.answered())
        };
        if primary_button(ui, label, ready, Size::Compact).clicked() {
            if last {
                effect = live.card.send();
            } else {
                live.card.next();
            }
        }
        if live.card.step() > 0 && quiet_button(ui, "Back", true, Size::Compact).clicked() {
            live.card.back();
        }
        let hint = if live.picks > 0 {
            format!("Answer every waiting question with {profile}'s pick")
        } else {
            format!("Skip the questions and let {profile} decide")
        };
        if quiet_button(ui, &format!("Let {profile} pick"), true, Size::Compact)
            .on_hover_text(hint)
            .clicked()
        {
            effect = if live.picks > 0 { Effect::GoWithPicks } else { Effect::Skip };
        }
        if quiet_button(ui, CHAT_LABEL, true, Size::Compact)
            .on_hover_text("Close this choice and talk it through in the chat")
            .clicked()
        {
            effect = live.card.chat();
        }
        let galley = ui.painter().layout_job(hint_job(live));
        let left = ui.max_rect().right() - ui.cursor().min.x;
        let spare = left - galley.size().x - 2.0 * ui.spacing().item_spacing.x;
        if spare >= 0.0 {
            ui.add_space(spare);
            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min, galley, brand::faint());
        }
    });
    effect
}

/// Draws the live card above the reply box: its bottom is the bottom of `dock`. Returns what the
/// user did. `grab` asks for the keyboard the first time the card shows.
pub(crate) fn live_card(
    ui: &mut Ui,
    dock: Rect,
    live: &mut Live,
    profile: &str,
    grab: bool,
) -> Effect {
    let width = dock.width() - 2.0 * INSET;
    if live.is_folded() {
        return folded_line(ui, dock, live, profile, grab);
    }
    let max_h = dock.height();
    let height = live.height.min(max_h);
    let region =
        Rect::from_min_size(pos2(dock.left() + INSET, dock.bottom() - height), vec2(width, height));
    #[cfg(test)]
    live.rects.borrow_mut().clear();
    let id = ui.id().with(("question-card", live.seq));
    let focus = ui.interact(region, id, Sense::focusable_noninteractive());
    if (grab && !live.focused_once) || std::mem::take(&mut live.reclaim) {
        focus.request_focus();
    }
    live.focused_once = true;
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(region).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = 0.0;
    let frame = card_frame(20, 20);
    let list_max = (max_h - CHROME_H).max(MIN_LIST_H);
    let mut effect = Effect::Nothing;
    let mut drawn = Drawn { clicked: None, field: None, sent: None };
    let mut multi_click = None;
    let inner = frame.show(&mut child, |ui| {
        ui.set_width(width - 2.0 * f32::from(CARD_PAD_X));
        header_row(ui, live, profile);
        ui.add_space(BLOCK_GAP);
        let (headline, detail) = headlines(live.card.question(), live.why.as_deref());
        ui.label(
            egui::RichText::new(headline)
                .font(crate::screen_kit::heading(16.0))
                .color(brand::text()),
        );
        if let Some(detail) = detail {
            ui.add_space(2.0);
            ui.label(egui::RichText::new(detail).font(body(13.0)).color(brand::muted()));
        }
        if !live.read.is_empty() {
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), crate::link_view::read_first_height(live.read.len())),
                Sense::hover(),
            );
            let links: Vec<&Link> = live.read.iter().collect();
            crate::link_view::paint_read_first(ui, rect.min, rect.width(), &links);
        }
        ui.add_space(BLOCK_GAP);
        egui::ScrollArea::vertical()
            .id_salt(("question-list", live.seq, live.card.step()))
            .max_height(list_max)
            .auto_shrink([false, true])
            .show(ui, |ui| match live.card.question().select {
                Select::Single => drawn = draw_single(ui, live, id, max_h * composer::SHARE),
                Select::Multi => multi_click = draw_multi(ui, live),
            });
        ui.add_space(12.0);
        effect = footer(ui, live, profile);
    });
    let rect = inner.response.rect;
    if (rect.height() - live.height).abs() > 0.5 {
        live.height = rect.height();
        ui.ctx().request_repaint();
    }
    let fold_at = Rect::from_center_size(
        pos2(
            rect.right() - f32::from(CARD_PAD_X) - FOLD_W / 2.0,
            rect.top() + 20.0 + HEADER_H / 2.0,
        ),
        vec2(FOLD_W, FOLD_W),
    );
    #[cfg(test)]
    live.fold_at.set(Some(fold_at));
    if fold_button(ui, fold_at).clicked() {
        live.fold();
        ui.ctx().request_repaint();
        return Effect::Nothing;
    }
    if let Some(row) = drawn.clicked.or(multi_click) {
        let chosen = live.card.choose(row);
        if chosen == Effect::TypeOther {
            live.focus_other = true;
            ui.ctx().request_repaint();
        }
    }
    let pressed_in = ui.input(|i| i.pointer.any_pressed())
        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| {
            rect.contains(at) && !drawn.field.is_some_and(|field| field.contains(at))
        });
    if pressed_in {
        live.reclaim = true;
        ui.ctx().request_repaint();
    }
    if drawn.sent.is_some() {
        live.focus_other = false;
        if live.card.is_last() {
            if live.card.can_send() {
                effect = live.card.send();
            }
        } else if live.card.answered() {
            live.card.next();
            live.reclaim = true;
            ui.ctx().request_repaint();
        }
    }
    if focus.has_focus() {
        ui.ctx().memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    vertical_arrows: true,
                    horizontal_arrows: false,
                    tab: false,
                    escape: false,
                },
            );
        });
    }
    if focus.has_focus() {
        for key in read_keys(ui, true) {
            let keyed = live.card.key(key);
            if keyed == Effect::TypeOther {
                live.focus_other = true;
                ui.ctx().request_repaint();
            }
            if matches!(keyed, Effect::Send(_))
                || matches!(keyed, Effect::GoWithPicks) && live.picks > 0
            {
                effect = keyed;
            }
        }
    }
    effect
}

fn fold_button(ui: &mut Ui, at: Rect) -> Response {
    let mut child = ui.new_child(UiBuilder::new().max_rect(at));
    let response = icon_button(&mut child, "", "Fold", Size::Compact);
    let center = response.rect.center();
    let stroke = Stroke::new(1.5, brand::soft());
    let painter = ui.painter();
    painter.line_segment([center + vec2(-4.0, 1.5), center + vec2(0.0, -2.5)], stroke);
    painter.line_segment([center + vec2(0.0, -2.5), center + vec2(4.0, 1.5)], stroke);
    response
}

fn options_text(count: usize) -> String {
    if count == 1 { "1 option".to_owned() } else { format!("{count} options") }
}

/// The folded line's button that answers with the agent's picks: the pick's own words when it is the
/// only waiting one, else how many picks it takes.
fn go_with_label(live: &Live) -> Option<String> {
    if live.picks == 0 {
        return None;
    }
    let question = live.card.question();
    let pick = match question.picks().as_slice() {
        [only] if live.picks == 1 && live.card.count() == 1 => {
            tidewatch_core::text::clip(question.options[*only].shown(), GO_WITH_CHARS)
        }
        _ => tidewatch_core::text::plural(live.picks, "pick", "picks"),
    };
    Some(format!("Go with {pick}"))
}

/// The folded card: one line over the reply box that says who asks what, with an Answer button and,
/// when the agent marked a pick, a button that answers with it and leaves the card folded. It takes
/// no keys except Enter, and only while the reply box is empty and nothing else holds the keyboard.
fn folded_line(
    ui: &mut Ui,
    dock: Rect,
    live: &mut Live,
    profile: &str,
    reply_empty: bool,
) -> Effect {
    let region = Rect::from_min_size(
        pos2(dock.left() + INSET, dock.bottom() - FOLDED_H),
        vec2(dock.width() - 2.0 * INSET, FOLDED_H),
    );
    let id = ui.id().with(("question-fold", live.seq));
    #[cfg(test)]
    {
        live.rects.borrow_mut().clear();
        live.rects.borrow_mut().push(region);
    }
    let line = ui.interact(region, id, Sense::click());
    let (headline, detail) = headlines(live.card.question(), live.why.as_deref());
    let mut tip = headline.clone();
    if let Some(detail) = detail {
        tip = format!("{tip}\n{detail}");
    }
    let line = line.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    let painter = ui.painter().clone();
    let radius = CornerRadius::same(FOLDED_RADIUS);
    painter.rect(
        region,
        radius,
        brand::item(),
        Stroke::new(1.0, brand::item_line()),
        StrokeKind::Inside,
    );
    let bar = Rect::from_min_size(region.min, vec2(FOLDED_BAR, region.height()));
    painter.with_clip_rect(bar).rect_filled(region, radius, brand::orange());
    let mid = region.center().y;
    paint_dot(
        &painter,
        pos2(region.left() + FOLDED_BAR + FOLDED_PAD + DOT / 2.0, mid),
        brand::orange(),
    );
    let text_left = region.left() + FOLDED_BAR + FOLDED_PAD + DOT + 8.0;
    let button_w = Size::Compact.pad() * 2.0
        + painter
            .layout_no_wrap("Answer".to_owned(), body(Size::Compact.font()), brand::text())
            .size()
            .x;
    let answer_left = region.right() - FOLDED_GAP - button_w;
    let go_with = go_with_label(live).map(|label| {
        let width = crate::screen_kit::button_width(ui, &label, Size::Compact);
        (label, width)
    });
    let go_with = go_with.filter(|(_, width)| {
        answer_left - FOLDED_GAP - width - FOLDED_GAP - text_left >= FOLDED_MIN_TEXT
    });
    let button_left =
        go_with.as_ref().map_or(answer_left, |(_, width)| answer_left - FOLDED_GAP - width);
    let meta = options_text(live.card.question().options.len());
    let meta_galley = painter.layout_no_wrap(meta, body(TEXT_TAG), brand::muted());
    let meta_left = button_left - FOLDED_GAP - meta_galley.size().x;
    let shows_meta = meta_left - FOLDED_GAP - text_left >= FOLDED_MIN_TEXT;
    let text_right = if shows_meta { meta_left } else { button_left } - FOLDED_GAP;
    let mut job = LayoutJob::default();
    job.append(
        &format!("{profile} asks:"),
        0.0,
        TextFormat::simple(heading(TEXT_BODY), brand::text()),
    );
    job.append(&format!(" {headline}"), 0.0, TextFormat::simple(body(TEXT_BODY), brand::text()));
    job.wrap = egui::text::TextWrapping::truncate_at_width((text_right - text_left).max(1.0));
    let galley = painter.layout_job(job);
    painter.galley(pos2(text_left, mid - galley.size().y / 2.0), galley, brand::text());
    if shows_meta {
        painter.galley(
            pos2(meta_left, mid - meta_galley.size().y / 2.0),
            meta_galley,
            brand::muted(),
        );
    }
    let button_at = |left: f32, width: f32| {
        Rect::from_min_size(
            pos2(left, mid - Size::Compact.height() / 2.0),
            vec2(width, Size::Compact.height()),
        )
    };
    let took_picks = go_with.is_some_and(|(label, width)| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(button_at(button_left, width)));
        quiet_button(&mut child, &label, true, Size::Compact)
            .on_hover_text(format!("Answer with {profile}'s pick, without opening the card"))
            .clicked()
    });
    let mut child = ui.new_child(UiBuilder::new().max_rect(button_at(answer_left, button_w)));
    let answer = primary_button(&mut child, "Answer", true, Size::Compact).clicked();
    let enter = reply_empty
        && (ui.ctx().memory(egui::Memory::focused).is_none()
            || ui.ctx().egui_wants_keyboard_input())
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    if took_picks {
        return Effect::GoWithPicks;
    }
    if answer || line.clicked() || enter {
        live.open();
        ui.ctx().request_repaint();
    }
    Effect::Nothing
}

fn paint_question_icon(painter: &Painter, center: Pos2, ink: Color32) {
    let scale = 14.0 / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * scale;
    let stroke = Stroke::new(1.3, ink);
    painter.circle_stroke(at(12.0, 12.0), 9.0 * scale, stroke);
    let arc: Vec<Pos2> = (0..=16)
        .map(|step| {
            let angle = (180.0_f32 + 15.4 * step as f32).to_radians();
            at(12.0 + 2.5 * angle.cos(), 9.5 + 2.5 * angle.sin())
        })
        .collect();
    painter.add(Shape::line(arc, stroke));
    painter.add(Shape::line(vec![at(13.0, 11.8), at(12.0, 13.3), at(12.0, 14.0)], stroke));
    painter.circle_filled(at(12.0, 17.2), 0.8, ink);
}

/// One answer in its own row: a teal check and the answer (or a faint note), with `label` at the
/// right.
fn answer_row(ui: &mut Ui, answer: Option<&str>, note: &str, label: &str) {
    let width = ui.available_width();
    let painter = ui.painter().clone();
    let label_galley = (!label.is_empty())
        .then(|| painter.layout_no_wrap(label.to_owned(), body(12.0), brand::faint()));
    let lead = if answer.is_some() { 26.0 } else { 0.0 };
    let side = f32::from(ANSWER_ROW_PAD_X) * 2.0 + 2.0;
    let label_w = label_galley.as_ref().map_or(0.0, |galley| galley.size().x + 12.0);
    let (text, ink, font) = match answer {
        Some(answer) => (answer, brand::text(), heading(TEXT_TITLE)),
        None => (note, brand::faint(), body(14.0)),
    };
    let galley =
        painter.layout(text.to_owned(), font, ink, (width - side - lead - label_w).max(60.0));
    let pad = f32::from(ANSWER_ROW_PAD_Y) * 2.0 + 2.0;
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, galley.size().y.max(16.0) + pad), Sense::hover());
    painter.rect(
        rect,
        CornerRadius::same(ROW_RADIUS),
        brand::sunken(),
        Stroke::new(1.0, brand::item_line()),
        StrokeKind::Inside,
    );
    let left = rect.left() + f32::from(ANSWER_ROW_PAD_X) + 1.0;
    if answer.is_some() {
        paint_tick(&painter, pos2(left + 8.0, rect.center().y), brand::teal());
    }
    painter.galley(pos2(left + lead, rect.center().y - galley.size().y / 2.0), galley, ink);
    if let Some(galley) = label_galley {
        painter.galley(
            pos2(
                rect.right() - f32::from(ANSWER_ROW_PAD_X) - 1.0 - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            brand::faint(),
        );
    }
}

/// The summary card: each question with its answer in its own row, or a waiting or skipped note.
pub(crate) fn summary(ui: &mut Ui, row: &QuestionRow, profile: &str, time: Option<&str>) {
    let (pairs, note, label): (Vec<(String, Option<String>)>, String, &str) = match &row.asked {
        Asked::Answered(pairs) => (
            pairs.iter().map(|(q, a)| (q.clone(), Some(a.clone()))).collect(),
            String::new(),
            "Your answer",
        ),
        Asked::Sent(pairs) => (
            pairs.iter().map(|(q, a)| (q.clone(), Some(a.clone()))).collect(),
            String::new(),
            "Sending...",
        ),
        Asked::Declined => (
            row.questions.iter().map(|q| (q.text.clone(), None)).collect(),
            format!("Skipped, {profile} picks"),
            "",
        ),
        Asked::Ended => (
            row.questions.iter().map(|q| (q.text.clone(), None)).collect(),
            format!("No answer in time, {profile} went on"),
            "",
        ),
        Asked::Closed => (
            row.questions.iter().map(|q| (q.text.clone(), None)).collect(),
            format!("Closed in the terminal, {profile} went on"),
            "",
        ),
        Asked::Pending => (
            row.questions.iter().map(|q| (q.text.clone(), None)).collect(),
            "Waiting for your answer".to_owned(),
            "",
        ),
    };
    card_frame(18, 20).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = SECTION_GAP;
        let (head, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
        let painter = ui.painter();
        paint_question_icon(painter, pos2(head.left() + 7.0, head.center().y), brand::muted());
        let galley = painter.layout_no_wrap("Question".to_owned(), body(12.0), brand::muted());
        painter.galley(
            pos2(head.left() + 22.0, head.center().y - galley.size().y / 2.0),
            galley,
            brand::muted(),
        );
        if let Some(time) = time {
            let galley = painter.layout_no_wrap(time.to_owned(), body(12.0), brand::faint());
            painter.galley(
                pos2(head.right() - galley.size().x, head.center().y - galley.size().y / 2.0),
                galley,
                brand::faint(),
            );
        }
        for (question, answer) in &pairs {
            ui.label(
                egui::RichText::new(question)
                    .font(body(TEXT_BODY))
                    .color(brand::soft())
                    .line_height(Some(23.0)),
            );
            answer_row(ui, answer.as_deref(), &note, label);
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PermissionClick {
    Answer(Answer),
    SwitchToTerminal,
}

/// The permission card in the strip above the reply box: what needs an OK in plain words, the
/// command, and the answers the CLI takes. `answers` is empty for a CLI whose keys are not verified.
pub(crate) fn permission_card(
    ui: &mut Ui,
    strip: Rect,
    tool: Option<(&str, &str)>,
    time: Option<&str>,
    answers: &[Answer],
) -> Option<PermissionClick> {
    let card = strip.shrink2(vec2(INSET, 0.0));
    let mut clicked = None;
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = SECTION_GAP;
    card_frame(18, 20).show(&mut child, |ui| {
        ui.set_width(card.width() - 2.0 * f32::from(CARD_PAD_X) - 2.0);
        let (head, label_right) = card_header(ui, "Needs your OK", brand::orange());
        let painter = ui.painter();
        if let Some((name, _)) = tool {
            let words = format!("\u{b7} {}", reader_turns::permission_words(ToolKind::of(name)));
            let galley = painter.layout_no_wrap(words, body(12.0), brand::faint());
            painter.galley(
                pos2(label_right + 6.0, head.center().y - galley.size().y / 2.0),
                galley,
                brand::faint(),
            );
        }
        if let Some(time) = time {
            let galley = painter.layout_no_wrap(time.to_owned(), body(12.0), brand::faint());
            painter.galley(
                pos2(head.right() - galley.size().x, head.center().y - galley.size().y / 2.0),
                galley,
                brand::faint(),
            );
        }
        if let Some((name, command)) = tool.filter(|(_, command)| !command.is_empty()) {
            let (rect, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), PERMISSION_COMMAND_H - SECTION_GAP),
                Sense::hover(),
            );
            ui.painter().rect(
                rect,
                CornerRadius::same(ROW_RADIUS),
                brand::sunken(),
                Stroke::new(1.0, brand::item_line()),
                StrokeKind::Inside,
            );
            let mut x = rect.left() + 15.0;
            if ToolKind::of(name) == ToolKind::Command {
                let dollar =
                    ui.painter().layout_no_wrap("$".to_owned(), mono(13.0), brand::faint());
                ui.painter().galley(
                    pos2(x, rect.center().y - dollar.size().y / 2.0),
                    dollar.clone(),
                    brand::faint(),
                );
                x += dollar.size().x + 10.0;
            }
            let galley = ellipsized(
                ui.painter(),
                command,
                mono(13.0),
                brand::text(),
                rect.right() - 15.0 - x,
            );
            ui.painter().galley(
                pos2(x, rect.center().y - galley.size().y / 2.0),
                galley,
                brand::text(),
            );
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for answer in answers {
                let response = match answer {
                    Answer::Allow => primary_button(ui, "Allow once", true, Size::Compact),
                    Answer::Deny => crate::screen_kit::danger_button(ui, "Deny", Size::Compact),
                };
                if response.clicked() {
                    clicked = Some(PermissionClick::Answer(*answer));
                }
            }
            let label =
                if answers.is_empty() { "Answer it in the terminal" } else { "Open in terminal" };
            let width = crate::screen_kit::button_width(ui, label, Size::Compact);
            ui.add_space((ui.available_width() - width).max(0.0));
            if quiet_button(ui, label, true, Size::Compact).clicked() {
                clicked = Some(PermissionClick::SwitchToTerminal);
            }
        });
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, TextEdit};

    fn option(label: &str) -> QuestionOption {
        QuestionOption::new(label)
    }

    fn opened(mut live: Live) -> Live {
        live.open();
        live.reclaim = false;
        live
    }

    fn live() -> Live {
        opened(Live::new(
            7,
            Card::new(vec![
                Question {
                    text: "Where?".into(),
                    header: Some("Retry".into()),
                    decision: None,
                    select: Select::Single,
                    options: vec![option("Stage"), option("Run")],
                },
                Question {
                    text: "Which?".into(),
                    header: None,
                    decision: None,
                    select: Select::Multi,
                    options: vec![option("Unit"), option("Lints"), option("UI")],
                },
            ]),
        ))
    }

    struct Screen {
        ctx: egui::Context,
        live: Live,
        composer: String,
        composer_focus: bool,
        grab: bool,
        effects: Vec<Effect>,
        width: f32,
        texts: Vec<(String, Rect)>,
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    impl Screen {
        fn new() -> Self {
            Self {
                ctx: crate::fonts::test_context(),
                live: live(),
                composer: String::new(),
                composer_focus: false,
                grab: true,
                effects: Vec::new(),
                width: 700.0,
                texts: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width, 800.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let Self { ctx, live, composer, composer_focus, grab, effects, width, texts } = self;
            let out = ctx.run_ui(raw, |ui| {
                let dock = Rect::from_min_max(pos2(0.0, 0.0), pos2(*width, 740.0));
                let field = Rect::from_min_size(pos2(14.0, 750.0), vec2(600.0, 30.0));
                let response =
                    ui.put(field, TextEdit::singleline(composer).id(Id::new("composer")));
                if std::mem::take(composer_focus) {
                    response.request_focus();
                }
                let effect = live_card(ui, dock, live, "Builder", *grab);
                effects.push(effect);
            });
            *texts = out
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Text(text) => {
                        Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
                    }
                    _ => None,
                })
                .collect();
            self.grab = false;
        }

        fn folded() -> Self {
            let mut screen = Self::new();
            screen.live.fold();
            screen
        }

        fn text(&self, text: &str) -> Option<Rect> {
            self.texts.iter().find(|(shown, _)| shown.contains(text)).map(|(_, rect)| *rect)
        }

        fn settle(&mut self) {
            for _ in 0..3 {
                self.frame(vec![]);
            }
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn rects(&self) -> Vec<Rect> {
            self.live.rects.borrow().clone()
        }

        fn sent(&self) -> bool {
            self.effects.iter().any(|effect| matches!(effect, Effect::Send(_)))
        }
    }

    #[test]
    fn a_click_picks_an_option_and_the_number_keys_work_once_the_card_has_the_keyboard() {
        let mut screen = Screen::new();
        screen.settle();
        let rects = screen.rects();
        assert_eq!(rects.len(), 2, "two options are drawn");
        screen.click(rects[1].center());
        assert!(screen.live.card.is_picked(1));
        screen.frame(vec![key(Key::Num1, Modifiers::NONE)]);
        assert!(screen.live.card.is_picked(0) && !screen.live.card.is_picked(1));
    }

    #[test]
    fn keys_go_to_the_composer_and_never_to_the_card_while_it_has_focus() {
        let mut screen = Screen::new();
        screen.grab = false;
        screen.composer_focus = true;
        screen.settle();
        screen.frame(vec![key(Key::Num1, Modifiers::NONE), Event::Text("1".into())]);
        screen.frame(vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert_eq!(screen.composer, "1");
        assert_eq!(screen.live.card.step(), 0);
        assert!(!screen.live.card.is_picked(0));
        assert!(!screen.sent());
    }

    #[test]
    fn the_card_takes_the_keyboard_when_it_appears_and_enter_and_command_enter_work() {
        let mut screen = Screen::new();
        screen.settle();
        screen.frame(vec![key(Key::Num2, Modifiers::NONE)]);
        assert!(screen.live.card.is_picked(1));
        screen.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(screen.live.card.step(), 1);
        screen.frame(vec![key(Key::Space, Modifiers::NONE)]);
        screen.frame(vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert!(screen.sent(), "send needs the multiple choice ticked");
        let Some(Effect::Send(given)) =
            screen.effects.iter().find(|e| matches!(e, Effect::Send(_)))
        else {
            panic!("no send")
        };
        assert_eq!(given[0].picked, [1]);
        assert_eq!(given[1].picked, [0]);
    }

    #[test]
    fn clicking_outside_the_card_gives_the_keyboard_back() {
        let mut screen = Screen::new();
        screen.settle();
        screen.click(pos2(300.0, 765.0));
        screen.frame(vec![key(Key::Num1, Modifiers::NONE)]);
        assert!(!screen.live.card.is_picked(0));
    }

    fn single_choice_screen() -> Screen {
        let mut screen = Screen::new();
        screen.live = opened(Live::new(
            9,
            Card::new(vec![Question {
                text: "Where?".into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![option("Stage"), option("Run")],
            }]),
        ));
        screen
    }

    fn the_box_has_the_keyboard(screen: &Screen) -> bool {
        screen.ctx.memory(egui::Memory::focused).is_some_and(|id| id != Id::new("composer"))
            && screen.live.card.other_is_on()
    }

    #[test]
    fn picking_something_else_opens_a_multi_line_box_that_takes_the_keyboard_once() {
        let mut screen = single_choice_screen();
        screen.settle();
        let before = screen.live.height;
        screen.frame(vec![key(Key::Num3, Modifiers::NONE)]);
        screen.settle();
        assert!(the_box_has_the_keyboard(&screen));
        assert!(screen.live.height > before, "the row grew to hold the box");
        screen.frame(vec![Event::Text("first".into())]);
        screen.frame(vec![key(Key::Enter, Modifiers::SHIFT)]);
        screen.frame(vec![Event::Text("second".into())]);
        assert_eq!(screen.live.card.typed_mut(), "first\nsecond");
        assert!(!screen.sent(), "Shift+Enter is a new line, not a send");
    }

    #[test]
    fn the_something_else_box_has_no_send_of_its_own_beside_the_cards_send_answer() {
        let mut screen = single_choice_screen();
        screen.settle();
        screen.frame(vec![key(Key::Num3, Modifiers::NONE)]);
        screen.settle();
        screen.frame(vec![Event::Text("ship it".into())]);
        screen.frame(Vec::new());
        let sends: Vec<&str> = screen
            .texts
            .iter()
            .map(|(text, _)| text.as_str())
            .filter(|text| text.starts_with("Send"))
            .collect();
        assert_eq!(sends, ["Send answer"]);
    }

    #[test]
    fn command_enter_in_the_something_else_box_sends_the_typed_answer() {
        let mut screen = single_choice_screen();
        screen.settle();
        screen.frame(vec![key(Key::Num3, Modifiers::NONE)]);
        screen.settle();
        screen.frame(vec![Event::Text("ship it".into())]);
        screen.frame(vec![key(Key::Enter, Modifiers::COMMAND)]);
        let Some(Effect::Send(given)) =
            screen.effects.iter().find(|e| matches!(e, Effect::Send(_)))
        else {
            panic!("no send")
        };
        assert_eq!(given[0].other.as_deref(), Some("ship it"));
        assert_eq!(given[0].picked, Vec::<usize>::new());
    }

    #[test]
    fn number_keys_pick_options_until_the_something_else_box_has_the_keyboard_then_they_type() {
        let mut screen = single_choice_screen();
        screen.settle();
        screen.frame(vec![key(Key::Num2, Modifiers::NONE)]);
        assert!(screen.live.card.is_picked(1));
        screen.frame(vec![key(Key::Num1, Modifiers::NONE)]);
        assert!(screen.live.card.is_picked(0));
        screen.frame(vec![key(Key::Num3, Modifiers::NONE)]);
        screen.settle();
        screen.frame(vec![key(Key::Num1, Modifiers::NONE), Event::Text("1".into())]);
        assert!(!screen.live.card.is_picked(0));
        assert_eq!(screen.live.card.typed_mut(), "1");
    }

    #[test]
    fn typing_in_something_else_picks_it_and_the_digits_land_in_the_field() {
        let mut screen = Screen::new();
        screen.settle();
        screen.frame(vec![key(Key::Num3, Modifiers::NONE)]);
        screen.settle();
        screen.frame(vec![Event::Text("45".into())]);
        assert!(screen.live.card.other_is_on());
        assert_eq!(screen.live.card.typed_mut(), "45");
        assert!(!screen.live.card.is_picked(0));
    }

    fn picks_screen() -> Screen {
        let mut screen = Screen::new();
        screen.live = opened(Live::new(
            8,
            Card::new(vec![Question {
                text: "Which storage?".into(),
                header: None,
                decision: Some("Pick where the retry count is kept.".into()),
                select: Select::Single,
                options: vec![
                    QuestionOption {
                        tradeoff: Some("Simple, but every stage shares one count.".into()),
                        ..option("On the run")
                    },
                    QuestionOption {
                        tradeoff: Some("A bit more code, each stage counts alone.".into()),
                        top_pick: true,
                        ..option("On the stage")
                    },
                ],
            }]),
        ));
        screen
    }

    #[test]
    fn the_pick_is_preselected_and_enter_with_the_command_key_sends_it_untouched() {
        let mut screen = picks_screen();
        screen.settle();
        assert!(screen.live.card.is_picked(1));
        assert_eq!(screen.live.card.cursor(), 1);
        screen.frame(vec![key(Key::Enter, Modifiers::COMMAND)]);
        let Some(Effect::Send(given)) =
            screen.effects.iter().find(|e| matches!(e, Effect::Send(_)))
        else {
            panic!("no send")
        };
        assert_eq!(given[0].picked, [1]);
    }

    #[test]
    fn g_goes_with_the_picks_only_when_the_tab_has_some_waiting() {
        let mut screen = picks_screen();
        screen.settle();
        screen.frame(vec![key(Key::G, Modifiers::NONE)]);
        assert!(!screen.effects.contains(&Effect::GoWithPicks));
        screen.live.picks = 2;
        screen.frame(vec![key(Key::G, Modifiers::NONE)]);
        assert!(screen.effects.contains(&Effect::GoWithPicks));
    }

    #[test]
    fn the_decision_and_the_tradeoffs_make_the_card_taller_than_the_bare_one() {
        let mut decided = picks_screen();
        decided.settle();
        let bare = {
            let mut screen = picks_screen();
            screen.live = opened(Live::new(
                9,
                Card::new(vec![Question {
                    text: "Which storage?".into(),
                    header: None,
                    decision: None,
                    select: Select::Single,
                    options: vec![option("On the run"), option("On the stage")],
                }]),
            ));
            screen.settle();
            screen.live.height
        };
        assert!(decided.live.height > bare, "{} vs {bare}", decided.live.height);
    }

    #[test]
    fn the_headline_is_the_decision_over_the_question_or_the_question_alone() {
        let mut q = Question {
            text: "Which storage?".into(),
            header: None,
            decision: None,
            select: Select::Single,
            options: vec![option("a"), option("b")],
        };
        assert_eq!(headlines(&q, None), ("Which storage?".to_owned(), None));
        q.decision = Some("Pick where the count lives.".into());
        assert_eq!(
            headlines(&q, None),
            ("Pick where the count lives.".to_owned(), Some("Which storage?".to_owned()))
        );
        q.decision = Some("Which storage?".into());
        assert_eq!(headlines(&q, None), ("Which storage?".to_owned(), None));
    }

    #[test]
    fn a_card_in_a_short_window_scrolls_its_options_instead_of_growing_past_the_dock() {
        let mut screen = Screen::new();
        screen.settle();
        assert!(screen.live.height <= 740.0);
    }

    #[test]
    fn the_answered_card_stacks_the_question_over_the_answer_row() {
        let ctx = crate::fonts::test_context();
        let row = QuestionRow {
            questions: Vec::new(),
            asked: Asked::Answered(vec![("Which retry?".into(), "Backoff".into())]),
            origin: crate::reader_rows::Origin::Claude,
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 400.0))),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| summary(ui, &row, "Builder", Some("12:41")));
            texts = out
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos)),
                    _ => None,
                })
                .collect();
        }
        let at = |want: &str| texts.iter().find(|(text, _)| text == want).map(|(_, pos)| *pos);
        let (question, answer) = (at("Which retry?").unwrap(), at("Backoff").unwrap());
        assert!(answer.y > question.y + 10.0, "the answer sits below the question");
        assert!(at("Question").is_some() && at("12:41").is_some() && at("Your answer").is_some());
    }

    #[test]
    fn a_new_question_opens_folded_at_one_44_px_line_over_the_reply_box() {
        let mut screen = Screen::new();
        screen.live = Live::new(3, screen.live.card.clone());
        assert!(screen.live.is_folded());
        assert_eq!(screen.live.height(), FOLDED_H + ROW_GAP);
        screen.settle();
        let rects = screen.rects();
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].height(), 44.0);
        assert_eq!(rects[0].bottom(), 740.0);
        assert_eq!(rects[0].width(), 700.0 - 2.0 * INSET);
        assert!(screen.text("Builder asks:").is_some());
        assert!(screen.text("2 options").is_some());
    }

    #[test]
    fn the_folded_line_counts_a_single_option_in_the_singular() {
        assert_eq!(options_text(1), "1 option");
        assert_eq!(options_text(3), "3 options");
    }

    #[test]
    fn the_answer_button_opens_the_full_card() {
        let mut screen = Screen::folded();
        screen.settle();
        let answer = screen.text("Answer").expect("the button").center();
        screen.click(answer);
        screen.settle();
        assert!(!screen.live.is_folded());
        assert_eq!(screen.rects().len(), 2, "the two options are drawn");
    }

    #[test]
    fn a_folded_card_with_a_top_pick_takes_it_in_one_click_without_opening() {
        let mut screen = picks_screen();
        screen.live.fold();
        screen.live.picks = 1;
        screen.settle();
        assert!(screen.text("Answer").is_some());
        let go = screen.text("Go with On the stage").expect("the pick's button").center();
        screen.click(go);
        assert!(screen.effects.contains(&Effect::GoWithPicks), "{:?}", screen.effects);
        assert!(screen.live.is_folded(), "the card stays folded");
        screen.live.picks = 3;
        screen.effects.clear();
        screen.settle();
        assert!(screen.text("Go with 3 picks").is_some(), "{:?}", screen.texts);
    }

    #[test]
    fn a_folded_card_without_a_top_pick_offers_only_answer() {
        let mut screen = Screen::folded();
        screen.settle();
        assert!(screen.text("Go with").is_none(), "{:?}", screen.texts);
        assert!(screen.text("Answer").is_some());
    }

    #[test]
    fn a_click_on_the_line_opens_the_full_card() {
        let mut screen = Screen::folded();
        screen.settle();
        screen.click(pos2(200.0, 720.0));
        assert!(!screen.live.is_folded());
    }

    #[test]
    fn digit_keys_and_the_other_card_keys_do_nothing_while_folded_and_pick_once_open() {
        let mut screen = Screen::folded();
        screen.settle();
        for pressed in [Key::Num1, Key::Num2, Key::Space, Key::ArrowDown, Key::G] {
            screen.frame(vec![key(pressed, Modifiers::NONE)]);
        }
        screen.frame(vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert!(screen.live.is_folded());
        assert!(!screen.live.card.is_picked(0) && !screen.live.card.is_picked(1));
        assert_eq!(screen.live.card.cursor(), 0);
        assert_eq!(screen.effects.iter().filter(|e| **e != Effect::Nothing).count(), 0);
        screen.live.open();
        screen.settle();
        screen.frame(vec![key(Key::Num2, Modifiers::NONE)]);
        assert!(screen.live.card.is_picked(1));
    }

    #[test]
    fn the_fold_button_folds_the_open_card_again() {
        let mut screen = Screen::new();
        screen.settle();
        assert!(!screen.live.is_folded());
        let at = screen.live.fold_at.get().expect("the fold button").center();
        screen.click(at);
        assert!(screen.live.is_folded());
        screen.settle();
        assert_eq!(screen.rects().len(), 1);
        assert_eq!(screen.live.height(), FOLDED_H + ROW_GAP);
    }

    #[test]
    fn enter_opens_the_folded_card_only_while_the_reply_box_is_empty() {
        let mut screen = Screen::folded();
        screen.composer_focus = true;
        screen.settle();
        screen.grab = false;
        screen.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(screen.live.is_folded(), "a reply box with text keeps its Enter");
        screen.grab = true;
        screen.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!screen.live.is_folded());
    }

    #[test]
    fn enter_opens_the_folded_card_when_nothing_holds_the_keyboard() {
        let mut screen = Screen::folded();
        screen.settle();
        screen.grab = true;
        screen.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!screen.live.is_folded());
    }

    #[test]
    fn the_folded_line_keeps_its_texts_inside_the_column_at_420_and_1400_px() {
        for width in [420.0, 1400.0] {
            let mut screen = Screen::folded();
            screen.width = width;
            screen.live.card = Card::new(vec![Question {
                text: "The show merge refuses 146682 into 60968 because their seasons do not \
                       match. How should we finish the show-level part?"
                    .into(),
                header: None,
                decision: None,
                select: Select::Single,
                options: vec![option("Stage"), option("Run"), option("Both")],
            }]);
            screen.settle();
            let line = screen.rects()[0];
            let answer = screen.text("Answer").expect("the button");
            let asks = screen.text("Builder asks:").expect("the question");
            assert!(line.contains_rect(answer), "{width}: {answer:?} in {line:?}");
            assert!(line.contains_rect(asks), "{width}: {asks:?} in {line:?}");
            if let Some(meta) = screen.text("options") {
                assert!(line.contains_rect(meta), "{width}: {meta:?} in {line:?}");
                assert!(asks.right() <= meta.left(), "{width}: the question meets the count");
            }
            assert!(asks.right() <= answer.left(), "{width}: the question meets the button");
        }
    }

    fn drawn_texts(row: &QuestionRow) -> Vec<String> {
        let ctx = crate::fonts::test_context();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 400.0))),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| summary(ui, row, "Builder", None));
            texts = out
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    #[test]
    fn an_answer_card_says_whose_answer_it_is() {
        let row = QuestionRow {
            questions: Vec::new(),
            asked: Asked::Answered(vec![("Which retry?".into(), "Backoff".into())]),
            origin: crate::reader_rows::Origin::Claude,
        };
        let texts = drawn_texts(&row);
        assert!(texts.contains(&"Your answer".to_owned()));
        assert!(!texts.iter().any(|text| text.contains("Tidewatch")));
    }
}
