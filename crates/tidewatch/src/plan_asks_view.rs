//! Draws the Waiting on you block of the Plan panel: one card per ask, each with what to do and the
//! buttons that do it (`plan_asks` decides what they say). What waits now is amber; a step for later
//! is a quiet card under its own label.

use egui::{
    Color32, CornerRadius, OpenUrl, Rect, Sense, Ui, UiBuilder, epaint::text::TextFormat, pos2,
    vec2,
};

use crate::brand;
use crate::history_pane::CARD_RADIUS;
use crate::light::{self, Lift};
use crate::link_text::{Laid, Text};
use crate::plan_asks::{self, Ask};
use crate::progress_blocks::Column;
use crate::progress_view::flow;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, body, button_width, heading, primary_button,
    quiet_button,
};

const PAD: f32 = 12.0;
const MIN_TEXT_W: f32 = 60.0;
const LABEL_H: f32 = 18.0;
const CARD_GAP: f32 = 8.0;
const BUTTON_GAP: f32 = 8.0;
const QUOTE_INDENT: f32 = 10.0;

/// What a click on a card asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    Answer,
    Prefill(String),
}

fn laid(ui: &Ui, text: &str, (size, ink): (f32, Color32), (width, rows): (f32, usize)) -> Laid {
    let mut run = Text::new();
    run.run(text, &TextFormat::simple(body(size), ink));
    run.wrapped(width, rows).lay_out(ui.painter())
}

/// What a button says and does.
struct Button {
    label: String,
    primary: bool,
    click: Option<Click>,
}

fn buttons_of(ask: &Ask) -> Vec<Button> {
    let button = |label: &str, primary, click| Button { label: label.to_owned(), primary, click };
    match ask {
        Ask::Question { .. } => vec![button("Answer", true, Some(Click::Answer))],
        Ask::Linked { step, link } => vec![
            Button { label: link.open_label(), primary: true, click: None },
            button("Reply", false, Some(Click::Prefill(plan_asks::reply_text(step)))),
        ],
        Ask::Later { step } => {
            vec![button("Reply", false, Some(Click::Prefill(plan_asks::reply_text(step))))]
        }
        Ask::Waiting { step, asked: true } => {
            vec![button("Reply", true, Some(Click::Prefill(plan_asks::reply_text(step))))]
        }
        Ask::Waiting { step, asked: false } => vec![
            button("Ask what it needs", true, Some(Click::Prefill(plan_asks::ask_text(step)))),
            button("Reply", false, Some(Click::Prefill(plan_asks::reply_text(step)))),
        ],
    }
}

/// The `Waiting on you` label and a card per ask. Returns the click, if any.
pub(crate) fn show(ui: &mut Ui, column: Column, asks: &[Ask]) -> Option<Click> {
    let mut click = None;
    let mut last = None;
    for (index, ask) in asks.iter().enumerate() {
        let due = ask.is_due();
        if last == Some(due) {
            ui.add_space(CARD_GAP);
        } else {
            if last.is_some() {
                ui.add_space(CARD_GAP + 4.0);
            }
            let (text, ink) = label_of(due);
            label(ui, column, text, ink);
            ui.add_space(4.0);
        }
        last = Some(due);
        click = card(ui, column, ask, index).or(click);
    }
    click
}

fn label_of(due: bool) -> (&'static str, Color32) {
    if due { ("WAITING ON YOU", brand::needs()) } else { ("LATER, FOR YOU", brand::muted()) }
}

fn label(ui: &mut Ui, column: Column, text: &str, ink: Color32) {
    let painter = ui.painter().clone();
    let label = painter.layout_no_wrap(text.to_owned(), heading(TEXT_TAG), ink);
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, LABEL_H), Sense::hover());
    painter.galley(pos2(rect.left(), rect.center().y - label.size().y / 2.0), label, ink);
}

fn card(ui: &mut Ui, column: Column, ask: &Ask, index: usize) -> Option<Click> {
    let inner_w = (column.width - 2.0 * PAD).max(MIN_TEXT_W);
    let head = laid(ui, ask.headline(), (TEXT_BODY, brand::text()), (inner_w, 4));
    let sub = ask.sub().map(|text| laid(ui, &text, (TEXT_SECONDARY, brand::muted()), (inner_w, 2)));
    let quote = match ask {
        Ask::Waiting { step, .. } => Some(laid(
            ui,
            step,
            (TEXT_SECONDARY, brand::soft()),
            (inner_w - QUOTE_INDENT, usize::MAX),
        )),
        _ => None,
    };
    let buttons = buttons_of(ask);
    let widths: Vec<f32> =
        buttons.iter().map(|button| button_width(ui, &button.label, Size::Compact)).collect();
    let (spots, buttons_h) = flow(&widths, inner_w, Size::Compact.height(), BUTTON_GAP);
    let mut height = 2.0 * PAD + head.size().y + 10.0 + buttons_h;
    if let Some(sub) = &sub {
        height += 2.0 + sub.size().y;
    }
    if let Some(quote) = &quote {
        height += 6.0 + quote.size().y;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(column.width, height), Sense::hover());
    if ask.is_due() {
        let inks = (brand::needs_fill(), brand::needs().gamma_multiply(0.45));
        light::raised(ui.painter(), rect, CARD_RADIUS, inks, Lift::Card);
        light::wash(ui.painter(), rect, CARD_RADIUS, brand::needs());
    } else {
        light::raised(
            ui.painter(),
            rect,
            CARD_RADIUS,
            (brand::card(), brand::item_line()),
            Lift::Card,
        );
    }
    let left = rect.left() + PAD;
    let mut y = rect.top() + PAD;
    let id = ui.id().with(("plan-ask", index));
    let head_h = head.size().y;
    head.paint_selectable(ui, id.with("head"), pos2(left, y), brand::text());
    y += head_h;
    if let Some(sub) = sub {
        y += 2.0;
        let sub_h = sub.size().y;
        sub.paint_selectable(ui, id.with("sub"), pos2(left, y), brand::muted());
        y += sub_h;
    }
    if let Some(quote) = quote {
        y += 6.0;
        let quote_h = quote.size().y;
        let line = Rect::from_min_size(pos2(left, y), vec2(2.0, quote_h));
        ui.painter().rect_filled(line, CornerRadius::same(1), brand::needs());
        quote.paint_selectable(ui, id.with("quote"), pos2(left + QUOTE_INDENT, y), brand::soft());
        y += quote_h;
    }
    y += 10.0;
    let mut click = None;
    for (at, button) in buttons.iter().enumerate() {
        let (x, dy) = spots[at];
        let area =
            Rect::from_min_size(pos2(left + x, y + dy), vec2(widths[at], Size::Compact.height()));
        let mut child =
            ui.new_child(UiBuilder::new().max_rect(area).id_salt(id.with(("button", at))));
        let pressed = if button.primary {
            primary_button(&mut child, &button.label, true, Size::Compact).clicked()
        } else {
            quiet_button(&mut child, &button.label, true, Size::Compact).clicked()
        };
        if !pressed {
            continue;
        }
        match (&button.click, ask) {
            (Some(done), _) => click = Some(done.clone()),
            (None, Ask::Linked { link, .. }) => {
                ui.ctx().open_url(OpenUrl::new_tab(&link.url));
            }
            (None, _) => {}
        }
    }
    click
}
