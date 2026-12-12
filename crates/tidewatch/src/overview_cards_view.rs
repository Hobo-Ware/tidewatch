//! Draws the Overview's agents (`overview_cards`): a card for each one that needs the owner, with
//! the whole question or command and its answers, and one compact row for everyone else. A click
//! on a card or a row opens the agent's tab. Only what is in the clip is painted.

use egui::text::LayoutJob;
use egui::{CornerRadius, FontId, Painter, Rect, Sense, Stroke, TextFormat, Ui, pos2, vec2};

use crate::agent_avatar::{self, Face};
use crate::brand;
use crate::light::{self, Lift};
use crate::overview::Row;
use crate::overview_agents::segments;
use crate::overview_cards::{Card, Group, Pick, PickDoes};
use crate::overview_view::{Out, SWATCH, in_rect, repo_label};
use crate::permission_card::TextBox;
use crate::progress_view::flow;
use crate::reader_rows::ToolKind;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, button_width, danger_button, heading, primary_button,
    quiet_button,
};
use crate::status_view;

pub(crate) const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 56.0;
const PAD: f32 = 18.0;
const RADIUS: u8 = 14;
const FACE: f32 = 26.0;
const FACE_GAP: f32 = 10.0;
const PART_GAP: f32 = 12.0;
const CARD_GAP: f32 = 12.0;
const COLUMN_GAP: f32 = 32.0;
const BAR_H: f32 = 4.0;
const BAR_W: f32 = 94.0;
const SEGMENT_GAP: f32 = 2.0;
const DOT_ROOM: f32 = 22.0;
const BUTTON_GAP: f32 = 8.0;
const TWO_COLUMNS_FROM: f32 = 760.0;
const NEEDS_SHARE: f32 = 0.54;
const OPEN_CHAT: &str = "Open chat";

/// The width of what needs the owner and of everyone else, side by side; `None` when they stack.
pub(crate) fn columns(width: f32) -> Option<(f32, f32)> {
    (width >= TWO_COLUMNS_FROM).then(|| {
        let room = width - COLUMN_GAP;
        let needs = (room * NEEDS_SHARE).round();
        (needs, room - needs)
    })
}

pub(crate) fn head(ui: &mut Ui, width: f32, (title, count): (&str, usize), ink: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEAD_H), Sense::hover());
    ui.painter().text(
        pos2(rect.left(), rect.center().y - 4.0),
        egui::Align2::LEFT_CENTER,
        format!("{title} \u{b7} {count}"),
        heading(TEXT_SECONDARY),
        ink,
    );
}

fn tip_of(row: &Row, card: &Card) -> String {
    let mut lines = vec![row.title.clone(), card.state.clone()];
    lines.extend(row.summary.clone());
    lines.push(status_view::describe(&row.status));
    lines.extend(row.tokens.as_ref().map(|tokens| tokens.tip.clone()));
    lines.join("\n")
}

fn paint_face(ui: &Ui, painter: &Painter, face: Rect, row: &Row) {
    let looks = Face::of(&row.profile, &row.agent_id, row.avatar.clone());
    if agent_avatar::paint_face(ui.ctx(), painter, face, &looks)
        && let Some(avatar) = looks.avatar()
    {
        agent_avatar::hover(ui, face, row.tab_id, avatar);
    }
}

/// The repo, when the window holds more than one, then `text`. Both end before `right`.
fn quiet_line(
    painter: &Painter,
    (left, right, mid): (f32, f32, f32),
    repo: Option<&str>,
    job: LayoutJob,
) {
    let mut x = left;
    if let Some(repo) = repo {
        let room = ((right - left) * 0.4).max(SWATCH + 12.0);
        x = repo_label(painter, left, mid, repo, room) + 10.0;
    }
    if right - x < 20.0 || job.is_empty() {
        return;
    }
    let mut job = job;
    job.wrap = egui::text::TextWrapping::truncate_at_width(right - x);
    let galley = painter.layout_job(job);
    painter.galley(pos2(x, mid - galley.size().y / 2.0), galley, brand::muted());
}

fn plain(text: &str, ink: egui::Color32) -> LayoutJob {
    LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(TEXT_SECONDARY), ink)
}

/// Where each answer goes, left to right and wrapping, with Open chat at the right of the last
/// line that has room for it.
fn button_spots(widths: &[f32], chat: Option<f32>, room: f32) -> (Vec<(f32, f32)>, f32) {
    let h = Size::Compact.height();
    let (mut spots, mut height) = flow(widths, room, h, BUTTON_GAP);
    if let Some(chat) = chat {
        let last = spots.last().zip(widths.last()).map_or(0.0, |((x, _), w)| x + w + BUTTON_GAP);
        let mut top = (height - h).max(0.0);
        if last + chat > room {
            top = height + BUTTON_GAP;
            height = top + h;
        }
        spots.push(((room - chat).max(0.0), top));
    }
    (spots, height)
}

