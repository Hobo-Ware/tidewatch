//! The review in the middle of the window: how many files are read, the list of files with their
//! ticks, and the open file's diff with its notes. The chat stays at its right.

use egui::{
    Align2, CornerRadius, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2,
    vec2,
};
use kelp_core::commit::FileChange;
use kelp_ui::diff::DiffStyle;

use crate::commit_files::{paint_path, removed_ink};
use crate::diff_pane::{PaneAction, PaneOut, header_text, message, show_body};
use crate::file_view::{self, GAP, Spot, note_buttons};
use crate::flow::PaneExtras;
use crate::icons::Icon;
use crate::layout::{CARD_MARGIN, CHROME_H};
use crate::pane_jobs::LineCounts;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_SECONDARY, TEXT_TAG, TEXT_TITLE, body, heading, keyed_button_width, mono,
    quiet_button_keyed, selected_ink, selection_row,
};
use crate::tab_view::TabView;
use crate::waiting_notes::Waiting;
use crate::{brand, history_pane, light, notes_strip};

const PAD: f32 = 16.0;
const BAR_W: f32 = 120.0;
const BAR_H: f32 = 5.0;
const LIST_W: f32 = 236.0;
/// Below this the list leaves its room to the diff, and the file's own line carries the tick.
const LIST_FROM_W: f32 = 660.0;
const SOURCE_H: f32 = 40.0;
const FILE_H: f32 = 44.0;
const ROW_H: f32 = 34.0;
const ROW_PAD: f32 = 8.0;
pub(crate) const TICK: f32 = 16.0;
const TICK_HIT: f32 = 28.0;

/// `1 of 3 files seen`.
pub(crate) fn seen_text(seen: usize, files: usize) -> String {
    let word = if files == 1 { "file" } else { "files" };
    format!("{seen} of {files} {word} seen")
}

