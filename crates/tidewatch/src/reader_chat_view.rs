//! Draws the Reader's chat: the user's messages as right-aligned bubbles beside the owner's face,
//! slash commands and their output, and the pieces an agent turn shares with `turn_view` (the face,
//! the meta line, the bubble's sizes, the pending pill).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::epaint::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Label, Layout, Margin, OutputCommand, Painter,
    Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, pos2, vec2,
};
use jiff::tz::TimeZone;
use tidewatch_core::question;
use tidewatch_core::sent::Record;
use tidewatch_core::user_markup::{self, TaskResult};

use crate::agent_avatar::{Face, paint_face};
use crate::brand;
use crate::bubble_toolbar::{self, BubbleAction};
use crate::code_block::{self, Look};
use crate::emoji_motion;
use crate::emoji_text;
use crate::job_model::clock_label;
use crate::light::{self, Lift};
use crate::link_text::{Laid, Text};
use crate::links;
use crate::long_step::LongStep;
use crate::me_face;
use crate::pictures::{self, Source};
use crate::progress_ring::paint_spinner;
use crate::reader_markdown::{self, Piece};
use crate::reader_rows::{Kind, Row, ToolKind};
use crate::reader_sent::Standing;
use crate::reader_view::ellipsized;
use crate::screen_kit::TEXT_TAG;
use crate::screen_kit::{body, mono};
use crate::tidewatch_view::{self, Click};
use crate::token_view;
use crate::tokens;

pub(crate) const BODY_PX: f32 = 16.0;
const CODE_EM: f32 = 0.88;
const HEADING_PX: f32 = 22.0;
const USER_SHARE: f32 = 0.62;
const AGENT_SHARE: f32 = 0.82;
const AVATAR: f32 = 32.0;
pub(crate) const AVATAR_GAP: f32 = 12.0;
/// Where the agent's text starts, beside its face.
pub(crate) const TEXT_LEFT: f32 = AVATAR + AVATAR_GAP;
pub(crate) const META_H: f32 = 16.0;
const QUEUED_OPACITY: f32 = 0.55;
const QUEUED_SPIN: f32 = 11.0;
const QUEUED_GAP: f32 = 6.0;
pub(crate) const META_GAP: f32 = 6.0;
pub(crate) const OUTER: f32 = 10.0;
pub(crate) const LIVE_H: f32 = 32.0;
const USER_PAD: Margin = Margin { left: 16, right: 16, top: 10, bottom: 10 };
const USER_RADIUS: CornerRadius = CornerRadius { nw: 16, ne: 16, se: 4, sw: 16 };
fn user_fill() -> Color32 {
    brand::teal_nav()
}
const LIST_SLACK: f32 = 32.0;
const TEXT_SLACK: f32 = 8.0;
const NOTE_GAP: f32 = 6.0;
const ANSWER_QUESTION_PX: f32 = 14.0;
const ANSWER_HEAD_PX: f32 = 12.0;
const ANSWER_PX: f32 = crate::screen_kit::TEXT_TITLE;
const ANSWER_LEAD: f32 = 22.0;
const ANSWER_PAIR_GAP: f32 = 12.0;
const ANSWER_LINE_GAP: f32 = 6.0;

/// What a drawn turn needs besides its rows.
pub(crate) struct Scene<'a> {
    pub(crate) root: Option<&'a Path>,
    pub(crate) pastes: Option<&'a Path>,
    pub(crate) profile: &'a str,
    pub(crate) face: Option<&'a Face>,
    pub(crate) zone: &'a TimeZone,
    pub(crate) now_ms: i64,
    /// Messages stamped at or after this arrived while the tab was open, so their emoji play.
    pub(crate) fresh_after_ms: Option<i64>,
    /// A tool call waits for the user's permission.
    pub(crate) waiting: bool,
    /// The running call that has run for long.
    pub(crate) long_step: Option<&'a LongStep>,
    /// When the owner left, while the line over what came since is on screen.
    pub(crate) left_ms: Option<i64>,
    /// Set in a sub-agent's chat: who wrote its prompt.
    pub(crate) parent: Option<Parent<'a>>,
}

/// Whether a message stamped `at_ms` came in after the tab started (`after_ms`), not from history.
pub(crate) fn is_fresh(at_ms: Option<i64>, after_ms: Option<i64>) -> bool {
    at_ms.zip(after_ms).is_some_and(|(at, after)| at >= after)
}

/// The "Jump to latest" pill, drawn at the top left of `slot`: an opaque fill, a 1 px line and a
/// small shadow, so the text scrolling under it does not bleed through.
pub(crate) fn jump_pill(ui: &mut Ui, slot: Rect, label: &str) -> Response {
    let size = crate::screen_kit::Size::Compact;
    let galley =
        ui.painter().layout_no_wrap(label.to_owned(), body(size.font()), brand::teal_text());
    let rect =
        Rect::from_min_size(slot.min, vec2(galley.size().x + 2.0 * size.pad(), size.height()));
    let response = ui.interact(rect, ui.id().with(("jump-pill", label)), Sense::click());
    let fill = if response.hovered() { brand::item() } else { brand::card() };
    let line = if response.hovered() { brand::field_line() } else { brand::card_line() };
    let painter = ui.painter();
    light::raised(painter, rect, size.radius(), (fill, line), Lift::Hover);
    painter.galley(rect.center() - galley.size() / 2.0, galley, brand::teal_text());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The width a user bubble may take of a column `width` wide, beside the owner's face.
pub(crate) fn user_width(width: f32) -> f32 {
    (width * USER_SHARE).round() - AVATAR - AVATAR_GAP
}

/// Where the owner's face sits: at the right edge, its bottom level with the bubble's.
fn user_face_rect(right: f32, bubble_bottom: f32) -> Rect {
    Rect::from_min_size(pos2(right - AVATAR, bubble_bottom - AVATAR), vec2(AVATAR, AVATAR))
}

/// The width of an agent turn's column (bubble and chips) beside the face.
pub(crate) fn agent_width(width: f32) -> f32 {
    (width * AGENT_SHARE).round() - AVATAR - AVATAR_GAP
}

/// Runs `add` with the chat's text sizes: 16 px body, inline code and code blocks at 0.88 em.
pub(crate) fn chat_text<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let styles = &mut ui.style_mut().text_styles;
        styles.insert(TextStyle::Body, FontId::proportional(BODY_PX));
        styles.insert(TextStyle::Monospace, FontId::monospace(BODY_PX * CODE_EM));
        styles.insert(TextStyle::Heading, FontId::proportional(HEADING_PX));
        styles.insert(TextStyle::Small, FontId::proportional(13.0));
        ui.visuals_mut().code_bg_color = brand::item();
        add(ui)
    })
    .inner
}

fn chat_repo_id() -> egui::Id {
    egui::Id::new("tidewatch.chat_repo")
}

/// The GitHub repo (`owner/name`) whose `#123` the chat drawn next links to; `None` after the chat.
pub(crate) fn set_chat_repo(ctx: &egui::Context, repo: Option<&str>) {
    let id = chat_repo_id();
    let held = ctx.data(|data| data.get_temp::<Arc<str>>(id));
    if held.as_deref() == repo {
        return;
    }
    ctx.data_mut(|data| {
        if let Some(repo) = repo {
            data.insert_temp(id, Arc::<str>::from(repo));
        } else {
            data.remove::<Arc<str>>(id);
        }
    });
}

