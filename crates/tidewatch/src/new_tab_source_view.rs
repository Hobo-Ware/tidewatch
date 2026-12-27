//! The list the New agent sheet opens for PR, Issue and Branch: a find field and one row each,
//! picked with a click or with Up, Down and Enter while the find field has the keyboard.

use egui::{
    Align2, Id, Key, Modifiers, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, pos2,
    vec2,
};

use crate::brand;
use crate::icons::Icon;
use crate::new_tab::NewTab;
use crate::new_tab::source::{Row, Rows, Side};
use crate::new_tab_layout::{FIELD_H, LIST_GAP, LIST_H, ROW_H};
use crate::reader_view::{ellipsized, field_frame_on};
use crate::screen_kit::{
    TEXT_BODY, TEXT_SECONDARY, body, clickable, mono, selected_ink, selection_row,
};

const ROW_PAD: f32 = 10.0;
const ICON_W: f32 = 24.0;
const TAG_GAP: f32 = 8.0;
const BRANCH_SHARE: f32 = 0.34;

pub(crate) fn find_id() -> Id {
    Id::new("new-tab-source-find")
}

fn icon(side: Side) -> Icon {
    match side {
        Side::Blank | Side::Pull => Icon::PullRequest,
        Side::Issue => Icon::Issue,
        Side::Branch => Icon::Branch,
    }
}

/// The keys of the open list, read before its find field sees them. Returns whether it took one.
pub(crate) fn keys(ctx: &egui::Context, state: &mut NewTab, rows: &Rows) -> bool {
    let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let rows: &[Row] = match rows {
        Rows::Some(rows) => rows,
        Rows::None(_) => &[],
    };
    if pressed(Key::Escape) {
        state.fold_list();
        return true;
    }
    for (key, down) in [(Key::ArrowUp, false), (Key::ArrowDown, true)] {
        if pressed(key) {
            state.source.step(down, rows.len());
            return true;
        }
    }
    if pressed(Key::Enter) {
        if let Some(row) = rows.get(state.source.at()) {
            state.pick_row(row);
        }
        return true;
    }
    false
}

fn find_field(ui: &mut Ui, rect: Rect, state: &mut NewTab) {
    let mut text = state.source.find().to_owned();
    let hint = match state.source.side() {
        Side::Blank | Side::Pull => "Find a pull request",
        Side::Issue => "Find an issue",
        Side::Branch => "Find a branch",
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(1.0)));
    let field = field_frame_on(&mut child, brand::segment(), false, |ui| {
        ui.add_sized(
            vec2(ui.available_width(), FIELD_H - 12.0),
            TextEdit::singleline(&mut text)
                .id(find_id())
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(body(TEXT_BODY))
                .text_color(brand::text())
                .vertical_align(egui::Align::Center)
                .hint_text(RichText::new(hint).color(brand::faint())),
        )
    });
    if std::mem::take(&mut state.source.focus_find) {
        field.request_focus();
    }
    state.source.set_find(&text);
}

fn paint_row(ui: &mut Ui, rect: Rect, side: Side, row: &Row, selected: bool) -> bool {
    let response = clickable(ui, rect, ("source-row", &row.tag, &row.title));
    selection_row(ui.painter(), rect, selected, response.hovered());
    let painter = ui.painter_at(rect);
    let mid = rect.center().y;
    let left = rect.left() + ROW_PAD;
    let glyph = egui::FontId::proportional(16.0);
    let ink = selected_ink(selected, brand::muted());
    painter.text(pos2(left, mid), Align2::LEFT_CENTER, icon(side).glyph(), glyph, ink);
    let mut x = left + ICON_W;
    if !row.tag.is_empty() {
        let font = mono(TEXT_SECONDARY);
        let tag = painter.text(pos2(x, mid), Align2::LEFT_CENTER, &row.tag, font, brand::muted());
        x = tag.right() + TAG_GAP;
    }
    let mut right = rect.right() - ROW_PAD;
    if !row.detail.is_empty() {
        let room = rect.width() * BRANCH_SHARE;
        let font = mono(TEXT_SECONDARY);
        let galley = ellipsized(&painter, &row.detail, font, brand::faint(), room);
        let at = pos2(right - galley.size().x, mid - galley.size().y / 2.0);
        right = at.x - TAG_GAP;
        painter.galley(at, galley, brand::faint());
    }
    let ink = selected_ink(selected, brand::text());
    let title = ellipsized(&painter, &row.title, body(TEXT_BODY), ink, (right - x).max(1.0));
    let at = pos2(x, mid - title.size().y / 2.0);
    painter.galley(at, title, ink);
    response.on_hover_text(&row.title).clicked()
}

/// Draws the list over the width of `ui` and returns where it went.
pub(crate) fn show(ui: &mut Ui, state: &mut NewTab, rows: &Rows) -> Rect {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), LIST_H), Sense::hover());
    let find = Rect::from_min_size(area.min, vec2(area.width(), FIELD_H));
    find_field(ui, find, state);
    let list = Rect::from_min_max(pos2(area.left(), find.bottom() + LIST_GAP), area.max);
    let rows = match rows {
        Rows::Some(rows) => rows,
        Rows::None(why) => {
            let galley = ui.painter().layout(
                why.clone(),
                body(TEXT_SECONDARY),
                brand::muted(),
                list.width(),
            );
            ui.painter().galley(list.min + vec2(ROW_PAD, ROW_PAD), galley, brand::muted());
            return area;
        }
    };
    let side = state.source.side();
    let at = state.source.at();
    let scroll_to = std::mem::take(&mut state.source.scroll);
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    let scroll = ScrollArea::vertical()
        .id_salt(("new-tab-source", side.label()))
        .auto_shrink([false, false])
        .max_height(list.height())
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = list.width() - brand::SCROLL_ROOM;
            let mut picked = None;
            for (index, row) in rows.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                if paint_row(ui, rect, side, row, index == at) {
                    picked = Some(row);
                }
                if index == at && scroll_to {
                    ui.scroll_to_rect(rect, None);
                }
            }
            picked
        });
    if let Some(row) = scroll.inner {
        state.pick_row(row);
    }
    area
}
