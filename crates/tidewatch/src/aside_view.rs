//! The card of a side question in the chat (Just ask): a dashed outline, so it never reads as part
//! of the agent's own conversation, with the question, Show or Hide, and the copy's answer.

use egui::{Align, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::aside_model::{Click, Item, State};
use crate::brand;
use crate::light;
use crate::reader_chat_view::{agent_markdown, agent_width, chat_text};
use crate::reader_view::ellipsized;
use crate::screen_kit::{Size, body, button_width, quiet_button};

const PAD: (f32, f32) = (16.0, 11.0);
const RADIUS: f32 = 13.0;
const DASH: (f32, f32) = (5.0, 4.0);
const GAP: f32 = 10.0;
const QUESTION_PX: f32 = 14.0;
const NOTE_PX: f32 = 12.0;
const ANSWERED: &str = "Answered by a copy of this chat. The agent did not see it.";
const ASKING: &str = "A copy of this chat is answering. The agent keeps working.";

fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    const STEPS: usize = 8;
    let corners = [
        (rect.right_top() + vec2(-radius, radius), -90.0_f32),
        (rect.right_bottom() + vec2(-radius, -radius), 0.0),
        (rect.left_bottom() + vec2(radius, -radius), 90.0),
        (rect.left_top() + vec2(radius, radius), 180.0),
    ];
    let mut points: Vec<Pos2> = corners
        .into_iter()
        .flat_map(|(center, from)| {
            (0..=STEPS).map(move |step| {
                let angle = (from + 90.0 * step as f32 / STEPS as f32).to_radians();
                center + radius * vec2(angle.cos(), angle.sin())
            })
        })
        .collect();
    points.extend(points.first().copied());
    points
}

/// Draws the card in a column `width` wide and returns what the owner pressed.
pub(crate) fn card(ui: &mut Ui, item: &Item, width: f32) -> Option<Click> {
    let mut click = None;
    let width = agent_width(width).min(width);
    ui.add_space(GAP / 2.0);
    let ground = ui.painter().add(Shape::Noop);
    let top = ui.cursor().min;
    let inner = Rect::from_min_size(
        top + vec2(PAD.0, PAD.1),
        vec2(width - 2.0 * PAD.0, ui.available_height().max(1.0)),
    );
    let mut content =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    content.push_id(("aside", item.at_ms), |ui| {
        let pressed = header(ui, item);
        if pressed {
            click = Some(Click::Fold(item.at_ms));
        }
        if !item.folded {
            click = answer(ui, item).or(click.take());
        }
    });
    let bottom = content.min_rect().bottom() + PAD.1;
    let rect = Rect::from_min_max(top, pos2(top.x + width, bottom));
    ui.allocate_rect(rect, Sense::hover());
    let stroke = Stroke::new(1.0, brand::teal().gamma_multiply(0.55));
    let mut shapes = vec![
        Shape::rect_filled(rect, RADIUS, brand::card()),
        light::tint(rect, RADIUS, brand::teal(), 0.05),
    ];
    shapes.extend(Shape::dashed_line(&outline(rect, RADIUS), stroke, DASH.0, DASH.1));
    ui.painter().set(ground, Shape::Vec(shapes));
    ui.add_space(GAP / 2.0);
    click
}

fn header(ui: &mut Ui, item: &Item) -> bool {
    let label = if item.folded { "Show" } else { "Hide" };
    let button = button_width(ui, label, Size::Compact);
    let room = ui.available_width() - button - GAP;
    let font = body(QUESTION_PX);
    let galley = if item.folded {
        ellipsized(ui.painter(), &item.question, font, brand::teal_text(), room)
    } else {
        ui.painter().layout(item.question.clone(), font, brand::teal_text(), room)
    };
    let height = galley.size().y.max(Size::Compact.height());
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let first_line =
        (Size::Compact.height() - galley.rows.first().map_or(0.0, |r| r.height())) / 2.0;
    ui.painter().galley(row.min + vec2(0.0, first_line.max(0.0)), galley, brand::teal_text());
    let slot = Rect::from_min_size(
        pos2(row.right() - button, row.top()),
        vec2(button, Size::Compact.height()),
    );
    ui.scope_builder(UiBuilder::new().max_rect(slot), |ui| {
        quiet_button(ui, label, true, Size::Compact).clicked()
    })
    .inner
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(NOTE_PX).color(brand::muted()));
}