/// An agent's message as markdown with every web link clickable (a bare URL, `localhost:5174`, a
/// URL in inline code) and no other kind of link able to open: a click on a link of another
/// scheme, whichever way it was written, is dropped before it leaves the frame.
pub(crate) fn agent_markdown(ui: &mut Ui, text: &str) {
    let repo = ui.ctx().data(|data| data.get_temp::<Arc<str>>(chat_repo_id()));
    ui.scope(|ui| {
        let ink = ui.visuals().text_color();
        let visuals = ui.visuals_mut();
        visuals.override_text_color = None;
        visuals.widgets.noninteractive.fg_stroke.color = ink;
        visuals.hyperlink_color = brand::teal_text();
        ui.style_mut().url_in_tooltip = true;
        reader_markdown::show(ui, &links::markdown(text, repo.as_deref()), Look::agent());
    });
    ui.ctx().output_mut(|out| {
        out.commands.retain(
            |command| !matches!(command, OutputCommand::OpenUrl(open) if !links::is_web_url(&open.url)),
        );
    });
}

pub(crate) fn meta(ui: &mut Ui, text: &str, align: Align) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, META_H), Sense::hover());
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text.to_owned(), body(12.0), brand::faint());
    let x = match align {
        Align::Max => rect.right() - galley.size().x,
        _ => rect.left(),
    };
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, brand::faint());
}

fn stamped(who: &str, at_ms: Option<i64>, zone: &TimeZone) -> String {
    match at_ms.and_then(|at| clock_label(at, zone)) {
        Some(at) => format!("{who} \u{b7} {at}"),
        None => who.to_owned(),
    }
}

/// Who wrote a prompt that is not the owner's: the agent that started the sub-agent reading it.
#[derive(Clone, Copy)]
pub(crate) struct Parent<'a> {
    pub(crate) name: &'a str,
    pub(crate) face: &'a Face,
}

/// A user message: a bubble at the right with the owner's face beside it, `You · 16:02` over it.
/// The text inside is markdown, left-aligned, in a bubble as wide as its text up to its share.
/// With a `parent` the owner did not write it: its name replaces `You`, its face the owner's, and
/// no actions sit under the bubble.
pub(crate) fn user(
    ui: &mut Ui,
    row: &Row,
    at_ms: Option<i64>,
    zone: &TimeZone,
    (width, pastes): (f32, Option<&Path>),
    fresh: bool,
    parent: Option<Parent<'_>>,
) -> Option<BubbleAction> {
    let voice = parent.map_or(Voice::Owner, Voice::Parent);
    user_bubble(ui, row, Meta::Stamp(at_ms, zone), (width, pastes), (fresh, voice))
}

/// Tidewatch speaks as the owner: the owner's bubble plus a badge and a reason line.
pub(crate) fn told(
    ui: &mut Ui,
    row: &Row,
    record: &Record,
    at_ms: Option<i64>,
    zone: &TimeZone,
    (width, pastes): (f32, Option<&Path>),
    fresh: bool,
) -> Option<Click> {
    let voice = Voice::Told(record);
    user_bubble(ui, row, Meta::Stamp(at_ms, zone), (width, pastes), (fresh, voice));
    tidewatch_view::actions(ui, width - AVATAR - AVATAR_GAP, record)
}

#[derive(Clone, Copy)]
enum Voice<'a> {
    Owner,
    Parent(Parent<'a>),
    Told(&'a Record),
}

fn sent_caption(record: &Record) -> String {
    format!("Sent for you \u{b7} {} \u{b7} {}", record.reason.tag(), record.footer())
}

fn caption(ui: &mut Ui, record: &Record, max_w: f32) {
    let (rect, response) = ui.allocate_exact_size(vec2(max_w, META_H), Sense::hover());
    let galley = ellipsized(ui.painter(), &sent_caption(record), body(12.0), brand::muted(), max_w);
    let x = rect.right() - galley.size().x;
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, brand::muted());
    response.on_hover_text(record.footer());
}

/// A dimmed bubble for a message the transcript does not have yet, with its standing over it.
pub(crate) fn queued(
    ui: &mut Ui,
    (text, record): (&str, Option<&Record>),
    key: u64,
    (standing, time): (Standing, f64),
    width: f32,
) -> Option<BubbleAction> {
    let row = Row {
        seq: key,
        kind: Kind::User,
        text: text.to_owned(),
        pictures: Vec::new(),
        end_turn: false,
    };
    let voice = record.map_or(Voice::Owner, Voice::Told);
    user_bubble(ui, &row, Meta::Queued(standing, time), (width, None), (false, voice))
}

/// The bubble of a question the owner asked a copy of the chat with Just ask.
pub(crate) fn asked(
    ui: &mut Ui,
    (question, at_ms): (&str, i64),
    (width, pastes): (f32, Option<&Path>),
    zone: &TimeZone,
) {
    let row = Row {
        seq: at_ms.unsigned_abs(),
        kind: Kind::User,
        text: question.to_owned(),
        pictures: Vec::new(),
        end_turn: false,
    };
    user_bubble(ui, &row, Meta::Asked(at_ms, zone), (width, pastes), (false, Voice::Owner));
}

#[derive(Clone, Copy)]
enum Meta<'a> {
    Stamp(Option<i64>, &'a TimeZone),
    Asked(i64, &'a TimeZone),
    Queued(Standing, f64),
}

fn standing_meta(ui: &mut Ui, standing: Standing, time: f64) {
    match standing {
        Standing::Waiting => queued_meta(ui, time),
        Standing::Sent => words_meta(ui, "Sent", brand::faint()),
        Standing::Received => words_meta(ui, "Received", brand::faint()),
        Standing::NotReceived => words_meta(ui, "Not received", brand::orange()),
        Standing::NotSeen => words_meta(ui, "Not seen by the agent", brand::orange()),
    }
}

fn queued_meta(ui: &mut Ui, time: f64) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, META_H), Sense::hover());
    let painter = ui.painter();
    let galley = painter.layout_no_wrap("Queued".to_owned(), body(12.0), brand::faint());
    let x = rect.right() - galley.size().x;
    let y = rect.center().y;
    painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::faint());
    paint_spinner(
        painter,
        pos2(x - QUEUED_GAP - QUEUED_SPIN / 2.0, y),
        QUEUED_SPIN,
        time,
        brand::teal(),
    );
}

fn words_meta(ui: &mut Ui, words: &str, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, META_H), Sense::hover());
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(words.to_owned(), body(12.0), color);
    let x = rect.right() - galley.size().x;
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
}

