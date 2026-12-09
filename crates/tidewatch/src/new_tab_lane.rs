//! The new-tab form's lane: the filter and a vertical list of the agents a tab can start.

use egui::{Id, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, pos2, vec2};
use tidewatch_core::providers::LaunchSpec;

use crate::brand;
use crate::catalog::Catalog;
use crate::new_tab::NewTab;
use crate::new_tab_layout as layout;
use crate::reader_view::field_frame_on;
use crate::screen_kit::{DETAIL_LESS, FaceLine, TEXT_SECONDARY};
use crate::screen_kit::{body, clickable, paint_face_line, selected_ink, selection_row};
use crate::settings_ui::fade_edges;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) index: usize,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    /// The id of the CLI whose logo the row shows.
    pub(crate) cli: String,
}

/// `opus · medium`, `sonnet · default (high)`, `opus`, or `default model`.
pub(crate) fn subtitle(spec: &LaunchSpec) -> String {
    let model = spec.model.as_deref().unwrap_or("default model");
    let chosen = spec.effort.as_deref().is_some_and(|effort| !effort.is_empty());
    match (chosen, spec.effective_effort()) {
        (true, Some(effort)) => format!("{model} \u{b7} {effort}"),
        (false, Some(default)) => format!("{model} \u{b7} default ({default})"),
        (_, None) => model.to_owned(),
    }
}

/// The lane's rows, in the order the number keys count them.
pub(crate) fn entries(state: &NewTab, catalog: &Catalog) -> Vec<Row> {
    state
        .visible(catalog)
        .into_iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let agent = catalog.agent(&id)?;
            let spec = catalog.spec(&id)?;
            Some(Row {
                index,
                title: agent.name.clone(),
                subtitle: subtitle(&spec),
                cli: id.clone(),
                id,
            })
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Out {
    pub(crate) picked: Option<usize>,
    pub(crate) filter: Option<String>,
    pub(crate) selected: Option<Rect>,
}

fn top_row(ui: &mut Ui, rect: Rect, state: &NewTab) -> Option<String> {
    let current = state.filter();
    let mut text = current.to_owned();
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    field_frame_on(&mut child, brand::segment(), false, |ui| {
        ui.add(
            TextEdit::singleline(&mut text)
                .id(Id::new("new-tab-filter"))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(body(TEXT_SECONDARY))
                .text_color(brand::text())
                .hint_text(RichText::new("Filter").color(brand::faint()))
                .desired_width(ui.available_width()),
        )
    });
    (text != current).then_some(text)
}

fn paint_row(ui: &mut Ui, rect: Rect, row: &Row, selected: bool) -> bool {
    let response = clickable(ui, rect, ("lane-row", &row.id));
    selection_row(ui.painter(), rect, selected, response.hovered());
    let key = (row.index < 9).then(|| (row.index + 1).to_string());
    let line = FaceLine {
        cli: &row.cli,
        name: &row.title,
        detail: &row.subtitle,
        key: key.as_deref(),
        detail_share: DETAIL_LESS,
        name_ink: selected_ink(selected, brand::text()),
        detail_ink: brand::muted(),
        reserve: 0.0,
    };
    paint_face_line(ui.painter(), rect, &line);
    response.on_hover_text(&row.subtitle).clicked()
}

pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    state: &NewTab,
    entries: &[Row],
    empty_text: &str,
    scroll_to_selected: bool,
) -> Out {
    let (top, list) = layout::lane_parts(rect);
    let mut out = Out { picked: None, filter: top_row(ui, top, state), selected: None };
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    if entries.is_empty() {
        child.label(RichText::new(empty_text).size(13.0).color(brand::muted()));
        return out;
    }
    let (placed, total) = layout::lane_slots(entries.len());
    let scroll = ScrollArea::vertical()
        .id_salt("new-tab-lane")
        .auto_shrink([false, false])
        .max_height(list.height())
        .show(&mut child, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(list.width(), total), Sense::hover());
            for (row, (top, height)) in entries.iter().zip(placed) {
                let rect = Rect::from_min_size(
                    pos2(area.left(), area.top() + top),
                    vec2(area.width(), height),
                );
                let selected = row.index == state.selected();
                if paint_row(ui, rect, row, selected) {
                    out.picked = Some(row.index);
                }
                if selected {
                    out.selected = Some(rect);
                }
                if selected && scroll_to_selected {
                    ui.scroll_to_rect(rect, None);
                }
            }
        });
    fade_edges(&child, &scroll, brand::ground());
    out
}

#[cfg(test)]
mod tests;
