//! The central panel: the overview, the settings page or the workspace, and the view toggles.

use super::terminal::ReaderAt;
use crate::reader_view::Seat;
use crate::while_away;
use std::time::Duration;

use egui::Frame;
use tidewatch_core::prefs::Panels;

use super::Tidewatch;
use super::frame::FrameIntent;
use super::repos::RepoCommand;
use super::terminal::TerminalGrid;
use crate::commands::Command;
use crate::light;
use crate::pane::FirstPrompt;
use crate::reader::Shown;
use crate::tab_view::TabView;
use crate::tabs::Action;
use crate::{
    brand, layout, overview, overview_fake, overview_view, reader_glue, reader_keys,
    terminal_strip, welcome_view,
};
use tidewatch_core::question::{Given, Reply};

const EMPTY_PANELS_H: f32 = 200.0;

impl Tidewatch {
    fn overview_data(&self, now: f64) -> overview::Overview {
        let places = self
            .workspaces
            .iter()
            .enumerate()
            .map(|(group, workspace)| {
                overview::collect(&workspace.chip_label(), workspace.dir(), group, &self.tabs, now)
            })
            .collect();
        let mut overview = overview::build(places);
        self.add_pr_pills(&mut overview);
        self.add_looks(&mut overview);
        overview
    }

    pub(super) fn toggle_overview(&mut self) {
        self.overview = !self.overview;
        self.settings = None;
    }

    pub(super) fn toggle_reader(&mut self, ctx: &egui::Context) {
        if let Some(shown) = reader_glue::toggle(self.tabs.active_pane_mut()) {
            self.show_toast(reader_glue::toggle_text(shown), ctx);
        }
    }

    pub(super) fn side_layout(&self) -> bool {
        self.shell.prefs().panels == Panels::Side
    }

    pub(super) fn panes_showing(&self) -> bool {
        self.workspace_has_panels() && !self.focus && !self.terminal_showing()
    }

    /// Whether the active tab shows its changed files in the middle, with the chat at their right.
    pub(super) fn file_view_showing(&self, active_id: u64) -> bool {
        self.side_layout()
            && self.panes_showing()
            && self.views.get(&active_id).is_some_and(TabView::file_open)
    }

    pub(super) fn with_active_view(&mut self, change: impl FnOnce(&mut TabView)) {
        let active_id = self.tabs.items()[self.tabs.active()].id;
        if let Some(view) = self.views.get_mut(&active_id) {
            change(view);
        }
    }

    pub(super) fn toggle_file_view(&mut self, ctx: &egui::Context) {
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let shown = self.side_layout()
            && self.views.get_mut(&active_id).is_some_and(TabView::toggle_file_view);
        if !shown {
            self.show_toast("Open a file from Changes or History first", ctx);
        }
    }

    pub(super) fn toggle_focus(&mut self, ctx: &egui::Context) {
        self.focus = !self.focus;
        let state = if self.focus { "on" } else { "off" };
        self.show_toast(format!("Focus mode {state} ({})", Command::Focus.keys()), ctx);
    }