fn user_bubble(
    ui: &mut Ui,
    row: &Row,
    meta_line: Meta<'_>,
    (width, pastes): (f32, Option<&Path>),
    (fresh, voice): (bool, Voice<'_>),
) -> Option<BubbleAction> {
    ui.add_space(OUTER);
    let max_w = user_width(width);
    let said = in_the_sentence(&row.text, &row.pictures);
    let markdown = user_markup::chat_markdown(&said, &[]);
    let has_text = !markdown.trim().is_empty();
    let placed = tokens::targets(&said);
    let pictures: Vec<Source<'_>> = row
        .pictures
        .iter()
        .filter(|picture| {
            picture.number.is_none_or(|number| !placed.contains(&tokens::Target::Pasted(number)))
        })
        .map(Source::Pasted)
        .collect();
    let dim = match meta_line {
        Meta::Stamp(..) | Meta::Asked(..) => 1.0,
        Meta::Queued(..) => QUEUED_OPACITY,
    };
    let lost = matches!(meta_line, Meta::Queued(standing, _) if standing.needs_the_owner());
    let actionable =
        lost || (matches!(voice, Voice::Owner) && question::parse_answers(&row.text).is_none());
    let mut asked = None;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let right = ui.max_rect().right();
        ui.add_space(AVATAR + AVATAR_GAP);
        let column =
            ui.allocate_ui_with_layout(vec2(max_w, 0.0), Layout::top_down(Align::Max), |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                match meta_line {
                    Meta::Stamp(at_ms, zone) => {
                        let who = match voice {
                            Voice::Parent(parent) => parent.name,
                            Voice::Owner | Voice::Told(_) => "You",
                        };
                        meta(ui, &stamped(who, at_ms, zone), Align::Max);
                    }
                    Meta::Asked(at_ms, zone) => {
                        let said = format!("{} \u{b7} Just ask", stamped("You", Some(at_ms), zone));
                        meta(ui, &said, Align::Max);
                    }
                    Meta::Queued(standing, time) => standing_meta(ui, standing, time),
                }
                let meta_rect = Rect::from_min_size(
                    pos2(ui.min_rect().left(), ui.min_rect().top()),
                    vec2(max_w, META_H),
                );
                ui.set_opacity(dim);
                let mut light_slot = None;
                let shadow_slot = ui.painter().add(egui::Shape::Noop);
                let bubble = Frame::new()
                    .fill(user_fill())
                    .stroke(Stroke::new(1.0, brand::user_line()))
                    .corner_radius(USER_RADIUS)
                    .inner_margin(USER_PAD)
                    .show(ui, |ui| {
                        light_slot = Some(ui.painter().add(egui::Shape::Noop));
                        let room = max_w - f32::from(USER_PAD.left + USER_PAD.right) - 2.0;
                        if let Some(pairs) = question::parse_answers(&row.text) {
                            answers_block(ui, &pairs, room, row.seq);
                            return;
                        }
                        let measured = LayoutJob::simple(
                            markdown.clone(),
                            FontId::proportional(BODY_PX),
                            brand::text(),
                            room,
                        );
                        let natural = ui
                            .painter()
                            .layout_job(emoji_text::slot_job(ui.ctx(), measured))
                            .size()
                            .x;
                        let blocks = reader_markdown::pieces(&markdown)
                            .iter()
                            .filter_map(|piece| match piece {
                                Piece::Code { text, .. } => {
                                    Some(code_block::natural_width(ui.painter(), text))
                                }
                                Piece::Image(label) => {
                                    Some(reader_markdown::image_chip_width(ui.painter(), label))
                                }
                                Piece::Quote(text) => {
                                    Some(reader_markdown::quote_width(ui.painter(), text))
                                }
                                Piece::Markdown(_) => None,
                            })
                            .fold(0.0, f32::max);
                        let text_w =
                            user_text_width(natural, user_markup::has_indented_block(&said), room)
                                .max(blocks.min(room));
                        let chips_w = pictures::block_width(pictures.len(), room);
                        let shown_w = if has_text { text_w.max(chips_w) } else { chips_w };
                        ui.set_width(shown_w.min(room));
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.push_id(("pictures", row.seq), |ui| {
                                sent_pictures(ui, &pictures, has_text, pastes);
                            });
                            if has_text {
                                chat_text(ui, |ui| {
                                    ui.visuals_mut().code_bg_color = brand::user_code_fill();
                                    ui.push_id(row.seq, |ui| {
                                        let ctx = ui.ctx().clone();
                                        emoji_motion::fresh_scope(&ctx, fresh, || {
                                            reader_markdown::show(ui, &markdown, Look::user());
                                        });
                                        if let Some(number) = token_view::take_clicked(&ctx)
                                            && let Some(picture) = row
                                                .pictures
                                                .iter()
                                                .find(|picture| picture.number == Some(number))
                                        {
                                            pictures::open_pasted(&ctx, picture, pastes);
                                        }
                                    });
                                });
                            }
                        });
                    });
                let shadow = light::shadow(Lift::Card).as_shape(bubble.response.rect, USER_RADIUS);
                ui.painter().set(shadow_slot, shadow);
                if let Some(slot) = light_slot
                    && brand::mode() == brand::Mode::Dark
                {
                    let inside = bubble.response.rect.shrink(1.0);
                    ui.painter().set(slot, light::tint(inside, 15.0, brand::teal(), 0.10));
                }
                if let Voice::Told(record) = voice {
                    caption(ui, record, max_w);
                }
                let whole = Rect::from_min_max(meta_rect.min, bubble.response.rect.max);
                let kind = match meta_line {
                    Meta::Stamp(..) => Some(bubble_toolbar::Kind::Sent),
                    Meta::Queued(Standing::NotReceived, _) => {
                        Some(bubble_toolbar::Kind::NotReceived)
                    }
                    Meta::Queued(Standing::NotSeen, _) => Some(bubble_toolbar::Kind::NotSeen),
                    Meta::Queued(..) | Meta::Asked(..) => None,
                };
                if let Some(kind) = kind.filter(|_| actionable) {
                    ui.set_opacity(1.0);
                    asked = bubble_toolbar::show(
                        ui,
                        row.seq,
                        &row.text,
                        kind,
                        (bubble.response.rect, whole),
                    );
                }
                bubble.response.rect
            });
        let mut painter = ui.painter().clone();
        painter.set_opacity(dim);
        let face_rect = user_face_rect(right, column.inner.bottom());
        match voice {
            Voice::Parent(parent) => {
                paint_face(ui.ctx(), &painter, face_rect, parent.face);
            }
            Voice::Owner => me_face::paint(ui.ctx(), &painter, face_rect),
            Voice::Told(record) => {
                me_face::paint(ui.ctx(), &painter, face_rect);
                tidewatch_view::paint_badge(&painter, face_rect);
                let id = ui.id().with(("told-badge", row.seq));
                ui.interact(tidewatch_view::badge_rect(face_rect), id, Sense::hover())
                    .on_hover_text(record.footer());
            }
        }
    });
    let room = if actionable && !matches!(meta_line, Meta::Queued(..)) {
        bubble_toolbar::ROOM
    } else {
        0.0
    };
    ui.add_space(OUTER + room);
    asked
}

/// A sent message as the bubble draws it: each path of something on the disk and each `[Image #N]`
/// of a picture the transcript holds is a token, in the place it was written.
fn in_the_sentence(text: &str, held: &[tidewatch_core::transcript_image::Picture]) -> String {
    let mut said = tokens::from_sent_on_disk(text);
    for number in held.iter().filter_map(|picture| picture.number) {
        said = said.replace(
            &format!("[Image #{number}]"),
            &tokens::encode(&tokens::Target::Pasted(number)),
        );
    }
    said
}

fn sent_pictures(ui: &mut Ui, pictures: &[Source<'_>], over_text: bool, pastes: Option<&Path>) {
    if pictures.is_empty() {
        return;
    }
    let width = ui.available_width();
    let rows = pictures::chip_rows(pictures.len(), width, pictures::chip_width(width, false));
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, pictures::chips_height(rows)), Sense::hover());
    pictures::paint_block(ui, rect.min, width, pictures.iter().copied(), (false, pastes));
    if over_text {
        ui.add_space(pictures::OVER_TEXT_GAP);
    }
}

