//! The History pane: a header with the branch, how far it is ahead of the default branch and the
//! Progress | Changes | History switch, then the side the tab shows: the Changes list, or the
//! commit search over Kelp's commit graph. Side by side it is a raised card.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use std::f32::consts::FRAC_PI_2;

use egui::text::LayoutJob;
use egui::{
    CornerRadius, Mesh, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use kelp_core::history::History;
use kelp_ui::avatars::AvatarStore;
use kelp_ui::graph::Marks;
use kelp_ui::graph::{
    GraphAction, GraphColumns, GraphInput, GraphStyle, Highlight, MenuFor, Preview, Selection, Wip,
};
use stdusk_egui::widgets::{menu_item, style_menu};
use tidewatch_core::avatar::Avatar;
use tidewatch_core::folder_repos::Scan;
use tidewatch_core::history::BaseCompare;

use crate::agent_avatar;
use crate::brand;
use crate::commit_files::{self, Spot};
use crate::folder_view;
use crate::icons::Icon;
use crate::light::{self, Lift};
use crate::pane_tabs::{self, PaneTab, Pick, Room};
use crate::progress_view::{self, Side, TabState};
use crate::screen_kit::TEXT_SECONDARY;
use crate::screen_kit::mono;
use crate::screen_kit::{Size, body, heading, icon_button};
use crate::screen_kit::{TagFill, paint_tag, tag_width};
use crate::search_bar;
use crate::selectable;
use crate::tab_view::TabView;
use crate::waiting_notes::Waiting;
use crate::{changes_view, layout, segmented};

pub(crate) const CARD_PAD: f32 = 18.0;
pub(crate) const CARD_RADIUS: u8 = 12;
const BODY_PAD_X: f32 = 8.0;
const BODY_PAD_Y: f32 = 6.0;
const PILL_GAP: f32 = 10.0;
const SWITCH_GAP: f32 = 8.0;
const DOT_R: f32 = 3.0;
const FACE: f32 = 24.0;
const FACE_GAP: f32 = 8.0;
const CORNER_STEPS: u32 = 8;
const MATCH_FILL: f32 = 0.25;

/// A tab's ledger for the card: the panel's input and the tab's memory of its two choices.
pub(crate) struct Face<'a> {
    pub(crate) tab: u64,
    pub(crate) avatar: &'a Arc<Avatar>,
}

pub(crate) struct Panel<'a> {
    pub(crate) agent: &'a str,
    pub(crate) progress: Option<progress_view::Input<'a>>,
    pub(crate) state: &'a mut TabState,
    pub(crate) face: Option<Face<'a>>,
    pub(crate) folder: Option<folder_view::Head<'a>>,
    /// A task folder outside git: its Changes side is the Files list with Undo last change.
    pub(crate) task: Option<folder_view::FilesIn<'a>>,
    /// The chat-first window's right pane: the header is the row of pane tabs.
    pub(crate) pane: Option<PaneIn>,
}

#[derive(Clone, Copy)]
pub(crate) struct PaneIn {
    pub(crate) file_open: bool,
    pub(crate) previewing: bool,
    /// The tab runs an agent, so Plan is a tab even before its first report.
    pub(crate) agent: bool,
}

/// The button that folds the pane to its strip, at the right end of the tab row. Returns whether
/// it was clicked and where the tabs must end.
fn fold_button(ui: &mut Ui, header: Rect) -> (bool, f32) {
    let side = Size::Compact.height();
    let rect = Rect::from_center_size(
        pos2(header.right() - 8.0 - side / 2.0, header.center().y),
        vec2(side, side),
    );
    let tip = format!("Fold this panel ({})", crate::commands::Command::FoldPanel.keys());
    let clicked = ui
        .scope_builder(UiBuilder::new().id_salt("fold-pane").max_rect(rect), |ui| {
            icon_button(ui, Icon::FoldRight, &tip, Size::Compact).clicked()
        })
        .inner;
    (clicked, rect.left() - 4.0)
}

#[derive(Default)]
pub(crate) struct Out {
    pub(crate) graph: Option<GraphAction>,
    pub(crate) progress: Option<progress_view::Action>,
    pub(crate) repo: Option<PathBuf>,
    pub(crate) pick: Option<Pick>,
    /// What the window draws itself under the pane tabs, and where.
    pub(crate) room: Option<(Room, Rect)>,
    pub(crate) files: folder_view::FilesOut,
    /// The fold button at the right end of the pane tabs was clicked.
    pub(crate) fold: bool,
}