    pub(super) fn show_central_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        now: f64,
        frame: &mut FrameIntent,
    ) {
        egui::CentralPanel::default().frame(Frame::new().fill(brand::sidebar())).show(ui, |ui| {
            let area = ui.max_rect();
            light::page(ui.painter(), ui.ctx().content_rect(), area);
            if self.overview && self.settings.is_none() && self.welcome.is_none() {
                self.show_overview(ui, area, ctx, now, frame);
                return;
            }
            if self.settings.is_some() {
                frame.settings_action = self.show_settings_page(ui, area);
                return;
            }
            if self.welcome.is_some() {
                self.show_welcome(ui, ctx, area, frame);
                return;
            }
            self.show_workspace(ui, area, ctx, now, frame);
        });
    }

    fn show_welcome(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        area: egui::Rect,
        frame: &mut FrameIntent,
    ) {
        self.open_pasted_link(ctx);
        let home = self.paths.as_ref().and_then(|paths| paths.root().parent());
        let recent = self.welcome.as_deref().unwrap_or_default();
        match welcome_view::show(ui, area, recent, home) {
            Some(welcome_view::Action::Open) => frame.repo_command = Some(RepoCommand::Open),
            Some(welcome_view::Action::Recent(dir)) => frame.open_dir = Some(dir),
            None => {}
        }
        self.show_toast_pill(ui);
    }

    fn show_overview(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        ctx: &egui::Context,
        now: f64,
        frame: &mut FrameIntent,
    ) {
        let fake = overview_fake::requested().map(overview_fake::build);
        let data = fake.as_ref().map_or_else(|| self.overview_data(now), |f| f.overview.clone());
        if overview::is_ticking(&data) {
            ctx.request_repaint_after(Duration::from_secs(1));
        } else {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        let sections = overview_view::Sections {
            now_secs: i64::try_from(tidewatch_core::clock::now_secs()).unwrap_or(0),
            news: self.while_away.news().to_vec(),
        };
        let repo = self.workspace().dir().to_path_buf();
        let mut state = std::mem::take(&mut self.overview_state);
        state.opened = self.today_folds.of(&repo).to_vec();
        let opened = state.opened.clone();
        let out = overview_view::show(ui, area, &data, &mut state, &sections);
        if state.opened != opened {
            self.today_folds.set(&repo, state.opened.clone());
        }
        self.overview_state = state;
        if let Some((tab, index)) = out.answer {
            let given = Given { picked: vec![index], other: None };
            self.answer_choice(tab, Reply::Answered(vec![given]), ctx, ctx.input(|i| i.time));
        }
        if let Some((tab, allow)) = out.permit {
            let answer = if allow { reader_keys::Answer::Allow } else { reader_keys::Answer::Deny };
            let time = ctx.input(|i| i.time);
            let said = vec![crate::reader_view::Action::Answer(answer)];
            let toast = reader_glue::apply(said, &mut self.tabs, tab, &mut self.flow, ctx, time);
            if let Some(text) = toast {
                self.show_toast(text, ctx);
            }
        }
        let mut jump = out.jump;
        if let Some(click) = &out.news {
            self.while_away.take(click);
            if let while_away::Click::Open(tab) = click {
                jump = Some(*tab);
            }
        }
        if let Some(tab) = out.chat {
            self.open_reply_box_of(tab);
            jump = Some(tab);
        }
        if let Some(tab) = jump
            && let Some(index) = self.tabs.index_of(tab)
        {
            frame.actions.push(Action::Select(index));
        }
    }

    fn show_workspace(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        ctx: &egui::Context,
        now: f64,
        frame: &mut FrameIntent,
    ) {
        let active_id = frame.active_id;
        self.chat_on_screen = None;
        let mut area = area;
        if self.terminal_showing() {
            let strip = layout::band_above(&mut area, terminal_strip::HEIGHT);
            self.show_terminal_strip(ui, strip, frame);
        }
        let frame = &*frame;
        let reviewing = self.file_view_showing(active_id);
        let panels = self.panes_showing() && !reviewing;
        let side = self.side_layout();
        let folded = self.panel_folded(active_id);
        if side && panels && !folded {
            self.drag_divider(ui, area);
        }
        let mut areas = if side && folded {
            layout::split_folded(area)
        } else if side {
            layout::split_side(area, self.side_fraction)
        } else if self.awaiting_first_prompt() || self.active_is_draft() {
            layout::split_panels(area, EMPTY_PANELS_H)
        } else {
            layout::split(area)
        };
        if !panels {
            areas.terminal = layout::terminal_only(area);
        }
        if reviewing {
            let (review, chat) = layout::split_review(area);
            let chat = chat.filter(|_| !self.active_is_draft());
            let room = chat.map_or((area, false), |_| (review, true));
            self.show_review(ui, room, active_id, ctx);
            let Some(chat) = chat else {
                self.show_toast_pill(ui);
                return;
            };
            areas.terminal = chat;
        }
        let place = match self.show_chats_beside(ui, areas.terminal, active_id, frame, ctx) {
            Some((column, place)) => {
                areas.terminal = column;
                Some(place)
            }
            None => None,
        };
        let pane_mode = self.pane_mode(active_id);
        if self.preview_showing(active_id) && !self.active_is_draft() && !pane_mode {
            self.show_preview(ui, areas.terminal, active_id, frame);
            if panels {
                self.show_panes(ui, &areas, ctx, frame);
            }
            self.show_toast_pill(ui);
            return;
        }
        if !self.active_is_draft()
            && let Some(name) = self.service_logs_showing()
        {
            let keys_free = !frame.keys.modal_open && !frame.keys.typing_in_a_panel;
            self.show_service_logs(ui, areas.terminal, &name, keys_free, frame.keys.modal_open);
            if panels {
                self.show_panes(ui, &areas, ctx, frame);
            }
            self.show_toast_pill(ui);
            return;
        }
        if !self.active_is_draft() && self.show_subagent_chat(ui, areas.terminal, active_id, frame)
        {
            if panels {
                self.show_panes(ui, &areas, ctx, frame);
            }
            self.show_toast_pill(ui);
            return;
        }
        if self.active_is_draft() {
            self.show_draft(ui, areas.terminal, ctx, frame);
            if panels {
                self.show_panes(ui, &areas, ctx, frame);
            }
            self.show_toast_pill(ui);
            return;
        }
        self.show_column_header(ui, &mut areas.terminal, active_id, ctx);
        self.show_restart_line(ui, &mut areas.terminal, ctx, active_id);
        let agent_name = self.tabs.items()[self.tabs.active()]
            .pane
            .agent
            .as_ref()
            .map(|agent| agent.agent_name.clone());
        let grid_area =
            if agent_name.is_some() { layout::agent_grid(areas.terminal) } else { areas.terminal };
        let grid = TerminalGrid::measure(ui, grid_area, self.terminal_font.in_use());
        let shown = reader_glue::shown(self.tabs.active_pane_mut());
        let reader_on = shown == Some(Shown::Reader);
        let tab = (active_id, true);
        self.show_terminal(ui, &grid, tab, agent_name.as_deref(), reader_on, frame);
        let at = ReaderAt {
            area: areas.terminal,
            tab: active_id,
            seat: place.map_or(Seat::Main, |place| Seat::Beside { place, active: true }),
            keys_free: !frame.keys.modal_open,
        };
        self.show_reader(ui, at, shown, ctx, now);

        if panels {
            self.show_panes(ui, &areas, ctx, frame);
        }
        self.show_toast_pill(ui);
    }

    fn drag_divider(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let grab = layout::divider_grab(area, self.side_fraction);
        let response = ui.interact(grab, egui::Id::new("side-divider"), egui::Sense::drag());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
            self.side_fraction = layout::fraction_at(area, pointer.x);
        }
    }

    pub(super) fn awaiting_first_prompt(&self) -> bool {
        let pane = &self.tabs.items()[self.tabs.active()].pane;
        pane.agent.as_ref().is_some_and(|agent| agent.first_prompt == FirstPrompt::Awaiting)
    }
}
