//! The review in the middle of the window: a changed file opened from the panel, the history or the
//! chat takes the wide room, with the chat at its right until Close.

use egui::{Context, Rect, Ui};

use super::Tidewatch;
use crate::diff_pane::{PaneAction, PaneOut};
use crate::reader::Shown;
use crate::{flow_glue, reader_glue, review_pane};

impl Tidewatch {
    pub(super) fn show_review(
        &mut self,
        ui: &mut Ui,
        (area, beside): (Rect, bool),
        tab: u64,
        ctx: &Context,
    ) {
        let now = flow_glue::unix_now();
        let agent = self.tabs.agent(tab);
        let pane = self.tabs.get(tab).map(|tab| &tab.pane);
        let beside = beside && pane.and_then(reader_glue::shown) == Some(Shown::Reader);
        let agent_id = agent.map_or_else(String::new, |agent| agent.run.agent_id.clone());
        let status = agent.map(|agent| agent.run.status().clone());
        let Some(view) = self.views.get_mut(&tab) else { return };
        let extras = status.and_then(|status| self.flow.extras(tab, &view.notes, &status));
        let out = review_pane::show(ui, area, view, extras.as_ref(), (&agent_id, beside), now);
        if out.back {
            view.back_to_terminal();
            ctx.request_repaint();
        }
        self.after_diff(tab, out, ctx);
    }

    /// Carries out what a diff's card asked for, starts the loads its view wants and saves its notes.
    pub(super) fn after_diff(&mut self, tab: u64, out: PaneOut, ctx: &Context) {
        let Some(view) = self.views.get_mut(&tab) else { return };
        let open_review = out.actions.contains(&PaneAction::OpenReview);
        let toasts = flow_glue::pane_actions(&mut self.flow, view, tab, out.actions, ctx);
        view.sync(&self.pane_jobs, ctx);
        for text in toasts {
            self.show_toast(text, ctx);
        }
        if open_review {
            self.open_review();
        }
        if out.notes_changed || self.apply_dev_panes(tab, flow_glue::unix_now()) {
            self.save_notes(tab);
            ctx.request_repaint();
        }
        if self.dev_panes.pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}