/// `agent` is the id the tab's agent signs replies with, `""` without one; `chat_on_show` says
/// that its chat, with the card of the draft review, is next to this one. `now` is unix seconds.
pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    view: &mut TabView,
    extras: Option<&PaneExtras>,
    (agent, chat_on_show): (&str, bool),
    now: i64,
) -> PaneOut {
    let card = rect.shrink(CARD_MARGIN);
    history_pane::paint_card(ui, card);
    let mut out = PaneOut::default();
    ui.scope_builder(UiBuilder::new().id_salt("review").max_rect(card), |ui| {
        ui.set_clip_rect(card.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let line = Stroke::new(1.0, brand::card_line());
        let header = Rect::from_min_size(card.min, vec2(card.width(), CHROME_H));
        ui.painter().hline(header.shrink2(vec2(1.0, 0.0)).x_range(), header.bottom(), line);
        out.back = show_header(ui, header, view, (extras, chat_on_show), &mut out.actions);
        let mut main = Rect::from_min_max(
            pos2(card.left() + 1.0, header.bottom() + 1.0),
            card.max - vec2(1.0, 1.0),
        );
        let listed = card.width() >= LIST_FROM_W;
        if listed {
            let list = Rect::from_min_max(main.min, pos2(main.left() + LIST_W, main.bottom()));
            main.min.x = list.right() + 1.0;
            ui.painter().vline(list.right() + 0.5, main.y_range(), line);
            show_list(ui, list, view, &Waiting::of(&view.notes, agent));
        }
        let file = Rect::from_min_size(main.min, vec2(main.width(), FILE_H));
        ui.painter().hline(file.x_range(), file.bottom(), line);
        show_file_line(ui, file, view, !listed);
        main.min.y = file.bottom() + 1.0;
        let strip_h = extras.map_or(0.0, |e| notes_strip::height(e.rows.len()));
        if let Some(extras) = extras.filter(|_| strip_h > 0.0) {
            let strip = Rect::from_min_size(main.min, vec2(main.width(), strip_h));
            let actions = notes_strip::show(ui, strip, &extras.rows, now);
            out.actions.extend(actions.into_iter().map(PaneAction::Strip));
            main.min.y += strip_h;
        }
        if view.loaded.is_none() {
            message(ui, main, view.error.as_deref(), "Loading the changes...");
        } else if view.files.is_empty() && !view.is_loading_source() {
            message(ui, main, view.error.as_deref(), "No changed files are left to review");
        } else {
            out.notes_changed = show_body(ui, main, view, DiffStyle::embedded(brand::teal()));
        }
        history_pane::round_bottom(ui, card);
    });
    out
}

/// Draws the title, the progress, the note buttons and Close; returns whether Close was clicked.
fn show_header(
    ui: &mut Ui,
    rect: Rect,
    view: &TabView,
    (extras, chat_on_show): (Option<&PaneExtras>, bool),
    actions: &mut Vec<PaneAction>,
) -> bool {
    let mid = rect.center().y;
    let size = Size::Compact;
    let width = keyed_button_width(ui, "Close", "Esc", size);
    let spot = Rect::from_min_size(
        pos2(rect.right() - 10.0 - width, mid - size.height() / 2.0),
        vec2(width, size.height()),
    );
    let closed = ui
        .scope_builder(UiBuilder::new().id_salt("review-close").max_rect(spot), |ui| {
            quiet_button_keyed(ui, "Close", "Esc", size).clicked()
        })
        .inner;
    let painter = ui.painter().clone();
    let title = painter.layout_no_wrap("Review".to_owned(), heading(TEXT_TITLE), brand::text());
    let mut x = rect.left() + PAD;
    let title_w = title.size().x;
    painter.galley(pos2(x, mid - title.size().y / 2.0), title, brand::text());
    x += title_w + GAP;
    let (seen, files) = (view.seen_count(), view.files.len());
    let mut right = spot.left() - GAP;
    let text = (files > 0).then(|| {
        painter.layout_no_wrap(seen_text(seen, files), body(TEXT_SECONDARY), brand::muted())
    });
    let floor = x + text.as_ref().map_or(0.0, |text| text.size().x) + GAP;
    if let Some(extras) = extras {
        let spot = Spot { right, floor, mid, card_on_show: chat_on_show };
        right = note_buttons(ui, &spot, extras, actions);
    }
    let Some(text) = text.filter(|text| x + text.size().x <= right) else { return closed };
    let text_w = text.size().x;
    painter.galley(pos2(x, mid - text.size().y / 2.0), text, brand::muted());
    x += text_w + GAP + 2.0;
    if x + BAR_W <= right {
        let bar = Rect::from_min_size(pos2(x, mid - BAR_H / 2.0), vec2(BAR_W, BAR_H));
        painter.rect_filled(bar, CornerRadius::same(3), brand::card_line());
        let share = seen as f32 / files as f32;
        light::bar(&painter, bar.with_max_x(bar.left() + BAR_W * share), brand::teal());
    }
    closed
}

/// The open file's path, counts and controls, with its tick when no list is drawn.
fn show_file_line(ui: &mut Ui, rect: Rect, view: &mut TabView, with_tick: bool) {
    let mut line = rect;
    if with_tick && let Some(path) = view.file.clone() {
        let at = pos2(rect.left() + PAD + TICK / 2.0, rect.center().y);
        if tick(ui, Id::new("review-file-tick"), at, view.is_seen(&path), &path) {
            view.toggle_seen(&path);
        }
        line.min.x += PAD + TICK - 4.0;
    }
    file_view::show_line(ui, line, view);
}

fn show_list(ui: &mut Ui, rect: Rect, view: &mut TabView, waiting: &Waiting) {
    let source = header_text(view);
    let painter = ui.painter_at(rect);
    let title = ellipsized(
        &painter,
        &source.title,
        heading(TEXT_SECONDARY),
        brand::soft(),
        rect.width() - 2.0 * PAD,
    );
    let at = pos2(rect.left() + PAD, rect.top() + SOURCE_H / 2.0 - title.size().y / 2.0);
    painter.galley(at, title, brand::soft());
    let list = Rect::from_min_max(
        pos2(rect.left() + ROW_PAD, rect.top() + SOURCE_H),
        rect.max - vec2(ROW_PAD, ROW_PAD),
    );
    let commit = view.wanted_commit();
    let (mut opened, mut ticked) = (None, None);
    let mut child = ui.new_child(UiBuilder::new().id_salt("review-list").max_rect(list));
    child.set_clip_rect(list.intersect(ui.clip_rect()));
    ScrollArea::vertical().auto_shrink(false).show_rows(
        &mut child,
        ROW_H,
        view.files.len(),
        |ui, span| {
            for index in span {
                let change = &view.files[index];
                let row = Row {
                    change,
                    counts: view.counts.get(index).copied().flatten(),
                    notes: waiting.file(commit, &change.path),
                    open: view.file.as_deref() == Some(change.path.as_str()),
                    seen: view.is_seen(&change.path),
                };
                match file_row(ui, &row) {
                    Some(Click::Open) => opened = Some(change.path.clone()),
                    Some(Click::Tick) => ticked = Some(change.path.clone()),
                    None => {}
                }
            }
        },
    );
    if let Some(path) = opened {
        view.open_file(&path);
    }
    if let Some(path) = ticked {
        view.toggle_seen(&path);
    }
}

struct Row<'a> {
    change: &'a FileChange,
    counts: Option<LineCounts>,
    notes: usize,
    open: bool,
    seen: bool,
}

