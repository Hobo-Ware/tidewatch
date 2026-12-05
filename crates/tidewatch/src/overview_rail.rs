//! The right rail of the Today screen: Coming up, then the folded sections (what waits on an event,
//! what is parked, Finished today and Poofed today) under one another, each opening in place.
//! Running elsewhere is drawn under them by the caller. When the rail stacks under the main column,
//! the column draws Coming up (`coming_up`) and the rail starts at the folded sections.

use egui::{Align2, CornerRadius, FontId, Painter, Rect, Sense, Ui, pos2, vec2};
use jiff::tz::TimeZone;

use crate::agenda::{self, Day, Item, Mark, Rail};
use crate::brand;
use crate::overview::{PoofedRow, poofed_header};
use crate::overview_agents::Finished;
use crate::overview_agents_view;
use crate::overview_view::{
    FOLD_HEAD_H, HEAD_GAP, Head, Out, SECTION_GAP, SECTION_HEAD_H, SECTION_PAD, State, fold_head,
    repo_label, section_frame, section_head,
};
use crate::reader_view::ellipsized;
use crate::screen_kit::TEXT_TAG;
use crate::screen_kit::{TagFill, body, heading, paint_tag, tag_width};
use crate::today_folds::Fold;

const DAY_H: f32 = 22.0;
const DAY_GAP: f32 = 6.0;
const MONTH_H: f32 = 18.0;
const MONTH_GAP: f32 = 10.0;
const ITEM_H: f32 = 44.0;
const POOFED_ROW_H: f32 = 28.0;
const DOT: f32 = 6.0;
const TEXT_X: f32 = 16.0;
const TAG_GAP: f32 = 6.0;
const ABOUT: &str = "about";

/// What the rail lists.
pub(crate) struct Lists<'a> {
    /// Coming up's days, empty when the main column draws them.
    pub(crate) dated: &'a [Day],
    pub(crate) rail: &'a Rail,
    pub(crate) finished: &'a [Finished],
    pub(crate) poofed: &'a [PoofedRow],
}

pub(crate) fn show(
    ui: &mut Ui,
    width: f32,
    lists: &Lists<'_>,
    (state, zone): (&mut State, &TimeZone),
    out: &mut Out,
) {
    let mut drawn = false;
    let mut gap = |ui: &mut Ui| {
        if drawn {
            ui.add_space(SECTION_GAP);
        }
        drawn = true;
    };
    if !lists.dated.is_empty() {
        gap(ui);
        out.agenda = out.agenda.or(coming_up(ui, width, lists.dated));
    }
    if !lists.rail.events.is_empty() {
        gap(ui);
        let events = ("Waiting on events", Fold::Events);
        out.agenda = out.agenda.or(folded(ui, width, events, &lists.rail.events, state));
    }
    if !lists.rail.parked.is_empty() {
        gap(ui);
        let parked = ("Parked", Fold::Parked);
        out.agenda = out.agenda.or(folded(ui, width, parked, &lists.rail.parked, state));
    }
    if !lists.finished.is_empty() {
        gap(ui);
        let open = state.is_open(Fold::Finished);
        let (jump, toggled) = overview_agents_view::finished(ui, width, lists.finished, open, zone);
        out.jump = out.jump.or(jump);
        if toggled {
            state.toggle(Fold::Finished);
        }
    }
    if !lists.poofed.is_empty() {
        gap(ui);
        out.poofed = out.poofed.or(poofed_today(ui, width, lists.poofed, state));
    }
}

