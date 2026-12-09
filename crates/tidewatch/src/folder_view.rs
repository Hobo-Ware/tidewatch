//! What a folder tab's panel draws that a repo tab's does not: the repo picker chip in the card
//! header (a dropdown in the look of the History scope switch, each repo with its branch), and, for
//! a folder with no git repo, the plain folder view: its path, one line saying so, and the files
//! changed in the last hour.

use std::path::{Path, PathBuf};

use egui::{Align2, CornerRadius, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use tidewatch_core::folder_repos::{self, FolderRepo, MAX_RECENT, Scan};
use tidewatch_core::paths::home_dir;

use crate::brand;
use crate::changes_view::{self, ROW_H};
use crate::history_pane::CARD_PAD;
use crate::screen_kit::{Size, TEXT_SECONDARY, TEXT_TAG, body, mono, quiet_button};
use crate::search_bar::{self, CHIP_HEIGHT};
use crate::selectable;
use crate::task_files::{self, FileRow};
use crate::task_undo;

pub(crate) const NO_REPO: &str = "No git repo in this folder";
pub(crate) const NOTHING_RECENT: &str = "Nothing changed in the last hour";
const MENU_W: f32 = 300.0;
const MENU_MAX_H: f32 = 320.0;
const MENU_ROW_H: f32 = 28.0;
const LABEL_CHARS: [usize; 3] = [24, 14, 8];
const CHIP_GAP: f32 = 10.0;
const SIDE_PAD: f32 = 8.0;
const ROW_PAD: f32 = 10.0;
const AGE_W: f32 = 64.0;
const INTRO_H: f32 = 64.0;

/// The repos of the folder and the one the panel reads.
pub(crate) struct Head<'a> {
    pub(crate) repos: &'a [FolderRepo],
    pub(crate) picked: &'a Path,
    /// Keeps the list open, for `TIDEWATCH_DEV_FOLDER_PICKER=1` captures.
    pub(crate) open: bool,
}

pub(crate) fn short_name(name: &str, chars: usize) -> String {
    if name.chars().count() <= chars {
        return name.to_owned();
    }
    let kept: String = name.chars().take(chars.saturating_sub(3)).collect();
    format!("{kept}...")
}

pub(crate) fn age_text(secs: i64) -> String {
    match secs {
        ..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", secs / 60),
        _ => format!("{}h ago", secs / 3600),
    }
}