fn answers_block(ui: &mut Ui, pairs: &[(String, String)], room: f32, seq: u64) {
    let laid = |text: &str, font: FontId, ink: Color32, width: f32| -> Laid {
        let mut line = Text::new();
        line.run(text, &egui::text::TextFormat::simple(font, ink));
        line.wrapped(width, usize::MAX).lay_out(ui.painter())
    };
    let heading_laid = laid("Your answers", body(ANSWER_HEAD_PX), brand::muted(), room);
    let lines: Vec<(Laid, Laid)> = pairs
        .iter()
        .map(|(question, answer)| {
            (
                laid(question, body(ANSWER_QUESTION_PX), brand::soft(), room),
                laid(
                    answer,
                    crate::screen_kit::heading(ANSWER_PX),
                    brand::text(),
                    room - ANSWER_LEAD,
                ),
            )
        })
        .collect();
    let natural = lines
        .iter()
        .flat_map(|(question, answer)| [question.size().x, answer.size().x + ANSWER_LEAD])
        .fold(heading_laid.size().x, f32::max);
    ui.set_width((natural.ceil() + TEXT_SLACK).min(room).max(0.0));
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let id = ui.id().with(("answers", seq));
        let put = |ui: &mut Ui, laid: &Laid, name: (usize, u8), ink: Color32| -> Rect {
            let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui, id.with(name), rect.min, ink);
            rect
        };
        put(ui, &heading_laid, (0, 0), brand::muted());
        for (index, (question, answer)) in lines.iter().enumerate() {
            ui.add_space(ANSWER_PAIR_GAP);
            if index > 0 {
                let (line, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(line, CornerRadius::ZERO, brand::user_line());
                ui.add_space(ANSWER_PAIR_GAP);
            }
            put(ui, question, (index, 1), brand::soft());
            ui.add_space(ANSWER_LINE_GAP);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (tick, _) = ui.allocate_exact_size(vec2(ANSWER_LEAD, 18.0), Sense::hover());
                let c = tick.left_center() + vec2(6.0, 0.0);
                let stroke = Stroke::new(2.0, brand::teal());
                ui.painter().line_segment([c + vec2(-3.5, 0.2), c + vec2(-1.0, 3.0)], stroke);
                ui.painter().line_segment([c + vec2(-1.0, 3.0), c + vec2(3.8, -3.0)], stroke);
                put(ui, answer, (index, 2), brand::text());
            });
        }
    });
}

/// The width of a user bubble's text: what the text measured, with room for the bullets and
/// numbers of a list and for the bold and code the measure did not see, never past `room`.
pub(crate) fn user_text_width(natural: f32, indented: bool, room: f32) -> f32 {
    let slack = if indented { LIST_SLACK } else { TEXT_SLACK };
    (natural.ceil() + slack).min(room).max(0.0)
}

/// A slash command the user ran, as a small teal-outline chip with when.
pub(crate) fn slash_command(ui: &mut Ui, text: &str, time: Option<&str>) {
    ui.add_space(NOTE_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let galley = ui.painter().layout_no_wrap(text.to_owned(), mono(13.0), brand::teal_text());
        let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(18.0, 8.0), Sense::hover());
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, brand::user_line()),
            StrokeKind::Inside,
        );
        ui.painter().galley(rect.min + vec2(9.0, 4.0), galley, brand::teal_text());
        let said = match time {
            Some(time) => format!("You ran a command \u{b7} {time}"),
            None => "You ran a command".to_owned(),
        };
        ui.label(RichText::new(said).size(12.0).color(brand::faint()));
    });
    ui.add_space(NOTE_GAP);
}

/// What a local command printed, in a sunken panel; a background task's note is its own slim card.
pub(crate) fn command_output(ui: &mut Ui, text: &str) {
    ui.add_space(NOTE_GAP);
    if let Some((name, result)) = user_markup::background_card(text) {
        background_row(ui, &name, &result);
    } else {
        Frame::new()
            .fill(brand::sunken())
            .stroke(Stroke::new(1.0, brand::item_line()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(text).font(body(13.0)).color(brand::step_text())));
            });
    }
    ui.add_space(NOTE_GAP);
}

fn background_row(ui: &mut Ui, name: &str, result: &TaskResult) {
    Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::card_line()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            let painter = ui.painter();
            let mid = rect.center().y;
            paint_icon(painter, pos2(rect.left() + 8.0, mid), ToolKind::Command, brand::muted());
            let tag = painter.layout_no_wrap("background".to_owned(), body(12.0), brand::faint());
            let tag_x = rect.right() - tag.size().x;
            painter.galley(pos2(tag_x, mid - tag.size().y / 2.0), tag, brand::faint());
            let (ink, text, mark) = match result {
                TaskResult::Done(text) => (brand::green(), text.as_str(), Some(true)),
                TaskResult::Failed(text) => (brand::red(), text.as_str(), Some(false)),
                TaskResult::Stopped => (brand::muted(), "Stopped", None),
            };
            let said = painter.layout_no_wrap(text.to_owned(), body(13.0), ink);
            let lead = if mark.is_some() { 19.0 } else { 0.0 };
            let said_w = said.size().x + lead;
            let said_x = tag_x - 16.0 - said_w;
            let room = said_x - 12.0 - (rect.left() + 28.0);
            let title = ellipsized(painter, name, body(14.0), brand::text(), room.max(40.0));
            let title_w = title.size().x;
            painter.galley(
                pos2(rect.left() + 28.0, mid - title.size().y / 2.0),
                title,
                brand::text(),
            );
            let at = (rect.left() + 28.0 + title_w + 12.0).min(said_x);
            let stroke = Stroke::new(1.6, ink);
            match mark {
                Some(true) => {
                    let c = pos2(at + 6.5, mid);
                    painter.line_segment([c + vec2(-3.5, 0.2), c + vec2(-1.0, 3.0)], stroke);
                    painter.line_segment([c + vec2(-1.0, 3.0), c + vec2(3.8, -3.0)], stroke);
                }
                Some(false) => {
                    let c = pos2(at + 6.5, mid);
                    painter.line_segment([c + vec2(-3.0, -3.0), c + vec2(3.0, 3.0)], stroke);
                    painter.line_segment([c + vec2(3.0, -3.0), c + vec2(-3.0, 3.0)], stroke);
                }
                None => {}
            }
            painter.galley(pos2(at + lead, mid - said.size().y / 2.0), said, ink);
        });
}

/// The agent has been asked and has written nothing yet: the face and a live pill.
pub(crate) fn pending(ui: &mut Ui, scene: &Scene<'_>, width: f32) {
    ui.add_space(OUTER);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        face(ui, scene);
        ui.add_space(AVATAR_GAP);
        ui.vertical(|ui| {
            ui.set_width(agent_width(width));
            pill(ui, "Working", None, false, agent_width(width));
        });
    });
    ui.add_space(OUTER);
    ui.ctx().request_repaint_after(Duration::from_secs(1));
}

pub(crate) fn face(ui: &mut Ui, scene: &Scene<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
    let fallback;
    let face = if let Some(face) = scene.face {
        face
    } else {
        fallback = Face::of(scene.profile, "", None);
        &fallback
    };
    paint_face(ui.ctx(), ui.painter(), rect, face);
}

fn icon_point(center: Pos2, x: f32, y: f32) -> Pos2 {
    let s = 14.0 / 24.0;
    center + vec2((x - 12.0) * s, (y - 12.0) * s)
}

