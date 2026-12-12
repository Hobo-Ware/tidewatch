//! Draws the Overview's cards (`overview_cards`): a grid of one card per agent under a group head.
//! A card shows the agent's face and name, its repo, its live state line, its goal, a bar of its
//! plan's steps and where it is in the plan; a card that needs the owner adds its main button and
//! Open chat. A click on a card opens the agent's tab. Only the cards in the clip are painted.

use egui::{Align2, CornerRadius, FontId, Painter, Rect, Sense, Ui, pos2, vec2};

use crate::agent_avatar::{self, Face};
use crate::brand;
use crate::light::{self, Lift};
use crate::overview::Row;
use crate::overview_agents::segments;
use crate::overview_cards::{CARD_GAP, Card, Group, card_width, columns};
use crate::overview_view::{Out, SWATCH, repo_label};
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, button_width, heading, primary_button, quiet_button,
};
use crate::status_view;

pub(crate) const CARD_H: f32 = 132.0;
pub(crate) const NEEDS_CARD_H: f32 = 172.0;
pub(crate) const HEAD_H: f32 = 28.0;
const PAD: f32 = 14.0;
const RADIUS: u8 = 12;
const FACE: f32 = 20.0;
const BAR_H: f32 = 4.0;
const SEGMENT_GAP: f32 = 2.0;
const BUTTON_GAP: f32 = 8.0;
const OPEN_CHAT: &str = "Open chat";

fn card_h(group: Group) -> f32 {
    if group == Group::Needs { NEEDS_CARD_H } else { CARD_H }
}

fn grid_height(group: Group, count: usize, width: f32) -> f32 {
    let rows = count.div_ceil(columns(width));
    rows as f32 * card_h(group) + rows.saturating_sub(1) as f32 * CARD_GAP
}

/// The head of a group and its grid. `total` is what the head counts, which is more than `cards`
/// when the group is capped.
pub(crate) fn section(
    ui: &mut Ui,
    width: f32,
    (group, total): (Group, usize),
    cards: &[(&Row, Card)],
    out: &mut Out,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEAD_H), Sense::hover());
    head(ui.painter(), rect, group, total);
    grid(ui, width, group, cards, out);
}

/// The cards of a group in rows of as many as fit `width`.
pub(crate) fn grid(ui: &mut Ui, width: f32, group: Group, cards: &[(&Row, Card)], out: &mut Out) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, grid_height(group, cards.len(), width)), Sense::hover());
    let painter = ui.painter_at(rect);
    let cols = columns(width);
    let each = card_width(width, cols);
    let clip = ui.clip_rect();
    for (index, (row, card)) in cards.iter().enumerate() {
        let (line, column) = (index / cols, index % cols);
        let at = pos2(
            rect.left() + column as f32 * (each + CARD_GAP),
            rect.top() + line as f32 * (card_h(group) + CARD_GAP),
        );
        let area = Rect::from_min_size(at, vec2(each, card_h(group)));
        if area.intersects(clip) {
            card_view(ui, &painter, area, (row, card), out);
        }
    }
}

fn head(painter: &Painter, rect: Rect, group: Group, total: usize) {
    let ink = group.ink();
    let mid = rect.center().y - 3.0;
    light::dot(painter, pos2(rect.left() + 4.0, mid), 4.0, ink);
    painter.text(
        pos2(rect.left() + 16.0, mid),
        Align2::LEFT_CENTER,
        format!("{} \u{b7} {total}", group.title()),
        heading(TEXT_TAG + 1.0),
        ink,
    );
}

fn tip_of(row: &Row, card: &Card) -> String {
    let mut lines = vec![row.title.clone(), card.state.clone()];
    lines.extend(card.goal.clone());
    lines.push(status_view::describe(&row.status));
    lines.extend(row.tokens.as_ref().map(|tokens| tokens.tip.clone()));
    lines.join("\n")
}

