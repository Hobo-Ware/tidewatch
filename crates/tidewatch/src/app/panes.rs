//! The History and Diff panes: one view per tab, finished pane jobs, notes and checkout.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use kelp_core::refs::RefLabel;
use kelp_ui::graph::GraphAction;
use kelp_ui::theme as kelp_theme;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::preview_target::Source;
use tidewatch_core::sent::{Reason, because};

use super::frame::FrameIntent;
use super::{Tidewatch, wall_ms};
use crate::checkout::{self, Plan};
use crate::diff_pane::{PaneAction, PaneOut};
use crate::file_view::{self, TerminalChip};
use crate::folder_panel::{self, Shown};
use crate::folder_view;
use crate::outbox::Send;
use crate::pane_tabs::{self, Pick, Room};
use crate::panel_blocks::{Blocks, Kept};
use crate::repo::Workspace;
use crate::tab_view::ViewSpec;
use crate::task_undo;
use crate::{diff_pane, flow_glue, history_pane, job_model, layout, pane_jobs, progress_view};

impl Tidewatch {
    /// Keeps one view per tab that has panes: only the visible tab's view is loaded and watched.
    pub(super) fn drive_views(&mut self, ctx: &egui::Context) {
        let open: HashSet<u64> = self.tabs.items().iter().map(|t| t.id).collect();
        self.views.retain(|id, _| open.contains(id));
        self.folders.keep(&open);
        self.task_undo.keep(&open);
        if self.focus || self.overview {
            for view in self.views.values_mut().filter(|view| view.is_active()) {
                view.stop();
            }
            return;
        }
        let active = &self.tabs.items()[self.tabs.active()];
        let active_id = active.id;
        for (id, view) in &mut self.views {
            if *id != active_id && view.is_active() {
                view.stop();
            }
        }
        let workspace = &self.workspaces[active.group];
        let spec = ViewSpec::of(workspace, self.paths.as_ref(), active)
            .or_else(|| self.folders.spec(ctx, workspace, active));
        let Some(spec) = spec else {
            if folder_panel::folder_of(workspace, active).is_some() {
                self.views.remove(&active_id);
            }
            return;
        };
        let dev_scope = self.dev_panes.scope;
        let side = self.side_layout();
        let view = spec.view_in(&mut self.views, dev_scope);
        if !view.is_active() {
            view.start();
        }
        view.set_counted(side);
        view.poll();
    }

    pub(super) fn apply_pane_done(&mut self, done: pane_jobs::Done, ctx: &egui::Context) {
        let tab = done.tab();
        if let pane_jobs::Done::Checkout { outcome, .. } = &done {
            self.show_toast(checkout::message(outcome), ctx);
            if let Some(view) = self.views.get_mut(&tab) {
                view.reload_after_checkout();
            }
            return;
        }
        if let Some(view) = self.views.get_mut(&tab) {
            view.apply(done);
        }
    }

    fn double_clicked_ref(&mut self, label: &RefLabel, ctx: &egui::Context) {
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let Some(view) = self.views.get(&active_id) else { return };
        match checkout::plan(view.is_main, label) {
            Plan::Ignore => {}
            Plan::Refuse(reason) => self.show_toast(reason, ctx),
            Plan::Switch(op) => {
                pane_jobs::run_checkout(&self.pane_jobs, ctx, active_id, view.dir.clone(), op);
            }
        }
    }

    pub(super) fn save_notes(&self, view_id: u64) {
        let Some(view) = self.views.get(&view_id) else { return };
        if let Some(file) = view.notes_file() {
            self.notes_writer.save(file.clone(), view.notes.clone());
        }
    }

    pub(super) fn workspace_has_panels(&self) -> bool {
        matches!(self.workspace(), Workspace::Repo(_)) || self.active_is_folder_tab()
    }

    fn active_is_folder_tab(&self) -> bool {
        let active = &self.tabs.items()[self.tabs.active()];
        folder_panel::folder_of(&self.workspaces[active.group], active).is_some()
    }