fn paint_icon(painter: &Painter, center: Pos2, kind: ToolKind, ink: Color32) {
    let stroke = Stroke::new(1.4, ink);
    let at = |x, y| icon_point(center, x, y);
    let open = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), stroke));
    };
    let closed = |points: &[(f32, f32)]| {
        painter.add(Shape::closed_line(points.iter().map(|(x, y)| at(*x, *y)).collect(), stroke));
    };
    match kind {
        ToolKind::Command => {
            open(&[(4.0, 7.0), (10.0, 12.0), (4.0, 17.0)]);
            open(&[(12.0, 19.0), (20.0, 19.0)]);
        }
        ToolKind::Edit => {
            closed(&[(4.0, 20.0), (8.0, 20.0), (19.0, 9.0), (15.0, 5.0), (4.0, 16.0)]);
        }
        ToolKind::Read => {
            closed(&[
                (2.0, 12.0),
                (6.0, 7.5),
                (12.0, 5.0),
                (18.0, 7.5),
                (22.0, 12.0),
                (18.0, 16.5),
                (12.0, 19.0),
                (6.0, 16.5),
            ]);
            painter.circle_stroke(at(12.0, 12.0), 3.0 * 14.0 / 24.0, stroke);
        }
        ToolKind::Search => {
            painter.circle_stroke(at(10.0, 10.0), 6.0 * 14.0 / 24.0, stroke);
            open(&[(15.0, 15.0), (21.0, 21.0)]);
        }
        ToolKind::Agent => {
            closed(&[(5.0, 9.0), (19.0, 9.0), (19.0, 19.0), (5.0, 19.0)]);
            open(&[(12.0, 4.0), (12.0, 9.0)]);
            painter.circle_filled(at(9.5, 14.0), 1.2, ink);
            painter.circle_filled(at(14.5, 14.0), 1.2, ink);
        }
        ToolKind::Other => {
            for x in [6.0, 12.0, 18.0] {
                painter.circle_filled(at(x, 12.0), 1.4, ink);
            }
        }
    }
}

