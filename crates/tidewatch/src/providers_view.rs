//! The Providers page: the agents on the left, the card with the defaults a new agent of that CLI
//! starts with on the right.

use std::collections::{BTreeMap, HashMap};

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Rect, Response, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use tidewatch_core::accounts::Account;
use tidewatch_core::agents::Level;
use tidewatch_core::providers::{CustomModel, default_effort_for};

use crate::brand;
use crate::catalog::Availability;
use crate::icons::Icon;
use crate::new_tab_fields::paint_chevron;
use crate::new_tab_pickers::effort_menu;
use crate::provider_editor::{Draft, Editor};
use crate::screen_kit::{
    Size, badge_colors, badge_letter, body, field_label, icon_button, mono, quiet_button,
};
use crate::segmented;
use crate::settings_ui::editor::{
    Bar, BarAction, Item, card_header, columns, list_item, page_area, page_top, save_bar,
    split_card,
};
use crate::settings_ui::{caption, disclosure, fade_edges, field, note};
use crate::settings_view::Action;

pub(crate) type Probes = HashMap<String, Availability>;

const EFFORTS: [(&str, &str); 6] = [
    ("", "Default"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra high"),
    ("max", "Max"),
];

pub(crate) fn level_note(level: Level) -> &'static str {
    match level {
        Level::Plan => "Looks, never changes",
        Level::Ask => "Asks before each step",
        Level::Edits => "Edits, asks to run",
        Level::Auto => "Edits and runs",
        Level::Yolo => "No limits, worktree only",
    }
}

fn tint(agent: &str) -> (String, (Color32, Color32)) {
    let letter = if agent.is_empty() { String::new() } else { badge_letter(agent) };
    (letter, badge_colors(agent))
}

fn probe_label(availability: Option<&Availability>) -> (String, Color32) {
    match availability {
        Some(Availability::Found(Some(version))) => (format!("{version} found"), brand::soft()),
        Some(Availability::Found(None)) => ("found".to_owned(), brand::soft()),
        Some(Availability::Missing) => ("not installed".to_owned(), brand::orange()),
        Some(Availability::Probing) | None => ("checking...".to_owned(), brand::faint()),
    }
}

fn summary(draft: &Draft) -> String {
    let mut parts = Vec::new();
    for part in [draft.model.trim(), draft.effort.trim()] {
        if !part.is_empty() {
            parts.push(part.to_owned());
        }
    }
    parts.push(draft.level.label().to_owned());
    parts.join(" \u{b7} ")
}

fn effort_line(effort: &str, default: Option<&str>) -> String {
    match (effort.trim(), default) {
        ("", Some(default)) => format!("The agent's own effort, {default} for this model."),
        ("", None) => "The agent's own effort.".to_owned(),
        ("low", _) => "Quick answers with little thinking.".to_owned(),
        ("medium", _) => "Balanced speed and depth.".to_owned(),
        ("high", _) => "Thinks longer before it answers.".to_owned(),
        ("xhigh", _) => "Deep thinking for hard problems.".to_owned(),
        ("max", _) => "The most thinking the model allows.".to_owned(),
        _ => "Passed to the agent as written.".to_owned(),
    }
}

pub(crate) fn effort_choices(current: &str, default: Option<&str>) -> Vec<(String, String)> {
    let mut choices: Vec<(String, String)> =
        EFFORTS.iter().map(|(value, label)| ((*value).to_owned(), (*label).to_owned())).collect();
    if let Some(default) = default {
        choices[0].1 = format!("Default ({default})");
    }
    let current = current.trim();
    if !current.is_empty() && !EFFORTS.iter().any(|(value, _)| *value == current) {
        choices.push((current.to_owned(), current.to_owned()));
    }
    choices
}

pub(crate) fn page(
    ui: &mut Ui,
    area: Rect,
    editor: &mut Editor,
    probes: &Probes,
    file: &str,
) -> Option<Action> {
    let inner = page_area(area);
    let bottom =
        page_top(ui, area, inner, ("Providers", "What a new agent of each CLI starts with.", file));
    let shown = shown(editor, probes);
    if !shown.contains(&editor.selected)
        && let Some(first) = shown.first()
    {
        editor.select(*first);
    }
    let (list, card) = columns(inner, bottom);
    list_column(ui, list, editor, &shown);
    editor_card(ui, card, editor, probes.get(&selected_agent(editor)), &shown, file)
}

/// The drafts the page lists: every agent not known to be missing.
fn shown(editor: &Editor, probes: &Probes) -> Vec<usize> {
    editor
        .drafts
        .iter()
        .enumerate()
        .filter(|(_, draft)| !matches!(probes.get(&draft.agent), Some(Availability::Missing)))
        .map(|(index, _)| index)
        .collect()
}

fn selected_agent(editor: &Editor) -> String {
    editor.drafts.get(editor.selected).map_or_default(|draft| draft.agent.clone())
}

