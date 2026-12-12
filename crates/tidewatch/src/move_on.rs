//! The line that takes the answer card's place once the owner answered: what they said, who waits
//! next and what that agent asks, with a button that goes there. It is told, never guessed: the app
//! says who waits (`Next`), this file only words it and draws it.

use egui::{Align, Key, Layout, Modifiers, Rect, Ui, UiBuilder, pos2, vec2};

use crate::brand;
use crate::icons::Icon;
use crate::light::{self, Lift};
use crate::reader_view::{INSET, ellipsized};
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, body, heading, icon_button, keyed_button_width,
    primary_button_keyed,
};

pub(crate) const HEIGHT: f32 = 68.0;
const GO: &str = "Go there";
const ENTER: &str = "\u{21b5}";
const RADIUS: u8 = 12;
const PAD: f32 = 16.0;
const GAP: f32 = 8.0;

/// The agent that waits next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Next {
    pub(crate) tab: u64,
    pub(crate) name: String,
    /// What it asks: the question, the command, or that it waits for a reply.
    pub(crate) ask: String,
}

/// What the line says after an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MoveOn {
    /// `Allowed`, `Denied`, `Answered`.
    pub(crate) said: &'static str,
    pub(crate) next: Option<Next>,
    /// How many more wait after `next`.
    pub(crate) more: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    /// Open the tab of the agent that waits next.
    Go(u64),
    Stay,
}

impl MoveOn {
    fn title(&self) -> String {
        match &self.next {
            Some(next) => format!("{}. Next: {}", self.said, next.name),
            None => format!("{}. Nobody else is waiting", self.said),
        }
    }

    fn detail(&self) -> String {
        let Some(next) = &self.next else { return "Everyone is working or done".to_owned() };
        match self.more {
            0 => next.ask.clone(),
            more => format!("{} \u{b7} {more} more after that", next.ask),
        }
    }
}

/// Draws the line in `strip` (`HEIGHT` tall). Enter goes to the next agent while `enter` says the
/// reply box is empty and the keyboard is free.
pub(crate) fn show(ui: &mut Ui, strip: Rect, line: &MoveOn, enter: bool) -> Option<Click> {
    let card = strip.shrink2(vec2(INSET, 4.0));
    light::raised(
        ui.painter(),
        card,
        RADIUS,
        (brand::card(), brand::teal().gamma_multiply(0.6)),
        Lift::Card,
    );
    light::wash(ui.painter(), card, RADIUS, brand::teal());
    let inner = card.shrink2(vec2(PAD, 0.0));
    let mut buttons =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    buttons.spacing_mut().item_spacing.x = GAP;
    let mut click = None;
    if icon_button(&mut buttons, Icon::Close, "Stay here", Size::Compact).clicked() {
        click = Some(Click::Stay);
    }
    if let Some(next) = &line.next {
        let pressed = enter && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let room = inner.width() - Size::Compact.height() - GAP;
        let fits = room > keyed_button_width(ui, GO, ENTER, Size::Compact) + 80.0;
        let clicked = if fits {
            primary_button_keyed(&mut buttons, GO, ENTER, true, Size::Compact).clicked()
        } else {
            icon_button(&mut buttons, Icon::Go, GO, Size::Compact).clicked()
        };
        if clicked || pressed {
            click = Some(Click::Go(next.tab));
        }
    }
    let width = (buttons.min_rect().left() - GAP * 1.5 - inner.left()).max(40.0);
    let painter = ui.painter();
    let mid = card.center().y;
    let title = ellipsized(painter, &line.title(), heading(TEXT_BODY), brand::text(), width);
    painter.galley(pos2(inner.left(), mid - 1.0 - title.size().y), title, brand::text());
    let detail = ellipsized(painter, &line.detail(), body(TEXT_SECONDARY), brand::muted(), width);
    painter.galley(pos2(inner.left(), mid + 2.0), detail, brand::muted());
    click
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::painted_strings;

    fn line(next: Option<Next>, more: usize) -> MoveOn {
        MoveOn { said: "Allowed", next, more }
    }

    fn waiting() -> Next {
        Next { tab: 7, name: "dedupe-slugs".to_owned(), ask: "Keep the old URLs?".to_owned() }
    }

    fn frame(line: &MoveOn, enter: bool, events: Vec<egui::Event>) -> (Option<Click>, Vec<String>) {
        let ctx = crate::fonts::test_context();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, HEIGHT));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            focused: true,
            ..Default::default()
        };
        let mut click = None;
        let out = ctx.run_ui(input, |ui| click = show(ui, screen, line, enter).or(click));
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            painted_strings(&clipped.shape, &mut texts);
        }
        (click, texts)
    }

    fn enter_key() -> egui::Event {
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn it_names_the_next_agent_its_question_and_how_many_follow() {
        let (_, texts) = frame(&line(Some(waiting()), 2), true, Vec::new());
        assert!(texts.iter().any(|text| text == "Allowed. Next: dedupe-slugs"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Keep the old URLs? \u{b7} 2 more after that"));
    }

    #[test]
    fn with_nobody_waiting_it_says_so_and_offers_nowhere_to_go() {
        let (click, texts) = frame(&line(None, 0), true, vec![enter_key()]);
        assert_eq!(click, None);
        assert!(texts.iter().any(|text| text == "Allowed. Nobody else is waiting"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == GO));
    }

    #[test]
    fn enter_goes_there_only_while_the_keyboard_is_free() {
        let there = line(Some(waiting()), 0);
        assert_eq!(frame(&there, true, vec![enter_key()]).0, Some(Click::Go(7)));
        assert_eq!(frame(&there, false, vec![enter_key()]).0, None);
    }
}
