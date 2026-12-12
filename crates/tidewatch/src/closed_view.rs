//! Draws the Resume side of the new-tab form: the repo's closed sessions, one two-line row each
//! (the tab's avatar, else the CLI badge, the label the tab had, when it closed, Resume; the goal it worked on, else its
//! branch or folder, under it), the picked one highlighted. Drawn from plain data (`closed_state.rs`);
//! reports which row was picked or resumed.

use egui::{Align2, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};

use crate::agent_avatar;
use crate::brand;
use crate::closed_state::Row;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    FACE, Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, body, button_width, clickable,
    paint_cli_badge, quiet_button, selected_ink, selection_row,
};

pub(crate) const ROW_H: f32 = 58.0;
const ROW_GAP: f32 = 4.0;
const INTRO_H: f32 = 34.0;
const PAD: f32 = 10.0;
const FACE_GAP: f32 = 10.0;
const LINE_SHIFT: f32 = 10.0;
const WHEN_GAP: f32 = 12.0;

pub(crate) const EMPTY: &str = "No session closed here in the last 14 days.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Select(usize),
    Resume(String),
}

/// How tall the list is with room for `rows` sessions.
pub(crate) fn height(rows: usize) -> f32 {
    INTRO_H + (ROW_H + ROW_GAP) * rows.max(1) as f32
}

/// The second line of a row: what the session was for, else the branch or folder it worked in.
pub(crate) fn detail(row: &Row) -> &str {
    row.summary.as_deref().unwrap_or(&row.place)
}

pub(crate) fn show(ui: &mut Ui, area: Rect, rows: &[Row], picked: usize) -> Option<Picked> {
    let intro = Rect::from_min_size(area.min, vec2(area.width(), INTRO_H));
    let text = if rows.is_empty() {
        EMPTY
    } else {
        "Each one comes back where it ran, with its conversation."
    };
    ui.painter().text(
        intro.left_center(),
        Align2::LEFT_CENTER,
        text,
        body(TEXT_SECONDARY),
        brand::muted(),
    );
    let list = Rect::from_min_max(pos2(area.left(), intro.bottom()), area.max);
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    ScrollArea::vertical()
        .id_salt("resume-list")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let width = ui.available_width() - brand::SCROLL_ROOM;
            let mut out = None;
            for (index, row) in rows.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                out = out.or(draw_row(ui, rect, row, index, index == picked));
            }
            out
        })
        .inner
}

fn draw_row(ui: &mut Ui, rect: Rect, row: &Row, index: usize, picked: bool) -> Option<Picked> {
    let response = clickable(ui, rect, ("resume-row", &row.session_id));
    selection_row(ui.painter(), rect, picked, response.hovered());
    let label = if row.busy { "Opening..." } else { "Resume" };
    let button_w = button_width(ui, label, Size::Compact);
    let button = Rect::from_center_size(
        pos2(rect.right() - PAD - button_w / 2.0, rect.center().y),
        vec2(button_w, Size::Compact.height()),
    );
    let mut button_ui = ui.new_child(UiBuilder::new().max_rect(button));
    let resumed = quiet_button(&mut button_ui, label, !row.busy, Size::Compact)
        .on_hover_text(
            "Bring its worktree or folder back and continue the conversation in a new tab",
        )
        .clicked();
    let painter = ui.painter_at(rect);
    let top = rect.center().y - LINE_SHIFT;
    let bottom = rect.center().y + LINE_SHIFT;
    let face = Rect::from_center_size(pos2(rect.left() + PAD + FACE / 2.0, top), vec2(FACE, FACE));
    let wears_avatar = row
        .avatar
        .as_ref()
        .is_some_and(|avatar| agent_avatar::paint(ui.ctx(), &painter, face, avatar));
    if !wears_avatar {
        paint_cli_badge(&painter, face, &row.cli_id);
    }
    let left = face.right() + FACE_GAP;
    let right = button.left() - WHEN_GAP;
    let when = painter.layout_no_wrap(row.closed.clone(), body(TEXT_TAG), brand::muted());
    let when_w = when.size().x;
    painter.galley(pos2(right - when_w, top - when.size().y / 2.0), when, brand::muted());
    let ink = selected_ink(picked, brand::text());
    let room = (right - when_w - WHEN_GAP - left).max(0.0);
    let title = ellipsized(&painter, &row.title, body(TEXT_BODY), ink, room);
    painter.galley(pos2(left, top - title.size().y / 2.0), title, ink);
    let detail_room = (right - left).max(0.0);
    let line = ellipsized(&painter, detail(row), body(TEXT_SECONDARY), brand::soft(), detail_room);
    painter.galley(pos2(left, bottom - line.size().y / 2.0), line, brand::soft());
    if resumed {
        return Some(Picked::Resume(row.session_id.clone()));
    }
    let response = response.on_hover_text(detail(row));
    if response.double_clicked() {
        return Some(Picked::Resume(row.session_id.clone()));
    }
    response.clicked().then_some(Picked::Select(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(summary: Option<&str>) -> Row {
        Row {
            session_id: "s".into(),
            cli_id: "claude".into(),
            title: "fix-login".into(),
            summary: summary.map(str::to_owned),
            place: "agent/heron".into(),
            closed: "closed 2h ago".into(),
            busy: false,
            avatar: None,
        }
    }

    fn painted(row: &Row) -> Vec<(String, Rect)> {
        let ctx = crate::fonts::test_context();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..egui::RawInput::default()
        };
        let mut texts = Vec::new();
        let output = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, ROW_H));
            draw_row(ui, rect, row, 0, false);
        });
        for clipped in &output.shapes {
            crate::test_support::painted_text_rects(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn a_row_wears_its_tabs_avatar_and_only_without_one_the_cli_badge() {
        let mut worn = row(None);
        worn.avatar = Some(tidewatch_core::avatar::Avatar {
            svg: "<svg viewBox='0 0 64 64'><circle cx='32' cy='32' r='20' fill='teal'/></svg>"
                .into(),
            reason: "a teal dot".into(),
        });
        let letters = |row: &Row| painted(row).iter().filter(|(text, _)| text == "C").count();
        assert_eq!(letters(&row(None)), 1);
        assert_eq!(letters(&worn), 0);
    }

    #[test]
    fn the_second_line_is_the_summary_else_the_branch() {
        assert_eq!(detail(&row(Some("Fix the login redirect"))), "Fix the login redirect");
        assert_eq!(detail(&row(None)), "agent/heron");
    }
}