    fn apply_progress_action(
        &mut self,
        active_id: u64,
        action: Option<progress_view::Action>,
        ctx: &egui::Context,
    ) {
        use progress_view::Action;
        match action {
            Some(Action::CopyLink(url)) => {
                ctx.copy_text(url);
                self.show_toast("Link copied", ctx);
            }
            Some(Action::Ask { message, .. }) => {
                let send = Send::by_hand(&message, Reason::StuckJob, because::STUCK_JOB);
                self.ask_agent(active_id, &send, ctx, ctx.input(|i| i.time));
            }
            Some(Action::Answer) => self.open_reply_box_of(active_id),
            Some(Action::Prefill(text)) => self.prefill_reply_box_of(active_id, &text, ctx),
            None => {}
        }
    }

    pub(super) fn show_panes(
        &mut self,
        ui: &mut egui::Ui,
        areas: &layout::Layout,
        ctx: &egui::Context,
        frame: &FrameIntent,
    ) {
        let active_id = self.tabs.items()[self.tabs.active()].id;
        if self.panel_folded(active_id) {
            self.show_rail(ui, areas.history, active_id, ctx);
            return;
        }
        let pane_mode = self.pane_mode(active_id);
        let job_agent = self.job_agent(active_id);
        let stale = self.ledger_stale(active_id);
        let now_ms = wall_ms() as i64;
        let kept = Kept {
            jobs_ms: self
                .job_live
                .board(active_id)
                .and_then(|board| board.jobs.iter().map(|job| job.updated_ms).max()),
            links_ms: self
                .link_live
                .board(active_id)
                .and_then(|board| board.links.iter().map(|link| link.first_seen_ms).max()),
        };
        let blocks = self.panel_view_of(active_id).map_or_else(Blocks::default, |view| {
            Blocks::of(&view, now_ms, &TimeZone::system(), kept)
        });
        let marks = self.panel.marks(active_id, now_ms);
        let checks = self.panel.checks(active_id);
        let side = self.side_layout();
        let open: Vec<String> =
            self.open_tool_questions(active_id).into_iter().map(|question| question.text).collect();
        let asked_in_chat = self.chat_shows_ask(active_id);
        let task_undo = self.task_undo_view(ctx, active_id);
        let view = self.views.get_mut(&active_id);
        let agent = self.tabs.items()[self.tabs.active()].pane.agent.as_ref();
        let status = agent.map(|agent| agent.run.status().clone());
        let chip = TerminalChip { profile: agent.map(|a| a.agent_name.clone()), status };
        let extras = chip
            .status
            .as_ref()
            .and_then(|status| self.flow.extras(active_id, &view.as_ref()?.notes, status));
        let agent_id = agent.map_or("", |agent| agent.run.agent_id.as_str());
        let mut cards =
            agent.and_then(|_| self.job_live.board(active_id)).map_or_default(|board| {
                job_model::cards(board, now_ms, job_agent, &TimeZone::system())
            });
        if agent.is_some() {
            let silent = self.job_live.background_silent(active_id, now_ms);
            job_model::add_background(&mut cards, &silent, now_ms);
        }
        let progress = agent.and_then(|_| {
            let known = self.progress.ledger(active_id);
            let links = self.link_live.board(active_id);
            if known.is_none() && open.is_empty() && cards.is_empty() && links.is_none() {
                return None;
            }
            let input = progress_view::Input {
                ledger: known,
                open: &open,
                asked_in_chat,
                stale,
                jobs: &cards,
                lead_job: agent
                    .and_then(|_| self.job_live.board(active_id))
                    .and_then(|board| board.lead().map(|job| job.id)),
                now_ms,
                time: ctx.input(|i| i.time),
                animate: ctx.input(|i| i.viewport().focused.unwrap_or(true)),
                first: self.new_tab_prefs.right_panel.into(),
                shown: agent.and_then(|agent| agent.run.reported()),
                links,
                link_live: self.link_live.live(),
                link_alerts: self.link_live.alerts(active_id),
                blocks,
                marks: &marks,
                checks: &checks,
            };
            Some(input)
        });
        let face = agent
            .and_then(|_| self.avatar_live.get(active_id))
            .map(|avatar| history_pane::Face { tab: active_id, avatar });
        let hand = agent.and_then(|agent| agent.folder_pick.as_deref());
        let edits = agent.map_or(&[][..], |agent| agent.reader.edited_files());
        let in_folder = self.folders.shown(active_id, hand, edits);
        let folder = match &in_folder {
            Some(Shown::Repo { root, repos }) if !repos.is_empty() => {
                Some(folder_view::Head { repos, picked: root, open: self.folders.dev_picker_open })
            }
            _ => None,
        };
        if let Some(view) = self.dev_links.take() {
            self.progress_ui.tab(active_id).links = view;
        }
        let task = task_undo
            .as_ref()
            .map(|undo| folder_view::FilesIn { rows: self.folders.rows(active_id), undo });
        let panel = history_pane::Panel {
            agent: agent_id,
            progress,
            state: self.progress_ui.tab(active_id),
            face,
            folder,
            task,
            pane: pane_mode.then(|| history_pane::PaneIn {
                file_open: view.as_ref().is_some_and(|view| view.file_open()),
                previewing: self.preview.showing(active_id),
                agent: agent.is_some(),
            }),
        };
        let Some(view) = view else {
            let Some(Shown::Folder(scan)) = &in_folder else {
                paint_empty_panes(ui, areas, side);
                return;
            };
            let mut out = history_pane::show_folder(ui, areas.history, scan, now_ms, panel);
            if !side {
                ui.painter().rect_filled(areas.diff, 0.0, kelp_theme::bg());
            }
            self.apply_progress_action(active_id, out.progress.take(), ctx);
            self.apply_files_out(out, active_id, ctx, frame, ui);
            return;
        };
        let shown = history_pane::show(ui, areas.history, view, &mut self.avatars, side, panel);
        let graph_action = shown.graph;
        if let Some(root) = shown.repo
            && let Some(agent) = self.tabs.active_pane_mut().agent.as_mut()
        {
            agent.folder_pick = Some(root);
        }
        let now_unix = flow_glue::unix_now();
        let diff_area = match shown.room {
            Some((Room::File, rect)) => Some(rect),
            _ if pane_mode => None,
            _ => Some(areas.diff),
        };
        let pane = match (side, view.file_open(), diff_area) {
            (false, _, _) => diff_pane::show(ui, areas.diff, view, extras.as_ref(), now_unix),
            (true, true, Some(area)) => {
                file_view::show(ui, area, view, extras.as_ref(), &chip, now_unix)
            }
            (true, _, _) => PaneOut::default(),
        };
        if let Some(pick) = shown.pick {
            pane_tabs::remember(self.progress_ui.tab(active_id), pick);
            match pick {
                Pick::ClosePreview => self.preview.close(active_id),
                Pick::Side(_) | Pick::Preview => view.back_to_terminal(),
            }
            ctx.request_repaint();
        }
        let preview_room = shown.room.filter(|(room, _)| *room == Room::Preview);
        let view = self.views.get_mut(&active_id).expect("the view was drawn this frame");
        if pane.back {
            view.back_to_terminal();
        }
        let notes_changed = pane.notes_changed;
        let open_review = pane.actions.contains(&PaneAction::OpenReview);
        let toasts = flow_glue::pane_actions(&mut self.flow, view, active_id, pane.actions, ctx);
        let mut clicked_ref = None;
        match graph_action {
            Some(GraphAction::Select(selection)) => {
                if side {
                    view.click_row(selection);
                } else {
                    view.select(selection);
                }
                ctx.request_repaint();
            }
            Some(GraphAction::ActivateRef(label)) => clicked_ref = Some(label),
            Some(_) | None => {}
        }
        view.sync(&self.pane_jobs, ctx);
        for text in toasts {
            self.show_toast(text, ctx);
        }
        if open_review {
            self.open_review();
        }
        self.apply_progress_action(active_id, shown.progress, ctx);
        if shown.fold {
            self.fold_panel(active_id, true);
        }
        let now = flow_glue::unix_now();
        if notes_changed || self.apply_dev_panes(active_id, now) {
            self.save_notes(active_id);
            ctx.request_repaint();
        }
        if self.dev_panes.pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if let Some(label) = clicked_ref {
            self.double_clicked_ref(&label, ctx);
        }
        if let Some((_, rect)) = preview_room {
            let keys_free = !frame.keys.modal_open && !frame.keys.typing_in_a_panel;
            self.preview.show(ui, rect.expand(layout::CARD_MARGIN), active_id, keys_free);
        }
    }