fn card_view(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    (row, card): (&Row, &Card),
    out: &mut Out,
) {
    let needs = card.group == Group::Needs;
    let resp = ui.interact(rect, ui.id().with(("overview-card", card.tab_id)), Sense::click());
    let warm = light::ease(ui.ctx(), resp.id.with("warm"), resp.hovered());
    let (fill, line, lit_line) = if needs {
        (brand::needs_fill(), brand::struggle_line(), brand::needs().gamma_multiply(0.6))
    } else {
        (brand::card(), brand::card_line(), brand::faint())
    };
    let lift = if resp.hovered() { Lift::Hover } else { Lift::Card };
    light::raised(painter, rect, RADIUS, (fill, line.lerp_to_gamma(lit_line, warm)), lift);
    if needs {
        painter.add(light::tint(rect.shrink(1.0), f32::from(RADIUS) - 1.0, brand::needs(), 0.07));
    }
    let (left, right) = (rect.left() + PAD, rect.right() - PAD);
    let width = right - left;
    let mut y = rect.top() + PAD;
    let face = Rect::from_min_size(pos2(left, y), vec2(FACE, FACE));
    let looks = Face::of(&row.profile, &row.agent_id, row.avatar.clone());
    if agent_avatar::paint_face(ui.ctx(), painter, face, &looks)
        && let Some(avatar) = looks.avatar()
    {
        agent_avatar::hover(ui, face, row.tab_id, avatar);
    }
    let mid = y + FACE / 2.0;
    let place = painter.layout_no_wrap(
        row.place.clone(),
        FontId::proportional(TEXT_SECONDARY),
        brand::soft(),
    );
    let place_w = (place.size().x + SWATCH + 4.0).min(width * 0.35);
    repo_label(painter, right - place_w, mid, &row.place, place_w);
    let name_x = left + FACE + 8.0;
    let name = ellipsized(
        painter,
        &row.title,
        heading(TEXT_BODY),
        brand::text(),
        (right - place_w - 8.0 - name_x).max(40.0),
    );
    painter.galley(pos2(name_x, mid - name.size().y / 2.0), name, brand::text());
    y += FACE + 8.0;
    let dot = if card.group == Group::Working { 16.0 } else { 0.0 };
    if dot > 0.0 {
        light::dot(painter, pos2(left + 4.0, y + 9.0), 3.0, brand::working());
    }
    let state =
        ellipsized(painter, &card.state, heading(TEXT_SECONDARY), card.state_ink, width - dot);
    painter.galley(pos2(left + dot, y + 9.0 - state.size().y / 2.0), state, card.state_ink);
    y += 18.0 + 4.0;
    if let Some(goal) = &card.goal {
        let galley =
            ellipsized(painter, goal, FontId::proportional(TEXT_SECONDARY), brand::muted(), width);
        painter.galley(pos2(left, y + 8.0 - galley.size().y / 2.0), galley, brand::muted());
    }
    y += 16.0 + 10.0;
    bar(painter, (left, y), width, card);
    y += BAR_H + 8.0;
    let place = ellipsized(
        painter,
        &card.where_line,
        FontId::proportional(TEXT_SECONDARY),
        brand::soft(),
        width,
    );
    painter.galley(pos2(left, y + 8.0 - place.size().y / 2.0), place, brand::soft());
    let mut clicked = false;
    if let Some(pick) = &card.pick {
        let top = rect.bottom() - PAD - Size::Compact.height();
        clicked = buttons(ui, (left, top), pick, card.tab_id, out);
    }
    let resp =
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip_of(row, card));
    if resp.clicked() && !clicked {
        out.jump = out.jump.or(Some(card.tab_id));
    }
}

fn bar(painter: &Painter, (x, y): (f32, f32), width: f32, card: &Card) {
    let Some((done, total)) = card.steps else { return };
    let (filled, count) = segments(done, total);
    let gaps = SEGMENT_GAP * count.saturating_sub(1) as f32;
    let each = ((width - gaps) / count as f32).max(1.0);
    for index in 0..count {
        let seg = Rect::from_min_size(
            pos2(x + index as f32 * (each + SEGMENT_GAP), y),
            vec2(each, BAR_H),
        );
        if index + 1 == filled {
            light::bar(painter, seg, brand::teal());
        } else {
            let ink = if index < filled { brand::teal() } else { brand::item_line() };
            painter.rect_filled(seg, CornerRadius::same(2), ink);
        }
    }
}

/// The main button and Open chat of a card that needs the owner; true when one was pressed.
fn buttons(
    ui: &mut Ui,
    (x, top): (f32, f32),
    pick: &crate::overview_cards::Pick,
    tab: u64,
    out: &mut Out,
) -> bool {
    let h = Size::Compact.height();
    let main_w = button_width(ui, &pick.label, Size::Compact);
    let main = Rect::from_min_size(pos2(x, top), vec2(main_w, h));
    let mut pressed = false;
    if crate::overview_view::in_rect(ui, main, |ui| {
        primary_button(ui, &pick.label, true, Size::Compact).clicked()
    }) {
        pressed = true;
        match pick.option {
            Some(index) if out.answer.is_none() => out.answer = Some((tab, index)),
            Some(_) => {}
            None => out.chat = out.chat.or(Some(tab)),
        }
    }
    if pick.option.is_none() {
        return pressed;
    }
    let chat_w = button_width(ui, OPEN_CHAT, Size::Compact);
    let chat = Rect::from_min_size(pos2(main.right() + BUTTON_GAP, top), vec2(chat_w, h));
    let opened = crate::overview_view::in_rect(ui, chat, |ui| {
        quiet_button(ui, OPEN_CHAT, true, Size::Compact).clicked()
    });
    if opened {
        out.chat = out.chat.or(Some(tab));
    }
    pressed || opened
}
