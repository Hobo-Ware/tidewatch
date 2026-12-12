//! Shared drawing pieces: headings, key caps, CLI badges, section labels.

use crate::brand;
use crate::commands::Platform;
use crate::icons::{self, Icon};
use crate::light::{self, Lift};
use crate::reader_view::ellipsized;
use crate::selectable;
use egui::{
    Align, Align2, Color32, Context, CornerRadius, FontId, Id, Layout, Margin, Modal,
    ModalResponse, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use kelp_ui::theme::semibold;

const BUTTON_RADIUS: u8 = 10;
const DISABLED_INK: f32 = 0.4;
const CAP_FONT: f32 = TEXT_TAG;
const CAP_PAD: f32 = 6.0;
const CAP_MIN_W: f32 = 22.0;
const CAP_GAP: f32 = 8.0;
const ICON_GAP: f32 = 6.0;
const ICON_NUDGE: f32 = 2.0;
const PRESS_DROP: f32 = 1.0;
const CAP_RADIUS: u8 = 5;
const FOOTER_GAP: f32 = 8.0;
const HINT_GAP: f32 = 16.0;
pub(crate) const DIALOG_HEADER_H: f32 = 48.0;
pub(crate) const LABEL_H: f32 = 16.0;
const DIALOG_PAD: i8 = 16;
const ROW_RADIUS: u8 = 8;

pub(crate) fn heading(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub(crate) fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(crate) fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Key names on caps and hints: the bundled mono face draws a letter O as a narrow oval that reads
/// as zero, so `Cmd+O` looked like `Cmd+0`.
pub(crate) fn key_font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(crate) fn badge_colors(agent_id: &str) -> (Color32, Color32) {
    match agent_id {
        "claude" => brand::claude_badge(),
        "codex" => brand::codex_badge(),
        "gemini" => brand::gemini_badge(),
        "copilot" => brand::copilot_badge(),
        _ => (brand::button(), brand::muted()),
    }
}

pub(crate) fn badge_letter(agent_id: &str) -> String {
    match agent_id {
        "claude" => "C".to_owned(),
        "codex" => "X".to_owned(),
        "gemini" => "G".to_owned(),
        "copilot" => "P".to_owned(),
        other => other.chars().next().map_or("?".to_owned(), |c| c.to_uppercase().to_string()),
    }
}

/// A CLI's round face: its colors and letter on a circle as wide as `rect`.
pub(crate) fn paint_cli_badge(painter: &Painter, rect: Rect, agent_id: &str) {
    let (fill, ink) = badge_colors(agent_id);
    painter.circle_filled(rect.center(), rect.width() / 2.0, fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        badge_letter(agent_id),
        heading(rect.width() * 0.48),
        ink,
    );
}

pub(crate) const FACE: f32 = 20.0;
pub(crate) const FACE_LINE_H: f32 = 34.0;
const FACE_GAP: f32 = 10.0;
/// How much of a one-line row a detail keeps when the name is cut: the lists that name things give
/// the name the room.
pub(crate) const DETAIL_LESS: f32 = 0.0;
const MIN_DETAIL: f32 = 48.0;

/// The widths a one-line row gives its name and its detail out of `total`: both as they are when
/// they fit, else the detail keeps at least `share` of the room (less when it is shorter) and the name
/// is cut to the rest. A detail left with under 48 px is dropped and the name takes the whole room.
pub(crate) fn face_line_room(total: f32, name_w: f32, detail_w: f32, share: f32) -> (f32, f32) {
    if name_w + FACE_GAP + detail_w <= total {
        return (name_w, detail_w);
    }
    let detail = detail_w.min((total - FACE_GAP - name_w).max(total * share));
    if detail < MIN_DETAIL.min(detail_w) {
        return (total, 0.0);
    }
    ((total - FACE_GAP - detail).max(0.0), detail)
}

pub(crate) struct FaceLine<'a> {
    pub(crate) cli: &'a str,
    pub(crate) name: &'a str,
    pub(crate) detail: &'a str,
    pub(crate) key: Option<&'a str>,
    pub(crate) detail_share: f32,
    pub(crate) name_ink: Color32,
    pub(crate) detail_ink: Color32,
    /// Room kept free at the right edge, for a button.
    pub(crate) reserve: f32,
}

/// One line in a list of profiles or sessions: a round face at the left, the name, the muted detail
/// right-aligned and, where the list has number keys, the key cap at the far right. Returns the
/// rects of the name and the detail text.
pub(crate) fn paint_face_line(painter: &Painter, rect: Rect, line: &FaceLine) -> [Rect; 2] {
    const PAD: f32 = 10.0;
    let mid = rect.center().y;
    let face = Rect::from_center_size(pos2(rect.left() + PAD + FACE / 2.0, mid), vec2(FACE, FACE));
    paint_cli_badge(painter, face, line.cli);
    let mut right = rect.right() - PAD - line.reserve;
    if let Some(key) = line.key {
        right = paint_caps(painter, right, mid, key) - FACE_GAP;
    }
    let left = face.right() + FACE_GAP;
    let name = painter.layout_no_wrap(line.name.to_owned(), body(TEXT_BODY), line.name_ink);
    let detail = painter.layout_no_wrap(line.detail.to_owned(), body(TEXT_TAG), line.detail_ink);
    let (name_room, detail_room) =
        face_line_room((right - left).max(0.0), name.size().x, detail.size().x, line.detail_share);
    let name = ellipsized(painter, line.name, body(TEXT_BODY), line.name_ink, name_room);
    let detail = ellipsized(
        painter,
        if detail_room > 0.0 { line.detail } else { "" },
        body(TEXT_TAG),
        line.detail_ink,
        detail_room,
    );
    let name_at = pos2(left, mid - name.size().y / 2.0);
    let detail_at = pos2(right - detail.size().x, mid - detail.size().y / 2.0);
    let rects =
        [Rect::from_min_size(name_at, name.size()), Rect::from_min_size(detail_at, detail.size())];
    painter.galley(name_at, name, line.name_ink);
    painter.galley(detail_at, detail, line.detail_ink);
    rects
}

pub(crate) fn clickable(
    ui: &mut Ui,
    rect: Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Response {
    ui.interact(rect, ui.id().with(salt), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) const TEXT_TAG: f32 = 12.0;
pub(crate) const TEXT_SECONDARY: f32 = 13.0;
pub(crate) const TEXT_BODY: f32 = 14.0;
pub(crate) const TEXT_TITLE: f32 = 16.0;
pub(crate) const TEXT_PAGE: f32 = 22.0;

/// The three control sizes, one per job: `Tag` for a label you read, `Compact` for a button inside
/// a card, row, strip or panel, `Regular` for forms, dialogs and Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Size {
    Tag,
    Compact,
    Regular,
}

impl Size {
    pub(crate) const fn height(self) -> f32 {
        match self {
            Self::Tag => 20.0,
            Self::Compact => 30.0,
            Self::Regular => 36.0,
        }
    }

    pub(crate) const fn pad(self) -> f32 {
        match self {
            Self::Tag => 8.0,
            Self::Compact => 13.0,
            Self::Regular => 16.0,
        }
    }

    pub(crate) const fn font(self) -> f32 {
        match self {
            Self::Tag => TEXT_TAG,
            Self::Compact => TEXT_SECONDARY,
            Self::Regular => TEXT_BODY,
        }
    }

    pub(crate) const fn radius(self) -> u8 {
        match self {
            Self::Tag => (self.height() / 2.0) as u8,
            Self::Compact | Self::Regular => BUTTON_RADIUS,
        }
    }

    const fn cap_h(self) -> f32 {
        match self {
            Self::Tag => 16.0,
            Self::Compact => 18.0,
            Self::Regular => 20.0,
        }
    }
}

/// How a tag is drawn: an outline in a color, or a tint of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TagFill {
    Line(Color32),
    Tint(Color32),
}

pub(crate) fn tag_width(painter: &Painter, text: &str) -> f32 {
    painter.layout_no_wrap(text.to_owned(), body(Size::Tag.font()), brand::soft()).size().x
        + 2.0 * Size::Tag.pad()
}

const CHIP_PAD_LEFT: f32 = 10.0;
const CHIP_PAD_RIGHT: f32 = 12.0;
const CHIP_DOT: f32 = 7.0;
const CHIP_GAP: f32 = 8.0;

/// One run of text in a status chip, in its own ink.
pub(crate) struct ChipPart<'a> {
    pub(crate) text: &'a str,
    pub(crate) ink: Color32,
}

/// The width of a status chip whose runs of text are `text_widths` wide.
pub(crate) fn chip_width(text_widths: &[f32]) -> f32 {
    let runs: f32 = text_widths.iter().sum();
    let gaps = text_widths.len().saturating_sub(1) as f32 * CHIP_GAP;
    CHIP_PAD_LEFT + CHIP_DOT + CHIP_GAP + runs + gaps + CHIP_PAD_RIGHT
}