    /// Whether the window draws the chat-first right pane: the side layout with its panes showing
    /// on a tab with a view, or on an agent tab of a task folder, which has Files in place of one.
    pub(super) fn pane_mode(&self, active_id: u64) -> bool {
        self.side_layout()
            && self.panes_showing()
            && (self.views.contains_key(&active_id) || self.active_is_task_tab())
    }

    /// An agent tab in a folder outside git whose folder holds no repo: Files and Undo, no git.
    fn active_is_task_tab(&self) -> bool {
        let active = &self.tabs.items()[self.tabs.active()];
        let workspace = &self.workspaces[active.group];
        !workspace.is_repo()
            && folder_panel::folder_of(workspace, active).is_some()
            && matches!(self.folders.shown(active.id, None, &[]), Some(Shown::Folder(_)) | None)
    }

    /// What the Undo button of a task tab shows, `None` for any other tab; reads the tab's copies
    /// once.
    fn task_undo_view(&mut self, ctx: &egui::Context, active_id: u64) -> Option<task_undo::View> {
        if !self.active_is_task_tab() {
            return None;
        }
        let active = &self.tabs.items()[self.tabs.active()];
        let working =
            active.pane.agent.as_ref().is_some_and(|agent| agent.run.shown_tone() == Tone::Working);
        if let Some((_, store)) = task_undo::task_of(&self.workspaces[active.group], active) {
            self.task_undo.look(ctx, active_id, &store);
        }
        Some(self.task_undo.view(active_id, working))
    }

