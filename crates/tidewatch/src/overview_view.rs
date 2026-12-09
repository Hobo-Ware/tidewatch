//! The Overview (Cmd+0): it replaces the terminal area with a header (the title, the agent counts
//! and the repo chips with two repos or more) over one column of cards, one per agent: Needs you,
//! Working, Waiting, Idle folded, then Finished today folded. A count is drawn once: in its
//! section's head. A click on a card jumps to its tab. Also the face and the count of the
//! Overview row in the chat list.

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use jiff::tz::TimeZone;
use stdusk_egui::colors;

use crate::brand;
use crate::commands::Command;
use crate::mascot::{self, Pose};
use crate::overview::Row;
use crate::overview::{Board, Overview, RepoChip, WORKING_CAP, capped, repo_ink};
use crate::overview_agents::finished_today;
use crate::overview_cards::{self, Card, Group};
use crate::overview_cards_view;
use crate::overview_rail;
use crate::progress_view::flow;
use crate::reader_view::ellipsized;
use crate::screen_kit::TEXT_TAG;
use crate::screen_kit::{Size, TEXT_PAGE, TEXT_SECONDARY, button_width, heading};
use crate::status_view;
use crate::today_folds::Fold;
use tidewatch_core::panel_view::Tone;

const SIDE: f32 = crate::layout::EDGE;
pub(crate) const SECTION_GAP: f32 = 16.0;
pub(crate) const SECTION_PAD: f32 = 14.0;
pub(crate) const SECTION_HEAD_H: f32 = 22.0;
pub(crate) const HEAD_GAP: f32 = 12.0;
pub(crate) const SECTION_RADIUS: u8 = 14;
pub(crate) const SWATCH: f32 = 7.0;
const CHIP_H: f32 = Size::Compact.height();
const CHIP_GAP: f32 = 8.0;
const CHIP_CHARS: usize = 18;
const CHIP_ROWS_MAX: usize = 3;
const MASCOT_H: f32 = 120.0;
const BADGE_H: f32 = 16.0;
const FACE_CHECK: f32 = 0.62;
const SUMMARY_MIN_W: f32 = 160.0;
const TITLE: &str = "Overview";

/// The Today row's face in the chat list: a check on a teal plate, as the board draws it.
pub(crate) fn paint_today_face(painter: &Painter, face: Rect) {
    painter.circle_filled(face.center(), face.width() / 2.0, brand::teal());
    let check = Rect::from_center_size(face.center(), face.size() * FACE_CHECK);
    crate::code_block::paint_check(painter, check, brand::sidebar());
}

pub(crate) fn button_tip(keys: &str, needs: &[(String, usize)]) -> String {
    let waiting: Vec<&(String, usize)> = needs.iter().filter(|(_, count)| *count > 0).collect();
    let total: usize = waiting.iter().map(|(_, count)| count).sum();
    let who = match total {
        1 => "1 agent needs".to_owned(),
        n => format!("{n} agents need"),
    };
    match waiting.as_slice() {
        [] => format!("Overview ({keys})"),
        [(repo, _)] => format!("Overview ({keys})\n{who} you in {repo}"),
        several => {
            let split: Vec<String> =
                several.iter().map(|(repo, count)| format!("{count} in {repo}")).collect();
            format!("Overview ({keys})\n{who} you: {}", split.join(", "))
        }
    }
}

/// The amber count of the tabs that need you, centered on `center`.
pub(crate) fn paint_count(painter: &Painter, center: Pos2, count: usize) {
    let text = if count > 9 { "9+".to_owned() } else { count.to_string() };
    let font = FontId::monospace(TEXT_TAG);
    let galley = painter.layout_no_wrap(text, font, colors::bg());
    let width = (galley.size().x + 8.0).max(BADGE_H);
    let badge = Rect::from_center_size(center, vec2(width, BADGE_H));
    let fill = status_view::color(Tone::Needs).unwrap_or(Color32::YELLOW);
    painter.rect_filled(badge, BADGE_H, fill);
    painter.galley(badge.center() - galley.size() / 2.0, galley, colors::bg());
}