fn chip_galleys(painter: &Painter, parts: &[ChipPart]) -> Vec<std::sync::Arc<egui::Galley>> {
    parts
        .iter()
        .map(|part| {
            painter.layout_no_wrap(part.text.to_owned(), body(Size::Compact.font()), part.ink)
        })
        .collect()
}

pub(crate) fn status_chip_width(painter: &Painter, parts: &[ChipPart]) -> f32 {
    let widths: Vec<f32> =
        chip_galleys(painter, parts).iter().map(|galley| galley.size().x).collect();
    chip_width(&widths)
}

/// A `Size::Compact` outline chip with no fill: a status dot, then each run of text.
pub(crate) fn paint_status_chip(
    painter: &Painter,
    rect: Rect,
    parts: &[ChipPart],
    dot: Color32,
    line: Color32,
) {
    painter.rect_stroke(
        rect,
        CornerRadius::same(Size::Compact.radius()),
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let y = rect.center().y;
    let mut x = rect.left() + CHIP_PAD_LEFT;
    painter.circle_filled(pos2(x + CHIP_DOT / 2.0, y), CHIP_DOT / 2.0, dot);
    x += CHIP_DOT + CHIP_GAP;
    for (galley, part) in chip_galleys(painter, parts).into_iter().zip(parts) {
        let width = galley.size().x;
        painter.galley(pos2(x, y - galley.size().y / 2.0), galley, part.ink);
        x += width + CHIP_GAP;
    }
}

/// `paint_status_chip` as a widget: allocates the chip, hovers into the stronger `hover_line`.
pub(crate) fn status_chip(
    ui: &mut Ui,
    parts: &[ChipPart],
    dot: Color32,
    (line, hover_line): (Color32, Color32),
    sense: Sense,
) -> Response {
    let width = status_chip_width(ui.painter(), parts);
    let (rect, response) = ui.allocate_exact_size(vec2(width, Size::Compact.height()), sense);
    let line = if response.hovered() && sense.senses_click() { hover_line } else { line };
    paint_status_chip(ui.painter(), rect, parts, dot, line);
    response
}

/// A read-only label: `Size::Tag` tall, fully round, its left edge at `left` and centered on
/// `mid`. Returns the rect it drew.
pub(crate) fn paint_tag(
    painter: &Painter,
    (left, mid): (f32, f32),
    text: &str,
    ink: Color32,
    fill: TagFill,
) -> Rect {
    let galley = painter.layout_no_wrap(text.to_owned(), body(Size::Tag.font()), ink);
    let size = vec2(galley.size().x + 2.0 * Size::Tag.pad(), Size::Tag.height());
    let rect = Rect::from_min_size(pos2(left, mid - size.y / 2.0), size);
    let radius = CornerRadius::same(Size::Tag.radius());
    match fill {
        TagFill::Line(line) => {
            painter.rect_stroke(rect, radius, Stroke::new(1.0, line), StrokeKind::Inside);
        }
        TagFill::Tint(tint) => {
            painter.rect_filled(rect, radius, tint);
        }
    }
    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    rect
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Quiet with no line until the pointer is on it, for a button that is only an icon.
    Bare,
    Quiet,
    Danger,
    Primary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Rest,
    Hover,
    Pressed,
    Disabled,
}

impl State {
    fn pick(enabled: bool, pressed: bool, hovered: bool) -> Self {
        match (enabled, pressed, hovered) {
            (false, _, _) => Self::Disabled,
            (true, true, _) => Self::Pressed,
            (true, false, true) => Self::Hover,
            (true, false, false) => Self::Rest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Paint {
    fill: Color32,
    line: Color32,
    ink: Color32,
    cap: Color32,
}

fn teal(alpha: f32) -> Color32 {
    brand::teal().gamma_multiply(alpha)
}

fn paint_of(look: Look, state: State) -> Paint {
    let clear = Color32::TRANSPARENT;
    let dim = |color: Color32| color.gamma_multiply(DISABLED_INK);
    match (look, state) {
        (Look::Primary, State::Rest) => {
            Paint { fill: clear, line: brand::teal(), ink: brand::teal_text(), cap: teal(0.16) }
        }
        (Look::Primary, State::Hover) => {
            Paint { fill: teal(0.1), line: brand::teal(), ink: brand::teal_text(), cap: teal(0.24) }
        }
        (Look::Primary, State::Pressed) => {
            Paint { fill: teal(0.2), line: brand::teal(), ink: brand::teal_text(), cap: teal(0.3) }
        }
        (Look::Primary, State::Disabled) => Paint {
            fill: clear,
            line: dim(brand::teal()),
            ink: dim(brand::teal_text()),
            cap: teal(0.08),
        },
        (Look::Bare, State::Rest) => {
            Paint { fill: clear, line: clear, ink: brand::soft(), cap: brand::button() }
        }
        (Look::Bare, _) => Paint { line: clear, ..paint_of(Look::Quiet, state) },
        (Look::Quiet, State::Rest) => Paint {
            fill: clear,
            line: brand::field_line(),
            ink: brand::text(),
            cap: brand::button(),
        },
        (Look::Quiet, State::Hover) => Paint {
            fill: brand::button(),
            line: brand::faint(),
            ink: brand::text(),
            cap: brand::segment(),
        },
        (Look::Quiet, State::Pressed) => Paint {
            fill: brand::segment(),
            line: brand::faint(),
            ink: brand::text(),
            cap: brand::button(),
        },
        (Look::Quiet, State::Disabled) => Paint {
            fill: clear,
            line: brand::segment_line(),
            ink: dim(brand::text()),
            cap: brand::button(),
        },
        (Look::Danger, State::Rest) => Paint {
            fill: clear,
            line: brand::red().gamma_multiply(0.6),
            ink: brand::red(),
            cap: brand::red_fill(),
        },
        (Look::Danger, State::Hover) => Paint {
            fill: brand::red_fill(),
            line: brand::red().gamma_multiply(0.5),
            ink: brand::red(),
            cap: brand::red_fill(),
        },
        (Look::Danger, State::Pressed) => Paint {
            fill: brand::red_fill(),
            line: brand::red(),
            ink: brand::red(),
            cap: brand::red_fill(),
        },
        (Look::Danger, State::Disabled) => Paint {
            fill: clear,
            line: brand::segment_line(),
            ink: dim(brand::red()),
            cap: brand::red_fill(),
        },
    }
}

impl Paint {
    fn toward(self, other: Self, t: f32) -> Self {
        let mix = |from: Color32, to: Color32| from.lerp_to_gamma(to, t);
        Self {
            fill: mix(self.fill, other.fill),
            line: mix(self.line, other.line),
            ink: mix(self.ink, other.ink),
            cap: mix(self.cap, other.cap),
        }
    }
}

/// Draws a button's body and returns the inks of what goes on it. A hover eases in and lights the
/// button from behind; a press answers at once.
fn paint_body(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    look: Look,
    enabled: bool,
    size: Size,
) -> Paint {
    let state = State::pick(enabled, response.is_pointer_button_down_on(), response.hovered());
    let warm = light::ease(ui.ctx(), response.id.with("warm"), state == State::Hover);
    let paint = match state {
        State::Rest | State::Hover => {
            paint_of(look, State::Rest).toward(paint_of(look, State::Hover), warm)
        }
        State::Pressed | State::Disabled => paint_of(look, state),
    };
    let painter = ui.painter();
    let radius = size.radius();
    if enabled {
        let ink = match look {
            Look::Primary => brand::teal(),
            Look::Danger => brand::red(),
            Look::Quiet | Look::Bare => brand::faint(),
        };
        light::glow(painter, rect, radius, ink, warm);
    }
    painter.rect(
        rect,
        CornerRadius::same(radius),
        paint.fill,
        Stroke::new(1.0, paint.line),
        StrokeKind::Inside,
    );
    let resting = matches!(state, State::Rest | State::Hover) && look != Look::Bare;
    if resting && brand::mode() == brand::Mode::Dark {
        let (ink, strength) = match look {
            Look::Primary => (brand::teal(), 0.13),
            Look::Danger => (brand::red(), 0.08),
            Look::Quiet | Look::Bare => (brand::hover_wash(), 0.6),
        };
        painter.add(light::tint(rect.shrink(1.0), f32::from(radius) - 1.0, ink, strength));
    }
    paint
}

fn cap_width(text_w: f32) -> f32 {
    (text_w + 2.0 * CAP_PAD).max(CAP_MIN_W)
}

/// The size of an icon beside or in place of a label of `size`.
fn icon_font(size: Size) -> FontId {
    FontId::proportional(size.font() + 2.0)
}

/// The room a label takes with the icon its words carry.
fn face_width(ui: &Ui, label: &str, size: Size) -> f32 {
    let icon = icons::of_words(label)
        .map_or(0.0, |icon| text_width(ui, icon.glyph(), icon_font(size)) + ICON_GAP);
    icon + text_width(ui, label, body(size.font()))
}

/// The width of a button whose label is `label_w` wide, with a key cap of `key_w` text when it has one.
fn width_of(size: Size, label_w: f32, key_w: Option<f32>) -> f32 {
    let cap = key_w.map_or(0.0, |w| CAP_GAP + cap_width(w));
    2.0 * size.pad() + label_w + cap
}

fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, brand::soft()).size().x
}

pub(crate) fn button_width(ui: &Ui, label: &str, size: Size) -> f32 {
    width_of(size, face_width(ui, label, size), None)
}

pub(crate) fn keyed_button_width(ui: &Ui, label: &str, key: &str, size: Size) -> f32 {
    let key_w = text_width(ui, key, key_font(CAP_FONT));
    width_of(size, face_width(ui, label, size), Some(key_w))
}

struct Spec<'a> {
    label: &'a str,
    key: Option<&'a str>,
    enabled: bool,
    size: Size,
    look: Look,
}

fn button(ui: &mut Ui, spec: &Spec) -> Response {
    let Spec { label, key, enabled, size, look } = *spec;
    let key_w = key.map(|key| text_width(ui, key, key_font(CAP_FONT)));
    let room = ui.max_rect().width() + 0.5;
    let whole = width_of(size, face_width(ui, label, size), key_w);
    let icon = icons::of_words(label).filter(|_| whole <= room);
    let width = if icon.is_some() {
        whole
    } else {
        width_of(size, text_width(ui, label, body(size.font())), key_w).min(room.max(1.0))
    };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, size.height()),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let paint = paint_body(ui, rect, &response, look, enabled, size);
    let painter = ui.painter();
    let mid = rect.center().y;
    let held = enabled && response.is_pointer_button_down_on();
    let drop = if held { PRESS_DROP } else { 0.0 };
    let mut x = rect.left() + size.pad();
    if let Some(icon) = icon {
        let ink = if look == Look::Quiet && enabled { brand::soft() } else { paint.ink };
        let step = if icon == Icon::Go {
            ICON_NUDGE * light::ease(ui.ctx(), response.id.with("nudge"), response.hovered())
        } else {
            0.0
        };
        let at = pos2(x + step, mid + drop);
        let drawn = painter.text(at, Align2::LEFT_CENTER, icon.glyph(), icon_font(size), ink);
        x += drawn.width() + ICON_GAP;
    }
    let end = rect.right() - size.pad() - key_w.map_or(0.0, |w| CAP_GAP + cap_width(w));
    let font = body(size.font());
    let words = crate::reader_view::ellipsized(painter, label, font, paint.ink, end - x + 0.5);
    painter.galley(pos2(x, mid + drop - words.size().y / 2.0), words, paint.ink);
    if let (Some(key), Some(key_w)) = (key, key_w) {
        paint_key_cap(painter, (rect.right() - size.pad(), mid), (key, key_w), size, paint);
    }
    kelp_ui::widgets::focus_ring(ui, &response, f32::from(size.radius()));
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// The icon and words of a compact button centered in `rect`, for a switch that draws its own body.
pub(crate) fn paint_label(painter: &Painter, rect: Rect, label: &str, ink: Color32) {
    let size = Size::Compact;
    let words = painter.layout_no_wrap(label.to_owned(), body(size.font()), ink);
    let icon = icons::of_words(label)
        .map(|icon| painter.layout_no_wrap(icon.glyph().to_owned(), icon_font(size), ink));
    let icon_w = icon.as_ref().map_or(0.0, |icon| icon.size().x + ICON_GAP);
    let left = rect.center().x - f32::midpoint(icon_w, words.size().x);
    let mid = rect.center().y;
    if let Some(icon) = icon {
        painter.galley(pos2(left, mid - icon.size().y / 2.0), icon, ink);
    }
    painter.galley(pos2(left + icon_w, mid - words.size().y / 2.0), words, ink);
}

/// The key cap inside a keyed button, its right edge at `right`, centered on `mid`.
fn paint_key_cap(
    painter: &Painter,
    (right, mid): (f32, f32),
    (key, key_w): (&str, f32),
    size: Size,
    paint: Paint,
) {
    let cap = Rect::from_min_size(
        pos2(right - cap_width(key_w), mid - size.cap_h() / 2.0),
        vec2(cap_width(key_w), size.cap_h()),
    );
    painter.rect_filled(cap, CornerRadius::same(CAP_RADIUS), paint.cap);
    painter.text(cap.center(), Align2::CENTER_CENTER, key, key_font(CAP_FONT), paint.ink);
}

/// The key cap of `primary_button_keyed` at rest, its right edge at `right`; returns its left edge.
pub(crate) fn paint_button_cap(painter: &Painter, right: f32, mid: f32, key: &str) -> f32 {
    let key_w = painter.layout_no_wrap(key.to_owned(), key_font(CAP_FONT), brand::soft()).size().x;
    let paint = paint_of(Look::Primary, State::Rest);
    paint_key_cap(painter, (right, mid), (key, key_w), Size::Compact, paint);
    right - cap_width(key_w)
}

fn plain(ui: &mut Ui, label: &str, enabled: bool, size: Size, look: Look) -> Response {
    button(ui, &Spec { label, key: None, enabled, size, look })
}

/// A bordered button with no fill: the default for every action that is not the one main action.
pub(crate) fn quiet_button(ui: &mut Ui, label: &str, enabled: bool, size: Size) -> Response {
    plain(ui, label, enabled, size, Look::Quiet)
}

/// A button that is only an icon, for an action everyone knows by its picture: a square as tall as
/// `size`, with no line at rest. `tip` names the action on hover and for a screen reader.
pub(crate) fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, size: Size) -> Response {
    icon_only(ui, icon, tip, true, size, Look::Bare)
}

