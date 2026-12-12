//! Folding the right pane to its strip (`panel_rail.rs`), per agent. A chosen preview
//! shows the pane for as long as it is open, then it folds again.

use super::Tidewatch;
use crate::pane_tabs::{self, PaneTab};
use crate::panel_rail::{self, Rail};
use crate::{progress_model, tab_view::TabView};

impl Tidewatch {
    pub(super) fn panel_folded(&self, tab: u64) -> bool {
        let folded = if self.chats_on_show().contains(&tab) {
            !self.beside.panel_open
        } else {
            self.tabs.agent(tab).is_some_and(|agent| agent.panel_folded)
        };
        self.pane_mode(tab)
            && folded
            && !self.views.get(&tab).is_some_and(TabView::file_open)
            && !(self.preview.showing(tab) && self.progress_ui.previews(tab))
    }

    /// Folds the pane of `tab`, closing what would keep it open, or opens it.
    pub(super) fn fold_panel(&mut self, tab: u64, folded: bool) {
        if self.chats_on_show().contains(&tab) {
            self.beside.panel_open = !folded;
        } else if let Some(agent) = self.tabs.agent_mut(tab) {
            agent.panel_folded = folded;
        }
        if folded {
            if let Some(view) = self.views.get_mut(&tab) {
                view.back_to_terminal();
            }
            self.progress_ui.tab(tab).pane = None;
        }
    }

    /// `TIDEWATCH_DEV_FOLD=1`: folds the right pane of every agent tab, for a capture.
    pub(super) fn drive_dev_fold(&mut self) {
        if self.dev_fold.is_some() && self.tabs.items().iter().any(|tab| tab.pane.agent.is_some()) {
            self.dev_fold = None;
            for tab in self.tabs.items_mut() {
                if let Some(agent) = &mut tab.pane.agent {
                    agent.panel_folded = true;
                }
            }
        }
    }

    pub(super) fn toggle_panel_fold(&mut self, ctx: &egui::Context) {
        let tab = self.tabs.items()[self.tabs.active()].id;
        if self.tabs.agent(tab).is_none() || !self.pane_mode(tab) {
            self.show_toast("Only an agent's right panel folds", ctx);
            return;
        }
        if self.file_view_showing(tab) {
            self.with_active_view(TabView::back_to_terminal);
            self.fold_panel(tab, false);
            return;
        }
        self.fold_panel(tab, !self.panel_folded(tab));
    }

    pub(super) fn show_rail(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        tab: u64,
        ctx: &egui::Context,
    ) {
        let ledger = self.progress.ledger(tab).map(|known| &known.ledger);
        let view = self.views.get(&tab);
        let previewing = self.preview.showing(tab);
        let rail = Rail {
            tabs: if view.is_some() {
                pane_tabs::tabs(true, previewing)
            } else {
                pane_tabs::folder_tabs(previewing)
            },
            plan: ledger.map(|ledger| progress_model::ring(ledger).fraction),
            waits: ledger.is_some_and(|ledger| !progress_model::you_steps(ledger).is_empty()),
            changes: view.map_or_else(|| self.folders.rows(tab).len(), |view| view.changes().len()),
        };
        if let Some(side) = panel_rail::show(ui, rect, &rail) {
            self.fold_panel(tab, false);
            pane_tabs::remember(self.progress_ui.tab(tab), pane_tabs::pick(side));
            if side != PaneTab::Preview
                && let Some(view) = self.views.get_mut(&tab)
            {
                view.back_to_terminal();
            }
            ctx.request_repaint();
        }
    }
}