fn list_column(ui: &mut Ui, rect: Rect, editor: &mut Editor, shown: &[usize]) {
    let mut picked = None;
    let mut column =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    ScrollArea::vertical().id_salt("provider_list").auto_shrink(false).show(&mut column, |ui| {
        ui.set_width(rect.width());
        ui.spacing_mut().item_spacing.y = 6.0;
        for &index in shown {
            let draft = &editor.drafts[index];
            let (letter, colors) = tint(&draft.agent);
            let selected = index == editor.selected;
            let item = Item {
                badge: Some((&letter, colors)),
                name: &draft.name,
                tag: draft.level.label(),
                tag_color: if selected { brand::teal_text() } else { brand::muted() },
                selected,
                dimmed: false,
            };
            if list_item(ui, &item).clicked() {
                picked = Some(index);
            }
        }
    });
    if let Some(index) = picked {
        editor.select(index);
    }
}

fn editor_card(
    ui: &mut Ui,
    rect: Rect,
    editor: &mut Editor,
    probe: Option<&Availability>,
    shown: &[usize],
    file: &str,
) -> Option<Action> {
    let Some(selected) = editor.drafts.get(editor.selected).filter(|_| !shown.is_empty()).cloned()
    else {
        ui.painter().rect_filled(rect, CornerRadius::same(14), brand::card());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No agent CLI found on PATH. Install Claude Code, Codex or another one.",
            FontId::proportional(14.0),
            brand::muted(),
        );
        return None;
    };
    let accounts = editor.accounts().clone();
    let error = editor.error.clone();
    let bar = Bar {
        dirty: editor.dirty,
        saving: editor.saving,
        error: error.as_deref(),
        can_revert: true,
        file,
    };
    let parts = split_card(ui, rect, bar.shows());
    let (letter, colors) = tint(&selected.agent);
    card_header(ui, parts.header, Some((&letter, colors)), &selected.name, &summary(&selected));
    let mut changed = false;
    let mut body =
        ui.new_child(UiBuilder::new().max_rect(parts.body).layout(Layout::top_down(Align::Min)));
    let form_scroll =
        ScrollArea::vertical().id_salt("provider_form").auto_shrink(false).show(&mut body, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(20, 18)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(draft) = editor.selected_draft() {
                    changed = form(ui, draft, probe, &accounts);
                }
            });
        });
    fade_edges(&body, &form_scroll, brand::card());
    let mut action = None;
    if bar.shows() {
        let mut bar_ui = ui.new_child(UiBuilder::new().max_rect(parts.bar));
        match save_bar(&mut bar_ui, &bar) {
            Some(BarAction::Save) => action = Some(Action::Save),
            Some(BarAction::Revert) => editor.revert(),
            None => {}
        }
    }
    if changed {
        editor.touched();
    }
    action
}

fn form(
    ui: &mut Ui,
    draft: &mut Draft,
    probe: Option<&Availability>,
    accounts: &BTreeMap<String, Account>,
) -> bool {
    let mut changed = false;
    let (found, color) = probe_label(probe);
    note(ui, &found, color);
    ui.add_space(12.0);
    let previous_model = draft.model.clone();
    changed |= field(ui, "Model", &mut draft.model, "empty: the agent's default");
    if draft.model != previous_model {
        draft.follow_model(&previous_model);
    }
    changed |= custom_models(ui, draft);
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    changed |= account_pick(ui, draft, accounts);
    ui.add_space(12.0);
    field_label(ui, "Effort");
    ui.add_space(2.0);
    let default = default_effort_for(&draft.agent, &draft.model);
    let efforts = effort_choices(&draft.effort, default);
    let labels: Vec<&str> = efforts.iter().map(|(_, label)| label.as_str()).collect();
    let current = draft.effort.trim();
    let active = efforts.iter().position(|(value, _)| value == current).unwrap_or(usize::MAX);
    let id = ui.id().with("provider_effort");
    if let Some(index) = segmented::inline_or_chips(ui, id, &labels, &[], &[], active) {
        draft.effort.clone_from(&efforts[index].0);
        changed = true;
    }
    caption(ui, &effort_line(&draft.effort, default));
    ui.add_space(12.0);
    field_label(ui, "Permission level");
    ui.add_space(2.0);
    changed |= levels(ui, draft);
    ui.add_space(12.0);
    disclosure(ui, "provider_advanced", "Advanced: extra arguments", |ui| {
        ui.add_space(8.0);
        changed |= field(
            ui,
            "Extra arguments",
            &mut draft.extra_args,
            "added to the agent's command line, quote words with spaces",
        );
    });
    changed
}

const BETA_W: f32 = 52.0;
const EFFORT_W: f32 = 112.0;
const ROW_GAP: f32 = 6.0;