/// `icon_button` for the main action of a view, in the accent with its line.
pub(crate) fn primary_icon_button(
    ui: &mut Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    size: Size,
) -> Response {
    icon_only(ui, icon, tip, enabled, size, Look::Primary)
}

fn icon_only(
    ui: &mut Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    size: Size,
    look: Look,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(size.height(), size.height()), sense);
    let paint = paint_body(ui, rect, &response, look, enabled, size);
    let drop = if enabled && response.is_pointer_button_down_on() { PRESS_DROP } else { 0.0 };
    ui.painter().text(
        rect.center() + vec2(0.0, drop),
        Align2::CENTER_CENTER,
        icon.glyph(),
        FontId::proportional(size.font() + 3.0),
        paint.ink,
    );
    kelp_ui::widgets::focus_ring(ui, &response, f32::from(size.radius()));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
    } else {
        response.on_disabled_hover_text(tip)
    }
}

/// A quiet button in red for an action that destroys something.
pub(crate) fn danger_button(ui: &mut Ui, label: &str, size: Size) -> Response {
    plain(ui, label, true, size, Look::Danger)
}

/// The button of the main action of a view or dialog: a teal line and teal text, no fill.
pub(crate) fn primary_button(ui: &mut Ui, label: &str, enabled: bool, size: Size) -> Response {
    plain(ui, label, enabled, size, Look::Primary)
}

/// `primary_button` with the shortcut that does the same drawn as a key cap at its right.
pub(crate) fn primary_button_keyed(
    ui: &mut Ui,
    label: &str,
    key: &str,
    enabled: bool,
    size: Size,
) -> Response {
    button(ui, &Spec { label, key: Some(key), enabled, size, look: Look::Primary })
}

/// `danger_button` with its key cap.
pub(crate) fn danger_button_keyed(ui: &mut Ui, label: &str, key: &str, size: Size) -> Response {
    button(ui, &Spec { label, key: Some(key), enabled: true, size, look: Look::Danger })
}

/// `quiet_button` with its key cap.
pub(crate) fn quiet_button_keyed(ui: &mut Ui, label: &str, key: &str, size: Size) -> Response {
    button(ui, &Spec { label, key: Some(key), enabled: true, size, look: Look::Quiet })
}

/// The label over a field, a control row or a switch group in a form, dialog or popover: 13 px
/// semibold in the soft ink, sentence case, at the left edge of the control under it. Settings
/// pages keep their own section labels.
pub(crate) fn field_label(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LABEL_H), Sense::hover());
    let galley =
        ellipsized(ui.painter(), text, heading(TEXT_SECONDARY), brand::soft(), rect.width());
    let at = rect.left_center() - vec2(0.0, galley.size().y / 2.0);
    selectable::galley(ui, at, galley, brand::soft());
}

/// The width `field_label` gives `text`.
pub(crate) fn field_label_width(painter: &Painter, text: &str) -> f32 {
    painter.layout_no_wrap(text.to_owned(), heading(TEXT_SECONDARY), brand::soft()).size().x
}