enum Click {
    Open,
    Tick,
}

fn file_row(ui: &mut Ui, row: &Row) -> Option<Click> {
    let path = row.change.path.as_str();
    let (slot, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let painter = ui.painter_at(slot);
    let rect = slot.shrink2(vec2(0.0, 1.0));
    selection_row(&painter, rect, row.open, response.hovered());
    let mid = rect.center().y;
    let at = pos2(rect.left() + ROW_PAD + TICK / 2.0, mid);
    let ticked = tick(ui, response.id.with("tick"), at, row.seen, path);
    let mut right = rect.right() - ROW_PAD;
    let put = |right: &mut f32, text: String, ink| {
        let drawn =
            painter.text(pos2(*right, mid), Align2::RIGHT_CENTER, text, mono(TEXT_TAG), ink);
        *right = drawn.left() - 6.0;
    };
    if let Some((added, removed)) = row.counts {
        put(&mut right, format!("-{removed}"), removed_ink(removed));
        put(&mut right, format!("+{added}"), brand::green());
    }
    if row.notes > 0 {
        put(&mut right, row.notes.to_string(), brand::teal_text());
        let (at, font) = (pos2(right + 3.0, mid), egui::FontId::proportional(TEXT_TAG));
        let icon = Icon::Ask.glyph();
        let drawn = painter.text(at, Align2::RIGHT_CENTER, icon, font, brand::teal_text());
        right = drawn.left() - 6.0;
    }
    let ink = if row.seen && !row.open { brand::muted() } else { brand::text() };
    let left = at.x + TICK / 2.0 + ROW_PAD;
    paint_path(ui, &painter, path, (left, right - 4.0, mid), selected_ink(row.open, ink));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(path);
    match (ticked, response.clicked()) {
        (true, _) => Some(Click::Tick),
        (_, true) => Some(Click::Open),
        _ => None,
    }
}

/// The box that says a file is read; true when it was clicked.
fn tick(ui: &mut Ui, id: Id, center: egui::Pos2, on: bool, path: &str) -> bool {
    let hit = Rect::from_center_size(center, vec2(TICK_HIT, TICK_HIT));
    let response = ui.interact(hit, id, Sense::click());
    let rect = Rect::from_center_size(center, vec2(TICK, TICK));
    let (fill, line) = match (on, response.hovered()) {
        (true, _) => (brand::teal().gamma_multiply(0.14), brand::teal()),
        (false, true) => (brand::item(), brand::soft()),
        (false, false) => (brand::segment(), brand::muted()),
    };
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(5), fill, Stroke::new(1.2, line), StrokeKind::Inside);
    if on {
        let font = egui::FontId::proportional(TICK - 4.0);
        let check = Icon::Check.glyph();
        painter.text(center, Align2::CENTER_CENTER, check, font, brand::teal_text());
    }
    let word = if on { "Not read yet" } else { "Mark as seen" };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, format!("Seen: {path}"))
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(word).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::painted_text_rects;
    use egui::{Event, Modifiers, PointerButton, RawInput};
    use kelp_core::commit::ChangeKind;
    use tidewatch_core::history::Source;

    struct Screen {
        ctx: egui::Context,
        view: TabView,
        width: f32,
        texts: Vec<(String, Rect)>,
        back: bool,
    }

    impl Screen {
        fn new(paths: &[&str], width: f32) -> Self {
            let mut view = TabView::new(1, "/work/web".into(), false, None);
            view.shown_source = Some(Source::WorkTree);
            view.files = paths
                .iter()
                .map(|path| FileChange { path: (*path).to_owned(), kind: ChangeKind::Modified })
                .collect();
            view.counts = paths.iter().map(|_| Some((2, 1))).collect();
            let ctx = crate::fonts::test_context();
            let mut screen = Self { ctx, view, width, texts: Vec::new(), back: false };
            screen.view.open_review();
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width, 600.0));
            let raw =
                RawInput { screen_rect: Some(area), events, focused: true, ..RawInput::default() };
            let view = &mut self.view;
            let mut out = PaneOut::default();
            let output =
                self.ctx.run_ui(raw, |ui| out = show(ui, area, &mut *view, None, ("", true), 0));
            self.back |= out.back;
            self.texts.clear();
            for clipped in &output.shapes {
                painted_text_rects(&clipped.shape, &mut self.texts);
            }
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                self.frame(events);
            }
            self.frame(Vec::new());
        }

        fn at(&self, text: &str) -> Option<Rect> {
            self.texts.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| *rect)
        }
    }

    #[test]
    fn a_tick_counts_the_file_as_seen_and_leaves_the_open_file_alone() {
        let mut screen = Screen::new(&["cart.ts", "promo.ts", "test.ts"], 900.0);
        assert!(screen.at("0 of 3 files seen").is_some(), "{:?}", screen.texts);
        let name = screen.at("promo.ts").expect("the file is listed");
        screen.click(pos2(name.left() - ROW_PAD - TICK / 2.0, name.center().y));
        assert!(screen.at("1 of 3 files seen").is_some(), "{:?}", screen.texts);
        assert_eq!(screen.view.file.as_deref(), Some("cart.ts"));
        screen.click(name.center());
        assert_eq!(screen.view.file.as_deref(), Some("promo.ts"));
        assert_eq!(screen.view.seen_count(), 1);
    }

    #[test]
    fn a_review_goes_on_at_the_first_file_not_seen() {
        let mut screen = Screen::new(&["cart.ts", "promo.ts"], 900.0);
        screen.view.toggle_seen("cart.ts");
        screen.view.open_review();
        assert_eq!(screen.view.file.as_deref(), Some("promo.ts"));
        screen.view.toggle_seen("promo.ts");
        screen.view.open_review();
        assert_eq!(screen.view.file.as_deref(), Some("cart.ts"), "all read: it starts over");
    }

    #[test]
    fn a_narrow_review_keeps_the_tick_and_drops_the_list() {
        let mut screen = Screen::new(&["cart.ts", "promo.ts"], 440.0);
        assert!(screen.at("promo.ts").is_none(), "{:?}", screen.texts);
        let name = screen.at("cart.ts").expect("the open file is named");
        screen.click(pos2(CARD_MARGIN + 1.0 + PAD + TICK / 2.0, name.center().y));
        assert!(screen.view.is_seen("cart.ts"));
    }

    #[test]
    fn close_asks_for_the_way_back() {
        let mut screen = Screen::new(&["cart.ts"], 900.0);
        let close = screen.at("Close").expect("a Close button").center();
        screen.click(close);
        assert!(screen.back);
    }

    #[test]
    fn the_count_reads_well_for_one_file() {
        assert_eq!(seen_text(0, 1), "0 of 1 file seen");
        assert_eq!(seen_text(2, 5), "2 of 5 files seen");
    }
}