/// The pane is a card in both layouts. `side` is the layout where a click on a commit opens its
/// files under the row and a file's diff takes the terminal's place. `agent` is the id the tab's
/// agent signs replies with, `""` without one. The header offers Progress (with a ledger) |
/// Changes | History and the card shows the side the tab chose.
pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    view: &mut TabView,
    avatars: &mut AvatarStore,
    side: bool,
    panel: Panel<'_>,
) -> Out {
    let Panel { agent, progress, state, face, folder, pane, .. } = panel;
    paint_card(ui, rect);
    let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + layout::CHROME_H));
    let first = progress.as_ref().map_or(Side::Progress, |input| input.first);
    let planned = progress.is_some() || pane.is_some_and(|pane| pane.agent);
    let shown = progress_view::side_shown(state.chosen, planned, first);
    state.shown = Some(shown);
    let attention = progress.as_ref().and_then(progress_view::Input::attention);
    let alerts = progress.as_ref().and_then(|input| input.link_alerts);
    let dot = shown != Side::Progress && (state.unseen(attention) || state.unseen_links(alerts));
    let mut pick = None;
    let mut repo = None;
    let mut fold = false;
    if let Some(PaneIn { file_open, previewing, agent }) = pane {
        let facts = pane_tabs::Facts { file_open, previewing, chosen: state.pane, side: shown };
        let tab = pane_tabs::shown(facts);
        let row = TabRow {
            tabs: pane_tabs::tabs(agent || progress.is_some(), previewing),
            shown: tab,
            dot,
            file_open,
            changes: view.changes().len(),
            files: false,
        };
        let right = foldable(ui, header, agent, &mut fold);
        pick = pane_tab_row(ui, header, right, &row);
        let room = match tab {
            PaneTab::Preview => Some(Room::Preview),
            PaneTab::Changes | PaneTab::History if file_open => Some(Room::File),
            PaneTab::Plan | PaneTab::Changes | PaneTab::History => None,
        };
        if let Some(room) = room {
            state.shown = None;
            let below = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
            return Out { pick, room: Some((room, below)), fold, ..Out::default() };
        }
    } else {
        let loaded = view.loaded.as_ref();
        let info = Header {
            title: branch_title(loaded.and_then(|l| l.branch.as_deref())),
            badge: view.changes().len(),
            base: loaded.and_then(|l| l.base.as_ref()),
            picker: folder.as_ref(),
            sides: progress_view::sides(progress.is_some()),
        };
        let chosen = show_card_header(ui, header, &info, (shown, dot), face.as_ref());
        if let Some(chose) = chosen.side {
            state.chosen = Some(chose);
        }
        repo = chosen.repo;
    }
    let below = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
    match (shown, progress.as_ref()) {
        (Side::Progress, Some(input)) => {
            let panel = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
            let progress = progress_view::show(ui, panel, input, state);
            return Out { progress, repo, pick, fold, ..Out::default() };
        }
        (Side::Progress, None) => {
            progress_view::show_empty(ui, below);
            return Out { repo, pick, fold, ..Out::default() };
        }
        (Side::Changes, _) => {
            changes_view::show(ui, below, view, side);
            return Out { repo, pick, fold, ..Out::default() };
        }
        _ => {}
    }
    let toolbar = Rect::from_min_size(below.min, vec2(below.width(), search_bar::HEIGHT));
    search_bar::show(ui, toolbar, view);
    let body = Rect::from_min_max(pos2(rect.left(), toolbar.bottom()), rect.max)
        .shrink2(vec2(BODY_PAD_X, BODY_PAD_Y));
    let waiting = Waiting::of(&view.notes, agent);
    let mut action = None;
    ui.scope_builder(UiBuilder::new().id_salt("history-graph").max_rect(body), |ui| {
        ui.set_clip_rect(body.intersect(ui.clip_rect()));
        action = show_graph(ui, view, avatars, side, &waiting);
        if side && let Some(spot) = card_spot(view) {
            commit_files::show(ui, view, spot, &waiting);
        }
    });
    Out { graph: action, repo, pick, fold, ..Out::default() }
}

/// Draws the fold button on an agent's tab, which is where the choice is kept, and returns where
/// the tabs must end.
fn foldable(ui: &mut Ui, header: Rect, agent: bool, fold: &mut bool) -> f32 {
    if !agent {
        return header.right() - CARD_PAD / 2.0;
    }
    let (clicked, right) = fold_button(ui, header);
    *fold = clicked;
    right
}

/// The right pane's tabs: which there are, which shows, the Plan dot and the Changes count.
struct TabRow {
    tabs: &'static [PaneTab],
    shown: PaneTab,
    dot: bool,
    /// A file's diff is open: a click on its lit tab closes it.
    file_open: bool,
    changes: usize,
    /// The Changes tab is the Files list of a task folder.
    files: bool,
}

const TAB_PAD_X: f32 = 10.0;
const TAB_GAP: f32 = 2.0;
const TAB_H: f32 = 28.0;
const TAB_FONT: f32 = 13.5;
const CLOSE_GLYPH: &str = "\u{00d7}";
const CLOSE_PX: f32 = 16.0;
const CLOSE_W: f32 = 18.0;

