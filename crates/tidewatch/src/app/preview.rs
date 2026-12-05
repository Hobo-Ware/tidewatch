//! The window's side of the preview: requests go to the tab in front, local links clicked anywhere
//! open there instead of the browser, and the system view follows the frame.

use super::Tidewatch;
use super::frame::FrameIntent;
use crate::preview_glue;

impl Tidewatch {
    pub(super) fn drive_preview(&mut self, ctx: &egui::Context, now: f64) {
        self.preview.drain(ctx);
        let tabs = &self.tabs;
        self.preview.retain_tabs(|id| tabs.index_of(id).is_some());
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let wanted = preview_glue::take_request(ctx).or_else(|| self.preview.take_dev_open());
        if let Some(source) = wanted {
            if let Some(view) = self.views.get_mut(&active_id) {
                view.back_to_terminal();
            }
            self.overview = false;
            self.progress_ui.tab(active_id).pane = Some(crate::pane_tabs::PaneTab::Preview);
            self.preview.open(active_id, source, ctx);
        }
        if self.preview.dev_hide_due(active_id, now) {
            self.preview.close(active_id);
            ctx.request_repaint();
        }
    }

    pub(super) fn preview_showing(&self, active_id: u64) -> bool {
        self.preview.showing(active_id)
    }

    pub(super) fn show_preview(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        active_id: u64,
        frame: &FrameIntent,
    ) -> bool {
        let keys_free = !frame.keys.modal_open && !frame.keys.typing_in_a_panel;
        self.preview.show(ui, area, active_id, keys_free)
    }

    pub(super) fn end_preview_frame(
        &mut self,
        ctx: &egui::Context,
        window: &eframe::Frame,
        covered: bool,
    ) {
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized || self.shell.window_hidden() {
            self.preview.drop_drawn();
        }
        let now = ctx.input(|i| i.time);
        self.preview.end_frame(window, covered, now);
        if self.preview.dev_snapshot_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}