/// One footer hint: the keys as caps (`"Enter"`, `"Cmd+Enter"`, none for a plain note) and the words
/// after them.
pub(crate) type Hint<'a> = (&'a str, &'a str);

const HINT_CAPS_GAP: f32 = 6.0;
const HINT_DOT_GAP: f32 = 8.0;
const HINT_DOT: &str = "\u{b7}";

fn hint_dot_width(painter: &Painter) -> f32 {
    painter.layout_no_wrap(HINT_DOT.to_owned(), body(TEXT_TAG), brand::faint()).size().x
}

fn hint_width(painter: &Painter, hint: &[Hint]) -> f32 {
    let parts: f32 = hint
        .iter()
        .map(|(keys, words)| {
            let words_w = painter
                .layout_no_wrap((*words).to_owned(), body(TEXT_TAG), brand::muted())
                .size()
                .x;
            if keys.is_empty() {
                words_w
            } else {
                caps_width(painter, keys) + HINT_CAPS_GAP + words_w
            }
        })
        .sum();
    let dots = hint.len().saturating_sub(1) as f32;
    parts + dots * (hint_dot_width(painter) + 2.0 * HINT_DOT_GAP)
}

fn paint_hint(painter: &Painter, left: f32, mid: f32, hint: &[Hint]) {
    let mut x = left;
    for (index, (keys, words)) in hint.iter().enumerate() {
        if index > 0 {
            x += HINT_DOT_GAP;
            painter.text(
                pos2(x, mid),
                Align2::LEFT_CENTER,
                HINT_DOT,
                body(TEXT_TAG),
                brand::faint(),
            );
            x += hint_dot_width(painter) + HINT_DOT_GAP;
        }
        if !keys.is_empty() {
            let width = caps_width(painter, keys);
            paint_caps(painter, x + width, mid, keys);
            x += width + HINT_CAPS_GAP;
        }
        let rect =
            painter.text(pos2(x, mid), Align2::LEFT_CENTER, words, body(TEXT_TAG), brand::muted());
        x = rect.right();
    }
}

/// A dialog or form footer: `hint` at the left, the buttons `add` draws right-aligned (the
/// rightmost first) with 8 px between them, all on one centered row `Size::Regular` tall. The
/// hint is key caps and words with a dot between its parts. One the buttons leave no room for
/// goes under the row.
pub(crate) fn footer_row(ui: &mut Ui, hint: &[Hint], add: impl FnOnce(&mut Ui)) {
    let mut below = false;
    ui.horizontal(|ui| {
        ui.set_min_height(Size::Regular.height());
        let left = ui.cursor().left();
        let centre = ui.min_rect().center().y;
        let buttons = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = FOOTER_GAP;
                add(ui);
            })
            .response
            .rect;
        if hint.is_empty() {
            return;
        }
        let width = hint_width(ui.painter(), hint);
        if hint_fits(left, width, buttons.left()) {
            paint_hint(ui.painter(), left, centre, hint);
        } else {
            below = true;
        }
    });
    if below {
        ui.add_space(8.0);
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), CAP_H + 4.0), Sense::hover());
        paint_hint(ui.painter(), rect.left(), rect.center().y, hint);
    }
}

fn hint_fits(left: f32, hint_width: f32, buttons_left: f32) -> bool {
    left + hint_width + HINT_GAP <= buttons_left
}

/// The shortcut that confirms a form or a dialog, as the text of a key cap.
#[derive(Clone, Copy, Default)]
struct Held {
    any: bool,
    not_text: bool,
}

fn held_id() -> egui::Id {
    egui::Id::new("focus-held-last-frame")
}

/// Records at the end of a frame whether a widget holds the keyboard. egui drops that focus on Esc
/// before any code of the next frame runs, so this is the only way to tell that Esc did it.
pub(crate) fn remember_focus(ctx: &egui::Context) {
    let focused =
        ctx.memory(egui::Memory::focused).is_some_and(|id| !stdusk_egui::focus::is_grid(ctx, id));
    let held = Held { any: focused, not_text: focused && !ctx.text_edit_focused() };
    ctx.data_mut(|data| data.insert_temp(held_id(), held));
}

/// Whether this frame's Esc only took the keyboard from a widget (any widget, or with `text` false
/// one that is not a text field), unless an open dropdown needs the key to close. When it did, the
/// key is used up.
pub(crate) fn esc_left_a_widget(ctx: &egui::Context, text: bool) -> bool {
    let held: Held = ctx.data(|data| data.get_temp(held_id())).unwrap_or_default();
    let held = if text { held.any } else { held.not_text };
    held && !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

pub(crate) fn confirm_key() -> &'static str {
    match Platform::CURRENT {
        Platform::Mac => "\u{2318}\u{21b5}",
        Platform::Linux => "Ctrl \u{21b5}",
    }
}

/// The two widths a dialog takes: a short question, a form or a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogWidth {
    Narrow,
    Medium,
}

impl DialogWidth {
    pub(crate) const fn px(self) -> f32 {
        match self {
            Self::Narrow => 480.0,
            Self::Medium => 640.0,
        }
    }
}

const WINDOW_MARGIN: f32 = 48.0;
const MIN_BODY_H: f32 = 96.0;
const PINNED_FOOTER_H: f32 = Size::Regular.height() + 2.0 * DIALOG_PAD as f32 + 1.0;

/// The tallest a dialog gets: the window less a margin, so its header and footer stay on screen.
pub(crate) fn dialog_max_height(ctx: &Context) -> f32 {
    (ctx.content_rect().height() - WINDOW_MARGIN)
        .max(DIALOG_HEADER_H + PINNED_FOOTER_H + MIN_BODY_H)
}

/// A modal dialog: a card with a 48 px header (title, divider) over a padded body of `width`.
pub(crate) fn dialog_frame<R>(
    ctx: &Context,
    id: Id,
    title: &str,
    width: DialogWidth,
    content: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    dialog_frame_in(ctx, (id, Modal::default_area(id)), title, width, content)
}

/// [`dialog_frame`] in an area of the caller's: a popover that sits under the tab strip.
pub(crate) fn dialog_frame_in<R>(
    ctx: &Context,
    area: (Id, egui::Area),
    title: &str,
    width: DialogWidth,
    content: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    dialog_shell(ctx, area, title, width, |ui| {
        egui::Frame::new().inner_margin(Margin::same(DIALOG_PAD)).show(ui, content).inner
    })
}

/// A dialog that never outgrows the window: the header and `footer` stay in place and `body`
/// scrolls between them. `state` is handed to both, so each can say what the user picked.
pub(crate) fn dialog_pinned<S, R>(
    ctx: &Context,
    id: Id,
    title: &str,
    width: DialogWidth,
    state: &mut S,
    body: impl FnOnce(&mut Ui, &mut S) -> R,
    footer: impl FnOnce(&mut Ui, &mut S),
) -> ModalResponse<R> {
    let body_max = dialog_max_height(ctx) - DIALOG_HEADER_H - PINNED_FOOTER_H;
    dialog_shell(ctx, (id, Modal::default_area(id)), title, width, |ui| {
        let inner = egui::ScrollArea::vertical()
            .max_height(body_max)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::same(DIALOG_PAD))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        body(ui, state)
                    })
                    .inner
            })
            .inner;
        let line = ui.cursor().top();
        ui.painter().hline(ui.min_rect().x_range(), line, Stroke::new(1.0, brand::card_line()));
        egui::Frame::new().inner_margin(Margin::same(DIALOG_PAD)).show(ui, |ui| footer(ui, state));
        inner
    })
}

fn dialog_shell<R>(
    ctx: &Context,
    (id, area): (Id, egui::Area),
    title: &str,
    width: DialogWidth,
    content: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    let width = width.px();
    let frame = egui::Frame::new()
        .fill(brand::card())
        .stroke(Stroke::new(1.0, brand::field_line()))
        .corner_radius(12)
        .shadow(light::shadow(Lift::Sheet))
        .inner_margin(Margin::ZERO);
    Modal::new(id).area(area).frame(frame).show(ctx, |ui| {
        light::lit_content(ui, 12.0, 0.0, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let (header, _) = ui.allocate_exact_size(vec2(width, DIALOG_HEADER_H), Sense::hover());
            let painter = ui.painter();
            painter.text(
                header.left_center() + vec2(f32::from(DIALOG_PAD), 0.0),
                Align2::LEFT_CENTER,
                title,
                heading(TEXT_TITLE),
                brand::text(),
            );
            painter.hline(header.x_range(), header.bottom(), Stroke::new(1.0, brand::card_line()));
            content(ui)
        })
    })
}