/// Draws the row of pane tabs from the left of `header` up to `right`; what a click asked for.
/// Preview carries a close button: the tab is there only while something is previewed.
fn pane_tab_row(ui: &mut Ui, header: Rect, right: f32, row: &TabRow) -> Option<Pick> {
    let painter = ui.painter().clone();
    painter.hline(header.x_range(), header.bottom(), Stroke::new(1.0, brand::card_line()));
    let mut x = header.left() + CARD_PAD - TAB_PAD_X;
    let mut clicked = None;
    for &tab in row.tabs {
        let on = tab == row.shown;
        let closable = tab == PaneTab::Preview;
        let font = if on { heading(TAB_FONT) } else { body(TAB_FONT) };
        let text = match tab {
            PaneTab::Changes if row.files => format!("Files {}", row.changes),
            PaneTab::Changes if row.changes > 0 => format!("{} {}", tab.label(), row.changes),
            _ => tab.label().to_owned(),
        };
        let label = painter.layout_no_wrap(text, font, brand::text());
        let close_w = if closable { CLOSE_W } else { 0.0 };
        let width = label.size().x + close_w + 2.0 * TAB_PAD_X;
        let rect =
            Rect::from_min_size(pos2(x, header.center().y - TAB_H / 2.0), vec2(width, TAB_H));
        if rect.right() > right {
            break;
        }
        let response = ui.interact(rect, ui.id().with(("pane-tab", tab)), Sense::click());
        if on {
            painter.rect_filled(rect, 6.0, brand::segment_on());
        } else if response.hovered() {
            painter.rect_filled(rect, 6.0, brand::item());
        }
        let ink = if on || response.hovered() { brand::text() } else { brand::soft() };
        let text_y = rect.center().y - label.size().y / 2.0;
        painter.galley(pos2(rect.left() + TAB_PAD_X, text_y), label, ink);
        if tab == PaneTab::Plan && row.dot {
            painter.circle_filled(rect.right_top() + vec2(-4.0, 6.0), DOT_R, brand::needs());
        }
        let closed = closable && close_button(ui, rect);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if closed {
            clicked = Some(Pick::ClosePreview);
        } else if response.clicked() && (!on || row.file_open) {
            clicked = Some(pane_tabs::pick(tab));
        }
        x = rect.right() + TAB_GAP;
    }
    clicked
}

/// The close button at the right end of a pane tab; true when it was clicked.
fn close_button(ui: &mut Ui, tab: Rect) -> bool {
    let rect = Rect::from_center_size(
        pos2(tab.right() - TAB_PAD_X / 2.0 - CLOSE_W / 2.0, tab.center().y),
        vec2(CLOSE_W, CLOSE_W),
    );
    let response = ui
        .interact(rect, ui.id().with("pane-tab-close"), Sense::click())
        .on_hover_text("Close the preview");
    if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, brand::item());
    }
    let ink = if response.hovered() { brand::text() } else { brand::muted() };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        CLOSE_GLYPH,
        egui::FontId::proportional(CLOSE_PX),
        ink,
    );
    response.clicked()
}

/// The panel of a folder tab that holds no git repo: the same card and header, with the folder's
/// name for a title and the folder view for Changes.
pub(crate) fn show_folder(
    ui: &mut Ui,
    rect: Rect,
    scan: &Scan,
    now_ms: i64,
    panel: Panel<'_>,
) -> Out {
    let Panel { progress, state, face, task, pane, .. } = panel;
    paint_card(ui, rect);
    let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + layout::CHROME_H));
    let first = progress.as_ref().map_or(Side::Progress, |input| input.first);
    let planned = progress.is_some() || pane.is_some_and(|pane| pane.agent);
    let shown = progress_view::folder_side_shown(state.chosen, planned, first);
    state.shown = Some(shown);
    let attention = progress.as_ref().and_then(progress_view::Input::attention);
    let alerts = progress.as_ref().and_then(|input| input.link_alerts);
    let dot = shown != Side::Progress && (state.unseen(attention) || state.unseen_links(alerts));
    if let (Some(task), Some(pane)) = (&task, pane) {
        let facts = pane_tabs::Facts {
            file_open: false,
            previewing: pane.previewing,
            chosen: state.pane,
            side: shown,
        };
        let tab = pane_tabs::shown(facts);
        let row = TabRow {
            tabs: pane_tabs::folder_tabs(pane.previewing),
            shown: tab,
            dot,
            file_open: false,
            changes: task.rows.len(),
            files: true,
        };
        let mut fold = false;
        let right = foldable(ui, header, pane.agent, &mut fold);
        let pick = pane_tab_row(ui, header, right, &row);
        let below = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
        return match (tab, progress.as_ref()) {
            (PaneTab::Preview, _) => {
                state.shown = None;
                Out { pick, room: Some((Room::Preview, below)), fold, ..Out::default() }
            }
            (PaneTab::Plan, Some(input)) => {
                let progress = progress_view::show(ui, below, input, state);
                Out { progress, pick, fold, ..Out::default() }
            }
            (PaneTab::Plan, None) => {
                progress_view::show_empty(ui, below);
                Out { pick, fold, ..Out::default() }
            }
            (PaneTab::Changes | PaneTab::History, _) => {
                let files = folder_view::show_files(ui, below, task, now_ms);
                Out { pick, files, fold, ..Out::default() }
            }
        };
    }
    let title = folder_view::folder_name(&scan.folder);
    let info = Header {
        title: &title,
        badge: scan.recent.len(),
        base: None,
        picker: None,
        sides: progress_view::folder_sides(progress.is_some()),
    };
    if let Some(chose) = show_card_header(ui, header, &info, (shown, dot), face.as_ref()).side {
        state.chosen = Some(chose);
    }
    if let (Side::Progress, Some(input)) = (shown, progress.as_ref()) {
        let panel = Rect::from_min_max(pos2(rect.left(), header.bottom() + 1.0), rect.max);
        let progress = progress_view::show(ui, panel, input, state);
        return Out { progress, ..Out::default() };
    }
    let below = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
    if let Some(task) = &task {
        let files = folder_view::show_files(ui, below, task, now_ms);
        return Out { files, ..Out::default() };
    }
    folder_view::show(ui, below, scan, now_ms);
    Out::default()
}