fn picked_label(head: &Head<'_>) -> String {
    head.repos
        .iter()
        .find(|repo| repo.root == head.picked)
        .map(|repo| repo.name.clone())
        .or_else(|| head.picked.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn fitted_label(ui: &Ui, name: &str, room: f32) -> String {
    let labels: Vec<String> = LABEL_CHARS.iter().map(|chars| short_name(name, *chars)).collect();
    labels
        .iter()
        .find(|label| search_bar::chip_width(ui, label) <= room)
        .or(labels.last())
        .cloned()
        .unwrap_or_default()
}

/// Draws the picker chip with its left edge at `left` and returns its right edge and the root the
/// owner chose in the list.
pub(crate) fn picker(
    ui: &mut Ui,
    (left, right): (f32, f32),
    center_y: f32,
    head: &Head<'_>,
) -> (f32, Option<PathBuf>) {
    let label = fitted_label(ui, &picked_label(head), (right - left - 80.0).max(0.0));
    let width = search_bar::chip_width(ui, &label);
    let chip =
        Rect::from_min_size(pos2(left, center_y - CHIP_HEIGHT / 2.0), vec2(width, CHIP_HEIGHT));
    let response = ui
        .interact(chip, ui.id().with("folder-repo-picker"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if head.open {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&response));
    }
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    search_bar::paint_chip(ui, chip, &label, response.hovered() || open);
    let mut chosen = None;
    egui::Popup::menu(&response).show(|ui| {
        ui.set_width(MENU_W);
        ScrollArea::vertical().max_height(MENU_MAX_H).show(ui, |ui| {
            for repo in head.repos {
                if repo_row(ui, repo, repo.root == head.picked) {
                    chosen = Some(repo.root.clone());
                }
            }
        });
    });
    (chip.right() + CHIP_GAP, chosen)
}

fn repo_row(ui: &mut Ui, repo: &FolderRepo, picked: bool) -> bool {
    let (slot, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW_H), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(slot);
    if response.hovered() {
        painter.rect_filled(slot, CornerRadius::same(6), brand::item());
    }
    let branch = repo.branch.as_deref().unwrap_or("detached HEAD");
    let branch = painter.layout_no_wrap(short_name(branch, 28), mono(TEXT_TAG), brand::muted());
    let branch_w = branch.size().x;
    painter.galley(
        pos2(slot.right() - ROW_PAD - branch_w, slot.center().y - branch.size().y / 2.0),
        branch,
        brand::muted(),
    );
    let ink = if picked { brand::teal_text() } else { brand::text() };
    let room = (slot.width() - ROW_PAD * 2.0 - branch_w - 12.0).max(0.0);
    let name =
        crate::reader_view::ellipsized(&painter, &repo.name, body(TEXT_SECONDARY), ink, room);
    painter.galley(pos2(slot.left() + ROW_PAD, slot.center().y - name.size().y / 2.0), name, ink);
    response.clicked()
}

pub(crate) fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// The folder's path with the home folder as `~`.
pub(crate) fn folder_title(folder: &Path) -> String {
    folder_repos::tilde(folder, home_dir().as_deref())
}

/// The plain folder view under the header.
pub(crate) fn show(ui: &mut Ui, rect: Rect, scan: &Scan, now_ms: i64) {
    let left = rect.left() + CARD_PAD;
    selectable::text(
        ui,
        pos2(left, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        &folder_title(&scan.folder),
        mono(TEXT_SECONDARY),
        brand::text(),
    );
    selectable::text(
        ui,
        pos2(left, rect.top() + 44.0),
        Align2::LEFT_CENTER,
        NO_REPO,
        body(TEXT_SECONDARY),
        brand::muted(),
    );
    let list = Rect::from_min_max(pos2(rect.left(), rect.top() + INTRO_H), rect.max);
    ui.painter().hline(list.x_range(), list.top(), egui::Stroke::new(1.0, brand::card_line()));
    let (header, body_area) = {
        let head = Rect::from_min_size(list.min, vec2(list.width(), ROW_H));
        (head, Rect::from_min_max(pos2(list.left(), head.bottom()), list.max))
    };
    section_row(ui, header, scan.recent.len());
    if scan.recent.is_empty() {
        selectable::text(
            ui,
            pos2(body_area.center().x, body_area.top() + 40.0),
            Align2::CENTER_CENTER,
            NOTHING_RECENT,
            body(TEXT_SECONDARY),
            brand::faint(),
        );
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().id_salt("folder-recent").max_rect(body_area));
    child.set_clip_rect(body_area.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        &mut child,
        ROW_H,
        scan.recent.len(),
        |ui, span| {
            for file in &scan.recent[span] {
                file_row(ui, &file.path, (now_ms - file.modified_ms) / 1000);
            }
        },
    );
}

fn section_row(ui: &Ui, slot: Rect, count: usize) {
    let left = slot.left() + SIDE_PAD + ROW_PAD;
    let title = ui.painter().layout_no_wrap(
        "Changed in the last hour".to_owned(),
        body(12.0),
        brand::soft(),
    );
    let width = title.size().x;
    selectable::galley(
        ui,
        pos2(left, slot.center().y - title.size().y / 2.0),
        title,
        brand::soft(),
    );
    let shown = if count >= MAX_RECENT { format!("{MAX_RECENT}+") } else { count.to_string() };
    selectable::text(
        ui,
        pos2(left + width + 6.0, slot.center().y),
        Align2::LEFT_CENTER,
        &shown,
        mono(TEXT_TAG),
        brand::faint(),
    );
}

fn file_row(ui: &mut Ui, path: &str, age_secs: i64) {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let painter = ui.painter_at(slot);
    let rect = slot.shrink2(vec2(SIDE_PAD, 1.0));
    let right = rect.right() - ROW_PAD;
    painter.text(
        pos2(right, rect.center().y),
        Align2::RIGHT_CENTER,
        age_text(age_secs),
        mono(12.0),
        brand::faint(),
    );
    changes_view::paint_name(
        ui,
        &painter,
        path,
        (rect.left() + ROW_PAD, right - AGE_W - 8.0),
        (rect.center().y, brand::text()),
    );
}

const FILE_ROW_H: f32 = 44.0;
const PLATE_W: f32 = 36.0;
const PLATE_H: f32 = 28.0;
const FOOTER_PAD: f32 = 14.0;
pub(crate) const FILES_HEAD: &str = "MADE OR CHANGED BY THE AGENT";
pub(crate) const NO_FILES: &str = "Nothing yet. Files the agent makes or changes show up here.";
pub(crate) const UNDO_LABEL: &str = "Undo last change";

/// What the Files pane of a task folder draws.
pub(crate) struct FilesIn<'a> {
    pub(crate) rows: &'a [FileRow],
    pub(crate) undo: &'a task_undo::View,
}

#[derive(Default)]
pub(crate) struct FilesOut {
    pub(crate) open: Option<PathBuf>,
    pub(crate) undo: bool,
}

/// The Files pane of a task folder under the header: the files the agent made or changed, each
/// opening in Preview, and Undo last change under them.
pub(crate) fn show_files(ui: &mut Ui, rect: Rect, files: &FilesIn<'_>, now_ms: i64) -> FilesOut {
    let mut out = FilesOut::default();
    let left = rect.left() + CARD_PAD;
    selectable::text(
        ui,
        pos2(left, rect.top() + 24.0),
        Align2::LEFT_CENTER,
        FILES_HEAD,
        body(TEXT_TAG),
        brand::faint(),
    );
    let footer_top = footer(ui, rect, files, &mut out);
    let list =
        Rect::from_min_max(pos2(rect.left(), rect.top() + 42.0), pos2(rect.right(), footer_top));
    if files.rows.is_empty() {
        selectable::text(
            ui,
            pos2(list.center().x, list.top() + 40.0),
            Align2::CENTER_CENTER,
            NO_FILES,
            body(TEXT_SECONDARY),
            brand::faint(),
        );
        return out;
    }
    let mut child = ui.new_child(UiBuilder::new().id_salt("task-files").max_rect(list));
    child.set_clip_rect(list.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        &mut child,
        FILE_ROW_H,
        files.rows.len(),
        |ui, span| {
            for row in &files.rows[span] {
                if file_card(ui, row, now_ms) {
                    out.open = Some(row.path.clone());
                }
            }
        },
    );
    out
}

/// Draws Undo last change and what the last undo did at the bottom of `rect`; returns the top of
/// that block.
fn footer(ui: &mut Ui, rect: Rect, files: &FilesIn<'_>, out: &mut FilesOut) -> f32 {
    let width = rect.width() - 2.0 * CARD_PAD;
    let painter = ui.painter().clone();
    let said = files
        .undo
        .said
        .as_ref()
        .map(|text| painter.layout(text.clone(), body(TEXT_SECONDARY), brand::soft(), width));
    let button_h = Size::Compact.height();
    let said_h = said.as_ref().map_or(0.0, |galley| galley.size().y + 8.0);
    let height = FOOTER_PAD * 2.0 + button_h + said_h;
    let top = rect.bottom() - height;
    painter.hline(rect.x_range(), top, egui::Stroke::new(1.0, brand::card_line()));
    let button =
        Rect::from_min_size(pos2(rect.left() + CARD_PAD, top + FOOTER_PAD), vec2(width, button_h));
    let mut inner = ui.new_child(
        UiBuilder::new()
            .id_salt("task-undo")
            .max_rect(button)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let enabled = files.undo.refusal.is_none();
    let response = quiet_button(&mut inner, UNDO_LABEL, enabled, Size::Compact);
    let response = match files.undo.refusal {
        Some(why) => response.on_disabled_hover_text(why.text()),
        None => response.on_hover_text(
            "Puts the files back as they were before the agent's last turn. Nothing is deleted.",
        ),
    };
    out.undo = response.clicked();
    if let Some(galley) = said {
        ui.painter().galley(pos2(left_of(rect), button.bottom() + 8.0), galley, brand::soft());
    }
    top
}

fn left_of(rect: Rect) -> f32 {
    rect.left() + CARD_PAD
}

/// One file: a plate with its kind, its name and when it was written, and Open at the end. A click
/// anywhere on the row opens it; true when it was clicked.
fn file_card(ui: &mut Ui, row: &FileRow, now_ms: i64) -> bool {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), FILE_ROW_H), Sense::hover());
    let response = ui
        .interact(slot, ui.id().with(("task-file", &row.path)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(row.path.display().to_string());
    let painter = ui.painter_at(slot);
    let card = slot.shrink2(vec2(SIDE_PAD, 2.0));
    if response.hovered() {
        painter.rect_filled(card, CornerRadius::same(8), brand::item());
    }
    let plate = Rect::from_min_size(
        pos2(card.left() + ROW_PAD, card.center().y - PLATE_H / 2.0),
        vec2(PLATE_W, PLATE_H),
    );
    painter.rect(
        plate,
        CornerRadius::same(4),
        brand::item(),
        egui::Stroke::new(1.0, brand::card_line()),
        egui::StrokeKind::Inside,
    );
    painter.text(
        plate.center(),
        Align2::CENTER_CENTER,
        task_files::kind_of(&row.name),
        mono(TEXT_TAG),
        brand::soft(),
    );
    let open = painter.layout_no_wrap("Open".to_owned(), body(TEXT_SECONDARY), brand::teal_text());
    let open_at =
        pos2(card.right() - ROW_PAD - open.size().x, card.center().y - open.size().y / 2.0);
    painter.galley(open_at, open, brand::teal_text());
    let text_left = plate.right() + 10.0;
    let text_right = open_at.x - 10.0;
    let name = crate::reader_view::ellipsized(
        &painter,
        &row.name,
        body(13.0),
        brand::text(),
        (text_right - text_left).max(0.0),
    );
    painter.galley(pos2(text_left, card.center().y - 15.0), name, brand::text());
    let when = row.modified_ms.map_or_else(
        || "Written by the agent".to_owned(),
        |ms| format!("Written {}", age_text((now_ms - ms) / 1000)),
    );
    painter.text(
        pos2(text_left, card.center().y + 9.0),
        Align2::LEFT_CENTER,
        when,
        body(TEXT_TAG),
        brand::faint(),
    );
    response.clicked()
}

#[cfg(test)]
mod tests;