/// The card of an agent that waits for the owner, as tall as what it asks.
pub(crate) fn needs_card(
    ui: &mut Ui,
    width: f32,
    (row, card): (&Row, &Card),
    repos: bool,
    out: &mut Out,
) {
    let inner = width - 2.0 * PAD;
    let wrapped = |text: &str, size: f32, ink| {
        ui.painter().layout(text.to_owned(), FontId::proportional(size), ink, inner)
    };
    let ask = wrapped(&card.state, TEXT_BODY, card.state_ink);
    let why = card.why.as_deref().map(|why| wrapped(why, TEXT_SECONDARY, brand::muted()));
    let call =
        card.call.as_ref().filter(|(_, argument)| !argument.is_empty()).map(|(tool, argument)| {
            TextBox::lay_out(ui, argument, ToolKind::of(tool) == ToolKind::Command, inner)
        });
    let cap = |width: f32| width.min(inner);
    let widths: Vec<f32> =
        card.picks.iter().map(|pick| cap(button_width(ui, &pick.label, Size::Compact))).collect();
    let only_opens = card.picks.iter().all(|pick| pick.does == PickDoes::Open);
    let chat = (!only_opens).then(|| button_width(ui, OPEN_CHAT, Size::Compact));
    let (spots, buttons_h) = button_spots(&widths, chat, inner);
    let head_h = FACE + 8.0;
    let why_h = why.as_ref().map_or(0.0, |why| 4.0 + why.size().y);
    let call_h = call.as_ref().map_or(0.0, |call| PART_GAP + call.height());
    let height = 2.0 * PAD + head_h + ask.size().y + why_h + call_h + PART_GAP + 2.0 + buttons_h;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.add_space(CARD_GAP);
    if !rect.intersects(ui.clip_rect()) {
        return;
    }
    let painter = ui.painter_at(rect.expand(8.0));
    let resp = ui.interact(rect, ui.id().with(("overview-card", card.tab_id)), Sense::click());
    let warm = light::ease(ui.ctx(), resp.id.with("warm"), resp.hovered());
    let line = brand::struggle_line().lerp_to_gamma(brand::needs().gamma_multiply(0.6), warm);
    let lift = if resp.hovered() { Lift::Hover } else { Lift::Card };
    light::raised(&painter, rect, RADIUS, (brand::card(), line), lift);
    let (left, right) = (rect.left() + PAD, rect.right() - PAD);
    let mut y = rect.top() + PAD;
    let mid = y + FACE / 2.0;
    paint_face(ui, &painter, Rect::from_min_size(pos2(left, y), vec2(FACE, FACE)), row);
    let font = FontId::proportional(TEXT_SECONDARY);
    let wait = painter.layout_no_wrap(card.wait.clone().unwrap_or_default(), font, brand::muted());
    let wait_left = right - wait.size().x;
    painter.galley(pos2(wait_left, mid - wait.size().y / 2.0), wait, brand::muted());
    let name_x = left + FACE + FACE_GAP;
    let name_room = ((wait_left - 12.0 - name_x) * 0.6).max(40.0);
    let name = ellipsized(&painter, &row.title, heading(TEXT_BODY), brand::text(), name_room);
    let after = name_x + name.size().x + 12.0;
    painter.galley(pos2(name_x, mid - name.size().y / 2.0), name, brand::text());
    let repo = repos.then_some(row.place.as_str());
    let place = plain(&card.where_line, brand::muted());
    quiet_line(&painter, (after, wait_left - 12.0, mid), repo, place);
    y += head_h;
    let ask_h = ask.size().y;
    painter.galley(pos2(left, y), ask, card.state_ink);
    y += ask_h;
    if let Some(why) = why {
        painter.galley(pos2(left, y + 4.0), why, brand::muted());
        y += why_h;
    }
    if let Some(call) = call {
        let area = Rect::from_min_size(pos2(left, y + PART_GAP), vec2(inner, call.height()));
        let id = format!("overview-call-{}", card.tab_id);
        in_rect(ui, area, |ui| call.show(ui, &id));
        y += call_h;
    }
    y += PART_GAP + 2.0;
    let at = |(x, top): (f32, f32), width: f32| {
        Rect::from_min_size(pos2(left + x, y + top), vec2(width, Size::Compact.height()))
    };
    let mut pressed = false;
    for ((pick, width), spot) in card.picks.iter().zip(&widths).zip(&spots) {
        if answer_button(ui, at(*spot, *width), pick) {
            pressed = true;
            take(pick, card.tab_id, out);
        }
    }
    if let Some((width, spot)) = chat.zip(spots.last().copied())
        && in_rect(ui, at(spot, width), |ui| {
            quiet_button(ui, OPEN_CHAT, true, Size::Compact).clicked()
        })
    {
        pressed = true;
        out.chat = out.chat.or(Some(card.tab_id));
    }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !pressed {
        out.jump = out.jump.or(Some(card.tab_id));
    }
}