/// The raised surface of the side layout.
pub(crate) fn paint_card(ui: &Ui, rect: Rect) {
    light::raised(ui.painter(), rect, CARD_RADIUS, (brand::card(), brand::card_line()), Lift::Card);
}

/// Gives the card's bottom corners back to the ground where the square diff body overlapped them.
pub(crate) fn round_bottom(ui: &Ui, card: Rect) {
    let radius = f32::from(CARD_RADIUS);
    let painter = ui.painter();
    for left_side in [true, false] {
        let sign = if left_side { 1.0 } else { -1.0 };
        let corner = pos2(if left_side { card.left() } else { card.right() }, card.bottom());
        let center = pos2(corner.x + sign * radius, corner.y - radius);
        let mut mesh = Mesh::default();
        mesh.colored_vertex(corner, brand::ground());
        for step in 0..=CORNER_STEPS {
            let angle = FRAC_PI_2 * step as f32 / CORNER_STEPS as f32;
            let at = center + vec2(-sign * radius * angle.cos(), radius * angle.sin());
            mesh.colored_vertex(at, brand::ground());
        }
        for step in 0..CORNER_STEPS {
            mesh.add_triangle(0, step + 1, step + 2);
        }
        painter.add(mesh);
    }
    painter.rect_stroke(
        card,
        CornerRadius::same(CARD_RADIUS),
        Stroke::new(1.0, brand::card_line()),
        StrokeKind::Inside,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PillKind {
    Ahead,
    Behind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pill {
    text: String,
    kind: PillKind,
}

/// The pills of the card header: how far ahead of the base, and how far behind.
fn pills(compare: Option<&BaseCompare>) -> Vec<Pill> {
    let Some(compare) = compare else { return Vec::new() };
    let mut pills = Vec::new();
    if compare.ahead > 0 {
        let text = format!("{} ahead of {}", compare.ahead, compare.base);
        pills.push(Pill { text, kind: PillKind::Ahead });
    }
    if compare.behind > 0 {
        let text = if compare.ahead > 0 {
            format!("{} behind", compare.behind)
        } else {
            format!("{} behind {}", compare.behind, compare.base)
        };
        pills.push(Pill { text, kind: PillKind::Behind });
    }
    pills
}

fn branch_title(branch: Option<&str>) -> &str {
    branch.unwrap_or("detached HEAD")
}

struct Header<'a> {
    title: &'a str,
    badge: usize,
    base: Option<&'a BaseCompare>,
    picker: Option<&'a folder_view::Head<'a>>,
    sides: &'static [Side],
}

struct Chosen {
    side: Option<Side>,
    repo: Option<PathBuf>,
}

fn show_card_header(
    ui: &mut Ui,
    rect: Rect,
    info: &Header<'_>,
    (shown, dot): (Side, bool),
    face: Option<&Face<'_>>,
) -> Chosen {
    let painter = ui.painter().clone();
    painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, brand::card_line()));
    let center_y = rect.center().y;
    let sides = info.sides;
    let labels: Vec<&str> = sides.iter().map(|side| side.label()).collect();
    let badges: Vec<Option<usize>> =
        sides.iter().map(|side| (*side == Side::Changes).then_some(info.badge)).collect();
    let id = ui.id().with("history-side");
    let active = sides.iter().position(|side| *side == shown).unwrap_or_default();
    let control =
        segmented::show_badged(ui, id, rect.right() - 10.0, center_y, (&labels, &badges), active);
    let side = control.clicked.and_then(|index| sides.get(index).copied());
    if dot && let Some(segment) = sides.iter().position(|side| *side == Side::Progress) {
        let at = control.segments[segment].right_top() + vec2(-6.0, 6.0);
        painter.circle_filled(at, DOT_R, brand::needs());
    }
    let right = control.left - SWITCH_GAP;
    let mut x = rect.left() + CARD_PAD;
    if let Some(face) = face {
        let place = Rect::from_center_size(pos2(x + FACE / 2.0, center_y), vec2(FACE, FACE));
        if agent_avatar::paint(ui.ctx(), &painter, place, face.avatar) {
            agent_avatar::hover(ui, place, face.tab, face.avatar);
            x += FACE + FACE_GAP;
        }
        let click = ui.interact(place, ui.id().with(("history-face", face.tab)), Sense::click());
        agent_avatar::menu(&click, face.tab);
    }
    let mut repo = None;
    if let Some(head) = info.picker {
        let (next, chosen) = folder_view::picker(ui, (x, right), center_y, head);
        x = next;
        repo = chosen;
    }
    let mut job = LayoutJob::simple_singleline(info.title.to_owned(), mono(14.0), brand::text());
    job.wrap.max_width = (right - x).max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let width = galley.size().x;
    selectable::galley(ui, pos2(x, center_y - galley.size().y / 2.0), galley, brand::text());
    if shown == Side::Progress {
        return Chosen { side, repo };
    }
    x += width + PILL_GAP;
    for pill in pills(info.base) {
        let (ink, fill) = match pill.kind {
            PillKind::Ahead => (brand::green(), brand::green().gamma_multiply(0.12)),
            PillKind::Behind => (brand::orange(), brand::orange().gamma_multiply(0.12)),
        };
        if x + tag_width(&painter, &pill.text) > right {
            break;
        }
        let pill_rect = paint_tag(&painter, (x, center_y), &pill.text, ink, TagFill::Tint(fill));
        x = pill_rect.right() + 8.0;
    }
    Chosen { side, repo }
}