fn pill(ui: &mut Ui, verb: &str, command: Option<&str>, waiting: bool, max_w: f32) {
    let (ink, fill, line) = if waiting {
        (brand::orange(), brand::orange().gamma_multiply(0.08), brand::orange().gamma_multiply(0.4))
    } else {
        (brand::teal_text(), brand::live_fill(), brand::user_line())
    };
    let verb_galley = ui.painter().layout_no_wrap(verb.to_owned(), body(TEXT_TAG), ink);
    let lead = 12.0 + 8.0 + 8.0;
    let room = (max_w - lead - verb_galley.size().x - 8.0 - 12.0).max(0.0);
    let command_galley = command
        .filter(|text| !text.is_empty() && room > 24.0)
        .map(|text| ellipsized(ui.painter(), text, mono(12.0), brand::soft(), room));
    let command_w = command_galley.as_ref().map_or(0.0, |galley| galley.size().x + 8.0);
    let width = lead + verb_galley.size().x + command_w + 12.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, LIVE_H), Sense::hover());
    let body_rect =
        Rect::from_center_size(rect.center(), vec2(width, crate::screen_kit::Size::Tag.height()));
    let painter = ui.painter();
    let radius = CornerRadius::same(crate::screen_kit::Size::Tag.radius());
    painter.rect_filled(body_rect, radius, fill);
    painter.add(light::tint(body_rect, body_rect.height() / 2.0, ink, 0.10));
    painter.rect_stroke(body_rect, radius, Stroke::new(1.0, line), StrokeKind::Inside);
    light::dot(painter, pos2(body_rect.left() + 12.0 + 4.0, body_rect.center().y), 3.5, ink);
    let mut x = body_rect.left() + lead;
    painter.galley(
        pos2(x, body_rect.center().y - verb_galley.size().y / 2.0),
        verb_galley.clone(),
        ink,
    );
    x += verb_galley.size().x + 8.0;
    if let Some(galley) = command_galley {
        painter.galley(
            pos2(x, body_rect.center().y - galley.size().y / 2.0),
            galley,
            brand::soft(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen_kit::Size;
    use egui::{Event, PointerButton, RawInput};

    const TEXT: &str = "Preview at localhost:5174 now, [docs](https://x.dev/docs) and \
        [bad](javascript:alert(1)) or <file:///etc/passwd> or [ref][r].\n\n[r]: javascript:alert(2)";

    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Vec<String> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 200.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            ui.set_width(600.0);
            ui.visuals_mut().override_text_color = Some(Color32::WHITE);
            chat_text(ui, |ui| agent_markdown(ui, TEXT));
        });
        out.platform_output
            .commands
            .into_iter()
            .filter_map(|c| match c {
                OutputCommand::OpenUrl(open) => Some(open.url),
                _ => None,
            })
            .collect()
    }

    fn click(ctx: &egui::Context, at: Pos2) -> Vec<String> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut opened = Vec::new();
        for events in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
            opened.extend(frame(ctx, events));
        }
        opened
    }

    fn every_click(y: f32) -> Vec<(f32, Vec<String>)> {
        let ctx = egui::Context::default();
        let _ = frame(&ctx, vec![]);
        let _ = frame(&ctx, vec![]);
        (0..640).step_by(4).map(|x| (x as f32, click(&ctx, pos2(x as f32, y)))).collect()
    }

    fn painted_text(text: &str) -> Vec<String> {
        let ctx = crate::fonts::test_context();
        let row = Row {
            seq: 1,
            kind: Kind::User,
            text: text.to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let mut texts = Vec::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                user(ui, &row, None, &zone, (800.0, None), false, None);
            });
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
    fn a_prompt_written_by_the_parent_agent_is_signed_with_its_name_and_takes_no_action_room() {
        let ctx = crate::fonts::test_context();
        let row = Row {
            seq: 1,
            kind: Kind::User,
            text: "Read the hover toolbar code.".to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let face = Face::of("Builder", "claude", None);
        let measured = |parent: Option<Parent<'_>>| {
            let mut texts = Vec::new();
            let mut height = 0.0;
            for _ in 0..2 {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                    ..RawInput::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    let top = ui.next_widget_position().y;
                    user(ui, &row, Some(1_700_000_000_000), &zone, (800.0, None), false, parent);
                    height = ui.next_widget_position().y - top;
                });
                texts = out
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
            }
            (texts, height)
        };
        let (own, own_h) = measured(None);
        let (theirs, theirs_h) = measured(Some(Parent { name: "Builder", face: &face }));
        assert!(own.iter().any(|text| text.starts_with("You")), "{own:?}");
        assert!(theirs.iter().any(|text| text.starts_with("Builder")), "{theirs:?}");
        assert!(theirs.iter().all(|text| !text.starts_with("You")), "{theirs:?}");
        assert!((own_h - theirs_h - bubble_toolbar::ROOM).abs() < 0.5, "{own_h} {theirs_h}");
    }

    #[test]
    fn the_bubble_draws_answers_as_a_heading_and_pairs_without_their_q_and_a_markers() {
        let questions =
            [("Where should the retry count live?", "On the stage"), ("Which?", "Unit")];
        let message = format!(
            "{}\n\n{}",
            "My answers to your earlier questions:",
            questions
                .iter()
                .map(|(q, a)| format!("Q: {q}\nA: {a}"))
                .collect::<Vec<_>>()
                .join("\n\n")
        );
        let drawn = painted_text(&message);
        for want in ["Your answers", questions[0].0, questions[0].1, questions[1].0, questions[1].1]
        {
            assert!(drawn.iter().any(|text| text == want), "{want}: {drawn:?}");
        }
        assert!(drawn.iter().all(|text| !text.contains("Q:") && !text.contains("A:")), "{drawn:?}");
    }

    #[test]
    fn a_message_that_only_mentions_q_in_prose_is_still_drawn_as_text() {
        let drawn = painted_text("Is it fine? Q: where\nA: here, I think");
        assert!(!drawn.iter().any(|text| text == "Your answers"), "{drawn:?}");
        assert!(drawn.iter().any(|text| text.contains("Q: where")), "{drawn:?}");
    }

    #[test]
    fn a_click_on_a_bare_address_opens_it_and_a_click_on_plain_text_does_not() {
        let hits = every_click(14.0);
        let opened: Vec<_> = hits.iter().filter(|(_, urls)| !urls.is_empty()).collect();
        let urls: Vec<_> = opened.iter().flat_map(|(_, urls)| urls.iter().cloned()).collect();
        assert!(urls.iter().any(|u| u == "http://localhost:5174"), "{urls:?}");
        assert!(urls.iter().all(|u| links::is_web_url(u)), "{urls:?}");
        assert_eq!(hits[1].1.len(), 0, "a click on the first word");
        assert_eq!(hits[0].1.len(), 0);
    }

    #[test]
    fn a_bare_issue_number_opens_on_the_tab_repo_only_while_the_repo_is_set() {
        let sweep = |repo: Option<&str>| {
            let ctx = egui::Context::default();
            let mut opened = Vec::new();
            for x in (0..200).step_by(4) {
                let at = pos2(x as f32, 10.0);
                let button = |pressed| Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                for events in
                    [vec![], vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
                {
                    let raw = RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 200.0))),
                        events,
                        focused: true,
                        ..RawInput::default()
                    };
                    let out = ctx.run_ui(raw, |ui| {
                        set_chat_repo(ui.ctx(), repo);
                        chat_text(ui, |ui| agent_markdown(ui, "see #2900 now"));
                        set_chat_repo(ui.ctx(), None);
                    });
                    opened.extend(out.platform_output.commands.into_iter().filter_map(
                        |c| match c {
                            OutputCommand::OpenUrl(open) => Some(open.url),
                            _ => None,
                        },
                    ));
                }
            }
            opened
        };
        let opened = sweep(Some("acme/app"));
        assert!(
            opened.iter().any(|u| u == "https://github.com/acme/app/issues/2900"),
            "{opened:?}"
        );
        assert_eq!(sweep(None), Vec::<String>::new());
    }

    #[test]
    fn only_web_links_ever_open_whatever_is_clicked() {
        let mut all = Vec::new();
        for y in [14.0, 36.0, 58.0, 80.0] {
            all.extend(every_click(y).into_iter().flat_map(|(_, urls)| urls));
        }
        assert!(all.iter().any(|url| url == "https://x.dev/docs"));
        assert!(all.iter().all(|url| links::is_web_url(url)), "{all:?}");
    }

    #[test]
    fn links_are_teal_and_other_text_keeps_the_ink_the_theme_gives_it() {
        let ctx = egui::Context::default();
        let mut inks = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(RawInput::default(), |ui| {
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                chat_text(ui, |ui| agent_markdown(ui, "plain localhost:5174 end"));
            });
            inks = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        t.fallback_color,
                        t.override_text_color,
                        t.galley.clone(),
                    )),
                    _ => None,
                })
                .collect();
        }
        let ink = |word: &str| {
            let galley = &inks.iter().find(|(text, ..)| text.contains("plain")).expect("text").3;
            galley
                .job
                .sections
                .iter()
                .find(|section| {
                    let range =
                        usize::from(section.byte_range.start)..usize::from(section.byte_range.end);
                    galley.job.text[range].contains(word)
                })
                .map(|section| section.format.color)
        };
        assert_eq!(ink("localhost"), Some(brand::teal_text()));
        assert_eq!(ink("plain"), Some(Color32::WHITE));
    }

    fn shots(names: &[&str]) -> (tempfile::TempDir, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let paths = names
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                std::fs::write(&path, b"").unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect();
        (dir, paths)
    }

    fn sentences(texts: &[String]) -> Vec<&String> {
        texts.iter().filter(|text| tokens::has_tokens(text)).collect()
    }

    fn sunken_chips(shapes: &[Shape]) -> Vec<Rect> {
        shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect)
                    if rect.fill == brand::sunken() && rect.rect.height() == Size::Tag.height() =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_sent_message_with_pictures_shows_chips_in_its_sentence_and_never_the_raw_paths() {
        let (dir, paths) = shots(&["shot-1793011211356.png", "shot-1793011218705.png"]);
        let message = format!("look at {} and {} please", paths[0], paths[1]);
        let texts = painted_text(&message);
        let sentence = sentences(&texts);
        assert_eq!(sentence.len(), 1, "{texts:?}");
        assert!(sentence[0].starts_with("look at "), "{sentence:?}");
        assert!(sentence[0].contains(" and "), "{sentence:?}");
        assert!(sentence[0].ends_with(" please"), "{sentence:?}");
        assert!(texts.iter().any(|text| text == "Screenshot 1"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Screenshot 2"), "{texts:?}");
        let folder = dir.path().to_string_lossy().into_owned();
        assert!(!texts.iter().any(|text| text.contains(&folder)), "{texts:?}");
    }

    #[test]
    fn a_marker_with_no_picture_keeps_its_chip_and_a_space_before_the_text() {
        let texts = painted_text("[Image #2]Also this should be costs");
        assert!(texts.iter().any(|text| text.contains("Image 2 Also this")), "{texts:?}");
        assert!(!texts.iter().any(|text| text.contains("Image 2Also")), "{texts:?}");
    }

    fn bubble_and_chips(text: &str, pane: f32) -> (Rect, Vec<Rect>, Vec<Rect>, Vec<String>) {
        let ctx = crate::fonts::test_context();
        let row = Row {
            seq: 1,
            kind: Kind::User,
            text: text.to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(pane + 100.0, 600.0))),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                ui.set_max_width(pane);
                user(ui, &row, None, &zone, (pane, None), false, None);
            });
            shapes = out.shapes.into_iter().map(|clipped| clipped.shape).collect();
        }
        let bubble = shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Rect(rect) if rect.fill == user_fill() => Some(rect.rect),
                _ => None,
            })
            .expect("bubble");
        let chips = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) if rect.fill == brand::item() => Some(rect.rect),
                _ => None,
            })
            .collect();
        let inside = shapes
            .iter()
            .filter(|shape| !matches!(shape, Shape::Mesh(_)))
            .map(Shape::visual_bounding_rect)
            .filter(|rect| rect.top() > bubble.top() && rect.bottom() < bubble.bottom())
            .collect();
        let rows = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) => Some(text.galley.rows.iter().map(|row| row.text()).collect()),
                _ => None,
            })
            .collect::<Vec<Vec<String>>>()
            .concat();
        (bubble, chips, inside, rows)
    }

    #[test]
    fn a_bubble_with_files_in_its_sentence_stays_inside_the_pane_with_even_padding() {
        let pad = f32::from(USER_PAD.left);
        let (_dir, p) = shots(&["shot-1.png", "shot-2.png"]);
        let cases = [
            (p[0].clone(), 600.0),
            (p[0].clone(), 340.0),
            (format!("{} {}", p[0], p[1]), 340.0),
            (format!("look at {} please", p[0]), 600.0),
            (format!("look at this {} and also {} and more words to wrap", p[0], p[1]), 300.0),
        ];
        for (text, pane) in cases {
            let (bubble, _, inside, _) = bubble_and_chips(&text, pane);
            let chips = inside_chips(&text, pane);
            assert!(bubble.right() <= pane, "{text:?} at {pane}: bubble {bubble:?}");
            assert!(!chips.is_empty(), "{text:?} at {pane}");
            for chip in &chips {
                assert!(
                    chip.right() <= bubble.right() - pad && chip.left() >= bubble.left() + pad,
                    "{text:?} at {pane}: chip {chip:?} in bubble {bubble:?}"
                );
            }
            let right = inside.iter().map(Rect::right).fold(0.0, f32::max);
            assert!(right <= bubble.right() - pad + 0.5, "{text:?} at {pane}: {right} {bubble:?}");
        }
    }

    fn inside_chips(text: &str, pane: f32) -> Vec<Rect> {
        let ctx = crate::fonts::test_context();
        let row = Row {
            seq: 1,
            kind: Kind::User,
            text: text.to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let mut found = Vec::new();
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(pane + 100.0, 600.0))),
                ..RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                ui.set_max_width(pane);
                user(ui, &row, None, &zone, (pane, None), false, None);
            });
            let shapes: Vec<Shape> = out.shapes.into_iter().map(|clipped| clipped.shape).collect();
            found = sunken_chips(&shapes);
        }
        found
    }

    #[test]
    fn a_bubble_with_an_image_marker_is_as_wide_as_its_chip_and_ends_where_a_text_bubble_does() {
        let pad = f32::from(USER_PAD.left);
        for pane in [830.0, 400.0, 340.0] {
            let (plain, ..) = bubble_and_chips("hi", pane);
            let cases = [
                ("[Image #105]", "Image 105"),
                ("look at this\n\n[Image #7]", "Image 7"),
                ("[Image #1]\n\n[Image #22]", "Image 22"),
            ];
            for (text, label) in cases {
                let (bubble, _, inside, rows) = bubble_and_chips(text, pane);
                assert!(rows.iter().any(|row| row == label), "{text:?} at {pane}: {rows:?}");
                assert_eq!(bubble.right(), plain.right(), "{text:?} at {pane}: right edge");
                assert!(bubble.left() >= 0.0, "{text:?} at {pane}: bubble {bubble:?}");
                let right = inside.iter().map(Rect::right).fold(0.0, f32::max);
                assert!(
                    right <= bubble.right() - pad,
                    "{text:?} at {pane}: content ends at {right}, bubble {bubble:?}"
                );
            }
        }
    }

    #[test]
    fn a_message_of_only_a_file_has_no_empty_text_and_a_path_that_is_no_file_stays_text() {
        let (_dir, p) = shots(&["shot-1.png"]);
        let only = painted_text(&p[0]);
        assert!(only.iter().any(|text| text == "Screenshot 1"), "{only:?}");
        let inline = painted_text("open /nope/shot-1.png please");
        assert!(inline.iter().any(|text| text.contains("/nope/shot-1.png")), "{inline:?}");
        assert!(!inline.iter().any(|text| text == "Screenshot 1"), "{inline:?}");
    }

    #[test]
    fn a_user_bubble_is_as_wide_as_its_text_and_never_past_the_room() {
        let cases = [
            (120.2, false, 500.0, 129.0),
            (120.2, true, 500.0, 153.0),
            (480.0, false, 400.0, 400.0),
            (0.0, false, 400.0, 8.0),
            (10.0, true, 20.0, 20.0),
        ];
        for (natural, indented, room, want) in cases {
            assert_eq!(user_text_width(natural, indented, room), want, "{natural} {indented}");
        }
    }

    #[test]
    fn the_jump_pill_is_an_opaque_card_with_a_line_and_a_shadow_under_it() {
        let ctx = crate::fonts::test_context();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
            ..egui::RawInput::default()
        };
        let slot = Rect::from_min_size(pos2(50.0, 50.0), vec2(140.0, 30.0));
        let out = ctx.run_ui(raw, |ui| {
            jump_pill(ui, slot, "Jump to latest");
        });
        let rects: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) => Some(rect.clone()),
                _ => None,
            })
            .collect();
        let card = rects.iter().position(|rect| rect.fill == brand::card()).unwrap();
        assert_eq!(rects[card].fill.a(), 255);
        assert!(
            rects
                .iter()
                .any(|rect| rect.stroke.width == 1.0 && rect.stroke.color == brand::card_line())
        );
        assert!(rects[..card].iter().any(|rect| rect.fill.a() < 255), "the shadow is under it");
    }

    fn flat(shape: &Shape, into: &mut Vec<Shape>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| flat(shape, into)),
            other => into.push(other.clone()),
        }
    }

    struct Drawn {
        bubble: Rect,
        face: Rect,
        face_ring: Color32,
        meta_right: f32,
    }

    fn draw_user_row(queued: bool) -> Drawn {
        let ctx = crate::fonts::test_context();
        crate::me_face::set(&ctx, crate::me_face::Me::Letter("V".to_owned()));
        let row = Row {
            seq: 7,
            kind: Kind::User,
            text: "In the chat could you also show my avatar?".to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 300.0))),
                focused: true,
                ..egui::RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                ui.set_width(600.0);
                if queued {
                    super::queued(ui, (&row.text, None), 1, (Standing::Waiting, 0.0), 600.0);
                } else {
                    user(ui, &row, Some(1_700_000_000_000), &zone, (600.0, None), false, None);
                }
            });
            shapes.clear();
            out.shapes.iter().for_each(|clipped| flat(&clipped.shape, &mut shapes));
        }
        let bubble = shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Rect(rect)
                    if rect.blur_width == 0.0 && rect.corner_radius == USER_RADIUS =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("the bubble is drawn");
        let (face, face_ring) = shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Circle(circle) if circle.stroke.width == 1.0 && circle.radius < 16.0 => {
                    Some((
                        Rect::from_center_size(circle.center, vec2(AVATAR, AVATAR)),
                        circle.stroke.color,
                    ))
                }
                _ => None,
            })
            .expect("the face ring is drawn");
        let meta_right = shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Text(text)
                    if text.galley.text().starts_with("You") || text.galley.text() == "Queued" =>
                {
                    Some(text.pos.x + text.galley.rect.right())
                }
                _ => None,
            })
            .expect("the meta line is drawn");
        Drawn { bubble, face, face_ring, meta_right }
    }

    #[test]
    fn the_owners_face_sits_right_of_the_bubble_level_with_its_pointed_corner() {
        let drawn = draw_user_row(false);
        assert!(
            (drawn.face.bottom() - drawn.bubble.bottom()).abs() <= 0.5,
            "face {:?} bubble {:?}",
            drawn.face,
            drawn.bubble
        );
        assert!(
            (drawn.face.left() - drawn.bubble.right() - AVATAR_GAP).abs() <= 0.5,
            "face {:?} bubble {:?}",
            drawn.face,
            drawn.bubble
        );
        assert!((drawn.face.width() - AVATAR).abs() <= 0.5);
        assert!(drawn.face.top() >= drawn.bubble.top(), "the face never rises over the bubble");
    }

    #[test]
    fn the_meta_line_ends_at_the_bubble_edge_not_the_face() {
        let drawn = draw_user_row(false);
        assert!(
            (drawn.meta_right - drawn.bubble.right()).abs() <= 0.5,
            "meta {} bubble {:?}",
            drawn.meta_right,
            drawn.bubble
        );
        assert!(drawn.meta_right < drawn.face.left());
    }

    #[test]
    fn a_queued_message_gets_the_face_too_dimmed_like_its_bubble() {
        let drawn = draw_user_row(true);
        assert!((drawn.face.bottom() - drawn.bubble.bottom()).abs() <= 0.5);
        assert!((drawn.face.left() - drawn.bubble.right() - AVATAR_GAP).abs() <= 0.5);
        assert!((drawn.meta_right - drawn.bubble.right()).abs() <= 0.5);
        let full = draw_user_row(false);
        assert!(drawn.face_ring.a() < full.face_ring.a(), "{:?}", drawn.face_ring);
    }

    #[test]
    fn the_user_bubble_gives_up_the_face_and_its_gap() {
        assert_eq!(user_width(1000.0), 620.0 - AVATAR - AVATAR_GAP);
        assert_eq!(
            user_face_rect(500.0, 100.0),
            Rect::from_min_size(pos2(500.0 - AVATAR, 100.0 - AVATAR), vec2(AVATAR, AVATAR))
        );
    }

    #[test]
    fn a_message_is_new_only_when_it_is_stamped_after_the_tab_started() {
        let cases = [
            (Some(2_000), Some(1_000), true),
            (Some(1_000), Some(1_000), true),
            (Some(999), Some(1_000), false),
            (None, Some(1_000), false),
            (Some(2_000), None, false),
        ];
        for (at, after, want) in cases {
            assert_eq!(is_fresh(at, after), want, "{at:?} {after:?}");
        }
    }

    fn bubble_textures(ctx: &egui::Context, time: f64, fresh: bool) -> Vec<egui::TextureId> {
        let row = Row {
            seq: 7,
            kind: Kind::User,
            text: "ship \u{1f600} it".to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
            time: Some(time),
            ..RawInput::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            user(ui, &row, None, &TimeZone::UTC, (800.0, None), fresh, None);
        });
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    Some(mesh.texture_id)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_emoji_of_a_new_bubble_play_and_those_of_a_history_bubble_do_not() {
        let still = |ctx: &egui::Context| crate::emoji_paint::still(ctx, "1f600").unwrap().id();
        let ctx = crate::fonts::test_context();
        let _ = ctx.run_ui(RawInput::default(), |_ui| {});
        let new = bubble_textures(&ctx, 10.0, true);
        assert_eq!(new.len(), 1);
        assert_ne!(new[0], still(&ctx), "plays when the message arrives");
        assert_eq!(bubble_textures(&ctx, 30.0, true), [still(&ctx)], "then rests");
        let ctx = crate::fonts::test_context();
        let _ = ctx.run_ui(RawInput::default(), |_ui| {});
        assert_eq!(bubble_textures(&ctx, 10.0, false), [still(&ctx)], "history stays still");
    }

    #[test]
    fn a_not_seen_message_keeps_its_label_clear_of_the_toolbar_at_any_width() {
        let ctx = crate::fonts::test_context();
        crate::me_face::set(&ctx, crate::me_face::Me::Letter("V".to_owned()));
        for width in [260.0, 420.0, 700.0] {
            let mut texts: Vec<(String, Rect)> = Vec::new();
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 300.0))),
                    focused: true,
                    ..egui::RawInput::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    ui.set_width(width);
                    let said = ("run the linter on the docs", None);
                    super::queued(ui, said, 1, (Standing::NotSeen, 0.0), width);
                });
                texts.clear();
                let mut shapes = Vec::new();
                out.shapes.iter().for_each(|clipped| flat(&clipped.shape, &mut shapes));
                for shape in &shapes {
                    if let Shape::Text(text) = shape {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        texts.push((text.galley.text().to_owned(), rect));
                    }
                }
            }
            let label = texts
                .iter()
                .find(|(text, _)| text == "Not seen by the agent")
                .map(|(_, rect)| *rect);
            let placed = ctx
                .data(|data| data.get_temp::<bubble_toolbar::Placed>(bubble_toolbar::placed_id(1)))
                .unwrap_or_else(|| panic!("the toolbar at {width}: {texts:?}"));
            assert!(placed.toolbar.right() <= width, "{placed:?} past the edge at {width}");
            assert!(label.is_some_and(|label| !label.intersects(placed.toolbar)), "{label:?}");
        }
    }

    struct Told {
        texts: Vec<(String, Rect)>,
        shapes: Vec<Shape>,
        bubble: Rect,
        face: Rect,
    }

    fn draw_told(record: Option<&Record>) -> Told {
        let ctx = crate::fonts::test_context();
        crate::me_face::set(&ctx, crate::me_face::Me::Letter("V".to_owned()));
        let row = Row {
            seq: 7,
            kind: Kind::User,
            text: "Keep going, I will be back in an hour.".to_owned(),
            pictures: Vec::new(),
            end_turn: false,
        };
        let zone = TimeZone::UTC;
        let mut told = Told {
            texts: Vec::new(),
            shapes: Vec::new(),
            bubble: Rect::NOTHING,
            face: Rect::NOTHING,
        };
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 300.0))),
                focused: true,
                ..egui::RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                ui.set_width(600.0);
                let at = Some(1_700_000_000_000);
                match record {
                    Some(record) => {
                        super::told(ui, &row, record, at, &zone, (600.0, None), false);
                    }
                    None => {
                        user(ui, &row, at, &zone, (600.0, None), false, None);
                    }
                }
            });
            told.texts.clear();
            told.shapes.clear();
            for clipped in &out.shapes {
                crate::test_support::painted_text_rects_nonblank(&clipped.shape, &mut told.texts);
                flat(&clipped.shape, &mut told.shapes);
            }
        }
        told.bubble = told
            .shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Rect(rect)
                    if rect.blur_width == 0.0 && rect.corner_radius == USER_RADIUS =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("the bubble is drawn");
        told.face = told
            .shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Circle(circle) if circle.stroke.width == 1.0 && circle.radius < 16.0 => {
                    Some(Rect::from_center_size(circle.center, vec2(AVATAR, AVATAR)))
                }
                _ => None,
            })
            .expect("the face ring is drawn");
        told
    }

    fn badge_rings(told: &Told) -> Vec<Pos2> {
        told.shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle) if circle.fill == brand::ground() => Some(circle.center),
                _ => None,
            })
            .collect()
    }

    fn away_record() -> Record {
        use tidewatch_core::sent::{Reason, because};
        Record::new(Reason::Away, because::AWAY_ON, "Keep going, I will be back in an hour.", None)
    }

    #[test]
    fn a_message_tidewatch_sent_is_signed_with_the_owners_name_and_says_why_in_one_muted_line() {
        let record = away_record();
        let told = draw_told(Some(&record));
        let starts = |prefix: &str| told.texts.iter().any(|(text, _)| text.starts_with(prefix));
        assert!(starts("You"), "{:?}", told.texts);
        assert!(!starts("Tidewatch"), "{:?}", told.texts);
        let (caption, rect) = told
            .texts
            .iter()
            .find(|(text, _)| text.starts_with("Sent for you"))
            .unwrap_or_else(|| panic!("the caption in {:?}", told.texts));
        assert!(caption.contains("away") && caption.contains("Because"), "{caption}");
        assert!(rect.top() >= told.bubble.bottom(), "the caption sits under the bubble");
        assert!((rect.right() - told.bubble.right()).abs() <= 0.5);
    }

    #[test]
    fn the_badge_sits_on_the_lower_right_of_the_owners_face() {
        let told = draw_told(Some(&away_record()));
        let rings = badge_rings(&told);
        assert_eq!(rings.len(), 1, "{rings:?}");
        let disc = tidewatch_view::badge_rect(told.face);
        assert_eq!(rings[0], disc.center());
        assert!(disc.center().x > told.face.center().x && disc.center().y > told.face.center().y);
        assert!((told.face.bottom() - told.bubble.bottom()).abs() <= 0.5, "same level as a bubble");
    }

    #[test]
    fn a_message_the_owner_typed_has_no_badge_and_no_caption() {
        let told = draw_told(None);
        assert_eq!(badge_rings(&told), Vec::<Pos2>::new());
        assert!(told.texts.iter().all(|(text, _)| !text.starts_with("Sent for you")));
        assert!(told.texts.iter().any(|(text, _)| text.starts_with("You")));
    }

    #[test]
    fn a_long_reason_is_cut_to_one_line_inside_the_bubble_width() {
        use tidewatch_core::sent::Reason;
        let record = Record::new(Reason::Away, &"because ".repeat(60), "Keep going.", None);
        let told = draw_told(Some(&record));
        let (caption, rect) = told
            .texts
            .iter()
            .find(|(text, _)| text.starts_with("Sent for you"))
            .unwrap_or_else(|| panic!("the caption in {:?}", told.texts));
        assert!(rect.height() < 20.0, "{caption}: {rect:?}");
        assert!(rect.width() <= user_width(600.0) + 0.5, "{rect:?}");
        assert!(rect.right() <= told.bubble.right() + 0.5, "{rect:?}");
    }
}
