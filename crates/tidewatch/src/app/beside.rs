//! Chats side by side: the row of chats on show at once. The active tab is one of them, so the
//! panel, the keys and every command follow the chat last clicked, and no chat changes place. A
//! tab outside the row shows alone, and the row is back with any chat of it.

use egui::{Rect, Stroke, Ui};

use super::Tidewatch;
use super::frame::FrameIntent;
use super::terminal::{ReaderAt, TerminalGrid};
use crate::agent_status_line;
use crate::icons::Icon;
use crate::reader::Shown;
use crate::reader_view::Seat;
use crate::screen_kit::{Size, icon_button};
use crate::tabs::Action;
use crate::{brand, layout, reader_glue};

const CLOSE_PAD: f32 = 12.0;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Beside {
    /// The chats from left to right: none, or two and more.
    tabs: Vec<u64>,
    /// The owner opened the folded right panel next to the chats.
    pub(super) panel_open: bool,
}

impl Beside {
    /// The chats on show when `active` is the active tab: empty when it shows alone.
    pub(super) fn on_show(&self, active: u64) -> &[u64] {
        if self.tabs.contains(&active) { &self.tabs } else { &[] }
    }

    /// Puts `tab` right of the chats on show. With `most` of them already there it takes the place
    /// of the last one that is not active.
    fn open(&mut self, active: u64, tab: u64, most: usize) {
        if tab == active || self.on_show(active).contains(&tab) {
            return;
        }
        if self.on_show(active).is_empty() {
            self.tabs = vec![active];
            self.panel_open = false;
        }
        self.tabs.retain(|id| *id != tab);
        if self.tabs.len() >= most.max(2)
            && let Some(last) = self.tabs.iter().rposition(|id| *id != active)
        {
            self.tabs.remove(last);
        }
        self.tabs.push(tab);
    }

    /// Takes `tab` out of the row and returns the chat that stays next to its place.
    fn close(&mut self, tab: u64) -> Option<u64> {
        let place = self.tabs.iter().position(|id| *id == tab)?;
        self.tabs.remove(place);
        let next = self.tabs.get(place.saturating_sub(1)).copied();
        if self.tabs.len() < 2 {
            self.tabs.clear();
        }
        next
    }

    fn keep(&mut self, alive: impl Fn(u64) -> bool) {
        let gone: Vec<u64> = self.tabs.iter().copied().filter(|id| !alive(*id)).collect();
        for tab in gone {
            self.close(tab);
        }
    }
}

impl Tidewatch {
    pub(super) fn chats_on_show(&self) -> &[u64] {
        let active = self.tabs.items()[self.tabs.active()].id;
        if self.overview || self.settings.is_some() || self.file_view_showing(active) {
            &[]
        } else {
            self.beside.on_show(active)
        }
    }

    /// Shows the chat of `tab` next to the active one, or alone when there is no chat to be beside.
    pub(super) fn open_beside(&mut self, tab: u64, ctx: &egui::Context) {
        let active = self.tabs.items()[self.tabs.active()].id;
        self.peek = None;
        if self.overview || self.settings.is_some() || self.tabs.agent(active).is_none() {
            self.select_tab(tab, ctx);
            return;
        }
        let room = ctx.content_rect().width() - super::chat_list::LIST_W - layout::RAIL_W;
        let most = layout::chats_that_fit(room);
        if most < 2 {
            self.show_toast("The window is too narrow for two chats", ctx);
            return;
        }
        self.beside.open(active, tab, most);
        ctx.request_repaint();
    }

    pub(super) fn select_tab(&mut self, tab: u64, ctx: &egui::Context) {
        if let Some(index) = self.tabs.index_of(tab) {
            self.dispatch(Action::Select(index), ctx);
        }
    }

    pub(super) fn drop_gone_chats(&mut self) {
        let tabs = &self.tabs;
        self.beside.keep(|id| tabs.agent(id).is_some());
    }

    /// Draws every chat on show but the active one, and returns the active one's place.
    pub(super) fn show_chats_beside(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        active: u64,
        frame: &FrameIntent,
        ctx: &egui::Context,
    ) -> Option<(Rect, u8)> {
        let chats = self.beside.on_show(active).to_vec();
        if chats.is_empty() {
            return None;
        }
        let mut main = None;
        let columns = layout::columns(area, chats.len());
        for (place, (tab, column)) in chats.iter().zip(&columns).enumerate() {
            if place > 0 {
                let x = column.left() - layout::COLUMN_GAP / 2.0;
                ui.painter().vline(x, area.y_range(), Stroke::new(1.0, brand::card_line()));
            }
            let place = u8::try_from(place).unwrap_or(u8::MAX);
            let pressed = !frame.keys.modal_open
                && ui.rect_contains_pointer(*column)
                && ui.input(|input| input.pointer.primary_pressed());
            if pressed && *tab != active {
                self.select_tab(*tab, ctx);
            }
            if *tab == active {
                main = Some((*column, place));
            } else {
                self.show_column(ui, *column, *tab, place, frame, ctx);
            }
        }
        main
    }

