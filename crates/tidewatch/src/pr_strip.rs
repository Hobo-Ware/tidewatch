//! The pull request chip of the chat header (PLAN.md, D4 follow-up): the number and its state, and
//! a popover with the title, the pills, Open on GitHub and the tab's GitHub mode.

use egui::{
    Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use tidewatch_core::github_forwarder::Why;
use tidewatch_core::pr_status::{Decision, State, Summary, SummaryChecks, Tone};
use tidewatch_core::prefs::{AutoJob, GithubPrefs, PrMode};

use crate::brand;
use crate::pr_card_model::Icon;
use crate::pr_cards_view::paint_icon;
use crate::pr_watch::SLOW_SECS;
use crate::screen_kit::{
    Size, TEXT_BODY, TEXT_SECONDARY, TEXT_TAG, TagFill, body, paint_tag, primary_button, tag_width,
};
use crate::segmented;

const CHEVRON_ROOM: f32 = 14.0;
const DOT_ROOM: f32 = 14.0;
const POPOVER_PAD: f32 = 14.0;
const POPOVER_W: f32 = 420.0;
/// A merged or closed pull request's strip goes this long after GitHub's merge or close time.
const ENDED_STRIP_MS: i64 = 60 * 60 * 1000;

pub(crate) struct Strip<'a> {
    pub(crate) summary: &'a Summary,
    pub(crate) policy: GithubPrefs,
    pub(crate) dev_open_popover: bool,
    /// What the number's tooltip says about how the card hears from GitHub (see `updates_line`).
    pub(crate) updates: String,
}

/// `Live from GitHub` while the repository's forwarder delivers, else how often Tidewatch looks and,
/// when the forwarder fell back, why.
pub(crate) fn updates_line(live: bool, why: Option<Why>) -> String {
    if live {
        return "Live from GitHub".to_owned();
    }
    let every = format!("Checking every {} min", (SLOW_SECS / 60.0).round());
    match why {
        Some(why) => format!("{every} ({})", why.text()),
        None => every,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Open(String),
    Policy(GithubPrefs),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pill {
    pub(crate) text: String,
    pub(crate) tone: Tone,
    pub(crate) outlined: bool,
}

fn state_pill(state: State) -> Option<Pill> {
    let (text, tone) = match state {
        State::Open => return None,
        State::Merged => ("Merged", Tone::Good),
        State::Closed => ("Closed", Tone::Bad),
    };
    Some(Pill { text: text.to_owned(), tone, outlined: true })
}

/// The pills of a pull request, most important first.
pub(crate) fn pills(summary: &Summary) -> Vec<Pill> {
    let mut pills: Vec<Pill> = state_pill(summary.state).into_iter().collect();
    let mut add =
        |text: &str, tone| pills.push(Pill { text: text.to_owned(), tone, outlined: false });
    if summary.state == State::Open {
        match summary.checks {
            SummaryChecks::Running => add("Checks running", Tone::Warn),
            SummaryChecks::Failed => add("Checks failed", Tone::Bad),
            SummaryChecks::Passed => add("Checks passed", Tone::Good),
            SummaryChecks::None => {}
        }
        match summary.decision {
            Decision::ChangesRequested => add("Changes requested", Tone::Warn),
            Decision::Approved => add("Approved", Tone::Good),
            Decision::None | Decision::ReviewRequired => {}
        }
        if summary.conflicting {
            add("Conflicts", Tone::Warn);
        }
    }
    if summary.comments > 0 {
        let noun = if summary.comments == 1 { "comment" } else { "comments" };
        add(&format!("{} {noun}", summary.comments), Tone::Quiet);
    }
    pills
}

/// Open pull requests always have a strip. A merged or closed one keeps it for an hour after GitHub's
/// merge or close time, and loses it when that time is unknown.
pub(crate) fn shows(state: State, ended_at_ms: Option<i64>, now_ms: i64) -> bool {
    match state {
        State::Open => true,
        State::Merged | State::Closed => {
            ended_at_ms.is_some_and(|ended| now_ms - ended < ENDED_STRIP_MS)
        }
    }
}

pub(crate) fn mode_label(mode: PrMode) -> &'static str {
    match mode {
        PrMode::Ask => "Ask me",
        PrMode::Auto => "Auto",
        PrMode::Off => "Off",
    }
}

pub(crate) fn tone_ink(tone: Tone) -> Color32 {
    match tone {
        Tone::Bad => brand::red(),
        Tone::Warn => brand::amber(),
        Tone::Good => brand::green(),
        Tone::Quiet => brand::soft(),
        Tone::Waiting => brand::blue(),
    }
}

pub(crate) struct JobRow {
    pub(crate) which: AutoJob,
    pub(crate) label: &'static str,
}

pub(crate) const JOBS: [JobRow; 3] = [
    JobRow { which: AutoJob::FailedChecks, label: "Fix failed checks, with the failing log lines" },
    JobRow { which: AutoJob::Reviews, label: "Answer review comments and requested changes" },
    JobRow { which: AutoJob::Conflicts, label: "Fix merge conflicts with the base branch" },
];

const MODES: [(PrMode, &str); 3] =
    [(PrMode::Ask, "Ask me"), (PrMode::Auto, "Auto"), (PrMode::Off, "Off")];

fn mode_help(mode: PrMode) -> &'static str {
    match mode {
        PrMode::Ask => "Ask me shows a card and does nothing until you click.",
        PrMode::Auto => {
            "Auto does the ticked jobs by itself, only when the agent is idle, at most 3 times per PR. It tells the agent each time."
        }
        PrMode::Off => "Off stops looking at this pull request.",
    }
}

