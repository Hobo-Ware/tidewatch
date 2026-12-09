//! The new-tab form's lane: the filter and a vertical list of profiles (grouped by CLI) or agents.

use egui::{
    Align2, CornerRadius, Id, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, pos2,
    vec2,
};
use tidewatch_core::providers::LaunchSpec;

use crate::brand;
use crate::catalog::{Availability, Catalog};
use crate::new_tab::NewTab;
use crate::new_tab_layout::{self as layout, Slot};
use crate::reader_view::field_frame_on;
use crate::screen_kit::{DETAIL_LESS, FaceLine, TEXT_SECONDARY, TEXT_TAG};
use crate::screen_kit::{body, clickable, paint_face_line, selected_ink, selection_row};
use crate::settings_ui::fade_edges;

const NOT_INSTALLED: f32 = 0.45;
const ROW_RADIUS: u8 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) index: usize,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    /// The id of the CLI whose logo the row shows.
    pub(crate) cli: String,
    pub(crate) dim: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Group(String),
    Row(Row),
}

/// `opus · medium`, `sonnet · default (high)`, `opus`, or `default model`; `not installed` when the CLI is missing.
pub(crate) fn subtitle(profile: &LaunchSpec, availability: &Availability) -> String {
    if *availability == Availability::Missing {
        return "not installed".to_owned();
    }
    let model = profile.model.as_deref().unwrap_or("default model");
    let chosen = profile.effort.as_deref().is_some_and(|effort| !effort.is_empty());
    match (chosen, profile.effective_effort()) {
        (true, Some(effort)) => format!("{model} \u{b7} {effort}"),
        (false, Some(default)) => format!("{model} \u{b7} default ({default})"),
        (_, None) => model.to_owned(),
    }
}

/// The lane's list, in the order the number keys count: groups by CLI with their profiles.
pub(crate) fn entries(state: &NewTab, catalog: &Catalog) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut index = 0;
    let profiles = catalog.entries();
    let names = catalog.agent_names();
    for (agent_id, ids) in state.agent_groups(catalog) {
        let label = names.iter().find(|(id, _)| *id == agent_id).map_or(&agent_id, |(_, n)| n);
        out.push(Entry::Group(label.clone()));
        let availability = catalog.availability(&agent_id);
        for id in ids {
            let Some((_, profile, _)) = profiles.iter().find(|(entry, _, _)| *entry == id) else {
                continue;
            };
            out.push(Entry::Row(Row {
                index,
                title: profile.name.clone(),
                subtitle: subtitle(profile, &availability),
                cli: agent_id.clone(),
                dim: availability == Availability::Missing,
                id,
            }));
            index += 1;
        }
    }
    out
}

pub(crate) fn slots(entries: &[Entry]) -> Vec<Slot> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Group(_) => Slot::Group,
            Entry::Row(_) => Slot::Row,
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
    if row.dim {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(ROW_RADIUS),
            brand::ground().gamma_multiply(1.0 - NOT_INSTALLED),
        );
    }
    response.on_hover_text(&row.subtitle).clicked()
}

pub(crate) fn show(
    ui: &mut Ui,
    rect: Rect,
    state: &NewTab,
    entries: &[Entry],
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
    let (placed, total) = layout::lane_slots(&slots(entries));
    let scroll = ScrollArea::vertical()
        .id_salt("new-tab-lane")
        .auto_shrink([false, false])
        .max_height(list.height())
        .show(&mut child, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(list.width(), total), Sense::hover());
            for (entry, (top, height)) in entries.iter().zip(placed) {
                let rect = Rect::from_min_size(
                    pos2(area.left(), area.top() + top),
                    vec2(area.width(), height),
                );
                match entry {
                    Entry::Group(label) => {
                        ui.painter().text(
                            pos2(rect.left() + 4.0, rect.bottom() - 4.0),
                            Align2::LEFT_BOTTOM,
                            label.to_uppercase(),
                            body(TEXT_TAG),
                            brand::faint(),
                        );
                    }
                    Entry::Row(row) => {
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
                }
            }
        });
    fade_edges(&child, &scroll, brand::ground());
    out
}

#[cfg(test)]
mod tests;