/// The Custom models list under Model: a name, a Beta flag, the effort the model starts with and a
/// remove button per row, then Add. Whether anything changed.
fn custom_models(ui: &mut Ui, draft: &mut Draft) -> bool {
    let mut changed = false;
    ui.add_space(12.0);
    field_label(ui, "Custom models");
    ui.add_space(2.0);
    caption(ui, "Names for beta or private models. The New agent form lists them under Custom.");
    ui.add_space(6.0);
    let mut removed = None;
    for index in 0..draft.custom_models.len() {
        let row_id = ui.id().with(("custom_model", index));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            let taken = BETA_W + EFFORT_W + Size::Compact.height() + 3.0 * ROW_GAP;
            let model = &mut draft.custom_models[index];
            changed |=
                name_input(ui, row_id, &mut model.name, ui.available_width() - taken).changed();
            changed |= beta_toggle(ui, &mut model.beta);
            changed |= effort_button(ui, row_id, model);
            if icon_button(ui, Icon::Close, "Remove this model", Size::Compact).clicked() {
                removed = Some(index);
            }
        });
        ui.add_space(ROW_GAP);
    }
    if let Some(index) = removed {
        draft.custom_models.remove(index);
        changed = true;
    }
    if quiet_button(ui, "Add model", true, Size::Compact).clicked() {
        draft.custom_models.push(CustomModel::default());
        changed = true;
    }
    changed
}

fn name_input(ui: &mut Ui, id: Id, name: &mut String, width: f32) -> Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.extreme_bg_color = brand::ground();
        visuals.selection.stroke = Stroke::new(1.0, brand::teal());
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, brand::field_line());
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, brand::faint());
        ui.add(
            TextEdit::singleline(name)
                .id(id.with("name"))
                .font(mono(13.0))
                .text_color(brand::text())
                .margin(Margin::symmetric(10, 5))
                .hint_text(egui::RichText::new("model name").font(mono(13.0)).color(brand::faint()))
                .desired_width(width.max(60.0)),
        )
    })
    .inner
}

fn beta_toggle(ui: &mut Ui, beta: &mut bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(BETA_W, Size::Compact.height()), Sense::click());
    let ink = if *beta { brand::amber() } else { brand::muted() };
    let line = if *beta { brand::amber() } else { brand::field_line() };
    let fill = if *beta { brand::amber().gamma_multiply(0.16) } else { Color32::TRANSPARENT };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(Size::Compact.radius()),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    painter.text(rect.center(), Align2::CENTER_CENTER, "Beta", body(13.0), ink);
    let clicked = response.clicked();
    if clicked {
        *beta = !*beta;
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Tags the model Beta in the form");
    clicked
}

fn effort_button(ui: &mut Ui, id: Id, model: &mut CustomModel) -> bool {
    let current = model.effort.clone().unwrap_or_default();
    let choices = effort_choices(&current, None);
    let shown = choices.iter().find(|(value, _)| *value == current).map_or(&choices[0].1, |c| &c.1);
    let (rect, response) =
        ui.allocate_exact_size(vec2(EFFORT_W, Size::Compact.height()), Sense::click());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(Size::Compact.radius()),
        brand::segment(),
        Stroke::new(1.0, if response.hovered() { brand::faint() } else { brand::field_line() }),
        StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        shown,
        body(13.0),
        brand::text(),
    );
    paint_chevron(ui, pos2(rect.right() - 12.0, rect.center().y));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let picked = effort_menu(&response, id.with("effort"), &choices, &current, false);
    if let Some(value) = picked {
        model.effort = Some(value).filter(|value| !value.is_empty());
        return true;
    }
    false
}

/// The account row, shown once the agent has an account. A default on another agent's account
/// goes back to the CLI's own folder.
fn account_pick(ui: &mut Ui, draft: &mut Draft, accounts: &BTreeMap<String, Account>) -> bool {
    let choices = account_choices(accounts, &draft.agent);
    if !draft.account.is_empty() && !choices.iter().any(|(id, _)| *id == draft.account) {
        draft.account.clear();
        return true;
    }
    if choices.len() < 2 {
        return false;
    }
    ui.add_space(12.0);
    field_label(ui, "Account");
    ui.add_space(2.0);
    let labels: Vec<&str> = choices.iter().map(|(_, name)| name.as_str()).collect();
    let active = choices.iter().position(|(id, _)| *id == draft.account).unwrap_or(0);
    let id = ui.id().with("provider_account");
    let picked = segmented::inline_or_chips(ui, id, &labels, &[], &[], active)
        .map(|index| draft.account.clone_from(&choices[index].0));
    picked.is_some()
}

/// `(id, name)` of each account `agent` can run on, the CLI's own folder first with an empty id.
fn account_choices(accounts: &BTreeMap<String, Account>, agent: &str) -> Vec<(String, String)> {
    let own = (String::new(), "Own sign-in".to_owned());
    let named = accounts
        .iter()
        .filter(|(_, account)| account.agent == agent)
        .map(|(id, account)| (id.clone(), account.name.clone()));
    std::iter::once(own).chain(named).collect()
}

fn levels(ui: &mut Ui, draft: &mut Draft) -> bool {
    let labels = Level::ALL.map(Level::label);
    let tones = Level::ALL.map(|level| (level == Level::Yolo).then_some(brand::red()));
    let active = Level::ALL.iter().position(|level| *level == draft.level).unwrap_or(usize::MAX);
    let id = ui.id().with("provider_level");
    let picked = segmented::inline_or_chips(ui, id, &labels, &tones, &[], active);
    if let Some(index) = picked {
        draft.level = Level::ALL[index];
    }
    caption(ui, level_note(draft.level));
    picked.is_some()
}

#[cfg(test)]
mod tests;
