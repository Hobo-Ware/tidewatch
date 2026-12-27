//! The window's side of the preview: requests go to the tab in front, local links clicked anywhere
//! open there instead of the browser, and the system view follows the frame.

use super::Tidewatch;
use super::frame::FrameIntent;
use crate::pane_tabs;
use crate::preview_glue;
use crate::preview_model::Source;

impl Tidewatch {
    pub(super) fn drive_preview(&mut self, ctx: &egui::Context, now: f64) {
        self.preview.drain(ctx);
        let tabs = &self.tabs;
        self.preview.retain_tabs(|id| tabs.index_of(id).is_some());
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let wanted = preview_glue::take_request(ctx).or_else(|| self.preview.take_dev_open());
        if let Some(source) = wanted {
            self.overview = false;
            let tab = self.pointed_peek(ctx).unwrap_or(active_id);
            if tab != active_id {
                self.select_tab(tab, ctx);
            }
            self.owner_opens_preview(tab, source, ctx);
        }
        if self.preview.dev_hide_due(active_id, now) {
            self.preview.close(active_id);
            ctx.request_repaint();
        }
    }

    /// The owner clicked something to preview: a diff or file open in `tab` makes room for it.
    pub(super) fn owner_opens_preview(&mut self, tab: u64, source: Source, ctx: &egui::Context) {
        if let Some(view) = self.views.get_mut(&tab) {
            view.back_to_terminal();
        }
        self.open_preview(tab, source, ctx);
    }

    /// Opens `source` in `tab`'s Preview pane. An agent's call lands in its own tab and leaves the
    /// diff the owner reads there open.
    pub(super) fn open_preview(&mut self, tab: u64, source: Source, ctx: &egui::Context) {
        self.progress_ui.tab(tab).pane = Some(pane_tabs::PaneTab::Preview);
        self.preview.open(tab, source, ctx);
    }

    /// Shows `tab`'s Changes list in the right pane, as a click on its tab there does.
    pub(super) fn see_changes(&mut self, tab: u64, ctx: &egui::Context) {
        let pick = pane_tabs::pick(pane_tabs::PaneTab::Changes);
        self.fold_panel(tab, false);
        pane_tabs::remember(self.progress_ui.tab(tab), pick);
        if let Some(view) = self.views.get_mut(&tab) {
            view.back_to_terminal();
        }
        ctx.request_repaint();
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