/// What the chip says about the pull request: `Checks failed`, `Merged`, or just that it is open.
fn headline(summary: &Summary) -> (Tone, &'static str) {
    match summary.state {
        State::Merged => (Tone::Good, "Merged"),
        State::Closed => (Tone::Bad, "Closed"),
        State::Open => summary.headline().unwrap_or((Tone::Quiet, "open")),
    }
}

/// The pull request chip of the chat header, its right edge at `right`: a dot in the state's
/// color, `#42 checks failed` (the number alone when `room` is short) and the popover with the
/// rest. Returns where the chip starts and what was picked.
pub(crate) fn show_chip(
    ui: &mut Ui,
    (right, y): (f32, f32),
    room: f32,
    strip: &Strip<'_>,
) -> (f32, Option<Action>) {
    let (tone, word) = headline(strip.summary);
    let number = format!("#{}", strip.summary.number);
    let whole = format!("{number} {}", word.to_lowercase());
    let font = body(Size::Compact.font());
    let width_of = |ui: &Ui, text: &str| {
        let words = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), brand::soft());
        DOT_ROOM + words.size().x + CHEVRON_ROOM + 2.0 * Size::Compact.pad()
    };
    let text = if width_of(ui, &whole) <= room { whole } else { number };
    let width = width_of(ui, &text);
    let rect = Rect::from_min_size(
        pos2(right - width, y - Size::Compact.height() / 2.0),
        vec2(width, Size::Compact.height()),
    );
    let response = ui.interact(rect, ui.id().with("pr-chip"), Sense::click());
    let hot = response.hovered();
    let painter = ui.painter();
    let line = if hot { brand::teal().gamma_multiply(0.5) } else { brand::field_line() };
    painter.rect_stroke(
        rect,
        CornerRadius::same(Size::Compact.radius()),
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let ink = if hot { brand::text() } else { brand::soft() };
    let x = rect.left() + Size::Compact.pad();
    painter.circle_filled(pos2(x + 3.5, y), 3.5, tone_ink(tone));
    painter.text(pos2(x + DOT_ROOM, y), Align2::LEFT_CENTER, text, font.clone(), ink);
    let chevron = pos2(rect.right() - Size::Compact.pad() - 3.0, y);
    let stroke = Stroke::new(1.3, ink);
    painter.line_segment([chevron + vec2(-3.0, -1.5), chevron + vec2(0.0, 1.5)], stroke);
    painter.line_segment([chevron + vec2(0.0, 1.5), chevron + vec2(3.0, -1.5)], stroke);
    kelp_ui::widgets::focus_ring(ui, &response, f32::from(Size::Compact.radius()));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!(
        "{}\n{}. {}",
        strip.summary.title,
        mode_label(strip.policy.mode),
        strip.updates
    ));
    if strip.dev_open_popover {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&response));
    }
    (rect.left(), popover(&response, strip))
}