/// What the screen keeps: the repo chip for the session only, and the open sections, which the
/// app saves per repo (`today_folds`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    /// The repo chip picked, `None` for All.
    pub(crate) repo: Option<String>,
    pub(crate) opened: Vec<Fold>,
}

impl State {
    pub(crate) fn is_open(&self, fold: Fold) -> bool {
        self.opened.contains(&fold)
    }

    pub(crate) fn toggle(&mut self, fold: Fold) {
        if self.is_open(fold) {
            self.opened.retain(|open| *open != fold);
        } else {
            self.opened.push(fold);
        }
    }
}

/// What the rail lists.
#[derive(Default)]
pub(crate) struct Sections {
    /// The wall clock in unix seconds: what Finished today counts as today.
    pub(crate) now_secs: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Out {
    /// The tab whose card was clicked.
    pub(crate) jump: Option<u64>,
    /// The tab whose Needs you card had its main answer pressed, and the option's place.
    pub(crate) answer: Option<(u64, usize)>,
    /// The tab whose Open chat or Answer button was pressed: opened with its reply box asking for
    /// the keyboard.
    pub(crate) chat: Option<u64>,
}

/// Draws the Overview in `area` and returns what the user clicked.
pub(crate) fn show(
    ui: &mut Ui,
    area: Rect,
    overview: &Overview,
    state: &mut State,
    sections: &Sections,
) -> Out {
    ui.painter().rect_filled(area, 0.0, brand::ground());
    let board = overview.board(state.repo.as_deref());
    state.repo = state.repo.take().filter(|repo| board.chips.iter().any(|c| c.label == *repo));
    let head_h = header(ui, area, &board, state);
    let board = overview.board(state.repo.as_deref());
    let zone = TimeZone::system();
    let rows = board.needs.iter().chain(&board.working).chain(&board.waiting).chain(&board.idle);
    let done = finished_today(rows, sections.now_secs, &zone);
    let mut out = Out::default();
    let body = Rect::from_min_max(
        pos2(area.left() + SIDE, area.top() + head_h),
        pos2(area.right() - SIDE, area.bottom() - 14.0),
    );
    let mut content = ui.new_child(UiBuilder::new().max_rect(body));
    ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
        let width = ui.available_width();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        main_column(ui, width, &board, state, &mut out);
        overview_rail::show(ui, width, &done, (state, &zone), &mut out);
        ui.add_space(SECTION_GAP);
    });
    out
}

fn chip_width(ui: &Ui, chip: Option<&RepoChip>, active_all: usize) -> f32 {
    let (label, count, swatch) = match chip {
        Some(chip) => (chip_label(&chip.label), chip.count, SWATCH + 6.0),
        None => ("All".to_owned(), active_all, 0.0),
    };
    let font = FontId::proportional(TEXT_SECONDARY);
    let text = ui.painter().layout_no_wrap(label, font.clone(), brand::soft()).size().x;
    let count = ui.painter().layout_no_wrap(count.to_string(), font, brand::faint()).size().x;
    2.0 * Size::Compact.pad() + swatch + text + 6.0 + count
}

fn chip_label(label: &str) -> String {
    stdusk_egui::ui::ellipsize(label, CHIP_CHARS).0
}

