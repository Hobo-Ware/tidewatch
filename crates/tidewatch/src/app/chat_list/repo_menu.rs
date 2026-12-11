//! A repo section's `···` button and the menu it opens (New agent here, Add service... and Close
//! with the repo's name and `closes N tabs`), also opened by a right-click on the section head; each
//! acts on its own repo, never on the one on show. Also the footer `+` button's menu with Open
//! repo... and New task....

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Margin, Painter, Rect, RectAlign, Response, Sense,
    Stroke, StrokeKind, pos2, vec2,
};
use stdusk_egui::ui::icons;

use super::{Add, ROW_INSET};
use crate::brand;
use crate::commands::Command;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Glyph, MENU_ROW_H, MENU_ROW_PAD, TEXT_BODY, TEXT_TAG, body, menu_row, paint_caps, paint_glyph,
};

pub(super) const MORE_W: f32 = 26.0;
const MORE_H: f32 = 20.0;
const MORE_RADIUS: u8 = 6;
const MORE_GLYPH: f32 = 14.0;
const MENU_W: f32 = 280.0;
const MENU_MARGIN: i8 = 6;
const ICON_SLOT: f32 = 20.0;
const ICON_PX: f32 = 16.0;
const ROW_GAP: f32 = 10.0;
const ADD_MENU_W: f32 = 220.0;
pub(super) const OPEN_REPO: &str = "Open repo...";
pub(super) const NEW_TASK: &str = "New task...";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    NewAgent,
    AddService,
    Close,
}

/// What the menu says about its repo.
pub(super) struct Repo<'a> {
    pub(super) label: &'a str,
    pub(super) tabs: usize,
    pub(super) can_close: bool,
}

/// Where the `···` buttons and the open menu's rows were drawn, left in egui's memory for the
/// headless tests.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Placed {
    pub(super) buttons: Vec<(usize, Rect)>,
    pub(super) terminals: Vec<(usize, Rect)>,
    pub(super) rows: Vec<(&'static str, Rect)>,
}

pub(super) fn placed_id() -> Id {
    Id::new("repo-section-menu-placed")
}

pub(super) fn forget_placed(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<Placed>(placed_id()));
}

fn note_placed(ctx: &egui::Context, add: impl FnOnce(&mut Placed)) {
    ctx.data_mut(|data| add(data.get_temp_mut_or_default::<Placed>(placed_id())));
}

pub(super) fn note_terminal(ctx: &egui::Context, group: usize, rect: Rect) {
    note_placed(ctx, |placed| placed.terminals.push((group, rect)));
}

pub(super) fn menu_id(group: usize) -> Id {
    Id::new(("repo-section-menu", group))
}

pub(super) fn tabs_text(count: usize) -> String {
    crate::review::plural(count, "tab")
}

/// `TIDEWATCH_DEV_REPO_MENU` set to a repo's name keeps its section menu open, for captures.
pub(super) fn dev_open(label: &str) -> bool {
    static OPEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    OPEN.get_or_init(|| std::env::var("TIDEWATCH_DEV_REPO_MENU").ok())
        .as_deref()
        .is_some_and(|want| want == label)
}

/// The `···` button's place at the right end of a section head.
pub(super) fn more_rect(head: Rect) -> Rect {
    Rect::from_center_size(
        pos2(head.right() - ROW_INSET - MORE_W / 2.0, head.center().y),
        vec2(MORE_W, MORE_H),
    )
}

pub(super) fn more_button(ui: &egui::Ui, group: usize, rect: Rect, open: bool) -> Response {
    let response = ui.interact(rect, Id::new(("repo-section-more", group)), Sense::click());
    let (fill, line, ink) = match (open, response.hovered()) {
        (true, _) => (Color32::TRANSPARENT, brand::teal(), brand::teal_text()),
        (false, true) => (brand::item(), brand::faint(), brand::soft()),
        (false, false) => (Color32::TRANSPARENT, brand::item_line(), brand::muted()),
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(MORE_RADIUS),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    paint_glyph(painter, rect.center(), MORE_GLYPH, Glyph::More, ink);
    note_placed(ui.ctx(), |placed| placed.buttons.push((group, rect)));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn menu_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::card_line()))
        .corner_radius(12)
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
        .inner_margin(Margin::same(MENU_MARGIN))
}

