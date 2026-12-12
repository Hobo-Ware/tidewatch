//! A side question in the chat (Just ask): the question as the owner's own bubble, and under it the
//! copy's answer in a card with a dashed outline, so it never reads as the agent's own words.

use std::path::Path;

use egui::{
    Align, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use jiff::tz::TimeZone;

use crate::aside_model::{Click, Item, State};
use crate::brand;
use crate::light;
use crate::reader_chat_view::{self, agent_markdown, agent_width, chat_text};
use crate::reader_view::ellipsized;
use crate::screen_kit::{Size, body, button_width, quiet_button};

const PAD: (f32, f32) = (16.0, 11.0);
const RADIUS: f32 = 13.0;
const DASH: (f32, f32) = (5.0, 4.0);
const GAP: f32 = 10.0;
const ERROR_PX: f32 = 14.0;
const NOTE_PX: f32 = 12.0;
/// What the card says about the answer, and the short words for a card too narrow for them.
type Note = (&'static str, &'static str);
const ANSWERED: Note =
    ("Answered by a copy of this chat. The agent did not see this.", "Answered by a copy");
const FAILED: Note = ("The copy of this chat could not answer.", "No answer");
const ASKING: Note =
    ("A copy of this chat is answering. The agent keeps working.", "A copy is answering");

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

/// Draws the question and its answer in a column `width` wide and returns what the owner pressed.
pub(crate) fn show(
    ui: &mut Ui,
    item: &Item,
    (width, pastes): (f32, Option<&Path>),
    zone: &TimeZone,
) -> Option<Click> {
    reader_chat_view::asked(ui, (&item.question, item.at_ms), (width, pastes), zone);
    card(ui, item, width)
}

fn card(ui: &mut Ui, item: &Item, width: f32) -> Option<Click> {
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
        if header(ui, item) {
            click = Some(match item.state {
                State::Asking => Click::Cancel(item.at_ms),
                State::Answered(_) => Click::Fold(item.at_ms),
                State::Failed(_) => Click::Again(item.at_ms),
            });
        }
        answer(ui, item);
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

/// One line that says who answers, with the one thing the owner can do at its right end. Returns
/// whether that was pressed.
fn header(ui: &mut Ui, item: &Item) -> bool {
    let (note, label) = match item.state {
        State::Asking => (ASKING, "Cancel"),
        State::Answered(_) if item.folded => (ANSWERED, "Show"),
        State::Answered(_) => (ANSWERED, "Hide"),
        State::Failed(_) => (FAILED, "Ask again"),
    };
    let button = button_width(ui, label, Size::Compact);
    let size = vec2(ui.available_width(), Size::Compact.height());
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    let spins = matches!(item.state, State::Asking);
    let lead = if spins { NOTE_PX + GAP } else { 0.0 };
    if spins {
        let at = Rect::from_center_size(
            pos2(row.left() + NOTE_PX / 2.0, row.center().y),
            Vec2::splat(NOTE_PX),
        );
        ui.put(at, egui::Spinner::new().size(NOTE_PX).color(brand::teal()));
    }
    let room = (row.width() - lead - button - GAP).max(0.0);
    let full = ui.painter().layout_no_wrap(note.0.to_owned(), body(NOTE_PX), brand::muted());
    let words = if full.size().x <= room { note.0 } else { note.1 };
    let galley = ellipsized(ui.painter(), words, body(NOTE_PX), brand::muted(), room);
    let at = pos2(row.left() + lead, row.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, brand::muted());
    let slot = Rect::from_min_size(
        pos2(row.right() - button, row.top()),
        vec2(button, Size::Compact.height()),
    );
    ui.scope_builder(UiBuilder::new().max_rect(slot), |ui| {
        quiet_button(ui, label, true, Size::Compact).clicked()
    })
    .inner
}

fn answer(ui: &mut Ui, item: &Item) {
    match &item.state {
        State::Answered(text) if !item.folded => {
            ui.add_space(GAP / 2.0);
            chat_text(ui, |ui| agent_markdown(ui, text));
        }
        State::Failed(why) => {
            ui.add_space(GAP / 2.0);
            ui.label(RichText::new(why).size(ERROR_PX).color(brand::red()));
        }
        State::Asking | State::Answered(_) => {}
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
        run_at(ctx, item, events, 700.0)
    }

    fn run_at(
        ctx: &Context,
        item: &Item,
        events: Vec<Event>,
        width: f32,
    ) -> (Option<Click>, egui::FullOutput) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut click = None;
        let output = ctx.run_ui(raw, |ui| click = show(ui, item, (width, None), &TimeZone::UTC));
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
        assert!(open.contains(ANSWERED.0), "{open}");
        let (_, folded) = run(&ctx, &item(answered, true), vec![]);
        let folded = said(&folded);
        assert!(folded.contains("Why did you pick zod?") && folded.contains("Show"), "{folded}");
        assert!(!folded.contains("already"), "{folded}");
    }

    #[test]
    fn the_question_is_the_owners_own_bubble_over_the_answer_at_the_right() {
        let ctx = Context::default();
        let answered = State::Answered("The package was there already.".into());
        for folded in [false, true] {
            run(&ctx, &item(answered.clone(), folded), vec![]);
            let (_, output) = run(&ctx, &item(answered.clone(), folded), vec![]);
            let found = texts(&output);
            let at = |words: &str| {
                let hit = found.iter().find(|(text, _)| text.contains(words));
                hit.unwrap_or_else(|| panic!("{words}: {found:?}")).1
            };
            let (question, note) = (at("Why did you pick zod?"), at("Answered by a copy"));
            assert!(at("You").right() > 600.0 && question.right() > 600.0, "{question:?}");
            assert!(question.bottom() < note.top() && note.left() < 40.0, "{note:?}");
            assert!(at("Just ask").bottom() <= question.top());
        }
    }

    #[test]
    fn a_narrow_card_says_it_in_short_words_instead_of_cutting_them_off() {
        let cases = [
            (State::Asking, ASKING),
            (State::Answered("yes".into()), ANSWERED),
            (State::Failed("Please run /login".into()), FAILED),
        ];
        for (state, (full, short)) in cases {
            let ctx = Context::default();
            for (width, want) in [(700.0, full), (350.0, short)] {
                run_at(&ctx, &item(state.clone(), true), vec![], width);
                let (_, output) = run_at(&ctx, &item(state.clone(), true), vec![], width);
                let found = texts(&output);
                assert!(found.iter().any(|(text, _)| text == want), "{width}: {found:?}");
            }
        }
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