/// The pull request's title and everything GitHub says about it, over the mode the tab has.
fn about(ui: &mut Ui, strip: &Strip<'_>) -> Option<Action> {
    let summary = strip.summary;
    let icon = match summary.state {
        State::Open => (Icon::Opened, brand::teal()),
        State::Merged => (Icon::Merged, brand::teal()),
        State::Closed => (Icon::Closed, brand::muted()),
    };
    ui.horizontal(|ui| {
        let (mark, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
        paint_icon(ui.painter(), mark.center(), icon.0, icon.1);
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("#{} {}", summary.number, summary.title))
                    .size(TEXT_BODY)
                    .color(brand::text()),
            )
            .wrap(),
        );
    });
    let pills = pills(summary);
    if !pills.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for pill in pills {
                let ink = tone_ink(pill.tone);
                let width = tag_width(ui.painter(), &pill.text);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(width, Size::Tag.height()), Sense::hover());
                let fill = if pill.outlined {
                    TagFill::Line(ink.gamma_multiply(0.6))
                } else {
                    TagFill::Tint(ink.gamma_multiply(0.12))
                };
                paint_tag(ui.painter(), (rect.left(), rect.center().y), &pill.text, ink, fill);
            }
        });
    }
    let mut action = None;
    ui.horizontal(|ui| {
        if primary_button(ui, "Open on GitHub", true, Size::Compact).clicked() {
            action = Some(Action::Open(summary.url.clone()));
            ui.close();
        }
        ui.label(egui::RichText::new(&strip.updates).size(TEXT_SECONDARY).color(brand::faint()));
    });
    action
}

fn popover(chip: &Response, strip: &Strip<'_>) -> Option<Action> {
    let policy = strip.policy;
    let mut action = None;
    egui::Popup::menu(chip).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(
        |ui| {
            egui::Frame::NONE.inner_margin(POPOVER_PAD).show(ui, |ui| {
                ui.set_width(POPOVER_W);
                ui.spacing_mut().item_spacing.y = 10.0;
                action = about(ui, strip);
                crate::screen_kit::menu_divider(ui);
                ui.label(
                    egui::RichText::new("What Tidewatch does when GitHub changes")
                        .size(TEXT_SECONDARY)
                        .color(brand::soft()),
                );
                let labels: Vec<&str> = MODES.iter().map(|(_, label)| *label).collect();
                let active = MODES.iter().position(|(mode, _)| *mode == policy.mode).unwrap_or(0);
                if let Some(index) = segmented::inline(ui, Id::new("pr-mode"), &labels, active) {
                    action = Some(Action::Policy(GithubPrefs { mode: MODES[index].0, ..policy }));
                }
                ui.label(
                    egui::RichText::new(mode_help(policy.mode))
                        .size(TEXT_SECONDARY)
                        .color(brand::soft()),
                );
                ui.label(
                    egui::RichText::new(if policy.mode == PrMode::Auto {
                        "AUTO DOES"
                    } else {
                        "WHEN SET TO AUTO"
                    })
                    .size(TEXT_TAG)
                    .extra_letter_spacing(0.8)
                    .color(brand::faint()),
                );
                for job in JOBS {
                    let on = policy.allows(job.which);
                    if tick_row(ui, job.label, on) {
                        action = Some(Action::Policy(policy.with(job.which, !on)));
                    }
                }
                ui.label(
                    egui::RichText::new("Default for new tabs: Settings, General, GitHub")
                        .size(TEXT_SECONDARY)
                        .color(brand::faint()),
                );
                if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                    ui.close();
                }
            });
        },
    );
    action
}

fn tick_row(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let boxed = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(16.0, 16.0));
    let painter = ui.painter();
    if on {
        painter.rect_filled(boxed, CornerRadius::same(4), brand::teal());
        let stroke = Stroke::new(1.8, brand::key_edge());
        painter.line_segment(
            [boxed.center() + vec2(-4.0, 0.5), boxed.center() + vec2(-1.2, 3.3)],
            stroke,
        );
        painter.line_segment(
            [boxed.center() + vec2(-1.2, 3.3), boxed.center() + vec2(4.2, -3.0)],
            stroke,
        );
    } else {
        painter.rect_stroke(
            boxed,
            CornerRadius::same(4),
            Stroke::new(1.0, brand::field_line()),
            StrokeKind::Inside,
        );
    }
    painter.text(
        pos2(boxed.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        body(TEXT_BODY),
        brand::text(),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests;
