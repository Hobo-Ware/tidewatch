//! The Model and Effort dropdowns of the new-tab form, and the effort menu button the Providers page
//! reuses for each custom model.

use egui::{Id, Key, Popup, Rect, ScrollArea, Sense, TextEdit, Ui, pos2, vec2};

use crate::brand;
use crate::new_tab::{ModelMenu, ModelPick};
use crate::new_tab_fields::{mono_text, paint_chevron};
use crate::new_tab_layout::{FIELD_H, LABEL_GAP};
use crate::providers_view::effort_choices;
use crate::reader_view::{ellipsized, field_frame_on};
use crate::screen_kit::{
    MENU_ROW_H, MENU_ROW_PAD, TEXT_SECONDARY, TagFill, body, field_label, menu_divider, menu_label,
    menu_row, mono, paint_tag, selected_ink,
};

const MODEL_MENU: &str = "new-tab-model-menu";
const EFFORT_MENU: &str = "new-tab-effort-menu";
const MODEL_INPUT: &str = "new-tab-model";
const MENU_MAX_H: f32 = 320.0;
const PAD: f32 = 4.0;
const NAME_GAP: f32 = 8.0;
const UNSUPPORTED: &str = "not supported by this CLI";
const BETA: &str = "Beta";

pub(crate) fn model_menu_id() -> Id {
    Id::new(MODEL_MENU)
}

pub(crate) fn effort_menu_id() -> Id {
    Id::new(EFFORT_MENU)
}

/// What a click in the Model dropdown chose: the provider's default, or a name (listed or typed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModelEdit {
    Default,
    Named(String),
}

fn typed_id() -> Id {
    Id::new(MODEL_INPUT)
}

fn closed_field(
    ui: &mut Ui,
    enabled: bool,
    paint: impl FnOnce(&egui::Painter, Rect),
) -> egui::Response {
    field_frame_on(ui, brand::segment(), enabled, |ui| {
        let size = vec2(ui.available_width(), FIELD_H - 12.0);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        paint(ui.painter(), rect);
        if enabled {
            paint_chevron(ui, pos2(rect.right() - 8.0, rect.center().y));
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    })
}

fn beta_tag(painter: &egui::Painter, left: f32, mid: f32) -> f32 {
    paint_tag(painter, (left, mid), BETA, brand::amber(), TagFill::Line(brand::amber())).right()
}

fn open_when(ui: &Ui, id: Id, requested: bool) -> bool {
    if requested {
        Popup::open_id(ui.ctx(), id);
    }
    Popup::is_id_open(ui.ctx(), id)
}

/// Whether the menu `id` opened since the last frame, so its first field can take the keyboard once.
fn just_opened(ui: &Ui, id: Id, open: bool) -> bool {
    let key = id.with("was-open");
    let was: bool = ui.ctx().data(|data| data.get_temp(key)).unwrap_or(false);
    ui.ctx().data_mut(|data| data.insert_temp(key, open));
    open && !was
}

/// The Model field and its dropdown. Returns the field's rect and what was picked.
pub(crate) fn model_field(ui: &mut Ui, menu: &ModelMenu, open: bool) -> (Rect, Option<ModelEdit>) {
    field_label(ui, "Model");
    ui.add_space(LABEL_GAP);
    let custom_beta = |name: &str| menu.custom.iter().any(|model| model.beta && model.name == name);
    let response = closed_field(ui, true, |painter, rect| {
        let mid = rect.center().y;
        let room = rect.width() - 2.0 * PAD - 22.0;
        match &menu.pick {
            ModelPick::Named(name) => {
                let tag_w = if custom_beta(name) { 44.0 } else { 0.0 };
                let galley = ellipsized(painter, name, mono(13.0), brand::text(), room - tag_w);
                let at = pos2(rect.left() + PAD, mid - galley.size().y / 2.0);
                let right = at.x + galley.size().x;
                painter.galley(at, galley, brand::text());
                if custom_beta(name) {
                    beta_tag(painter, right + NAME_GAP, mid);
                }
            }
            ModelPick::Default => {
                let label = painter.layout_no_wrap("Default".to_owned(), body(13.0), brand::text());
                let at = pos2(rect.left() + PAD, mid - label.size().y / 2.0);
                let right = at.x + label.size().x;
                painter.galley(at, label, brand::text());
                let muted = default_text(menu);
                let galley = ellipsized(
                    painter,
                    &muted,
                    mono(13.0),
                    brand::muted(),
                    room - (right - rect.left()),
                );
                painter.galley(
                    pos2(right + NAME_GAP, mid - galley.size().y / 2.0),
                    galley,
                    brand::muted(),
                );
            }
        }
    });
    let id = model_menu_id();
    let is_open = open_when(ui, id, open);
    let fresh = just_opened(ui, id, is_open);
    let mut picked = None;
    let width = response.rect.width();
    Popup::menu(&response).id(id).width(width).show(|ui| {
        ui.set_min_width(width);
        ScrollArea::vertical().max_height(MENU_MAX_H).show(ui, |ui| {
            picked = model_rows(ui, menu, fresh);
        });
    });
    (response.rect, picked)
}

fn default_text(menu: &ModelMenu) -> String {
    if menu.default_name.is_empty() {
        "the CLI's own".to_owned()
    } else {
        menu.default_name.clone()
    }
}

fn typed_input(ui: &mut Ui, fresh: bool) -> Option<ModelEdit> {
    let key = typed_id().with("text");
    let mut text: String = ui.ctx().data(|data| data.get_temp(key)).unwrap_or_default();
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(typed_id())
            .font(mono(13.0))
            .text_color(brand::text())
            .hint_text(mono_text("Type a model name").color(brand::faint()))
            .desired_width(ui.available_width()),
    );
    if fresh {
        response.request_focus();
    }
    let entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let name = text.trim().to_owned();
    let picked = (entered && !name.is_empty()).then_some(ModelEdit::Named(name));
    if picked.is_some() {
        text.clear();
    }
    ui.ctx().data_mut(|data| data.insert_temp(key, text));
    picked
}

