//! The right rail of the Today screen: Finished today, folded, opening in place.

use egui::Ui;
use jiff::tz::TimeZone;

use crate::overview_agents::Finished;
use crate::overview_agents_view;
use crate::overview_view::{Out, State};
use crate::today_folds::Fold;

pub(crate) fn show(
    ui: &mut Ui,
    width: f32,
    finished: &[Finished],
    (state, zone): (&mut State, &TimeZone),
    out: &mut Out,
) {
    if finished.is_empty() {
        return;
    }
    let open = state.is_open(Fold::Finished);
    let (jump, toggled) = overview_agents_view::finished(ui, width, finished, open, zone);
    out.jump = out.jump.or(jump);
    if toggled {
        state.toggle(Fold::Finished);
    }
}