/// A group of items that starts folded: its header with the count, and the items under it once open.
fn folded(
    ui: &mut Ui,
    width: f32,
    (title, fold): (&str, Fold),
    items: &[Item],
    state: &mut State,
) -> Option<usize> {
    let open = state.is_open(fold);
    let body_h = if open { HEAD_GAP + items.len() as f32 * ITEM_H } else { 0.0 };
    let height = FOLD_HEAD_H + body_h;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    section_frame(&painter, rect, false);
    let title = format!("{title} \u{b7} {}", items.len());
    if fold_head(ui, &painter, rect, (&title, ""), open) {
        state.toggle(fold);
    }
    let mut clicked = None;
    if open {
        let mut y = rect.top() + FOLD_HEAD_H + HEAD_GAP - SECTION_PAD;
        for item in items {
            let row = Rect::from_min_size(
                pos2(rect.left() + SECTION_PAD - 6.0, y),
                vec2(width - SECTION_PAD * 2.0 + 12.0, ITEM_H),
            );
            if item_row(ui, &painter, row, item) {
                clicked = Some(item.row);
            }
            y += ITEM_H;
        }
    }
    clicked
}

/// Coming up: the dated days, each item a row that opens its tab.
pub(crate) fn coming_up(ui: &mut Ui, width: f32, days: &[Day]) -> Option<usize> {
    let body_h: f32 = days
        .iter()
        .enumerate()
        .map(|(at, day)| month_h(at, day) + DAY_H + day.items.len() as f32 * ITEM_H + DAY_GAP)
        .sum();
    let height = SECTION_PAD * 2.0 + SECTION_HEAD_H + HEAD_GAP + body_h - DAY_GAP;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    section_frame(&painter, rect, false);
    let count = format!("{} scheduled", agenda::count(days));
    section_head(
        &painter,
        rect,
        &Head { title: "Coming up", caption: "", count: &count, dot: None, ink: brand::text() },
    );
    let mut y = rect.top() + SECTION_PAD + SECTION_HEAD_H + HEAD_GAP;
    let mut clicked = None;
    for (at, day) in days.iter().enumerate() {
        if let (true, Some(month)) = (day.starts_month, &day.month) {
            if at > 0 {
                y += MONTH_GAP;
            }
            month_header(&painter, rect, y, month);
            y += MONTH_H;
        }
        let ink = if day.today { brand::teal_text() } else { brand::muted() };
        painter.text(
            pos2(rect.left() + SECTION_PAD, y + DAY_H / 2.0),
            Align2::LEFT_CENTER,
            &day.label,
            heading(TEXT_TAG),
            ink,
        );
        y += DAY_H;
        for item in &day.items {
            let row = Rect::from_min_size(
                pos2(rect.left() + SECTION_PAD - 6.0, y),
                vec2(width - SECTION_PAD * 2.0 + 12.0, ITEM_H),
            );
            if item_row(ui, &painter, row, item) {
                clicked = Some(item.row);
            }
            y += ITEM_H;
        }
        y += DAY_GAP;
    }
    clicked
}

fn month_h(at: usize, day: &Day) -> f32 {
    if day.starts_month { MONTH_H + if at > 0 { MONTH_GAP } else { 0.0 } } else { 0.0 }
}

fn month_header(painter: &Painter, rect: Rect, y: f32, month: &str) {
    let left = rect.left() + SECTION_PAD;
    let mid = y + MONTH_H / 2.0;
    let name =
        painter.text(pos2(left, mid), Align2::LEFT_CENTER, month, body(TEXT_TAG), brand::muted());
    painter.hline(
        (name.right() + 8.0)..=(rect.right() - SECTION_PAD),
        mid,
        egui::Stroke::new(1.0, brand::item_line()),
    );
}