/// The section's menu under its head; `open` opens, toggles or keeps it as asked.
pub(super) fn menu(
    ui: &egui::Ui,
    group: usize,
    anchor: Rect,
    open: Option<egui::SetOpenCommand>,
    repo: &Repo,
) -> Option<Pick> {
    let mut pick = None;
    let mut rows = Vec::new();
    egui::Popup::new(menu_id(group), ui.ctx().clone(), anchor, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .open_memory(open)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[RectAlign::TOP_START])
        .gap(4.0)
        .frame(menu_frame())
        .show(|ui| {
            ui.set_width(MENU_W - f32::from(MENU_MARGIN) * 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let close_note = format!("closes {}", tabs_text(repo.tabs));
            let items = [
                (
                    "New agent here",
                    icons::PLUS,
                    "New agent here".to_owned(),
                    "",
                    true,
                    Pick::NewAgent,
                ),
                (
                    "Add service",
                    icons::PLAY,
                    "Add service...".to_owned(),
                    "",
                    true,
                    Pick::AddService,
                ),
                (
                    "Close",
                    icons::X,
                    format!("Close {}", repo.label),
                    close_note.as_str(),
                    repo.can_close,
                    Pick::Close,
                ),
            ];
            for (name, icon, label, note, enabled, target) in items {
                let (rect, row) = menu_row(ui, MENU_ROW_H, false, enabled);
                rows.push((name, rect));
                paint_item(
                    ui.painter(),
                    rect,
                    (icon, &label),
                    if enabled { note } else { "" },
                    enabled,
                );
                if row.clicked() {
                    pick = Some(target);
                }
            }
            if pick.is_some() {
                ui.close();
            }
        });
    if !rows.is_empty() {
        note_placed(ui.ctx(), |placed| placed.rows = rows);
    }
    pick
}

fn paint_item(
    painter: &Painter,
    rect: Rect,
    (icon, label): (&str, &str),
    note: &str,
    enabled: bool,
) {
    let mid = rect.center().y;
    let fade = if enabled { 1.0 } else { 0.4 };
    let slot = pos2(rect.left() + MENU_ROW_PAD + ICON_SLOT / 2.0, mid);
    painter.text(
        slot,
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(ICON_PX),
        brand::soft().gamma_multiply(fade),
    );
    let mut right = rect.right() - MENU_ROW_PAD;
    if !note.is_empty() {
        let galley = painter.layout_no_wrap(note.to_owned(), body(TEXT_TAG), brand::faint());
        painter.galley(
            pos2(right - galley.size().x, mid - galley.size().y / 2.0),
            galley.clone(),
            brand::faint(),
        );
        right -= galley.size().x + ROW_GAP;
    }
    let left = slot.x + ICON_SLOT / 2.0 + ROW_GAP;
    let ink = brand::text().gamma_multiply(fade);
    let text = ellipsized(painter, label, body(TEXT_BODY), ink, right - left);
    painter.galley(pos2(left, mid - text.size().y / 2.0), text, ink);
}

fn add_menu_id() -> Id {
    Id::new("chat-list-add-menu")
}

/// `TIDEWATCH_DEV_ADD_MENU=1` keeps the footer's `+` menu open, for captures.
fn dev_add_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| std::env::var_os("TIDEWATCH_DEV_ADD_MENU").is_some())
}

/// The footer `+` button's menu, opened over it: Open repo... with its chord, and New task....
pub(super) fn add_menu(ui: &egui::Ui, plus: &Response) -> Option<Add> {
    let open = if dev_add_open() {
        Some(egui::SetOpenCommand::Bool(true))
    } else if plus.clicked() {
        Some(egui::SetOpenCommand::Toggle)
    } else {
        None
    };
    let mut pick = None;
    let mut rows = Vec::new();
    egui::Popup::new(add_menu_id(), ui.ctx().clone(), plus.rect, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .open_memory(open)
        .align(RectAlign::TOP_END)
        .align_alternatives(&[RectAlign::BOTTOM_END])
        .gap(6.0)
        .frame(menu_frame())
        .show(|ui| {
            ui.set_width(ADD_MENU_W - f32::from(MENU_MARGIN) * 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let keys = Command::OpenRepo.keys();
            let items = [
                (OPEN_REPO, icons::FOLDER, Some(keys.as_str()), Add::Repo),
                (NEW_TASK, icons::PLUS, None, Add::Task),
            ];
            for (label, icon, caps, target) in items {
                let (rect, row) = menu_row(ui, MENU_ROW_H, false, true);
                rows.push((label, rect));
                let painter = ui.painter();
                let mid = rect.center().y;
                let slot = pos2(rect.left() + MENU_ROW_PAD + ICON_SLOT / 2.0, mid);
                painter.text(
                    slot,
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(ICON_PX),
                    brand::soft(),
                );
                let right = caps.map_or(rect.right() - MENU_ROW_PAD, |keys| {
                    paint_caps(painter, rect.right() - MENU_ROW_PAD, mid, keys)
                });
                let left = slot.x + ICON_SLOT / 2.0 + ROW_GAP;
                let text = ellipsized(
                    painter,
                    label,
                    body(TEXT_BODY),
                    brand::text(),
                    right - ROW_GAP - left,
                );
                painter.galley(pos2(left, mid - text.size().y / 2.0), text, brand::text());
                if row.clicked() {
                    pick = Some(target);
                }
            }
            if pick.is_some() {
                ui.close();
            }
        });
    if !rows.is_empty() {
        note_placed(ui.ctx(), |placed| placed.rows = rows);
    }
    pick
}