    fn show_column(
        &mut self,
        ui: &mut Ui,
        column: Rect,
        tab: u64,
        place: u8,
        frame: &FrameIntent,
        ctx: &egui::Context,
    ) {
        let now = ctx.input(|i| i.time);
        let seat = Seat::Beside { place, active: false };
        ui.scope_builder(reader_glue::chat_column(tab), |ui| {
            let mut area = column;
            self.show_column_header(ui, &mut area, tab, ctx);
            let Some(found) = self.tabs.get_mut(tab) else { return };
            let shown = reader_glue::shown(&found.pane);
            let name = found.pane.agent.as_ref().map(|agent| agent.agent_name.clone());
            let grid =
                TerminalGrid::measure(ui, layout::agent_grid(area), self.terminal_font.in_use());
            let reader_on = shown == Some(Shown::Reader);
            self.show_terminal(ui, &grid, (tab, false), name.as_deref(), reader_on, frame);
            let at = ReaderAt { area, tab, seat, keys_free: false };
            self.show_reader(ui, at, shown, ctx, now);
        });
    }

    /// The chat's header, with a way to close the column while several chats are on show.
    pub(super) fn show_column_header(
        &mut self,
        ui: &mut Ui,
        area: &mut Rect,
        tab: u64,
        ctx: &egui::Context,
    ) {
        let several = !self.chats_on_show().is_empty();
        if !several {
            self.show_chat_header(ui, area, tab, ctx);
            return;
        }
        let band = layout::band_above(area, agent_status_line::HEIGHT);
        let side = Size::Compact.height();
        let mut head = band;
        head.set_right(band.right() - side - CLOSE_PAD / 2.0);
        self.show_chat_header(ui, &mut head, tab, ctx);
        let at = egui::pos2(band.right() - side, band.center().y - side / 2.0);
        let spot = Rect::from_min_size(at, egui::Vec2::splat(side));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("close", tab)).max_rect(spot));
        if icon_button(&mut child, Icon::Close, "Close this side", Size::Compact).clicked() {
            let active = self.tabs.items()[self.tabs.active()].id;
            let next = self.beside.close(tab);
            if let Some(next) = next.filter(|_| tab == active) {
                self.select_tab(next, ctx);
            }
            ctx.request_repaint();
        }
    }

    /// `TIDEWATCH_DEV_BESIDE=<n>`: shows the n-th agent next to the active one, for a capture.
    pub(super) fn drive_dev_beside(&mut self, ctx: &egui::Context) {
        let Some(n) = self.dev_beside else { return };
        let agents: Vec<u64> =
            self.tabs.items().iter().filter(|t| t.pane.agent.is_some()).map(|t| t.id).collect();
        if let Some(tab) = agents.get(n.saturating_sub(1)) {
            self.dev_beside = None;
            self.open_beside(*tab, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_opens_next_to_the_active_one_and_the_row_comes_back_with_either() {
        let mut row = Beside::default();
        row.open(1, 2, 2);
        assert_eq!(row.on_show(1), [1, 2]);
        assert_eq!(row.on_show(2), [1, 2]);
        assert_eq!(row.on_show(3), [0; 0], "another chat shows alone");
    }

    #[test]
    fn a_full_row_gives_up_its_last_chat_but_never_the_active_one() {
        let mut row = Beside::default();
        row.open(1, 2, 2);
        row.open(2, 3, 2);
        assert_eq!(row.on_show(2), [2, 3]);
        row.open(2, 4, 3);
        assert_eq!(row.on_show(2), [2, 3, 4]);
    }

    #[test]
    fn closing_one_of_two_ends_the_row_and_names_the_chat_that_stays() {
        let mut row = Beside::default();
        row.open(1, 2, 2);
        assert_eq!(row.close(1), Some(2));
        assert_eq!(row.on_show(2), [0; 0]);
        row.open(1, 2, 3);
        row.open(1, 3, 3);
        row.keep(|id| id != 3);
        assert_eq!(row.on_show(1), [1, 2]);
    }
}
