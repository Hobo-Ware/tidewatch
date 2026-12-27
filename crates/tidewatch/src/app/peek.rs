//! Peek: the chat of another agent in a small window beside the list, so the owner reads its last
//! message, answers it or replies without leaving the chat on show.

use egui::{
    Align, Area, Id, Key, LayerId, Layout, Modifiers, Order, Pos2, Rect, UiBuilder, pos2, vec2,
};

use super::Tidewatch;
use super::chat_list::LIST_W;
use super::terminal::ReaderAt;
use crate::icons::Icon;
use crate::light::{self, Lift};
use crate::reader::Shown;
use crate::reader_view::Seat;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, body, heading, icon_button, quiet_button,
};
use crate::{brand, reader_glue, reader_view, status_view};

const W: f32 = 500.0;
const H: f32 = 520.0;
const GAP: f32 = 8.0;
const EDGE: f32 = 16.0;
const HEAD_H: f32 = 50.0;
const PAD: f32 = 16.0;
const RADIUS: u8 = 14;
/// The chat's scroll bar sits right of the chat, so it needs a place inside the peek.
const SCROLL_ROOM: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Peek {
    tab: u64,
    /// Top of the row it was opened from.
    top: f32,
}

/// Where the peek sits: right of the list, level with its row, whole on screen.
fn place(window: Rect, top: f32) -> Rect {
    let left = window.left() + LIST_W + GAP;
    let width = W.min(window.right() - EDGE - left);
    let height = H.min(window.height() - 2.0 * EDGE);
    let top = (top - EDGE).clamp(window.top() + EDGE, window.bottom() - EDGE - height);
    Rect::from_min_size(pos2(left, top), vec2(width, height))
}

/// The layer the peek is drawn in, so a field with the keyboard can be told from one beneath it.
pub(super) fn layer() -> LayerId {
    LayerId::new(Order::Middle, Id::new("chat-peek"))
}

/// The peeked tab when `at` is on its peek.
fn under(peek: Option<Peek>, window: Rect, at: Pos2) -> Option<u64> {
    peek.filter(|peek| place(window, peek.top).contains(at)).map(|peek| peek.tab)
}

/// Where a press landed outside the peek and right of the list. `Context::input` holds egui's lock
/// while its closure runs, so the window is read first: asking for it inside would wait forever.
fn pressed_outside(ctx: &egui::Context, peek: Rect) -> Option<egui::Pos2> {
    let list_right = ctx.content_rect().left() + LIST_W;
    let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()));
    pressed.flatten().filter(|at| !peek.contains(*at) && at.x > list_right)
}

impl Tidewatch {
    pub(super) fn toggle_peek(&mut self, tab: u64, top: f32, ctx: &egui::Context) {
        if self.peek.take().is_some_and(|open| open.tab == tab) {
            return;
        }
        self.peek = Some(Peek { tab, top });
        if let Some(agent) = self.tabs.agent_mut(tab) {
            agent.reader.view.request_reply_focus();
        }
        ctx.request_repaint();
    }

    /// The peeked tab while the pointer is over the peek, so what a click there opens lands in it.
    pub(super) fn pointed_peek(&self, ctx: &egui::Context) -> Option<u64> {
        self.peek_at(ctx, ctx.input(|i| i.pointer.latest_pos())?)
    }

    pub(super) fn peek_at(&self, ctx: &egui::Context, at: Pos2) -> Option<u64> {
        under(self.peek, ctx.content_rect(), at)
    }

    pub(super) fn peeked(&self) -> Option<u64> {
        self.peek.map(|peek| peek.tab)
    }

