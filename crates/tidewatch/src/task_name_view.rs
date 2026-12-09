//! Draws the New task dialog: one name field, the folder it makes and a Create button.

use egui::{Id, Key, RichText};
use std::path::Path;

use crate::brand;
use crate::screen_kit::{
    DialogWidth, Size, dialog_frame, field_label, footer_row, primary_button_keyed, quiet_button,
};
use crate::settings_ui::text_input;
use crate::task_name::NewTask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Close,
    Create,
}

pub(crate) fn show(
    ctx: &egui::Context,
    task: &mut NewTask,
    home: Option<&Path>,
) -> Option<Outcome> {
    let mut outcome = None;
    let modal = dialog_frame(ctx, Id::new("new_task"), "New task", DialogWidth::Narrow, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        field_label(ui, "What is it about?");
        let field = text_input(ui, &mut task.name, "Lisbon trip, Taxes 2026, Newsletter draft");
        if std::mem::take(&mut task.focus) {
            field.request_focus();
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.add_space(2.0);
        let (text, ink) = match &task.error {
            Some(error) => (error.clone(), brand::red()),
            None => (task.preview(home), brand::muted()),
        };
        ui.label(RichText::new(text).size(12.0).color(ink));
        ui.add_space(6.0);
        footer_row(ui, &[("Enter", "creates"), ("Esc", "cancels")], |ui| {
            if primary_button_keyed(ui, "Create", "\u{21b5}", task.ready(), Size::Regular).clicked()
            {
                outcome = Some(Outcome::Create);
            }
            if quiet_button(ui, "Cancel", true, Size::Regular).clicked() {
                outcome = Some(Outcome::Close);
            }
        });
        if entered && task.ready() && outcome.is_none() {
            outcome = Some(Outcome::Create);
        }
    });
    if outcome.is_none() && modal.should_close() {
        outcome = Some(Outcome::Close);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, RawInput, Rect, pos2, vec2};

    fn frame(ctx: &egui::Context, task: &mut NewTask, events: Vec<Event>) -> Option<Outcome> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))),
            events,
            focused: true,
            ..Default::default()
        };
        let mut outcome = None;
        let _ = ctx.run_ui(raw, |ui| {
            outcome = show(ui.ctx(), task, None);
        });
        outcome
    }

    #[test]
    fn typing_a_name_shows_the_folder_it_makes_and_enter_creates() {
        let ctx = crate::fonts::test_context();
        let mut task = NewTask::open();
        assert_eq!(frame(&ctx, &mut task, Vec::new()), None);
        let typed = vec![Event::Text("Lisbon trip".to_owned())];
        frame(&ctx, &mut task, typed);
        assert_eq!(task.name, "Lisbon trip");
        let enter = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let outcome = frame(&ctx, &mut task, vec![enter(true), enter(false)]);
        assert_eq!(outcome, Some(Outcome::Create));
    }

    #[test]
    fn enter_on_an_empty_name_creates_nothing() {
        let ctx = crate::fonts::test_context();
        let mut task = NewTask::open();
        frame(&ctx, &mut task, Vec::new());
        let enter = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, &mut task, vec![enter(true), enter(false)]), None);
    }
}