fn side_style() -> GraphStyle {
    GraphStyle::embedded(brand::teal())
}

/// The row the open commit's card hangs under and the gap it asks the graph for, `None` when no
/// commit is open.
fn card_gap(view: &TabView, style: &GraphStyle, available: f32) -> Option<(usize, f32)> {
    if !view.expanded() {
        return None;
    }
    let Some(Selection::Commit(row)) = view.selection() else { return None };
    let files = if view.is_loading_source() { 0 } else { view.files.len() };
    Some((row, commit_files::gap_height(files, available - style.row_h)))
}

/// Where the graph put the gap of the open commit in the frame it just drew.
fn card_spot(view: &TabView) -> Option<Spot> {
    let style = side_style();
    let loaded = view.loaded.as_ref()?;
    let pinned_wip = !view.changes().is_empty() && loaded.head_row.is_some_and(|row| row > 0);
    Some(Spot {
        gap: view.graph.expanded_rect?,
        row_h: style.row_h,
        inset: commit_files::message_inset(&style, loaded.history.layout.lane_count(), pinned_wip),
        viewport: view.graph.viewport_rect,
    })
}

fn show_graph(
    ui: &mut Ui,
    view: &mut TabView,
    avatars: &mut AvatarStore,
    side: bool,
    waiting: &Waiting,
) -> Option<GraphAction> {
    let selected = view.selection();
    let style = side_style();
    let expanded = if side { card_gap(view, &style, ui.available_height()) } else { None };
    if view.loaded.is_some() && (expanded.is_none() || !view.is_loading_source()) {
        view.graph.scroll_to = view.take_room().or(view.graph.scroll_to);
    }
    let Some(loaded) = &view.loaded else {
        message(ui, view.error.as_deref(), "Loading history...");
        return None;
    };
    let history = &loaded.history;
    let summaries = &loaded.summaries;
    let highlight = view.search.highlight().map(|needle| Highlight {
        needle: needle.to_owned(),
        fill: brand::teal().gamma_multiply(MATCH_FILL),
    });
    if view.graph.highlight != highlight {
        view.graph.highlight = highlight;
    }
    let changes = view.wip.as_deref().unwrap_or_default();
    let wip = (!changes.is_empty()).then(|| Wip {
        head_row: loaded.head_row.unwrap_or(0),
        changes,
        notes: waiting.uncommitted(),
    });
    let mut summary = |row: usize| summaries.get(history.id(row));
    let checks = HashMap::new();
    let input = GraphInput {
        history,
        summary: &mut summary,
        remote_owners: &[],
        preview: Preview::default(),
        selected,
        head_row: loaded.head_row,
        wip,
        lit: view.search.lit(history.len()),
        descriptions: false,
        other_wips: &[],
        columns: GraphColumns { date: true, ..GraphColumns::default() },
        compare: Marks::default(),
        picking: false,
        filter_active: false,
        checks: &checks,
        notes: waiting.commits(),
        style,
        expanded,
    };
    view.graph.ui(ui, input, avatars, |ui, target| context_menu(ui, &target, history))
}

fn message(ui: &mut Ui, error: Option<&str>, idle: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| match error {
        Some(error) => ui.label(RichText::new(error).size(TEXT_SECONDARY).color(brand::red())),
        None => ui.label(RichText::new(idle).size(TEXT_SECONDARY).color(brand::faint())),
    });
}