fn answer_button(ui: &mut Ui, rect: Rect, pick: &Pick) -> bool {
    in_rect(ui, rect, |ui| {
        let button = match pick.does {
            PickDoes::Deny => danger_button(ui, &pick.label, Size::Compact),
            _ if pick.main => primary_button(ui, &pick.label, true, Size::Compact),
            _ => quiet_button(ui, &pick.label, true, Size::Compact),
        };
        match &pick.whole {
            Some(whole) => button.on_hover_text(whole),
            None => button,
        }
        .clicked()
    })
}

fn take(pick: &Pick, tab: u64, out: &mut Out) {
    match pick.does {
        PickDoes::Option(index) => out.answer = out.answer.or(Some((tab, index))),
        PickDoes::Allow | PickDoes::Deny => {
            out.permit = out.permit.or(Some((tab, pick.does == PickDoes::Allow)));
        }
        PickDoes::Open => out.chat = out.chat.or(Some(tab)),
    }
}

/// One agent that does not need the owner: its face, its name over what it does and where it is
/// in its plan, the bar of its steps and its status dot.
pub(crate) fn line(
    ui: &mut Ui,
    width: f32,
    (row, card): (&Row, &Card),
    (repos, last): (bool, bool),
    out: &mut Out,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    if !rect.intersects(ui.clip_rect()) {
        return;
    }
    let painter = ui.painter_at(rect);
    let warm = light::ease(ui.ctx(), resp.id.with("warm"), resp.hovered());
    if warm > 0.0 {
        let fill = brand::hover_wash().gamma_multiply(warm);
        painter.rect_filled(rect.shrink2(vec2(0.0, 2.0)), CornerRadius::same(10), fill);
    }
    if !last {
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, brand::item_line()));
    }
    let mid = rect.center().y;
    let left = rect.left() + 8.0;
    let face = Rect::from_min_size(pos2(left, mid - FACE / 2.0), vec2(FACE, FACE));
    paint_face(ui, &painter, face, row);
    let dot = pos2(rect.right() - 12.0, mid);
    if let Some(ink) = status_view::color(row.tone) {
        light::dot(&painter, dot, 4.0, ink);
    }
    let bar_w = BAR_W.min(width * 0.2);
    let bar_left = rect.right() - DOT_ROOM - bar_w - 4.0;
    bar(&painter, (bar_left, mid - BAR_H / 2.0), bar_w, card);
    let right = if card.steps.is_some() { bar_left } else { rect.right() - DOT_ROOM } - 14.0;
    let text_x = face.right() + FACE_GAP;
    let name = ellipsized(&painter, &row.title, heading(TEXT_BODY), brand::text(), right - text_x);
    painter.galley(pos2(text_x, mid - 10.0 - name.size().y / 2.0), name, brand::text());
    let font = FontId::proportional(TEXT_SECONDARY);
    let mut job = LayoutJob::default();
    job.append(&card.state, 0.0, TextFormat::simple(font.clone(), card.state_ink));
    if !card.where_line.is_empty() {
        let gap = if card.state.is_empty() { "" } else { " \u{b7} " };
        let text = format!("{gap}{}", card.where_line);
        job.append(&text, 0.0, TextFormat::simple(font, brand::muted()));
    }
    quiet_line(&painter, (text_x, right, mid + 10.0), repos.then_some(row.place.as_str()), job);
    let resp =
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip_of(row, card));
    if resp.clicked() {
        out.jump = out.jump.or(Some(card.tab_id));
    }
}

fn bar(painter: &Painter, (x, y): (f32, f32), width: f32, card: &Card) {
    let Some((done, total)) = card.steps else { return };
    let (filled, count) = segments(done, total);
    let gaps = SEGMENT_GAP * count.saturating_sub(1) as f32;
    let each = ((width - gaps) / count as f32).max(1.0);
    for index in 0..count {
        let left = x + index as f32 * (each + SEGMENT_GAP);
        let seg = Rect::from_min_size(pos2(left, y), vec2(each, BAR_H));
        let ink = if index < filled { brand::teal() } else { brand::item_line() };
        painter.rect_filled(seg, CornerRadius::same(2), ink);
    }
}

/// The ink of a group's head.
pub(crate) fn head_ink(group: Group) -> egui::Color32 {
    if group == Group::Needs { brand::needs() } else { brand::teal_text() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_chat_sits_at_the_right_and_takes_a_line_of_its_own_only_without_room() {
        let h = Size::Compact.height();
        let (spots, height) = button_spots(&[80.0, 60.0], Some(90.0), 400.0);
        assert_eq!((spots[2], height), ((310.0, 0.0), h));
        let (spots, height) = button_spots(&[80.0, 60.0], Some(90.0), 200.0);
        assert_eq!((spots[2], height), ((110.0, h + BUTTON_GAP), 2.0 * h + BUTTON_GAP));
    }

    #[test]
    fn the_two_columns_stack_in_a_narrow_window() {
        assert_eq!(columns(700.0), None);
        let (needs, rest) = columns(1000.0).expect("two columns");
        assert!(needs > rest && needs + rest + COLUMN_GAP <= 1000.0);
    }
}
