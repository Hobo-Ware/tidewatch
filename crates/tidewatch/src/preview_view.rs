//! Draws the preview as a card in the terminal's place: a `CHROME_H` header (`‹ Back`, the folder
//! dimmed and the name, the renderer's tag, Reload, Open, Show in Finder) over the body. A picture,
//! markdown, text or a diff is drawn here; for a page or a document the body is left to the system
//! view, and `Shown::child` says where it goes.

use egui::{
    Align, Align2, Color32, Key, Layout, Modifiers, Rect, ScrollArea, Sense, Stroke, TextureHandle,
    Ui, UiBuilder, pos2, vec2,
};

use crate::history_pane;
use crate::layout::{CARD_MARGIN, CHROME_H};
use crate::preview_load::Loaded;
use crate::preview_model::Renderer;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_SECONDARY, TEXT_TAG, TagFill, body, mono, paint_tag, quiet_button, tag_width,
};
use crate::{brand, diff_pane};

pub(crate) const BACK_LABEL: &str = "\u{2039} Back";
const GAP: f32 = 10.0;
const PAD: f32 = 8.0;
const CHILD_INSET: f32 = 4.0;
const PICTURE_PAD: f32 = 16.0;
const PAGE_W: f32 = 820.0;
const PAGE_PAD: f32 = 24.0;
const LINE_FONT: f32 = 13.0;
const GUTTER_PAD: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Out {
    Back,
    Open,
    Reveal,
    Reload,
}

/// What the body holds this frame.
pub(crate) enum Body<'a> {
    Loading,
    Picture(&'a TextureHandle, [usize; 2]),
    Ready(&'a Loaded),
    /// A system view draws it; with the reason when that view could not start.
    Child(Option<&'a str>),
}

pub(crate) struct Facts<'a> {
    /// Keeps the scroll place of each opened file apart.
    pub(crate) id: egui::Id,
    pub(crate) title: (&'a str, &'a str),
    pub(crate) renderer: Renderer,
    pub(crate) is_file: bool,
    pub(crate) body: Body<'a>,
    pub(crate) keys_free: bool,
}

#[derive(Default)]
pub(crate) struct Shown {
    pub(crate) out: Option<Out>,
    pub(crate) child: Option<Rect>,
}

pub(crate) fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" }
}

fn open_tip(renderer: Renderer, is_file: bool) -> &'static str {
    match (renderer, is_file) {
        (Renderer::Web, false) => "Open in the browser",
        _ => "Open with the default app",
    }
}

pub(crate) fn show(ui: &mut Ui, area: Rect, facts: &Facts<'_>) -> Shown {
    let card = area.shrink(CARD_MARGIN);
    history_pane::paint_card(ui, card);
    let mut shown = Shown::default();
    ui.scope_builder(UiBuilder::new().id_salt("preview").max_rect(card), |ui| {
        ui.set_clip_rect(card.intersect(ui.clip_rect()));
        let header = Rect::from_min_size(card.min, vec2(card.width(), CHROME_H));
        ui.painter().hline(
            header.shrink2(vec2(1.0, 0.0)).x_range(),
            header.bottom(),
            Stroke::new(1.0, brand::card_line()),
        );
        shown.out = show_header(ui, header.shrink2(vec2(PAD, 0.0)), facts);
        let area = Rect::from_min_max(
            pos2(card.left() + 1.0, header.bottom() + 1.0),
            card.max - vec2(1.0, 1.0),
        );
        match &facts.body {
            Body::Loading => diff_pane::message(ui, area, None, "Loading..."),
            Body::Child(Some(error)) => diff_pane::message(ui, area, Some(error), ""),
            Body::Child(None) => shown.child = Some(clear_of_card_corners(area)),
            Body::Picture(texture, natural) => paint_picture(ui, area, texture, *natural),
            Body::Ready(loaded) => show_body(ui, area, facts.id, loaded),
        }
        if shown.child.is_none() {
            history_pane::round_bottom(ui, card);
        }
    });
    if facts.keys_free
        && ui.ctx().input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        shown.out = Some(Out::Back);
    }
    shown
}

pub(crate) fn clear_of_card_corners(body: Rect) -> Rect {
    Rect::from_min_max(
        pos2(body.left() + CHILD_INSET, body.top()),
        pos2(body.right() - CHILD_INSET, body.bottom() - CHILD_INSET),
    )
}

fn show_header(ui: &mut Ui, header: Rect, facts: &Facts<'_>) -> Option<Out> {
    let mut out = None;
    ui.scope_builder(
        UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            if quiet_button(ui, BACK_LABEL, true, Size::Compact)
                .on_hover_text("Back to the terminal (Esc)")
                .clicked()
            {
                out = Some(Out::Back);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if facts.is_file && quiet_button(ui, reveal_label(), true, Size::Compact).clicked()
                {
                    out = Some(Out::Reveal);
                }
                if quiet_button(ui, "Open", true, Size::Compact)
                    .on_hover_text(open_tip(facts.renderer, facts.is_file))
                    .clicked()
                {
                    out = Some(Out::Open);
                }
                if facts.renderer.is_native_child()
                    && quiet_button(ui, "Reload", true, Size::Compact).clicked()
                {
                    out = Some(Out::Reload);
                }
                let label = facts.renderer.label();
                let (tag, _) = ui.allocate_exact_size(
                    vec2(tag_width(ui.painter(), label), Size::Tag.height()),
                    Sense::hover(),
                );
                paint_tag(
                    ui.painter(),
                    (tag.left(), tag.center().y),
                    label,
                    brand::soft(),
                    TagFill::Line(brand::item_line()),
                );
                let room = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(vec2(room, CHROME_H), Sense::hover());
                paint_title(ui, rect, facts.title);
            });
        },
    );
    out
}