fn header(ui: &mut Ui, area: Rect, board: &Board, state: &mut State) -> f32 {
    let (left, right) = (area.left() + SIDE, area.right() - SIDE);
    let painter = ui.painter().clone();
    let title = painter.layout_no_wrap(TITLE.to_owned(), heading(TEXT_PAGE), brand::text());
    let all: usize = board.chips.iter().map(|chip| chip.count).sum();
    let mut chips: Vec<Option<&RepoChip>> = vec![None];
    chips.extend(board.chips.iter().map(Some));
    let widths: Vec<f32> = chips.iter().map(|chip| chip_width(ui, *chip, all)).collect();
    let total: f32 = widths.iter().sum::<f32>() + CHIP_GAP * widths.len().saturating_sub(1) as f32;
    let row_top = area.top() + 16.0;
    let mid = row_top + CHIP_H / 2.0;
    let room = right - left - title.size().x - 24.0;
    let inline = total <= room;
    let title_at = pos2(left, mid - title.size().y / 2.0);
    let title_rect = Rect::from_min_size(title_at, title.size());
    painter.galley(title_at, title, brand::text());
    if board.total() > 0 {
        ui.interact(title_rect, ui.id().with("today-title"), Sense::hover())
            .on_hover_text(board.summary());
        let from = title_rect.right() + 16.0;
        let to = if inline && board.chips.len() > 1 { right - total - 16.0 } else { right };
        if to - from >= SUMMARY_MIN_W {
            let summary = ellipsized(
                &painter,
                &board.summary(),
                FontId::proportional(TEXT_SECONDARY),
                brand::muted(),
                to - from,
            );
            let at = pos2(from, title_rect.center().y - summary.size().y / 2.0 + 2.0);
            painter.galley(at, summary, brand::muted());
        }
    }
    if board.chips.len() < 2 {
        return 16.0 + CHIP_H + 14.0;
    }
    let wide = right - left;
    let wrapped = if inline {
        let mut x = right - total;
        let at = widths
            .iter()
            .map(|width| {
                let at = (x - left, 0.0);
                x += width + CHIP_GAP;
                at
            })
            .collect();
        Wrapped { at, full: CHIP_H, shown: CHIP_H, scrolls: false }
    } else {
        wrap_chips(&widths, wide)
    };
    let origin = if inline { pos2(left, row_top) } else { pos2(left, row_top + CHIP_H + 10.0) };
    let active: Option<String> =
        state.repo.clone().filter(|repo| board.chips.iter().any(|c| c.label == *repo));
    let laid = Laid { chips: &chips, widths: &widths, at: &wrapped.at, all };
    if wrapped.scrolls {
        let area = Rect::from_min_size(origin, vec2(wide, wrapped.shown));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
        ScrollArea::vertical().id_salt("overview-chips").auto_shrink([false, false]).show(
            &mut inner,
            |ui| {
                let size = vec2(wide - brand::SCROLL_ROOM, wrapped.full);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                paint_chips(ui, rect.min, &laid, active.as_deref(), state);
            },
        );
    } else {
        paint_chips(ui, origin, &laid, active.as_deref(), state);
    }
    let height = wrapped.shown;
    16.0 + height + if inline { 0.0 } else { 10.0 } + 14.0
}

struct Wrapped {
    at: Vec<(f32, f32)>,
    full: f32,
    shown: f32,
    scrolls: bool,
}

struct Laid<'a> {
    chips: &'a [Option<&'a RepoChip>],
    widths: &'a [f32],
    at: &'a [(f32, f32)],
    all: usize,
}

fn wrap_chips(widths: &[f32], width: f32) -> Wrapped {
    let cap = CHIP_ROWS_MAX as f32 * CHIP_H + (CHIP_ROWS_MAX - 1) as f32 * CHIP_GAP;
    let (at, full) = flow(widths, width, CHIP_H, CHIP_GAP);
    if full <= cap {
        return Wrapped { at, full, shown: full, scrolls: false };
    }
    let (at, full) = flow(widths, width - brand::SCROLL_ROOM, CHIP_H, CHIP_GAP);
    Wrapped { at, full, shown: cap, scrolls: true }
}

