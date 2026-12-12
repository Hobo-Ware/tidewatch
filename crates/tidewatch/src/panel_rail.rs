//! The right pane folded to a strip: a progress ring for Plan, then Changes, History and Preview,
//! each an icon over one short word. A click opens the pane on that side.

use egui::{Align2, Color32, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::brand;
use crate::history_pane::paint_card;
use crate::icons::Icon;
use crate::light;
use crate::pane_tabs::PaneTab;
use crate::screen_kit::body;

const ITEM_H: f32 = 52.0;
const ITEM_GAP: f32 = 2.0;
const TOP: f32 = 8.0;
const ICON_PX: f32 = 18.0;
const WORD_PX: f32 = 11.5;
const RING_R: f32 = 9.0;
const RING_W: f32 = 2.5;
const RING_STEPS: usize = 40;

/// What the strip says, filled by `app/panes.rs`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rail {
    pub(crate) tabs: &'static [PaneTab],
    /// How much of the plan is done, when the agent reported one.
    pub(crate) plan: Option<f32>,
    /// Something in the plan waits on the owner.
    pub(crate) waits: bool,
    pub(crate) changes: usize,
}

fn word(tab: PaneTab, rail: &Rail) -> String {
    match tab {
        PaneTab::Plan => "Plan".to_owned(),
        PaneTab::Changes if rail.changes == 0 => "None".to_owned(),
        PaneTab::Changes if rail.changes > 99 => "99+".to_owned(),
        PaneTab::Changes => rail.changes.to_string(),
        PaneTab::History => "Past".to_owned(),
        PaneTab::Preview => "View".to_owned(),
    }
}

fn tip(tab: PaneTab, rail: &Rail) -> String {
    match tab {
        PaneTab::Plan if rail.waits => "Plan: something waits on you".to_owned(),
        PaneTab::Plan => match rail.plan {
            Some(done) => format!("Plan: {:.0}% done", done * 100.0),
            None => "Plan".to_owned(),
        },
        PaneTab::Changes => match rail.changes {
            0 => "No changed files".to_owned(),
            1 => "1 changed file".to_owned(),
            files => format!("{files} changed files"),
        },
        PaneTab::History => "History".to_owned(),
        PaneTab::Preview => "Preview".to_owned(),
    }
}

/// Draws the strip and returns the side that was clicked. The amber `You` under the sides is there
/// only while something waits, and opens the plan.
pub(crate) fn show(ui: &mut Ui, rect: Rect, rail: &Rail) -> Option<PaneTab> {
    paint_card(ui, rect);
    let mut picked = None;
    let mut top = rect.top() + TOP;
    for &tab in rail.tabs {
        let (icon, ink) = match tab {
            PaneTab::Plan => (Icon::Plan, brand::soft()),
            PaneTab::Changes => (Icon::Changes, brand::soft()),
            PaneTab::History => (Icon::History, brand::soft()),
            PaneTab::Preview => (Icon::Eye, brand::soft()),
        };
        let ring = (tab == PaneTab::Plan).then_some(rail.plan).flatten();
        let mark = ring.map_or(Mark::Icon(icon, ink), Mark::Ring);
        if item(ui, rect, top, &mark, &word(tab, rail), &tip(tab, rail)) {
            picked = Some(tab);
        }
        top += ITEM_H + ITEM_GAP;
    }
    if rail.waits && item(ui, rect, top, &Mark::Waits, "You", "Waits on you: open the plan") {
        picked = Some(PaneTab::Plan);
    }
    picked
}

enum Mark {
    Icon(Icon, Color32),
    Ring(f32),
    Waits,
}

fn item(ui: &mut Ui, strip: Rect, top: f32, mark: &Mark, word: &str, tip: &str) -> bool {
    let rect =
        Rect::from_min_size(pos2(strip.left() + 4.0, top), vec2(strip.width() - 8.0, ITEM_H));
    let response = ui.interact(rect, ui.id().with(("rail", word)), Sense::click());
    let lit = light::ease(ui.ctx(), response.id.with("lit"), response.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, brand::item().gamma_multiply(lit));
    let mid = pos2(rect.center().x, rect.top() + 18.0);
    let mut ink = if response.hovered() { brand::text() } else { brand::muted() };
    match mark {
        Mark::Icon(icon, rest) => {
            let shade = if response.hovered() { brand::text() } else { *rest };
            let font = egui::FontId::proportional(ICON_PX);
            painter.text(mid, Align2::CENTER_CENTER, icon.glyph(), font, shade);
        }
        Mark::Ring(done) => {
            painter.circle_stroke(mid, RING_R, Stroke::new(RING_W, brand::field_line()));
            painter.add(Shape::line(arc(mid, *done), Stroke::new(RING_W, brand::teal())));
        }
        Mark::Waits => {
            painter.circle_filled(mid, 9.0, brand::needs().gamma_multiply(0.18));
            painter.circle_filled(mid, 4.5, brand::needs());
            ink = brand::needs();
        }
    }
    painter.text(
        pos2(rect.center().x, rect.bottom() - 13.0),
        Align2::CENTER_CENTER,
        word,
        body(WORD_PX),
        ink,
    );
    kelp_ui::widgets::focus_ring(ui, &response, 9.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn arc(center: egui::Pos2, done: f32) -> Vec<egui::Pos2> {
    let steps = (RING_STEPS as f32 * done.clamp(0.0, 1.0)).round() as usize;
    (0..=steps)
        .map(|step| {
            let turn = std::f32::consts::TAU * step as f32 / RING_STEPS as f32;
            center + vec2(turn.sin(), -turn.cos()) * RING_R
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen_kit::painted_texts;

    fn rail(waits: bool) -> Rail {
        Rail { tabs: crate::pane_tabs::tabs(true, false), plan: Some(0.5), waits, changes: 3 }
    }

    fn frame(
        ctx: &egui::Context,
        rail: &Rail,
        events: Vec<egui::Event>,
    ) -> (Option<PaneTab>, Vec<(String, Rect)>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 600.0))),
            events,
            focused: true,
            ..egui::RawInput::default()
        };
        let mut picked = None;
        let strip = Rect::from_min_size(pos2(140.0, 10.0), vec2(crate::layout::RAIL_W, 560.0));
        let out = ctx.run_ui(raw, |ui| picked = show(ui, strip, rail));
        (picked, painted_texts(&out))
    }

    #[test]
    fn each_side_opens_from_the_strip_and_you_opens_the_plan() {
        let cases = [
            ("Plan", PaneTab::Plan),
            ("3", PaneTab::Changes),
            ("Past", PaneTab::History),
            ("You", PaneTab::Plan),
        ];
        for (label, want) in cases {
            let ctx = crate::fonts::test_context();
            let rail = rail(true);
            let (_, texts) = frame(&ctx, &rail, Vec::new());
            let at = texts.iter().find(|(text, _)| text == label).expect(label).1.center();
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(&ctx, &rail, vec![egui::Event::PointerMoved(at)]);
            let _ = frame(&ctx, &rail, vec![press(true)]);
            let (picked, _) = frame(&ctx, &rail, vec![press(false)]);
            assert_eq!(picked, Some(want), "{label}");
        }
    }

    #[test]
    fn you_shows_only_while_something_waits_and_no_files_says_none() {
        let ctx = crate::fonts::test_context();
        let quiet = Rail { changes: 0, ..rail(false) };
        let (_, texts) = frame(&ctx, &quiet, Vec::new());
        let words: Vec<&str> = texts.iter().map(|(text, _)| text.as_str()).collect();
        assert!(words.contains(&"None") && !words.contains(&"You"), "{words:?}");
    }
}