fn item_row(ui: &mut Ui, painter: &Painter, rect: Rect, item: &Item) -> bool {
    let resp = ui.interact(rect, ui.id().with(("agenda-row", item.row)), Sense::click());
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), brand::item());
    }
    let parked = item.mark == Mark::Parked;
    let left = rect.left() + 6.0;
    let dot = if parked { brand::faint() } else { brand::teal() };
    painter.circle_filled(pos2(left + DOT / 2.0, rect.top() + 14.0), DOT / 2.0, dot);
    let text_x = left + TEXT_X;
    let room = rect.right() - 6.0 - text_x;
    let ink = if parked { brand::muted() } else { brand::text() };
    let tag = item.about.then(|| tag_width(painter, ABOUT));
    let title_room = tag.map_or(room, |tag| room - tag - TAG_GAP);
    let title = ellipsized(painter, &item.what, FontId::proportional(13.0), ink, title_room);
    let title_w = title.size().x;
    painter.galley(pos2(text_x, rect.top() + 6.0), title, ink);
    if tag.is_some() {
        paint_tag(
            painter,
            (text_x + title_w + TAG_GAP, rect.top() + 14.0),
            ABOUT,
            brand::muted(),
            TagFill::Line(brand::item_line()),
        );
    }
    let mid = rect.top() + 29.0;
    let right = repo_label(painter, text_x, mid, &item.place, room * 0.4);
    let mut tail = format!("\u{b7} {}", item.tab);
    if let Some(note) = &item.note {
        tail = format!("{tail} \u{b7} {note}");
    }
    let tail = ellipsized(
        painter,
        &tail,
        FontId::proportional(12.0),
        brand::muted(),
        (text_x + room - right - 6.0).max(1.0),
    );
    painter.galley(pos2(right + 6.0, mid - tail.size().y / 2.0), tail, brand::muted());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&item.tip).clicked()
}

fn poofed_today(ui: &mut Ui, width: f32, rows: &[PoofedRow], state: &mut State) -> Option<usize> {
    let open = state.is_open(Fold::Poofed);
    let body_h = if open { HEAD_GAP + rows.len() as f32 * POOFED_ROW_H } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, FOLD_HEAD_H + body_h), Sense::hover());
    let painter = ui.painter_at(rect);
    section_frame(&painter, rect, false);
    if fold_head(ui, &painter, rect, ("Poofed today", ""), open) {
        state.toggle(Fold::Poofed);
    }
    painter.text(
        pos2(rect.right() - SECTION_PAD, rect.top() + FOLD_HEAD_H / 2.0),
        Align2::RIGHT_CENTER,
        poofed_header(rows),
        FontId::proportional(TEXT_TAG + 1.0),
        brand::muted(),
    );
    if !open {
        return None;
    }
    let mut y = rect.top() + FOLD_HEAD_H + HEAD_GAP - SECTION_PAD;
    let mut clicked = None;
    for (index, row) in rows.iter().enumerate() {
        let line = Rect::from_min_size(
            pos2(rect.left() + SECTION_PAD - 6.0, y),
            vec2(width - SECTION_PAD * 2.0 + 12.0, POOFED_ROW_H),
        );
        let resp = ui.interact(
            line,
            ui.id().with(("poofed-row", row.name.as_str(), index)),
            Sense::click(),
        );
        if resp.hovered() {
            painter.rect_filled(line, CornerRadius::same(6), brand::item());
        }
        let outcome_ink =
            if row.outcome == "answered" { brand::muted() } else { brand::teal_text() };
        let took =
            painter.layout_no_wrap(row.took.clone(), FontId::proportional(12.0), brand::muted());
        let outcome =
            painter.layout_no_wrap(row.outcome.clone(), FontId::proportional(12.0), outcome_ink);
        let right = line.right() - 6.0;
        painter.galley(
            pos2(right - took.size().x, line.center().y - took.size().y / 2.0),
            took.clone(),
            brand::muted(),
        );
        let outcome_x = right - took.size().x - 10.0 - outcome.size().x;
        painter.galley(
            pos2(outcome_x, line.center().y - outcome.size().y / 2.0),
            outcome,
            outcome_ink,
        );
        let name = ellipsized(
            &painter,
            &row.name,
            FontId::proportional(13.0),
            brand::soft(),
            (outcome_x - line.left() - 6.0 - 12.0).max(1.0),
        );
        painter.galley(
            pos2(line.left() + 6.0, line.center().y - name.size().y / 2.0),
            name,
            brand::soft(),
        );
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&row.summary)
            .clicked()
        {
            clicked = Some(row.index);
        }
        y += POOFED_ROW_H;
    }
    clicked
}