fn paint_chips(
    ui: &mut Ui,
    origin: Pos2,
    laid: &Laid<'_>,
    active: Option<&str>,
    state: &mut State,
) {
    let painter = ui.painter().clone();
    for ((chip, width), (x, y)) in laid.chips.iter().zip(laid.widths).zip(laid.at) {
        let rect = Rect::from_min_size(origin + vec2(*x, *y), vec2(*width, CHIP_H));
        let selected = match chip {
            Some(chip) => active == Some(chip.label.as_str()),
            None => active.is_none(),
        };
        let id = ui.id().with(("overview-chip", chip.map(|c| c.label.as_str())));
        let resp = ui.interact(rect, id, Sense::click());
        let (line, ink) = if selected {
            (brand::teal(), brand::teal_text())
        } else if resp.hovered() {
            (brand::faint(), brand::text())
        } else {
            (brand::item_line(), brand::soft())
        };
        painter.rect_stroke(
            rect,
            CornerRadius::same(Size::Compact.radius()),
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        let mut x = rect.left() + Size::Compact.pad();
        let (label, count) = match chip {
            Some(chip) => {
                let swatch = Rect::from_center_size(
                    pos2(x + SWATCH / 2.0, mid_of(rect)),
                    vec2(SWATCH, SWATCH),
                );
                painter.rect_filled(swatch, CornerRadius::same(2), repo_ink(&chip.label));
                x += SWATCH + 6.0;
                (chip_label(&chip.label), chip.count)
            }
            None => ("All".to_owned(), laid.all),
        };
        let font = FontId::proportional(TEXT_SECONDARY);
        let text = painter.layout_no_wrap(label, font.clone(), ink);
        let count = painter.layout_no_wrap(count.to_string(), font, brand::faint());
        painter.galley(pos2(x, mid_of(rect) - text.size().y / 2.0), text.clone(), ink);
        painter.galley(
            pos2(x + text.size().x + 6.0, mid_of(rect) - count.size().y / 2.0),
            count,
            brand::faint(),
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            state.repo = chip.map(|chip| chip.label.clone());
            ui.ctx().request_repaint();
        }
    }
}

fn mid_of(rect: Rect) -> f32 {
    rect.center().y
}

fn empty(ui: &mut Ui) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        let size = vec2(mascot::width_at(Pose::Asleep, MASCOT_H), MASCOT_H);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        mascot::show(ui, area, Pose::Asleep);
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(format!(
                "Nothing running. Start an agent with {}.",
                Command::NewTab.keys()
            ))
            .size(TEXT_SECONDARY)
            .color(brand::muted()),
        );
    });
}

fn cards_of<'a>(rows: &[&'a Row], group: Group) -> Vec<(&'a Row, Card)> {
    rows.iter().map(|row| (*row, overview_cards::card(row, group))).collect()
}

/// What the main column draws, top to bottom: a grid of cards for each of Needs you (the agents
/// that ask and the ones that failed), Working (capped, with Show all) and Waiting, then Idle
/// folded.
fn main_column(ui: &mut Ui, width: f32, board: &Board, state: &mut State, out: &mut Out) {
    if board.total() == 0 {
        empty(ui);
        return;
    }
    let failed = |row: &&Row| row.tone == Tone::Failed;
    let needs: Vec<&Row> = board.needs.iter().chain(board.idle.iter().filter(failed)).collect();
    let working: Vec<&Row> = board.working.iter().collect();
    let waiting: Vec<&Row> = board.waiting.iter().collect();
    let idle: Vec<&Row> = board.idle.iter().filter(|row| !failed(row)).collect();
    if !needs.is_empty() {
        let cards = cards_of(&needs, Group::Needs);
        overview_cards_view::section(ui, width, (Group::Needs, cards.len()), &cards, out);
        ui.add_space(SECTION_GAP);
    }
    if !working.is_empty() {
        let open = state.is_open(Fold::Working);
        let (shown, _) = capped(&working, WORKING_CAP, open);
        let cards = cards_of(shown, Group::Working);
        overview_cards_view::section(ui, width, (Group::Working, working.len()), &cards, out);
        if working.len() > WORKING_CAP {
            ui.add_space(8.0);
            let label = if open { "Show fewer" } else { "Show all" };
            if ghost(ui, ui.cursor().min, label) {
                state.toggle(Fold::Working);
            }
            ui.add_space(Size::Compact.height());
        }
        ui.add_space(SECTION_GAP);
    }
    if !waiting.is_empty() {
        let cards = cards_of(&waiting, Group::Waiting);
        overview_cards_view::section(ui, width, (Group::Waiting, cards.len()), &cards, out);
        ui.add_space(SECTION_GAP);
    }
    if !idle.is_empty() {
        idle_section(ui, width, &idle, state, out);
        ui.add_space(SECTION_GAP);
    }
}