fn model_rows(ui: &mut Ui, menu: &ModelMenu, fresh: bool) -> Option<ModelEdit> {
    let mut picked = typed_input(ui, fresh);
    ui.add_space(4.0);
    let (rect, response) = menu_row(ui, MENU_ROW_H, menu.pick == ModelPick::Default, true);
    let painter = ui.painter();
    let ink = selected_ink(menu.pick == ModelPick::Default, brand::text());
    let label = painter.layout_no_wrap("Default".to_owned(), body(TEXT_SECONDARY), ink);
    painter.galley(
        pos2(rect.left() + MENU_ROW_PAD, rect.center().y - label.size().y / 2.0),
        label,
        ink,
    );
    painter.text(
        pos2(rect.right() - MENU_ROW_PAD, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        default_text(menu),
        mono(13.0),
        brand::muted(),
    );
    if response.clicked() {
        picked = Some(ModelEdit::Default);
    }
    for name in &menu.known {
        if named_row(ui, name, false, &menu.pick) {
            picked = Some(ModelEdit::Named(name.clone()));
        }
    }
    if !menu.custom.is_empty() {
        menu_divider(ui);
        menu_label(ui, "Custom", "");
        for model in &menu.custom {
            if named_row(ui, &model.name, model.beta, &menu.pick) {
                picked = Some(ModelEdit::Named(model.name.clone()));
            }
        }
    }
    if picked.is_some() {
        ui.close();
    }
    picked
}

fn named_row(ui: &mut Ui, name: &str, beta: bool, pick: &ModelPick) -> bool {
    let selected = matches!(pick, ModelPick::Named(current) if current == name);
    let (rect, response) = menu_row(ui, MENU_ROW_H, selected, true);
    let painter = ui.painter();
    let ink = selected_ink(selected, brand::text());
    let galley =
        ellipsized(painter, name, mono(13.0), ink, rect.width() - 2.0 * MENU_ROW_PAD - 52.0);
    let at = pos2(rect.left() + MENU_ROW_PAD, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, ink);
    if beta {
        let left = rect.right() - MENU_ROW_PAD - 40.0;
        beta_tag(painter, left, rect.center().y);
    }
    response.clicked()
}

/// The Effort field and its dropdown, greyed with a reason when the CLI takes no effort. Returns the
/// field's rect and the value picked, empty for the model's default.
pub(crate) fn effort_field(
    ui: &mut Ui,
    supported: bool,
    current: &str,
    default: Option<&str>,
    open: bool,
) -> (Rect, Option<String>) {
    field_label(ui, "Effort");
    ui.add_space(LABEL_GAP);
    let choices = effort_choices(current, default);
    let shown = choices
        .iter()
        .find(|(value, _)| value == current.trim())
        .map_or_else(|| choices[0].1.clone(), |(_, label)| label.clone());
    let response = closed_field(ui, supported, |painter, rect| {
        let (text, ink) =
            if supported { (shown.as_str(), brand::text()) } else { (UNSUPPORTED, brand::faint()) };
        let galley = ellipsized(painter, text, body(13.0), ink, rect.width() - 2.0 * PAD - 22.0);
        painter.galley(
            pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
    });
    if !supported {
        return (response.rect, None);
    }
    let picked = effort_menu(&response, effort_menu_id(), &choices, current, open);
    (response.rect, picked)
}

/// The popup of the six efforts under `anchor`. Returns the value picked.
pub(crate) fn effort_menu(
    anchor: &egui::Response,
    id: Id,
    choices: &[(String, String)],
    current: &str,
    open: bool,
) -> Option<String> {
    if open {
        Popup::open_id(&anchor.ctx, id);
    }
    let mut picked = None;
    let width = anchor.rect.width().max(120.0);
    Popup::menu(anchor).id(id).width(width).show(|ui| {
        ui.set_min_width(width);
        for (value, label) in choices {
            let selected = value == current.trim();
            let (rect, response) = menu_row(ui, MENU_ROW_H, selected, true);
            let ink = selected_ink(selected, brand::text());
            let galley = ui.painter().layout_no_wrap(label.clone(), body(TEXT_SECONDARY), ink);
            let at = pos2(rect.left() + MENU_ROW_PAD, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, ink);
            if response.clicked() {
                picked = Some(value.clone());
                ui.close();
            }
        }
    });
    picked
}