fn context_menu(ui: &mut Ui, target: &MenuFor<'_>, history: &History) {
    style_menu(ui);
    match target {
        MenuFor::Commit(Selection::Commit(row), _) => {
            copy_item(ui, "Copy commit hash", history.id(*row).to_string());
        }
        MenuFor::Ref(label) => copy_item(ui, "Copy branch name", label.name.clone()),
        MenuFor::Commit(Selection::Wip, _) | MenuFor::Drop(_) | MenuFor::Worktree(_) => {}
    }
}

fn copy_item(ui: &mut Ui, label: &str, text: String) {
    if menu_item(ui, label, "").clicked() {
        ui.ctx().copy_text(text);
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::painted_text_rects;

    fn compare(ahead: usize, behind: usize) -> BaseCompare {
        BaseCompare { base: "main".into(), ahead, behind }
    }

    #[test]
    fn the_card_header_pills_say_how_far_ahead_and_behind_the_base() {
        let pill = |text: &str, kind| Pill { text: text.to_owned(), kind };
        let cases = [
            (None, vec![]),
            (Some(compare(0, 0)), vec![]),
            (Some(compare(2, 0)), vec![pill("2 ahead of main", PillKind::Ahead)]),
            (Some(compare(0, 3)), vec![pill("3 behind main", PillKind::Behind)]),
            (
                Some(compare(2, 1)),
                vec![pill("2 ahead of main", PillKind::Ahead), pill("1 behind", PillKind::Behind)],
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(pills(input.as_ref()), expected, "{input:?}");
        }
    }

    #[test]
    fn a_detached_head_has_no_branch_name_to_show() {
        assert_eq!(branch_title(Some("agent/sunny-reef")), "agent/sunny-reef");
        assert_eq!(branch_title(None), "detached HEAD");
    }

    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};
    use tidewatch_core::progress::Ledger;

    use crate::panel_blocks::Blocks;
    use crate::progress_state::TabLedger;
    use tidewatch_core::panel_view::Why;

    const LEDGER: &str = "# Goal\nShip it\n\n## Status\nstate: working\n\n## Checklist\n### 1. Build\n- [~] Write it\n\n## Needs you\n- Pick one\n";

    struct Card {
        ctx: egui::Context,
        view: TabView,
        avatars: AvatarStore,
        ledger: TabLedger,
        state: TabState,
        with_ledger: bool,
        stale: bool,
        face: Option<Arc<Avatar>>,
        shapes: Vec<egui::epaint::ClippedShape>,
        texts: Vec<(String, egui::Rect)>,
        out: Out,
        pane: Option<PaneIn>,
        picks: Vec<pane_tabs::Pick>,
    }

    impl Card {
        fn new(with_ledger: bool) -> Self {
            let ctx = crate::fonts::test_context();
            let mut card = Self {
                avatars: AvatarStore::offline(ctx.clone()),
                ctx,
                view: TabView::new(1, "/work/web".into(), false, None),
                ledger: TabLedger { ledger: Ledger::parse(LEDGER), updated_ms: None },
                state: TabState::default(),
                with_ledger,
                stale: false,
                face: None,
                shapes: Vec::new(),
                texts: Vec::new(),
                out: Out::default(),
                pane: None,
                picks: Vec::new(),
            };
            card.frame(Vec::new());
            card.frame(Vec::new());
            card
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 600.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let (view, avatars, ledger, state) =
                (&mut self.view, &mut self.avatars, &self.ledger, &mut self.state);
            let (with_ledger, stale) = (self.with_ledger, self.stale);
            let face = self.face.clone();
            let pane = self.pane;
            let width = if pane.is_some() { 600.0 } else { 420.0 };
            let no_live = std::collections::HashSet::new();
            let mut out = Out::default();
            let output = self.ctx.run_ui(raw, |ui| {
                let progress = with_ledger.then_some(progress_view::Input {
                    asked_in_chat: false,
                    ledger: Some(ledger),
                    open: &[],
                    stale,
                    jobs: &[],
                    lead_job: None,
                    now_ms: 0,
                    time: 0.0,
                    animate: false,
                    first: Side::Progress,
                    shown: None,
                    links: None,
                    link_live: &no_live,
                    link_alerts: None,
                    blocks: Blocks {
                        out_of_date: stale.then_some(Why::OlderThanTurn),
                        report: Some("8m ago".to_owned()),
                        ..Blocks::default()
                    },
                    marks: &[],
                    checks: &[],
                });
                let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 600.0));
                let face = face.as_ref().map(|avatar| Face { tab: 1, avatar });
                let panel = Panel {
                    agent: "",
                    progress,
                    state: &mut *state,
                    face,
                    folder: None,
                    task: None,
                    pane,
                };
                out = show(ui, rect, view, avatars, true, panel);
            });
            if let Some(pick) = out.pick {
                pane_tabs::remember(&mut self.state, pick);
                self.picks.push(pick);
            }
            self.out = out;
            self.shapes.clone_from(&output.shapes);
            self.texts.clear();
            for clipped in &output.shapes {
                painted_text_rects(&clipped.shape, &mut self.texts);
            }
        }

        fn at(&self, text: &str) -> Option<Pos2> {
            self.texts.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| rect.center())
        }

        fn click(&mut self, at: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(Vec::new());
        }
    }

    fn pane_card(file_open: bool, previewing: bool) -> Card {
        let mut card = Card::new(true);
        card.pane = Some(PaneIn { file_open, previewing, agent: true });
        card.frame(Vec::new());
        card.frame(Vec::new());
        card
    }

    #[test]
    fn the_right_pane_offers_plan_changes_and_history_and_opens_on_plan() {
        let card = pane_card(false, false);
        let plan = card.at("Plan").unwrap_or_else(|| panic!("{:?}", card.texts));
        let changes = card.at("Changes").unwrap_or_else(|| panic!("{:?}", card.texts));
        let history = card.at("History").unwrap_or_else(|| panic!("{:?}", card.texts));
        assert!(plan.x < changes.x && changes.x < history.x);
        for gone in ["Progress", "Commits", "Preview", "Files", "Diff", "Terminal"] {
            assert!(card.at(gone).is_none(), "no {gone} tab: {:?}", card.texts);
        }
        assert_eq!(card.state.shown, Some(Side::Progress), "an agent tab opens on Plan");
        assert!(card.at("Write it").is_some());
    }

    #[test]
    fn an_agent_that_has_not_reported_still_opens_on_plan_and_says_so() {
        let mut card = Card::new(false);
        card.pane = Some(PaneIn { file_open: false, previewing: false, agent: true });
        card.frame(Vec::new());
        assert!(card.at("Plan").is_some(), "{:?}", card.texts);
        assert_eq!(card.state.shown, Some(Side::Progress));
        assert!(card.at("No plan yet").is_some(), "{:?}", card.texts);
        card.pane = Some(PaneIn { file_open: false, previewing: false, agent: false });
        card.frame(Vec::new());
        assert!(card.at("Plan").is_none(), "a shell tab has no Plan: {:?}", card.texts);
        assert_eq!(card.state.shown, Some(Side::History));
    }

    #[test]
    fn preview_appears_while_previewing_hands_its_room_to_the_window_and_its_x_closes_it() {
        let mut card = pane_card(false, true);
        let preview = card.at("Preview").expect("a Preview tab while something is previewed");
        assert!(card.at("History").unwrap().x < preview.x, "Preview comes last");
        card.click(preview);
        assert_eq!(card.picks.last(), Some(&Pick::Preview));
        assert_eq!(card.out.room.map(|(room, _)| room), Some(Room::Preview));
        assert_eq!(card.state.shown, None, "Cmd+F stays off while Preview shows");
        assert!(card.at("Write it").is_none());
        let close = card.at("\u{00d7}").expect("the close button");
        card.click(close);
        assert_eq!(card.picks.last(), Some(&Pick::ClosePreview));
        card.pane = Some(PaneIn { file_open: false, previewing: false, agent: true });
        card.frame(Vec::new());
        assert!(card.at("Preview").is_none(), "the tab goes with the preview");
        assert_eq!(card.out.room, None);
        assert_eq!(card.state.shown, Some(Side::Progress));
    }

    #[test]
    fn a_preview_that_opens_is_the_tab_that_shows() {
        let mut card = Card::new(true);
        card.state.pane = Some(PaneTab::Preview);
        card.pane = Some(PaneIn { file_open: false, previewing: true, agent: true });
        card.frame(Vec::new());
        assert_eq!(card.out.room.map(|(room, _)| room), Some(Room::Preview));
    }

    #[test]
    fn an_open_file_shows_under_changes_and_a_click_on_a_tab_closes_it() {
        let mut card = pane_card(true, false);
        assert_eq!(card.out.room.map(|(room, _)| room), Some(Room::File));
        assert!(card.at("Files").is_none() && card.at("Diff").is_none());
        assert!(card.at("Write it").is_none());
        let changes = card.at("Changes").unwrap();
        card.click(changes);
        assert_eq!(card.picks.last(), Some(&Pick::Side(Side::Changes)));
    }

    #[test]
    fn history_is_the_commit_graph_and_changes_is_its_own_tab() {
        let mut card = pane_card(false, false);
        let history = card.at("History").unwrap();
        card.click(history);
        assert_eq!(card.picks.last(), Some(&Pick::Side(Side::History)));
        assert_eq!(card.state.shown, Some(Side::History), "Cmd+F finds commits");
        assert!(card.at("This branch").is_some(), "the commit graph shows");
        let changes = card.at("Changes").unwrap();
        card.click(changes);
        assert_eq!(card.picks.last(), Some(&Pick::Side(Side::Changes)));
        assert_eq!(card.state.shown, Some(Side::Changes));
        assert!(card.at("This branch").is_none(), "the Changes list in its place");
    }

    #[test]
    fn a_tab_with_a_ledger_opens_on_plan_and_the_switch_flips_to_history_and_back() {
        let mut card = Card::new(true);
        assert!(card.at("Plan").is_some() && card.at("History").is_some());
        assert!(card.at("This branch").is_none(), "Plan hides the scope switch");
        assert!(card.at("Write it").is_some());
        let history = card.at("History").unwrap();
        card.click(history);
        assert_eq!(card.state.chosen, Some(Side::History));
        assert!(card.at("This branch").is_some(), "History brings its own header back");
        assert!(card.at("Write it").is_none());
        let plan = card.at("Plan").unwrap();
        card.click(plan);
        assert_eq!(card.state.chosen, Some(Side::Progress));
        assert!(card.at("Write it").is_some());
    }

    #[test]
    fn a_stale_ledger_says_the_progress_is_old_and_the_panel_never_asks() {
        let mut card = Card::new(true);
        card.ledger.updated_ms = Some(-480_000);
        card.frame(Vec::new());
        assert!(card.at("Pick one").is_some(), "the panel says it waits on you, once");
        assert!(card.at("Answer").is_some(), "the one button that brings the question card");
        card.stale = true;
        card.frame(Vec::new());
        assert!(card.at("Pick one").is_none(), "an answered report asks nothing");
        let drawn = |text: &str| card.texts.iter().any(|(drawn, _)| drawn.ends_with(text));
        assert!(drawn("Working") && drawn("out of date") && drawn("8m ago"), "{:?}", card.texts);
    }

    #[test]
    fn a_tab_without_a_ledger_has_history_and_no_switch() {
        let card = Card::new(false);
        assert!(card.at("Plan").is_none());
        assert!(card.at("This branch").is_some());
    }

    fn with_ledger_text(card: &mut Card, text: &str) {
        card.ledger = TabLedger { ledger: Ledger::parse(text), updated_ms: None };
    }

    fn dot_pixels(card: &Card) -> usize {
        let on = card.at("Plan").unwrap();
        let mut found = 0;
        for clipped in &card.shapes {
            count_dots(&clipped.shape, on, &mut found);
        }
        found
    }

    fn count_dots(shape: &Shape, near: Pos2, found: &mut usize) {
        match shape {
            Shape::Circle(circle)
                if circle.fill == brand::needs() && (circle.center - near).length() < 40.0 =>
            {
                *found += 1;
            }
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| count_dots(shape, near, found)),
            _ => {}
        }
    }

    #[test]
    fn a_new_question_puts_a_dot_on_plan_while_another_side_shows_and_showing_it_clears_it() {
        let mut card = Card::new(true);
        with_ledger_text(&mut card, &LEDGER.replace("Pick one", "Pick two"));
        card.state.chosen = Some(Side::History);
        card.frame(Vec::new());
        assert_eq!(dot_pixels(&card), 1);
        let progress = card.at("Plan").unwrap();
        card.click(progress);
        assert_eq!(card.state.shown, Some(Side::Progress));
        assert!(card.at("Pick two").is_some());
        let history = card.at("History").unwrap();
        card.click(history);
        assert_eq!(card.state.shown, Some(Side::History));
        assert_eq!(dot_pixels(&card), 0, "what Progress showed is not new again");
        with_ledger_text(&mut card, &LEDGER.replace("Pick one", "Pick three"));
        card.frame(Vec::new());
        assert_eq!(dot_pixels(&card), 1, "a different question is new");
    }

    #[test]
    fn no_dot_without_a_question() {
        let mut card = Card::new(true);
        card.state.chosen = Some(Side::History);
        with_ledger_text(&mut card, "# Goal\nShip it\n\n## Status\nstate: working\n");
        card.frame(Vec::new());
        assert_eq!(dot_pixels(&card), 0);
    }

    fn picture() -> Arc<Avatar> {
        let (svg, reason) = crate::avatar_glue::FAKE[0];
        Arc::new(tidewatch_core::avatar::clean(svg, reason).unwrap())
    }

    #[test]
    fn an_avatar_takes_the_left_of_the_header_on_both_sides_and_pushes_the_title_over() {
        for with_ledger in [false, true] {
            let plain = Card::new(with_ledger);
            let mut drawn = Card::new(with_ledger);
            drawn.face = Some(picture());
            drawn.frame(Vec::new());
            drawn.frame(Vec::new());
            let left = |card: &Card| {
                card.texts.iter().find(|(text, _)| text == "detached HEAD").unwrap().1.left()
            };
            assert!(
                (left(&drawn) - left(&plain) - (FACE + FACE_GAP)).abs() < 0.5,
                "{with_ledger}: {} vs {}",
                left(&drawn),
                left(&plain)
            );
        }
    }

    #[test]
    fn a_plan_header_names_the_branch_where_the_mockup_has_the_tab_name() {
        let card = Card::new(true);
        assert!(card.at("detached HEAD").is_some());
        assert!(card.at("Plan").is_some());
    }
}