/// Idle: its head alone while folded, its cards under it once open.
fn idle_section(ui: &mut Ui, width: f32, rows: &[&Row], state: &mut State, out: &mut Out) {
    let open = state.is_open(Fold::Idle);
    let (rect, _) = ui.allocate_exact_size(vec2(width, FOLD_HEAD_H), Sense::hover());
    let painter = ui.painter_at(rect);
    section_frame(&painter, rect, false);
    let title = format!("{} \u{b7} {}", Group::Idle.title(), rows.len());
    if fold_head(ui, &painter, rect, (&title, "nothing asked"), open) {
        state.toggle(Fold::Idle);
    }
    if open {
        ui.add_space(HEAD_GAP);
        overview_cards_view::grid(ui, width, Group::Idle, &cards_of(rows, Group::Idle), out);
    }
}

pub(crate) fn section_frame(painter: &Painter, rect: Rect, needs: bool) {
    let (fill, line) = if needs {
        (brand::needs_fill(), brand::struggle_line())
    } else {
        (brand::card(), brand::card_line())
    };
    painter.rect(
        rect,
        CornerRadius::same(SECTION_RADIUS),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
}

/// The height of a folded section: its head alone.
pub(crate) const FOLD_HEAD_H: f32 = SECTION_PAD * 2.0 + SECTION_HEAD_H;

/// The head of a section that folds, at the top of `section`: a chevron, `title` (with its count)
/// and a muted caption. True when clicked.
pub(crate) fn fold_head(
    ui: &mut Ui,
    painter: &Painter,
    section: Rect,
    (title, caption): (&str, &str),
    open: bool,
) -> bool {
    let head = Rect::from_min_size(section.min, vec2(section.width(), FOLD_HEAD_H));
    let key = title.split(" \u{b7} ").next().unwrap_or(title);
    let resp = ui.interact(head, ui.id().with(("fold-head", key)), Sense::click());
    let ink = if resp.hovered() { brand::text() } else { brand::soft() };
    let mid = head.center().y;
    chevron(painter, pos2(section.left() + SECTION_PAD + 4.0, mid), open, ink);
    let drawn = painter.text(
        pos2(section.left() + SECTION_PAD + 18.0, mid),
        Align2::LEFT_CENTER,
        title,
        heading(TEXT_TAG + 1.0),
        ink,
    );
    if !caption.is_empty() {
        painter.text(
            pos2(drawn.right() + 8.0, mid),
            Align2::LEFT_CENTER,
            caption,
            FontId::proportional(TEXT_TAG),
            brand::faint(),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn chevron(painter: &Painter, at: Pos2, open: bool, ink: Color32) {
    let points = if open {
        vec![at + vec2(-4.0, -2.0), at + vec2(4.0, -2.0), at + vec2(0.0, 3.0)]
    } else {
        vec![at + vec2(-2.0, -4.0), at + vec2(-2.0, 4.0), at + vec2(3.0, 0.0)]
    };
    painter.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// Draws `add` in `rect` without taking room in `ui`: a scope would pull its cursor back up.
pub(crate) fn in_rect<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    add(&mut child)
}

/// A ghost button of `label` at the left of `rect`'s top; true when clicked.
pub(crate) fn ghost(ui: &mut Ui, at: Pos2, label: &str) -> bool {
    let width = button_width(ui, label, Size::Compact);
    let rect = Rect::from_min_size(at, vec2(width, Size::Compact.height()));
    in_rect(ui, rect, |ui| {
        crate::screen_kit::quiet_button(ui, label, true, Size::Compact).clicked()
    })
}

/// The repo's square and name, its left edge at `left` and centered on `mid`. Returns the right edge.
pub(crate) fn repo_label(painter: &Painter, left: f32, mid: f32, name: &str, max_w: f32) -> f32 {
    let square = Rect::from_center_size(pos2(left + SWATCH / 2.0, mid), vec2(SWATCH, SWATCH));
    painter.rect_filled(square, CornerRadius::same(2), repo_ink(name));
    let text = ellipsized(
        painter,
        name,
        FontId::proportional(TEXT_SECONDARY),
        brand::soft(),
        max_w - SWATCH - 4.0,
    );
    let right = left + SWATCH + 4.0 + text.size().x;
    painter.galley(pos2(left + SWATCH + 4.0, mid - text.size().y / 2.0), text, brand::soft());
    right
}

#[cfg(test)]
mod tests;