fn answer(ui: &mut Ui, item: &Item) -> Option<Click> {
    ui.add_space(GAP / 2.0);
    match &item.state {
        State::Asking => {
            let mut cancelled = false;
            ui.horizontal(|ui| {
                ui.set_min_height(Size::Compact.height());
                ui.add(egui::Spinner::new().size(NOTE_PX).color(brand::teal()));
                note(ui, ASKING);
                cancelled = quiet_button(ui, "Cancel", true, Size::Compact).clicked();
            });
            cancelled.then_some(Click::Cancel(item.at_ms))
        }
        State::Answered(text) => {
            chat_text(ui, |ui| agent_markdown(ui, text));
            ui.add_space(GAP / 2.0);
            note(ui, ANSWERED);
            None
        }
        State::Failed(why) => {
            ui.label(RichText::new(why).size(QUESTION_PX).color(brand::red()));
            ui.add_space(GAP / 2.0);
            quiet_button(ui, "Ask again", true, Size::Compact)
                .clicked()
                .then_some(Click::Again(item.at_ms))
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};

    use super::*;
    use crate::test_support::painted_text_rects;

    fn item(state: State, folded: bool) -> Item {
        Item { at_ms: 7, question: "Why did you pick zod?".into(), state, folded }
    }

    fn run(ctx: &Context, item: &Item, events: Vec<Event>) -> (Option<Click>, egui::FullOutput) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut click = None;
        let output = ctx.run_ui(raw, |ui| click = card(ui, item, 700.0));
        (click, output)
    }

    fn texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut found = Vec::new();
        for clipped in &output.shapes {
            painted_text_rects(&clipped.shape, &mut found);
        }
        found
    }

    fn said(output: &egui::FullOutput) -> String {
        texts(output).into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" ")
    }

    fn click_on(item: &Item, label: &str) -> Option<Click> {
        let ctx = Context::default();
        run(&ctx, item, vec![]);
        let (_, output) = run(&ctx, item, vec![]);
        let at = texts(&output)
            .into_iter()
            .find(|(text, _)| text == label)
            .expect("the button is painted")
            .1
            .center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&ctx, item, vec![Event::PointerMoved(at)]);
        run(&ctx, item, vec![button(true)]);
        run(&ctx, item, vec![button(false)]).0
    }

    #[test]
    fn an_open_card_says_the_agent_did_not_see_it_and_a_folded_one_hides_the_answer() {
        let ctx = Context::default();
        let answered = State::Answered("The package was there already.".into());
        run(&ctx, &item(answered.clone(), false), vec![]);
        let (_, open) = run(&ctx, &item(answered.clone(), false), vec![]);
        let open = said(&open);
        assert!(open.contains("The package was there already."), "{open}");
        assert!(open.contains(ANSWERED), "{open}");
        let (_, folded) = run(&ctx, &item(answered, true), vec![]);
        let folded = said(&folded);
        assert!(folded.contains("Why did you pick zod?") && folded.contains("Show"), "{folded}");
        assert!(!folded.contains("already"), "{folded}");
    }

    #[test]
    fn each_button_names_its_question() {
        let answered = item(State::Answered("yes".into()), false);
        assert_eq!(click_on(&answered, "Hide"), Some(Click::Fold(7)));
        assert_eq!(click_on(&item(State::Asking, false), "Cancel"), Some(Click::Cancel(7)));
        let failed = item(State::Failed("Please run /login".into()), false);
        assert_eq!(click_on(&failed, "Ask again"), Some(Click::Again(7)));
    }
}