fn paint_title(ui: &Ui, rect: Rect, (dir, name): (&str, &str)) {
    let painter = ui.painter();
    let font = mono(TEXT_SECONDARY);
    let name_galley = ellipsized(painter, name, font.clone(), brand::text(), rect.width());
    let dir_room = rect.width() - name_galley.size().x;
    let dir_galley = ellipsized(painter, dir, font, brand::muted(), dir_room);
    let dir_w = if dir.is_empty() || dir_room < 40.0 { 0.0 } else { dir_galley.size().x };
    let mid = rect.center().y;
    if dir_w > 0.0 {
        painter.galley(
            pos2(rect.left(), mid - dir_galley.size().y / 2.0),
            dir_galley,
            brand::muted(),
        );
    }
    painter.galley(
        pos2(rect.left() + dir_w, mid - name_galley.size().y / 2.0),
        name_galley,
        brand::text(),
    );
}

fn show_body(ui: &mut Ui, area: Rect, id: egui::Id, loaded: &Loaded) {
    match loaded {
        Loaded::Picture { .. } => {}
        Loaded::Markdown(text) => show_markdown(ui, area, id, text),
        Loaded::Lines { lines, cut } => show_lines(ui, area, id, lines, *cut),
        Loaded::Folder => diff_pane::message(ui, area, None, "A folder has no preview"),
        Loaded::Binary => diff_pane::message(ui, area, None, "No preview for this file"),
        Loaded::Failed(error) => diff_pane::message(ui, area, Some(error), ""),
    }
}

/// Where a picture of `natural` pixels sits in `area`: as large as fits, never past its own size
/// in points, centered.
pub(crate) fn picture_rect(area: Rect, natural: [usize; 2], pixels_per_point: f32) -> Rect {
    let room = area.shrink(PICTURE_PAD);
    let own = vec2(natural[0] as f32, natural[1] as f32) / pixels_per_point.max(0.1);
    let scale = (room.width() / own.x.max(1.0)).min(room.height() / own.y.max(1.0)).clamp(0.0, 1.0);
    Rect::from_center_size(room.center(), own * scale)
}

fn paint_picture(ui: &Ui, area: Rect, texture: &TextureHandle, natural: [usize; 2]) {
    let rect = picture_rect(area, natural, ui.ctx().pixels_per_point());
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole, Color32::WHITE);
    let size = format!("{} \u{d7} {}", natural[0], natural[1]);
    ui.painter().text(
        pos2(area.left() + PICTURE_PAD, area.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        size,
        body(TEXT_TAG),
        brand::faint(),
    );
}

fn show_markdown(ui: &mut Ui, area: Rect, id: egui::Id, text: &str) {
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ScrollArea::vertical().id_salt(id.with("md")).auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 2.0 * PAGE_PAD).clamp(1.0, PAGE_W);
            let left = ((ui.available_width() - width) / 2.0).max(PAGE_PAD);
            ui.add_space(PAGE_PAD);
            ui.horizontal(|ui| {
                ui.add_space(left);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    crate::reader_chat_view::web_markdown(ui, text, false);
                });
            });
            ui.add_space(PAGE_PAD);
        });
    });
}

/// The ink of a diff line: added, removed, a hunk header, or plain.
pub(crate) fn diff_ink(line: &str) -> Color32 {
    if line.starts_with("+++") || line.starts_with("---") {
        brand::soft()
    } else if line.starts_with('+') {
        brand::green()
    } else if line.starts_with('-') {
        brand::red()
    } else if line.starts_with("@@") {
        brand::teal_text()
    } else {
        brand::text()
    }
}

fn show_lines(ui: &mut Ui, area: Rect, id: egui::Id, lines: &[String], cut: bool) {
    let font = mono(LINE_FONT);
    let row_h = ui.fonts_mut(|fonts| fonts.row_height(&font)).ceil() + 2.0;
    let digits = lines.len().max(1).to_string().len();
    let gutter =
        ui.painter().layout_no_wrap("0".repeat(digits), font.clone(), brand::faint()).size().x
            + 2.0 * GUTTER_PAD;
    let rows = lines.len() + usize::from(cut);
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ScrollArea::both().id_salt(id.with("lines")).auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            rows,
            |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for index in range {
                    let Some(line) = lines.get(index) else {
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                        ui.painter().text(
                            pos2(rect.left() + gutter, rect.center().y),
                            Align2::LEFT_CENTER,
                            "Showing the first 1 MB",
                            body(TEXT_TAG),
                            brand::faint(),
                        );
                        continue;
                    };
                    let galley = ui.painter().layout_no_wrap(
                        line.replace('\t', "    "),
                        font.clone(),
                        diff_ink(line),
                    );
                    let width = ui.available_width().max(gutter + galley.size().x);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                    let painter = ui.painter();
                    painter.text(
                        pos2(rect.left() + gutter - GUTTER_PAD, rect.center().y),
                        Align2::RIGHT_CENTER,
                        (index + 1).to_string(),
                        font.clone(),
                        brand::faint(),
                    );
                    let at = pos2(rect.left() + gutter, rect.center().y - galley.size().y / 2.0);
                    painter.galley(at, galley, Color32::PLACEHOLDER);
                }
            },
        );
    });
}

#[cfg(test)]
mod tests;