/// `prefix` then `path` on one line, the path cut at the start with an ellipsis to the room the
/// line has; the whole of `full` shows as a tooltip when it was cut.
pub(crate) fn fit_path(
    painter: &Painter,
    prefix: &str,
    path: &str,
    font: &FontId,
    max_w: f32,
) -> String {
    let measure =
        |text: &str| painter.layout_no_wrap(text.to_owned(), font.clone(), brand::text()).size().x;
    let room = max_w - measure(prefix);
    format!("{prefix}{}", crate::middle_cut::start_cut(path, room, &measure))
}

pub(crate) fn path_line(
    ui: &mut Ui,
    prefix: &str,
    path: &str,
    full: &str,
    font: FontId,
    ink: Color32,
) -> Response {
    let width = ui.available_width();
    let text = fit_path(ui.painter(), prefix, path, &font, width);
    let galley = ui.painter().layout_no_wrap(text.clone(), font, ink);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    let response = selectable::galley(ui, rect.min, galley, ink);
    if text == format!("{prefix}{path}") { response } else { response.on_hover_text(full) }
}

/// Every text a frame painted with where it landed, for tests of what a screen says.
#[cfg(test)]
pub(crate) fn painted_texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
    out.shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => {
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => None,
        })
        .collect()
}

/// The fill and border of a small floating card: a notice, a pill, a message over a pane.
pub(crate) fn paint_pill_card(painter: &Painter, rect: Rect) {
    painter.rect(
        rect,
        CornerRadius::same(ROW_RADIUS),
        brand::item(),
        Stroke::new(1.0, brand::item_line()),
        StrokeKind::Inside,
    );
}

/// The tint under a selectable row, if any.
fn selection_fill(selected: bool, hovered: bool) -> Option<Color32> {
    match (selected, hovered) {
        (true, _) => Some(brand::segment_on()),
        (false, true) => Some(brand::segment_on().gamma_multiply(0.6)),
        (false, false) => None,
    }
}

/// Paints a selectable row: a tint when selected, a fainter tint when hovered. The row's name takes
/// `selected_ink`.
pub(crate) fn selection_row(painter: &Painter, rect: Rect, selected: bool, hovered: bool) {
    if let Some(fill) = selection_fill(selected, hovered) {
        painter.rect_filled(rect, CornerRadius::same(ROW_RADIUS), fill);
        if selected {
            paint_picked_light(painter, rect);
        }
    }
}

/// The light on a picked row: a little teal from above, never a bar on its edge.
pub(crate) fn paint_picked_light(painter: &Painter, rect: Rect) {
    painter.add(light::tint(rect, f32::from(ROW_RADIUS), brand::teal(), 0.09));
}

/// The ink of the name in a row `selection_row` paints: teal when selected, `normal` otherwise.
pub(crate) fn selected_ink(selected: bool, normal: Color32) -> Color32 {
    if selected { brand::teal_text() } else { normal }
}

pub(crate) const MENU_ROW_H: f32 = 32.0;
pub(crate) const MENU_ROW_PAD: f32 = 10.0;
const MENU_LABEL_H: f32 = 28.0;
const MENU_LABEL_PAD: f32 = 12.0;
const CAP_H: f32 = 20.0;
const CAP_STEP: f32 = 3.0;

/// The small upper-case label over a group of rows in a menu or popover, with an optional muted
/// note at its right edge. Returns the rect it took.
pub(crate) fn menu_label(ui: &mut Ui, text: &str, note: &str) -> Rect {
    menu_label_with(ui, text, "", note)
}

/// `menu_label` with `plain` after the upper-case `text`, in the same ink and case as given:
/// `SERVICES · acme-workers`.
pub(crate) fn menu_label_with(ui: &mut Ui, text: &str, plain: &str, note: &str) -> Rect {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), MENU_LABEL_H), Sense::hover());
    let painter = ui.painter();
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::text::TextFormat::simple(heading(TEXT_TAG), brand::faint()),
    );
    job.append(plain, 0.0, egui::text::TextFormat::simple(heading(TEXT_TAG), brand::faint()));
    let galley = painter.layout_job(job);
    painter.galley(
        pos2(rect.left() + MENU_LABEL_PAD, rect.center().y + 2.0 - galley.size().y / 2.0),
        galley,
        brand::faint(),
    );
    if !note.is_empty() {
        painter.text(
            pos2(rect.right() - MENU_LABEL_PAD, rect.center().y + 2.0),
            Align2::RIGHT_CENTER,
            note,
            body(TEXT_TAG),
            brand::faint(),
        );
    }
    rect
}

/// A 1 px line across a menu, between two groups of rows.
pub(crate) fn menu_divider(ui: &mut Ui) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.left() + 4.0..=rect.right() - 4.0,
        rect.center().y,
        Stroke::new(1.0, brand::card_line()),
    );
    ui.add_space(3.0);
}

/// A menu row as wide as the menu and `height` tall: the picked look when `selected`, a fainter
/// tint under the pointer. A disabled row has no tint and takes no click.
pub(crate) fn menu_row(
    ui: &mut Ui,
    height: f32,
    selected: bool,
    enabled: bool,
) -> (Rect, Response) {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    selection_row(ui.painter(), rect, selected, enabled && response.hovered());
    if enabled {
        (rect, response.on_hover_cursor(egui::CursorIcon::PointingHand))
    } else {
        (rect, response)
    }
}

/// One cap per key of a chord such as `Cmd+Shift+P`; a range such as `Cmd+1 to 9` keeps its `to`.
pub(crate) fn chord_keys(keys: &str) -> Vec<&str> {
    let mut caps = Vec::new();
    for (index, span) in keys.split(" to ").enumerate() {
        if index > 0 {
            caps.push("to");
        }
        caps.extend(span.split('+').filter(|key| !key.is_empty()));
    }
    caps
}

fn cap_w(painter: &Painter, key: &str) -> f32 {
    let text = painter.layout_no_wrap(key.to_owned(), key_font(TEXT_TAG), brand::soft()).size().x;
    (text + 2.0 * CAP_PAD).max(CAP_MIN_W)
}

/// The width `paint_caps` takes for `keys`.
pub(crate) fn caps_width(painter: &Painter, keys: &str) -> f32 {
    let keys = chord_keys(keys);
    let parts: f32 = keys
        .iter()
        .map(|key| {
            if *key == "to" {
                painter.layout_no_wrap((*key).to_owned(), body(TEXT_TAG), brand::faint()).size().x
                    + CAP_STEP
                    + 2.0
            } else {
                cap_w(painter, key) + CAP_STEP
            }
        })
        .sum();
    (parts - CAP_STEP).max(0.0)
}

/// Key caps for `keys` ending at `right`, centered on `mid`, like the Shortcuts page. Returns the
/// left edge of the first one, or `right` for no keys.
pub(crate) fn paint_caps(painter: &Painter, right: f32, mid: f32, keys: &str) -> f32 {
    let mut x = right;
    for key in chord_keys(keys).into_iter().rev() {
        if key == "to" {
            let at = pos2(x - CAP_STEP - 2.0, mid);
            painter.text(at, Align2::RIGHT_CENTER, key, body(TEXT_TAG), brand::faint());
            x = at.x
                - painter.layout_no_wrap(key.to_owned(), body(TEXT_TAG), brand::faint()).size().x;
            continue;
        }
        let width = cap_w(painter, key);
        let cap = Rect::from_min_size(pos2(x - width, mid - CAP_H / 2.0), vec2(width, CAP_H));
        let radius = CornerRadius::same(CAP_RADIUS);
        painter.rect_filled(cap, radius, brand::key_edge());
        let face = Rect::from_min_max(cap.min, cap.max - vec2(0.0, 1.0));
        painter.rect_filled(face, radius, brand::button());
        painter.text(face.center(), Align2::CENTER_CENTER, key, key_font(TEXT_TAG), brand::soft());
        x -= width + CAP_STEP;
    }
    if x == right { right } else { x + CAP_STEP }
}

/// The glyphs menu rows and hover actions draw themselves, so no font has to have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    Restart,
    More,
    Up,
    Down,
    Play,
    Stop,
}