    fn apply_files_out(
        &mut self,
        out: history_pane::Out,
        active_id: u64,
        ctx: &egui::Context,
        frame: &FrameIntent,
        ui: &mut egui::Ui,
    ) {
        if let Some(pick) = out.pick {
            pane_tabs::remember(self.progress_ui.tab(active_id), pick);
            if pick == Pick::ClosePreview {
                self.preview.close(active_id);
            }
            ctx.request_repaint();
        }
        if out.fold {
            self.fold_panel(active_id, true);
        }
        if let Some(path) = out.files.open {
            self.open_preview(active_id, Source::File(path), ctx);
        }
        if out.files.undo {
            let active = &self.tabs.items()[self.tabs.active()];
            let place = task_undo::task_of(&self.workspaces[active.group], active);
            if let Some(place) = place {
                self.task_undo.undo(ctx, active_id, place);
            }
        }
        if let Some((Room::Preview, rect)) = out.room {
            let keys_free = !frame.keys.modal_open && !frame.keys.typing_in_a_panel;
            self.preview.show(ui, rect.expand(layout::CARD_MARGIN), active_id, keys_free);
        }
    }
}

fn paint_empty_panes(ui: &egui::Ui, areas: &layout::Layout, side: bool) {
    if side {
        history_pane::paint_card(ui, areas.history);
    } else {
        for rect in [areas.history, areas.diff] {
            ui.painter().rect_filled(rect, 0.0, kelp_theme::bg());
        }
    }
}