    /// Space peeks at the hovered row while no text is being written, and Esc closes the peek.
    /// Read before any widget sees the keys.
    pub(super) fn peek_keys(&mut self, ctx: &egui::Context, modal_open: bool) {
        let row = self.hovered_row.take();
        if modal_open || egui::Popup::is_any_open(ctx) {
            return;
        }
        if self.peek.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.peek = None;
            ctx.request_repaint();
            return;
        }
        let Some((tab, top)) = row else { return };
        let empty = |tab: Option<u64>| {
            tab.and_then(|tab| self.tabs.agent(tab))
                .is_some_and(|agent| agent.reader.view.reply.is_empty())
        };
        let active = self.tabs.items()[self.tabs.active()].id;
        let typing_in = self.peek.map_or(active, |peek| peek.tab);
        let free = if ctx.memory(|memory| memory.focused().is_none()) {
            self.overview
        } else {
            reader_view::reply_has_focus(ctx) && empty(Some(typing_in))
        };
        if free && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            ctx.input_mut(|i| i.events.retain(|e| *e != egui::Event::Text(" ".to_owned())));
            self.toggle_peek(tab, top, ctx);
        }
    }

    pub(super) fn show_peek(&mut self, ctx: &egui::Context, modal_open: bool) {
        let Some(Peek { tab, top }) = self.peek else { return };
        let active = self.tabs.items()[self.tabs.active()].id;
        let in_view = (tab == active && !self.overview) || self.chats_on_show().contains(&tab);
        if in_view || self.tabs.agent(tab).is_none() || self.settings.is_some() {
            self.peek = None;
            return;
        }
        let rect = place(ctx.content_rect(), top);
        let LayerId { order, id: layer } = layer();
        let now = ctx.input(|i| i.time);
        let mut open = false;
        let mut close = false;
        Area::new(layer).order(order).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
            ui.set_min_size(rect.size());
            ui.interact(rect, layer.with("ground"), egui::Sense::click_and_drag());
            let look = (brand::card(), brand::card_line());
            light::raised(ui.painter(), rect, RADIUS, look, Lift::Sheet);
            let (head, chat) = rect.split_top_bottom_at_y(rect.top() + HEAD_H);
            (open, close) = self.peek_head(ui, head, tab, now);
            let Some(found) = self.tabs.get_mut(tab) else { return };
            let shown = reader_glue::shown(&found.pane);
            if shown == Some(Shown::Reader) {
                let keys_free = !modal_open;
                let max = pos2(chat.right() - SCROLL_ROOM, chat.bottom() - 4.0);
                let chat = Rect::from_min_max(chat.min, max);
                let at = ReaderAt { area: chat, tab, seat: Seat::Peek, keys_free };
                self.show_reader(ui, at, shown, ctx, now);
            } else {
                let words = "This agent shows its terminal. Open it to see what it says.";
                let font = body(TEXT_SECONDARY);
                let center = egui::Align2::CENTER_CENTER;
                ui.painter().text(chat.center(), center, words, font, brand::muted());
            }
        });
        let outside = pressed_outside(ctx, rect);
        let on_top = outside
            .and_then(|at| ctx.layer_id_at(at))
            .is_some_and(|layer| matches!(layer.order, Order::Foreground | Order::Tooltip));
        if open {
            self.select_tab(tab, ctx);
        }
        if open || close || (outside.is_some() && !on_top && !modal_open) {
            self.peek = None;
            ctx.request_repaint();
        }
    }

    /// The agent's name with Open and Close. Returns which of the two was clicked.
    fn peek_head(&self, ui: &mut egui::Ui, head: Rect, tab: u64, now: f64) -> (bool, bool) {
        let Some(found) = self.tabs.get(tab) else { return (false, true) };
        let Some(agent) = found.pane.agent.as_ref() else { return (false, true) };
        let inner = head.shrink2(vec2(PAD, 0.0)).with_max_x(head.right() - 10.0);
        let mut row = ui.new_child(
            UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)),
        );
        let close = icon_button(&mut row, Icon::Close, "Close (Esc)", Size::Compact).clicked();
        let open = quiet_button(&mut row, "Open chat", true, Size::Compact).clicked();
        let dot = pos2(inner.left() + status_view::DOT / 2.0, head.center().y);
        status_view::paint_dot(ui, dot, agent.run.shown_tone(), now);
        let name = crate::tab_title::label(Some(agent), &found.title);
        let x = dot.x + status_view::DOT + 6.0;
        let room = row.min_rect().left() - 12.0 - x;
        let name =
            reader_view::ellipsized(ui.painter(), &name, heading(TEXT_BODY), brand::text(), room);
        let at = pos2(x, head.center().y - name.size().y / 2.0);
        ui.painter().galley(at, name, brand::text());
        ui.painter().hline(
            head.x_range().shrink(PAD),
            head.bottom(),
            egui::Stroke::new(1.0, brand::card_line()),
        );
        (open, close)
    }

    /// `TIDEWATCH_DEV_PEEK=<n>`: peeks at the n-th agent, for a capture.
    pub(super) fn drive_dev_peek(&mut self, ctx: &egui::Context) {
        let Some(n) = self.dev_peek else { return };
        let agents: Vec<u64> =
            self.tabs.items().iter().filter(|t| t.pane.agent.is_some()).map(|t| t.id).collect();
        if let Some(tab) = agents.get(n.saturating_sub(1)) {
            self.dev_peek = None;
            self.toggle_peek(*tab, 60.0 + 52.0 * n as f32, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::RecvTimeoutError;

    #[test]
    fn the_peek_is_level_with_its_row_and_never_leaves_the_window() {
        let cases = [(960.0, 600.0), (1280.0, 800.0), (2560.0, 1400.0)];
        for (width, height) in cases {
            let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
            for top in [0.0, 200.0, height] {
                let rect = place(window, top);
                assert!(window.contains_rect(rect), "{width}x{height} at {top}: {rect:?}");
                assert!(rect.left() > LIST_W && rect.width() >= 400.0);
            }
            assert_eq!(
                place(Rect::from_min_size(window.min, vec2(1280.0, 800.0)), 120.0).top(),
                104.0
            );
        }
    }

    /// Presses at `at` and returns what the peek makes of it, or an error when the frame never ends.
    fn press(at: egui::Pos2) -> Result<Option<egui::Pos2>, RecvTimeoutError> {
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let ctx = egui::Context::default();
            let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
            let button = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            };
            let raw = egui::RawInput {
                screen_rect: Some(window),
                events: vec![egui::Event::PointerMoved(at), button],
                focused: true,
                ..Default::default()
            };
            let mut seen = None;
            let _ = ctx.run_ui(raw, |ui| seen = pressed_outside(ui.ctx(), place(window, 120.0)));
            let _ = done.send(seen);
        });
        answer.recv_timeout(std::time::Duration::from_secs(10))
    }

    #[test]
    fn only_a_point_on_the_peek_belongs_to_the_peeked_tab() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let open = Some(Peek { tab: 7, top: 120.0 });
        let inside = place(window, 120.0).center();
        let cases = [
            (open, inside, Some(7)),
            (open, pos2(LIST_W / 2.0, inside.y), None),
            (open, pos2(1270.0, inside.y), None),
            (None, inside, None),
        ];
        for (peek, at, want) in cases {
            assert_eq!(under(peek, window, at), want, "{peek:?} at {at:?}");
        }
    }

    #[test]
    fn a_press_beside_the_peek_closes_it_and_never_freezes_the_app() {
        let peek = place(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0)), 120.0);
        let beside = pos2(peek.right() + 100.0, 400.0);
        assert_eq!(press(beside), Ok(Some(beside)), "a press in the chat closes it");
        assert_eq!(press(peek.center()), Ok(None), "a press in the peek keeps it");
        assert_eq!(press(pos2(LIST_W / 2.0, 400.0)), Ok(None), "the list handles its own press");
    }
}