/// Paints `glyph` in a `size` square centered on `center`.
pub(crate) fn paint_glyph(
    painter: &Painter,
    center: egui::Pos2,
    size: f32,
    glyph: Glyph,
    ink: Color32,
) {
    let unit = size / 16.0;
    let at = |x: f32, y: f32| center + vec2((x - 8.0) * unit, (y - 8.0) * unit);
    let stroke = Stroke::new(1.5 * unit.max(0.75), ink);
    match glyph {
        Glyph::Restart => {
            let arc: Vec<egui::Pos2> = (0..=21)
                .map(|step| {
                    let angle = (step as f32 * 15.0).to_radians();
                    at(8.0 + 5.0 * angle.cos(), 8.0 + 5.0 * angle.sin())
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            painter
                .add(egui::Shape::line(vec![at(13.0, 3.0), at(13.0, 5.5), at(10.5, 5.5)], stroke));
        }
        Glyph::More => {
            for x in [3.5, 8.0, 12.5] {
                painter.circle_filled(at(x, 8.0), 1.3 * unit, ink);
            }
        }
        Glyph::Up => {
            painter
                .add(egui::Shape::line(vec![at(4.0, 10.0), at(8.0, 6.0), at(12.0, 10.0)], stroke));
        }
        Glyph::Down => {
            painter
                .add(egui::Shape::line(vec![at(4.0, 6.0), at(8.0, 10.0), at(12.0, 6.0)], stroke));
        }
        Glyph::Play => {
            let corners = vec![at(5.0, 3.5), at(12.5, 8.0), at(5.0, 12.5)];
            painter.add(egui::Shape::convex_polygon(corners, ink, Stroke::new(1.0, ink)));
        }
        Glyph::Stop => {
            let square = Rect::from_min_max(at(4.5, 4.5), at(11.5, 11.5));
            painter.rect_filled(square, CornerRadius::same(2), ink);
        }
    }
}

/// `icon_button` with a painted glyph.
pub(crate) fn glyph_button(ui: &mut Ui, glyph: Glyph, tip: &str, size: Size) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(size.height(), size.height()), Sense::click());
    let paint = paint_body(ui, rect, &response, Look::Bare, true, size);
    paint_glyph(ui.painter(), rect.center(), 16.0, glyph, paint.ink);
    kelp_ui::widgets::focus_ring(ui, &response, f32::from(size.radius()));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut add: impl FnMut(&mut Ui)) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..egui::RawInput::default()
        };
        let _ = Context::default().run_ui(input, |ui| add(ui));
    }

    fn painted(out: &egui::FullOutput) -> Vec<(String, FontId, Color32, egui::Pos2)> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    let format = &text.galley.job.sections.first()?.format;
                    Some((
                        text.galley.text().to_owned(),
                        format.font_id.clone(),
                        format.color,
                        text.pos,
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// Glyphs, a picture's letter, two big greetings and the hour marks of the Amphetamine track.
    const OFF_SCALE: [(&str, f32); 8] = [
        ("agent_ready.rs", 24.0),
        ("welcome_view.rs", 30.0),
        ("amphetamine_menu.rs", 18.0),
        ("amphetamine_menu.rs", 10.5),
        ("broadcast_view.rs", 18.0),
        ("palette_view.rs", 18.0),
        ("settings_ui.rs", 18.0),
        ("settings_ui.rs", 30.0),
    ];

    fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }

    #[test]
    fn every_text_size_is_on_the_one_scale() {
        let scale = [TEXT_TAG, TEXT_SECONDARY, TEXT_BODY, TEXT_TITLE, TEXT_PAGE];
        let makers = ["body(", "heading(", "mono(", "proportional(", "font_semibold(", ".size("];
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 100);
        let mut odd = Vec::new();
        for path in files {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let shipped = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            if name.contains("tests") {
                continue;
            }
            for maker in makers {
                for after in shipped.split(maker).skip(1) {
                    let Some(size) =
                        after.split(')').next().and_then(|size| size.parse::<f32>().ok())
                    else {
                        continue;
                    };
                    if !scale.contains(&size) && !OFF_SCALE.contains(&(name.as_str(), size)) {
                        odd.push(format!("{name}: {size}"));
                    }
                }
            }
        }
        assert!(odd.is_empty(), "text sizes off the scale: {odd:?}");
    }

    #[test]
    fn key_caps_draw_a_letter_o_that_cannot_pass_for_a_zero() {
        let ctx = crate::fonts::test_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..egui::RawInput::default()
        };
        let mut widths = (0.0, 0.0);
        let out = ctx.run_ui(input, |ui| {
            paint_caps(ui.painter(), 300.0, 50.0, "Cmd+O");
            let _ = primary_button_keyed(ui, "Open", "Cmd+O", true, Size::Compact);
            let width = |key: &str| {
                ui.painter()
                    .layout_no_wrap(key.to_owned(), key_font(TEXT_TAG), brand::soft())
                    .size()
                    .x
            };
            widths = (width("O"), width("0"));
        });
        let caps: Vec<_> =
            painted(&out).into_iter().filter(|(text, ..)| text.ends_with('O')).collect();
        assert_eq!(caps.len(), 2, "{caps:?}");
        for (text, font, ..) in caps {
            assert_eq!(font.family, egui::FontFamily::Proportional, "{text}");
        }
        assert!(widths.0 > widths.1 + 1.0, "O {} vs 0 {}", widths.0, widths.1);
    }

    #[test]
    fn a_field_label_is_sentence_case_13_px_semibold_soft_at_the_left_edge() {
        let ctx = crate::fonts::test_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..egui::RawInput::default()
        };
        let (mut left, mut height) = (0.0, 0.0);
        let out = ctx.run_ui(input, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            left = ui.max_rect().left();
            let top = ui.cursor().top();
            field_label(ui, "Worktree name");
            height = ui.cursor().top() - top;
        });
        let labels = painted(&out);
        let [(text, font, ink, at)] = &labels[..] else { panic!("one label: {labels:?}") };
        assert_eq!(text, "Worktree name");
        assert_eq!((font.clone(), *ink), (heading(TEXT_SECONDARY), brand::soft()));
        assert!((at.x - left).abs() < 0.5, "{} vs {left}", at.x);
        assert_eq!(height, LABEL_H);
    }

    #[test]
    fn a_button_is_as_tall_as_its_size_whatever_its_look_and_label() {
        let mut sizes = Vec::new();
        run(|ui| {
            sizes.clear();
            for size in [Size::Tag, Size::Compact, Size::Regular] {
                for label in ["Ok", "A much longer label"] {
                    sizes.push((size, quiet_button(ui, label, true, size).rect.size()));
                }
                sizes.push((size, primary_button(ui, "Go", false, size).rect.size()));
                sizes.push((size, danger_button(ui, "Delete", size).rect.size()));
                sizes.push((
                    size,
                    primary_button_keyed(ui, "Start", "\u{2318}\u{21b5}", true, size).rect.size(),
                ));
            }
        });
        for (size, rect) in &sizes {
            assert_eq!(rect.y, size.height(), "{size:?}");
        }
        assert!(sizes[1].1.x > sizes[0].1.x);
    }

    #[test]
    fn an_icon_button_is_a_square_as_tall_as_its_size_with_no_fill_at_rest() {
        let mut rects = Vec::new();
        let mut fills = 0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(200.0, 100.0))),
            ..egui::RawInput::default()
        };
        let output = Context::default().run_ui(input, |ui| {
            rects.clear();
            for size in [Size::Tag, Size::Compact, Size::Regular] {
                rects.push((size, icon_button(ui, Icon::Close, "tip", size).rect.size()));
            }
        });
        for (size, rect) in &rects {
            assert_eq!((rect.x, rect.y), (size.height(), size.height()), "{size:?}");
        }
        for clipped in &output.shapes {
            if let egui::Shape::Rect(rect) = &clipped.shape {
                fills += usize::from(rect.fill != Color32::TRANSPARENT);
            }
        }
        assert_eq!(fills, 0, "an icon button rests without a fill");
    }

    #[test]
    fn each_size_is_the_height_text_and_corner_of_the_scale() {
        let table = [
            (Size::Tag, 20.0, 12.0, 10),
            (Size::Compact, 30.0, 13.0, 10),
            (Size::Regular, 36.0, 14.0, 10),
        ];
        for (size, height, font, radius) in table {
            assert_eq!(size.height(), height, "{size:?} height");
            assert_eq!(size.font(), font, "{size:?} font");
            assert_eq!(size.radius(), radius, "{size:?} radius");
        }
    }

    #[test]
    fn a_tag_is_drawn_as_tall_as_the_tag_size_and_a_button_as_tall_as_its_own() {
        let mut tag = Rect::NOTHING;
        let mut drawn = Vec::new();
        run(|ui| {
            drawn.clear();
            let (rect, _) = ui.allocate_exact_size(vec2(100.0, Size::Tag.height()), Sense::hover());
            tag = paint_tag(
                ui.painter(),
                (rect.left(), rect.center().y),
                "Claude",
                brand::teal(),
                TagFill::Line(brand::teal()),
            );
            for size in [Size::Tag, Size::Compact, Size::Regular] {
                drawn.push((size, quiet_button(ui, "Go", true, size).rect.height()));
            }
        });
        assert_eq!(tag.height(), 20.0);
        for (size, height) in drawn {
            assert_eq!(height, size.height(), "{size:?}");
        }
    }

    #[test]
    fn a_tag_is_as_wide_as_its_text_and_two_pads() {
        run(|ui| {
            let painter = ui.painter();
            let one = tag_width(painter, "3");
            let more = tag_width(painter, "Checks running");
            assert!(more > one);
            assert!(one >= 2.0 * Size::Tag.pad());
        });
    }

    #[test]
    fn padding_grows_a_button_and_a_key_cap_adds_its_width_and_a_gap() {
        let cases = [
            (Size::Regular, 40.0, None, 72.0),
            (Size::Compact, 40.0, None, 66.0),
            (Size::Regular, 40.0, Some(8.0), 72.0 + CAP_GAP + 22.0),
            (Size::Compact, 40.0, Some(30.0), 66.0 + CAP_GAP + 30.0 + 2.0 * CAP_PAD),
        ];
        for (size, label, key, want) in cases {
            assert_eq!(width_of(size, label, key), want, "{size:?} {key:?}");
        }
    }

    #[test]
    fn a_disabled_button_never_looks_hovered_or_pressed() {
        for (pressed, hovered) in [(false, false), (false, true), (true, true)] {
            assert_eq!(State::pick(false, pressed, hovered), State::Disabled);
        }
        let cases = [
            (false, false, State::Rest),
            (false, true, State::Hover),
            (true, true, State::Pressed),
            (true, false, State::Pressed),
        ];
        for (pressed, hovered, want) in cases {
            assert_eq!(State::pick(true, pressed, hovered), want, "{pressed} {hovered}");
        }
    }

    #[test]
    fn each_look_has_the_colors_it_promises() {
        let quiet = paint_of(Look::Quiet, State::Rest);
        assert_eq!(
            (quiet.fill, quiet.line, quiet.ink),
            (Color32::TRANSPARENT, brand::field_line(), brand::text())
        );
        let primary = paint_of(Look::Primary, State::Rest);
        assert_eq!(
            (primary.fill, primary.line, primary.ink),
            (Color32::TRANSPARENT, brand::teal(), brand::teal_text())
        );
        assert_ne!(primary.cap, primary.fill);
        assert_eq!(paint_of(Look::Danger, State::Rest).fill, Color32::TRANSPARENT);
        let danger = paint_of(Look::Danger, State::Rest);
        assert_eq!((danger.ink, danger.line), (brand::red(), brand::red().gamma_multiply(0.6)));
        assert_eq!(paint_of(Look::Danger, State::Hover).fill, brand::red_fill());
        for look in [Look::Quiet, Look::Primary, Look::Danger] {
            assert_ne!(paint_of(look, State::Rest), paint_of(look, State::Hover), "{look:?} hover");
            assert_ne!(
                paint_of(look, State::Hover),
                paint_of(look, State::Pressed),
                "{look:?} pressed"
            );
            let off = paint_of(look, State::Disabled);
            assert!(off.ink.a() < 120, "{look:?} disabled ink is 40%: {}", off.ink.a());
        }
    }

    #[test]
    fn a_disabled_button_is_never_clicked() {
        let mut clicked = false;
        run(|ui| clicked |= quiet_button(ui, "Send", false, Size::Regular).clicked());
        assert!(!clicked);
    }

    #[test]
    fn a_footer_right_aligns_its_buttons_8_px_apart_on_one_baseline() {
        let mut rects = Vec::new();
        let mut footer = Rect::NOTHING;
        run(|ui| {
            rects.clear();
            footer = ui.max_rect();
            footer_row(ui, &[("Esc", "cancels")], |ui| {
                rects.push(primary_button(ui, "Go", true, Size::Regular).rect);
                rects.push(quiet_button(ui, "Cancel", true, Size::Regular).rect);
            });
        });
        assert_eq!(rects[0].center().y, rects[1].center().y);
        assert_eq!(rects[1].right() + 8.0, rects[0].left());
        assert_eq!(rects[0].right(), footer.right());
    }

    fn footer_rects(width: f32, hint: &[Hint]) -> (Rect, Vec<(String, Rect)>, f32) {
        let mut buttons = Rect::NOTHING;
        let mut left = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 200.0))),
            ..egui::RawInput::default()
        };
        let out = Context::default().run_ui(input, |ui| {
            left = ui.max_rect().left();
            footer_row(ui, hint, |ui| {
                buttons = primary_button(ui, "Go", true, Size::Regular).rect;
                buttons = buttons.union(quiet_button(ui, "Cancel", true, Size::Regular).rect);
            });
        });
        let texts = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
                }
                _ => None,
            })
            .filter(|(text, _)| !["Go", "Cancel", Icon::Close.glyph()].contains(&text.as_str()))
            .collect();
        (buttons, texts, left)
    }

    #[test]
    fn a_footer_hint_sits_left_of_the_buttons_on_their_row() {
        let (buttons, hint, left) = footer_rects(600.0, &[("Esc", "cancels")]);
        let words = &hint.iter().find(|(text, _)| text == "cancels").unwrap().1;
        let keys = &hint.iter().find(|(text, _)| text == "Esc").unwrap().1;
        assert!(words.right() < buttons.left());
        assert!(keys.right() < words.left());
        assert!((words.center().y - buttons.center().y).abs() < 1.0);
        assert!((keys.center().y - buttons.center().y).abs() < 2.0);
        assert!(
            keys.left() >= left && keys.left() - left < CAP_PAD + 3.0,
            "{} vs {left}",
            keys.left()
        );
    }

    #[test]
    fn a_footer_hint_the_buttons_leave_no_room_for_goes_under_the_row() {
        let long = [
            ("Enter", "deletes the branch"),
            ("Esc", "cancels"),
            ("", "nothing happens until you pick"),
        ];
        let (buttons, hint, _) = footer_rects(260.0, &long);
        assert_ne!(hint.len(), 0);
        for (text, rect) in hint {
            assert!(rect.top() >= buttons.bottom(), "{text}: {rect:?}");
        }
    }

    #[test]
    fn hint_parts_are_key_caps_and_words_with_one_dot_between_them() {
        let (_, hint, _) =
            footer_rects(600.0, &[("Enter", "opens"), ("Esc", "cancels"), ("", "a note")]);
        let texts: Vec<&str> = hint.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["Enter", "opens", "\u{b7}", "Esc", "cancels", "\u{b7}", "a note"]);
        let xs: Vec<f32> = hint.iter().map(|(_, rect)| rect.left()).collect();
        assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "{xs:?}");
    }

    #[test]
    fn a_dialog_takes_one_of_two_widths() {
        let ctx = crate::fonts::test_context();
        for width in [DialogWidth::Narrow, DialogWidth::Medium] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))),
                ..egui::RawInput::default()
            };
            let mut seen = 0.0;
            let _ = ctx.run_ui(input, |ui| {
                let modal = dialog_frame(ui.ctx(), Id::new("w"), "Title", width, |_| {});
                seen = modal.response.rect.width() - 2.0;
            });
            assert_eq!(seen, width.px(), "{width:?}");
        }
        let all = [DialogWidth::Narrow, DialogWidth::Medium].map(DialogWidth::px);
        assert_eq!(all, [480.0, 640.0]);
    }

    #[test]
    fn a_pinned_dialog_keeps_its_header_and_footer_in_a_short_window() {
        let ctx = crate::fonts::test_context();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 400.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..egui::RawInput::default() };
        let mut card = Rect::NOTHING;
        let mut ok = Rect::NOTHING;
        let mut state = ();
        let mut frame = || {
            ctx.run_ui(input.clone(), |ui| {
                let modal = dialog_pinned(
                    ui.ctx(),
                    Id::new("tall"),
                    "Title",
                    DialogWidth::Medium,
                    &mut state,
                    |ui, ()| {
                        for n in 0..60 {
                            ui.label(format!("row {n}"));
                        }
                    },
                    |ui, ()| {
                        footer_row(ui, &[("Esc", "closes")], |ui| {
                            ok = quiet_button(ui, "Ok", true, Size::Regular).rect;
                        });
                    },
                );
                card = modal.response.rect;
            })
        };
        let _ = frame();
        let _ = frame();
        assert!(card.height() <= 400.0 - WINDOW_MARGIN + 1.0, "{card:?}");
        assert!(screen.contains_rect(card), "{card:?}");
        assert!(ok.bottom() <= card.bottom() && ok.top() > card.top() + DIALOG_HEADER_H, "{ok:?}");
    }

    #[test]
    fn a_long_path_is_cut_at_its_start_to_the_room_and_a_short_one_is_left_alone() {
        let ctx = crate::fonts::test_context();
        let font = mono(TEXT_TAG);
        let long = "~/Git/Hoboware/a-very-long-folder-name/with/many/more/folders/kelp";
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            let width = |text: &str| {
                painter.layout_no_wrap(text.to_owned(), font.clone(), brand::text()).size().x
            };
            let cut = fit_path(painter, "Clones to ", long, &font, 220.0);
            assert!(cut.starts_with("Clones to \u{2026}/") && cut.ends_with("/kelp"), "{cut}");
            assert!(width(&cut) <= 220.0, "{cut}");
            assert_eq!(fit_path(painter, "", "~/kelp", &font, 220.0), "~/kelp");
        });
    }

    #[test]
    fn a_hint_needs_its_width_and_a_gap_before_the_buttons() {
        let cases = [
            (0.0, 100.0, 116.0, true),
            (0.0, 100.0, 115.0, false),
            (8.0, 100.0, 124.0, true),
            (8.0, 100.0, 50.0, false),
        ];
        for (left, width, buttons_left, want) in cases {
            assert_eq!(hint_fits(left, width, buttons_left), want, "{left} {width} {buttons_left}");
        }
    }

    #[test]
    fn badges_use_the_brand_hues_and_unknown_clis_fall_back_to_muted() {
        assert_eq!(badge_colors("claude"), brand::claude_badge());
        assert_eq!(badge_colors("gemini"), brand::gemini_badge());
        assert_eq!(badge_colors("other"), (brand::button(), brand::muted()));
        assert_eq!(badge_letter("copilot"), "P");
        assert_eq!(badge_letter("zed"), "Z");
    }

    fn esc_frame(ctx: &Context, text: bool) -> bool {
        let key = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput { events: vec![key], ..egui::RawInput::default() };
        let mut taken = false;
        let _ = ctx.run_ui(input, |_| taken = esc_left_a_widget(ctx, text));
        taken
    }

    fn held(ctx: &Context, any: bool, not_text: bool) {
        ctx.data_mut(|data| data.insert_temp(held_id(), Held { any, not_text }));
    }

    #[test]
    fn esc_is_left_alone_when_no_widget_held_the_keyboard() {
        let ctx = Context::default();
        held(&ctx, false, false);
        assert!(!esc_left_a_widget(&ctx, true));
        assert!(!esc_left_a_widget(&ctx, false));
        assert!(!esc_frame(&ctx, true));
        assert!(!esc_frame(&ctx, false));
    }

    #[test]
    fn esc_is_used_up_by_a_widget_that_held_the_keyboard() {
        let ctx = Context::default();
        held(&ctx, true, true);
        assert!(esc_frame(&ctx, false));
        assert!(esc_frame(&ctx, true));
    }

    #[test]
    fn esc_in_a_text_field_is_left_to_its_own_owner_unless_asked() {
        let ctx = Context::default();
        held(&ctx, true, false);
        assert!(!esc_frame(&ctx, false));
        assert!(esc_frame(&ctx, true));
    }

    #[test]
    fn a_chord_is_one_cap_per_key_and_a_range_keeps_its_to() {
        let cases: [(&str, Vec<&str>); 4] = [
            ("Cmd+Shift+P", vec!["Cmd", "Shift", "P"]),
            ("Cmd+1 to 9", vec!["Cmd", "1", "to", "9"]),
            ("Ctrl+,", vec!["Ctrl", ","]),
            ("", vec![]),
        ];
        for (keys, want) in cases {
            assert_eq!(chord_keys(keys), want, "{keys:?}");
        }
    }

    #[test]
    fn caps_end_at_the_right_edge_and_take_the_width_caps_width_says() {
        let ctx = crate::fonts::test_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(600.0, 200.0))),
            ..egui::RawInput::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            for keys in ["Cmd+O", "Cmd+Shift+Left", "Cmd+1 to 9", ""] {
                let width = caps_width(ui.painter(), keys);
                let left = paint_caps(ui.painter(), 500.0, 20.0, keys);
                assert!((500.0 - width - left).abs() < 0.01, "{keys:?}: {width} {left}");
            }
            assert_eq!(caps_width(ui.painter(), ""), 0.0);
        });
    }

    #[test]
    fn a_selected_row_is_one_tint_and_a_hovered_one_a_fainter_tint() {
        assert_eq!(selection_fill(true, false), Some(brand::segment_on()));
        assert_eq!(selection_fill(true, true), Some(brand::segment_on()));
        assert_eq!(selection_fill(false, true), Some(brand::segment_on().gamma_multiply(0.6)));
        assert_eq!(selection_fill(false, false), None);
        assert_ne!(selection_fill(false, true), selection_fill(true, false));
    }

    #[test]
    fn a_selected_name_is_teal_and_any_other_keeps_its_ink() {
        assert_eq!(selected_ink(true, brand::text()), brand::teal_text());
        assert_eq!(selected_ink(false, brand::text()), brand::text());
    }

    #[test]
    fn a_one_line_row_cuts_the_name_first_and_keeps_two_fifths_of_the_room_for_a_long_detail() {
        let cases = [
            (300.0, 100.0, 80.0, DETAIL_LESS, (100.0, 80.0)),
            (300.0, 400.0, 80.0, DETAIL_LESS, (300.0, 0.0)),
            (300.0, 400.0, 200.0, DETAIL_LESS, (300.0, 0.0)),
            (150.0, 100.0, 80.0, DETAIL_LESS, (150.0, 0.0)),
            (180.0, 100.0, 80.0, DETAIL_LESS, (100.0, 70.0)),
            (300.0, 400.0, 200.0, 0.65, (95.0, 195.0)),
            (300.0, 40.0, 400.0, DETAIL_LESS, (40.0, 250.0)),
        ];
        for (total, name, detail, share, want) in cases {
            assert_eq!(face_line_room(total, name, detail, share), want, "{total} {name} {detail}");
        }
    }

    #[test]
    fn a_face_line_keeps_the_name_left_and_the_detail_and_key_at_the_right() {
        let ctx = crate::fonts::test_context();
        let mut rects = [Rect::NOTHING; 2];
        let mut row = Rect::NOTHING;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
                ..egui::RawInput::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(300.0, FACE_LINE_H), Sense::hover());
                let line = FaceLine {
                    cli: "claude",
                    name: "Builder",
                    detail: "opus \u{b7} medium",
                    key: Some("1"),
                    detail_share: DETAIL_LESS,
                    name_ink: brand::text(),
                    detail_ink: brand::muted(),
                    reserve: 0.0,
                };
                rects = paint_face_line(ui.painter(), rect, &line);
                row = rect;
            });
        }
        assert!(rects[1].right() < row.right() - 10.0, "the key cap sits right of the detail");
        assert!(rects[0].left() > row.left() + 10.0 + FACE);
        assert!(rects[0].right() < rects[1].left());
    }

    #[test]
    fn a_status_chip_is_the_dot_and_each_run_with_the_same_gap_and_edges() {
        let dot = CHIP_PAD_LEFT + CHIP_DOT + CHIP_GAP + CHIP_PAD_RIGHT;
        assert_eq!(chip_width(&[]), dot);
        assert_eq!(chip_width(&[50.0]), dot + 50.0);
        assert_eq!(chip_width(&[50.0, 30.0]) - chip_width(&[50.0]), CHIP_GAP + 30.0);
    }

    #[test]
    fn a_status_chip_is_an_outline_with_a_dot_and_fills_nothing() {
        let ctx = crate::fonts::test_context();
        let mut kinds = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))),
                ..egui::RawInput::default()
            };
            let out = ctx.run_ui(input, |ui| {
                let parts = [ChipPart { text: "Update stuck", ink: brand::soft() }];
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(160.0, 28.0));
                paint_status_chip(ui.painter(), rect, &parts, brand::orange(), brand::field_line());
            });
            kinds = out
                .shapes
                .iter()
                .map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect) => {
                        format!("rect filled {}", rect.fill != Color32::TRANSPARENT)
                    }
                    egui::Shape::Circle(_) => "circle".to_owned(),
                    egui::Shape::Text(_) => "text".to_owned(),
                    other => format!("{other:?}"),
                })
                .collect();
        }
        assert_eq!(kinds, ["rect filled false", "circle", "text"]);
    }

    #[test]
    fn a_glyph_button_is_a_square_as_tall_as_its_size() {
        let mut sizes = Vec::new();
        run(|ui| {
            sizes.clear();
            for size in [Size::Tag, Size::Compact, Size::Regular] {
                sizes.push((size, glyph_button(ui, Glyph::More, "more", size).rect.size()));
            }
        });
        for (size, rect) in sizes {
            assert_eq!((rect.x, rect.y), (size.height(), size.height()), "{size:?}");
        }
    }

    #[test]
    fn a_menu_row_is_as_wide_as_the_menu_and_a_disabled_one_takes_no_click() {
        let mut rows = Vec::new();
        run(|ui| {
            rows.clear();
            ui.set_width(300.0);
            rows.push(menu_row(ui, MENU_ROW_H, false, true));
            rows.push(menu_row(ui, MENU_ROW_H, true, false));
        });
        for (rect, _) in &rows {
            assert_eq!((rect.width(), rect.height()), (300.0, MENU_ROW_H));
        }
        assert!(rows[0].1.sense.senses_click());
        assert!(!rows[1].1.sense.senses_click());
    }
}
