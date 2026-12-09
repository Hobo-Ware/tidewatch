//! Draws Finished today on the Overview: a folded head with the count and, once open, one row per
//! step ticked today. A click on a row jumps to the agent's tab.

use egui::{Align2, CornerRadius, FontId, Painter, Rect, Sense, Ui, pos2, vec2};
use jiff::tz::TimeZone;

use crate::brand;
use crate::overview_agents::{FINISHED_ROW_H, Finished, clock};
use crate::overview_view::{FOLD_HEAD_H, HEAD_GAP, SECTION_PAD, fold_head, section_frame};
use crate::reader_view::ellipsized;
use crate::screen_kit::TEXT_SECONDARY;

/// The Finished today panel's height: its head alone while folded.
pub(crate) fn finished_height(count: usize, open: bool) -> f32 {
    if open {
        FOLD_HEAD_H + HEAD_GAP - SECTION_PAD + count as f32 * FINISHED_ROW_H + SECTION_PAD
    } else {
        FOLD_HEAD_H
    }
}

/// Draws Finished today: a folded head with the count, every row once open. Returns the tab of a
/// clicked row and whether the head was clicked.
pub(crate) fn finished(
    ui: &mut Ui,
    width: f32,
    done: &[Finished],
    open: bool,
    zone: &TimeZone,
) -> (Option<u64>, bool) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, finished_height(done.len(), open)), Sense::hover());
    let painter = ui.painter_at(rect);
    section_frame(&painter, rect, false);
    let title = format!("Finished today \u{b7} {}", done.len());
    let toggled = fold_head(ui, &painter, rect, (&title, ""), open);
    let mut jump = None;
    if !open {
        return (jump, toggled);
    }
    let mut y = rect.top() + FOLD_HEAD_H + HEAD_GAP - SECTION_PAD;
    for (index, item) in done.iter().enumerate() {
        let line = Rect::from_min_size(
            pos2(rect.left() + SECTION_PAD - 6.0, y),
            vec2(width - SECTION_PAD * 2.0 + 12.0, FINISHED_ROW_H),
        );
        let resp =
            ui.interact(line, ui.id().with(("finished-row", item.tab_id, index)), Sense::click());
        if resp.hovered() {
            painter.rect_filled(line, CornerRadius::same(6), brand::item());
        }
        finished_row(&painter, line, item, zone);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&item.text).clicked()
        {
            jump = Some(item.tab_id);
        }
        y += FINISHED_ROW_H;
    }
    (jump, toggled)
}

fn finished_row(painter: &Painter, line: Rect, item: &Finished, zone: &TimeZone) {
    let mid = line.center().y;
    let time = painter.text(
        pos2(line.left() + 6.0, mid),
        Align2::LEFT_CENTER,
        clock(item.at, zone),
        FontId::monospace(TEXT_SECONDARY),
        brand::faint(),
    );
    let agent = painter.layout_no_wrap(
        item.agent.clone(),
        FontId::proportional(TEXT_SECONDARY),
        brand::muted(),
    );
    let agent_w = agent.size().x.min(line.width() * 0.3);
    let agent = ellipsized(
        painter,
        &item.agent,
        FontId::proportional(TEXT_SECONDARY),
        brand::muted(),
        agent_w,
    );
    let agent_left = line.right() - 6.0 - agent.size().x;
    painter.galley(pos2(agent_left, mid - agent.size().y / 2.0), agent, brand::muted());
    let text = ellipsized(
        painter,
        &item.text,
        FontId::proportional(TEXT_SECONDARY),
        brand::step_text(),
        (agent_left - time.right() - 24.0).max(20.0),
    );
    painter.galley(pos2(time.right() + 12.0, mid - text.size().y / 2.0), text, brand::step_text());
}
