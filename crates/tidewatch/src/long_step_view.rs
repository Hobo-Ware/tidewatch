//! The row under the live pill for a call that has run for long: which one, for how long, and the
//! three things the owner can do about it.

use egui::{Align, Label, Layout, RichText, Ui};

use crate::brand;
use crate::light::{self, Lift};
use crate::long_step::LongStep;
use crate::reader_view::{Action, item_frame};
use crate::screen_kit::{Size, TEXT_SECONDARY, body, quiet_button};

pub(crate) const ASK: &str = "Ask what it is doing";
pub(crate) const OUTPUT: &str = "See output";
pub(crate) const STOP: &str = "Stop the turn";

pub(crate) fn row(ui: &mut Ui, long: &LongStep) -> Option<Action> {
    let mut picked = None;
    let frame = item_frame()
        .inner_margin(egui::Margin::symmetric(12, 10))
        .shadow(light::shadow(Lift::Card));
    light::lit_frame(ui, frame, |ui| {
        ui.set_width(ui.available_width());
        let words =
            RichText::new(long.sentence()).font(body(TEXT_SECONDARY)).color(brand::orange());
        ui.add(Label::new(words).wrap());
        ui.add_space(6.0);
        ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
            for label in [ASK, OUTPUT, STOP] {
                if quiet_button(ui, label, true, Size::Compact).clicked() {
                    picked = Some(match label {
                        ASK => Action::AskAside(long.question()),
                        OUTPUT => Action::SeeOutput,
                        _ => Action::Stop,
                    });
                }
            }
        });
    });
    picked
}
