//! The chat header: the agent's name, its state, who runs it, the facts that have room, its pull
//! request, the one next step, and the view choice.

use egui::{Color32, Rect, Ui, pos2};
use stdusk_egui::colors;
use tidewatch_core::status::{AgentStatus, Reason};

use crate::brand;
use crate::icons::{self, Icon};
use crate::layout::CHROME_H;
use crate::next_step::{Next, Step};
use crate::pane::{AgentTab, FirstPrompt, Pane};
use crate::pr_strip;
use crate::reader::Shown;
use crate::reader_view::ellipsized;
use crate::screen_kit::{
    Size, TEXT_TAG, body, button_width, heading, mono, primary_button, primary_icon_button,
};
use crate::segmented;
use crate::status_view;
use crate::token_budget::Mark;
use tidewatch_core::panel_view::Tone;

pub(crate) const HEIGHT: f32 = CHROME_H;
const LEFT_PAD: f32 = 10.0;
const RIGHT_PAD: f32 = 6.0;
const FACT_GAP: f32 = 16.0;
const FACT_FONT: f32 = 13.0;
const ACTION_GAP: f32 = 8.0;
const NAME_FONT: f32 = 15.0;
/// What the pull request chip leaves for the dot and the agent's name.
const NAME_ROOM: f32 = 170.0;
/// What the pull request's chip needs at its shortest, `#1234` and its arrow.
const CHIP_ROOM: f32 = 92.0;
const VIEWS: [(Icon, &str); 2] =
    [(Icon::Reader, "Chat"), (Icon::Terminal, "The agent's own terminal")];

/// One thing the strip says about the tab after who runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// The stage the work is in: `Build · stage 2 of 3`.
    Stage(String),
    /// The lead job: `21% \u{b7} 1h 39m`.
    Job(String),
    /// `Review: 3 notes`: a click brings the review into view.
    Review(String),
    Tokens(Mark),
    /// The branch, with where it forked from in the tooltip.
    Branch {
        name: String,
        base: Option<String>,
    },
    Hint(&'static str),
}

/// `agent/sunny-reef from main`, or just the branch when no base is known.
pub(crate) fn place(branch: &str, base: Option<&str>) -> String {
    base.map_or_else(|| branch.to_owned(), |base| format!("{branch} from {base}"))
}

/// Which facts of these widths fit in `room`, in order, a `gap` before each: one that does not
/// fit is left out and the next, narrower one may still fit.
fn fitting(widths: &[f32], room: f32, gap: f32) -> Vec<bool> {
    let mut used = 0.0;
    widths
        .iter()
        .map(|width| {
            let fits = used + gap + width <= room;
            if fits {
                used += gap + width;
            }
            fits
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    /// The name the chat list gives the tab.
    pub(crate) name: String,
    pub(crate) label: &'static str,
    /// Said after the label in a quieter color: when a paused agent goes on.
    pub(crate) note: Option<String>,
    pub(crate) tone: Tone,
    pub(crate) ready: bool,
    pub(crate) who: String,
    /// The profile alone, what the chip says; `who` is its tooltip.
    pub(crate) profile: String,
    pub(crate) reader_on: bool,
    pub(crate) reader_available: bool,
    pub(crate) facts: Vec<Fact>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Reader,
    Terminal,
}

/// What the line asks for this frame.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Out {
    pub(crate) choice: Option<Choice>,
    pub(crate) open_review: bool,
    pub(crate) step: Option<Step>,
    pub(crate) pr: Option<pr_strip::Action>,
}

/// A tab that waits for its first message with its agent up, or still printing its banner.
pub(crate) fn is_ready(first_prompt: FirstPrompt, tone: Tone) -> bool {
    first_prompt == FirstPrompt::Awaiting
        && matches!(tone, Tone::Working | Tone::Done | Tone::Shell)
}

/// The line of an agent tab. `None` for the rest.
pub(crate) fn line_of<T>(
    pane: &Pane<T>,
    shown: Shown,
    reader_available: bool,
    cli_name: &str,
) -> Option<Line> {
    let agent = pane.agent.as_ref()?;
    let ready = is_ready(agent.first_prompt, agent.run.shown_tone());
    let tone = agent.run.shown_tone();
    let level = agent.launched.as_ref().map(|launched| launched.level.label());
    let who = [Some(agent.agent_name.as_str()), Some(cli_name), level]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    Some(Line {
        name: String::new(),
        label: label_of(agent, ready, tone),
        note: None,
        tone,
        ready,
        who,
        profile: agent.agent_name.clone(),
        reader_on: shown == Shown::Reader,
        reader_available,
        facts: Vec::new(),
    })
}

const UNREPORTED: &str = "Quiet since the restart, auto-sends wait";
pub(crate) const PAUSED: &str = "Paused, usage limit";

fn label_of(agent: &AgentTab, ready: bool, tone: Tone) -> &'static str {
    if ready {
        "Ready"
    } else if *agent.run.status() == AgentStatus::Paused {
        PAUSED
    } else if agent.run.unreported() && *agent.run.status() == AgentStatus::NeedsYou(Reason::Quiet)
    {
        UNREPORTED
    } else {
        status_view::label(tone)
    }
}

fn dot_color(line: &Line) -> Color32 {
    if line.ready {
        return brand::teal();
    }
    status_view::color(line.tone).unwrap_or_else(colors::dim)
}

/// What the right end of the header offers about the work, filled by `app/bar.rs`.
pub(crate) struct Delivery<'a> {
    pub(crate) next: Option<&'a Next>,
    pub(crate) pr: Option<pr_strip::Strip<'a>>,
}

pub(crate) fn show(ui: &mut Ui, rect: Rect, line: &Line, delivery: &Delivery<'_>) -> Out {
    let y = rect.center().y;
    let mut out = Out::default();
    let mut right = rect.right() - RIGHT_PAD;
    if line.reader_available {
        let active = usize::from(!line.reader_on);
        let id = ui.id().with("status-line");
        let switch = segmented::show_icons(ui, id, right, y, &VIEWS, active);
        out.choice = switch.clicked.map(|index| [Choice::Reader, Choice::Terminal][index.min(1)]);
        right = switch.left - ACTION_GAP;
    }
    let left = rect.left() + LEFT_PAD + 4.0;
    if let Some(next) = delivery.next {
        let chip_w = if delivery.pr.is_some() { CHIP_ROOM } else { 0.0 };
        let room = right - left - NAME_ROOM - chip_w;
        let (start, step) = show_next(ui, (right, y), room, next);
        right = start - ACTION_GAP;
        out.step = step;
    }
    if let Some(strip) = &delivery.pr {
        let room = right - left - NAME_ROOM;
        let (start, action) = pr_strip::show_chip(ui, (right, y), room, strip);
        right = start - ACTION_GAP;
        out.pr = action;
    }
    let painter = ui
        .painter()
        .with_clip_rect(Rect::from_min_max(rect.min, pos2(right.max(left), rect.bottom())));
    let tone = dot_color(line);
    painter.circle_filled(pos2(left + 4.0, y), 8.0, tone.gamma_multiply(0.15));
    painter.circle_filled(pos2(left + 4.0, y), 4.0, tone);
    let mut x = left + 18.0;
    let name =
        ellipsized(&painter, &line.name, heading(NAME_FONT), brand::text(), (right - x).max(0.0));
    painter.galley(pos2(x, y - name.size().y / 2.0), name.clone(), brand::text());
    x += name.size().x + 12.0;
    let x = quiet_text(ui, &painter, pos2(x, y), line, right);
    out.open_review = draw_facts(ui, &painter, (x, right), y, &line.facts);
    out
}

/// The button, or what was just asked, with its right edge at `right`: only its icon when its
/// words need more than `room`. Returns where it starts.
fn show_next(ui: &mut Ui, (right, y): (f32, f32), room: f32, next: &Next) -> (f32, Option<Step>) {
    match next {
        Next::Button { label, tip, step } => {
            let full = button_width(ui, label, Size::Compact);
            let icon = icons::of_words(label).filter(|_| full > room);
            let width = if icon.is_some() { Size::Compact.height() } else { full };
            let rect = Rect::from_min_size(
                pos2(right - width, y - Size::Compact.height() / 2.0),
                egui::vec2(width, Size::Compact.height()),
            );
            let clicked = ui
                .scope_builder(egui::UiBuilder::new().id_salt("next-step").max_rect(rect), |ui| {
                    match icon {
                        Some(icon) => {
                            let tip = format!("{label}\n{tip}");
                            primary_icon_button(ui, icon, &tip, true, Size::Compact).clicked()
                        }
                        None => primary_button(ui, label, true, Size::Compact)
                            .on_hover_text(tip)
                            .clicked(),
                    }
                })
                .inner;
            (rect.left(), clicked.then(|| step.clone()))
        }
        Next::Said { text, tip } => {
            let words = ui.painter().layout_no_wrap(text.clone(), body(FACT_FONT), brand::muted());
            if words.size().x > room {
                return (right, None);
            }
            let rect = Rect::from_min_size(
                pos2(right - words.size().x - 4.0, y - words.size().y / 2.0),
                words.size(),
            );
            ui.painter().galley(rect.min, words, brand::muted());
            ui.interact(rect, ui.id().with("next-said"), egui::Sense::hover()).on_hover_text(tip);
            (rect.left(), None)
        }
    }
}

/// As many of `parts` as fit in `room`, from the first; `None` when not even that one does.
fn whole_parts(
    painter: &egui::Painter,
    parts: &[&str],
    room: f32,
) -> Option<std::sync::Arc<egui::Galley>> {
    let laid_out = |count: usize| {
        let text = parts[..count].join(" \u{b7} ");
        painter.layout_no_wrap(text, body(FACT_FONT), brand::muted())
    };
    (1..=parts.len()).rev().map(laid_out).find(|galley| galley.size().x <= room)
}

/// The state, why it waits and who runs the tab in one quiet line, with the whole of it on hover.
/// Returns where it ends.
fn quiet_text(ui: &Ui, painter: &egui::Painter, at: egui::Pos2, line: &Line, right: f32) -> f32 {
    let who = if line.profile.is_empty() { &line.who } else { &line.profile };
    let said: Vec<&str> = [Some(line.label), line.note.as_deref(), Some(who.as_str())]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect();
    let Some(words) = whole_parts(painter, &said, right - at.x) else {
        return at.x;
    };
    let rect = Rect::from_min_size(pos2(at.x, at.y - words.size().y / 2.0), words.size());
    painter.galley(rect.min, words, brand::muted());
    let tip = format!("{}\n{}", line.label, line.who);
    ui.interact(rect, ui.id().with("who-label"), egui::Sense::hover()).on_hover_text(tip);
    rect.right()
}

fn fact_galley(painter: &egui::Painter, fact: &Fact) -> std::sync::Arc<egui::Galley> {
    let (text, font, ink) = match fact {
        Fact::Stage(text) => (text.clone(), body(FACT_FONT), brand::muted()),
        Fact::Review(text) | Fact::Job(text) => (text.clone(), body(FACT_FONT), brand::teal_text()),
        Fact::Tokens(mark) => (mark.text.clone(), body(FACT_FONT), brand::muted()),
        Fact::Branch { name, .. } => (name.clone(), mono(TEXT_TAG), brand::muted()),
        Fact::Hint(text) => ((*text).to_owned(), body(FACT_FONT), brand::muted()),
    };
    painter.layout_no_wrap(text, font, ink)
}

fn lead_width(fact: &Fact) -> f32 {
    match fact {
        Fact::Review(_) => 2.0 * Size::Tag.pad(),
        Fact::Stage(_) | Fact::Job(_) | Fact::Tokens(_) | Fact::Branch { .. } | Fact::Hint(_) => {
            0.0
        }
    }
}

/// Draws the facts that fit between `left` and `right` and says whether the review chip was
/// clicked.
fn draw_facts(
    ui: &Ui,
    painter: &egui::Painter,
    (left, right): (f32, f32),
    y: f32,
    facts: &[Fact],
) -> bool {
    let galleys: Vec<_> = facts.iter().map(|fact| fact_galley(painter, fact)).collect();
    let widths: Vec<f32> = facts
        .iter()
        .zip(&galleys)
        .map(|(fact, galley)| lead_width(fact) + galley.size().x)
        .collect();
    let mut x = left;
    let mut open_review = false;
    for ((fact, galley), fits) in
        facts.iter().zip(galleys).zip(fitting(&widths, right - left, FACT_GAP))
    {
        if !fits {
            continue;
        }
        x += FACT_GAP;
        let width = lead_width(fact) + galley.size().x;
        let area = Rect::from_min_size(pos2(x, y - HEIGHT / 2.0), egui::vec2(width, HEIGHT));
        match fact {
            Fact::Review(_) => {
                let chip = Rect::from_min_size(
                    pos2(x, y - Size::Tag.height() / 2.0),
                    egui::vec2(width, Size::Tag.height()),
                );
                let response =
                    ui.interact(chip, ui.id().with("strip-review"), egui::Sense::click());
                let fill = brand::teal().gamma_multiply(if response.hovered() { 0.2 } else { 0.1 });
                painter.rect_filled(chip, egui::CornerRadius::same(Size::Tag.radius()), fill);
                painter.galley(chip.center() - galley.size() / 2.0, galley, brand::teal_text());
                open_review = response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open your review above the agent's chat box")
                    .clicked();
            }
            Fact::Tokens(mark) => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::muted());
                ui.interact(area, ui.id().with("strip-tokens"), egui::Sense::hover())
                    .on_hover_text(mark.tip.as_str());
            }
            Fact::Branch { name, base } => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::muted());
                ui.interact(area, ui.id().with("strip-branch"), egui::Sense::hover())
                    .on_hover_text(place(name, base.as_deref()));
            }
            Fact::Job(_) => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::teal_text());
            }
            Fact::Stage(_) | Fact::Hint(_) => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::muted());
            }
        }
        x += width;
    }
    open_review
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tidewatch_core::agents::Level;
    use tidewatch_core::worktree::Worktree;

    use crate::agent_run::AgentRun;
    use crate::pane::{AgentTab, Launched};

    fn pane(first: FirstPrompt, worktree: bool) -> Pane<u32> {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.first_prompt = first;
        agent.launched = Some(Launched {
            model: None,
            effort: None,
            level: Level::Edits,
            session_id: None,
            dir: None,
            account: None,
        });
        let worktree = worktree.then(|| Worktree {
            repo: PathBuf::from("/work/web"),
            path: PathBuf::from("/home/.tidewatch/web-1/quick-beacon"),
            branch: "agent/quick-beacon".into(),
        });
        Pane { body: crate::pane::Body::Creating, worktree, agent: Some(agent) }
    }

    #[test]
    fn a_tab_that_waits_for_its_first_message_is_ready_and_names_who() {
        let mut pane = pane(FirstPrompt::Awaiting, true);
        let run = &mut pane.agent.as_mut().unwrap().run;
        run.started(None, 0.0);
        run.refresh(1.0);
        let line = line_of(&pane, Shown::Reader, true, "Claude Code").unwrap();
        assert_eq!(line.who, "Builder \u{b7} Claude Code \u{b7} Auto edit");
        assert!(line.reader_on);
        assert_eq!((line.label, line.ready), ("Ready", true));
    }

    #[test]
    fn a_tab_still_setting_up_is_not_ready() {
        let pane = pane(FirstPrompt::Awaiting, false);
        let line = line_of(&pane, Shown::Terminal(None), false, "Claude Code").unwrap();
        assert_eq!((line.label, line.ready), ("Setting up", false));
        assert!(!line.reader_on && !line.reader_available);
    }

    #[test]
    fn a_handed_over_agent_nothing_has_spoken_for_says_why_its_auto_sends_wait() {
        let mut pane = pane(FirstPrompt::NotNeeded, true);
        let run = &mut pane.agent.as_mut().unwrap().run;
        run.started(None, 0.0);
        run.await_report();
        run.refresh(600.0);
        let line = line_of(&pane, Shown::Reader, true, "Claude Code").unwrap();
        assert_eq!(line.label, "Quiet since the restart, auto-sends wait");
        let run = &mut pane.agent.as_mut().unwrap().run;
        run.hold(Some(AgentStatus::Done), None);
        run.refresh(601.0);
        let line = line_of(&pane, Shown::Reader, true, "Claude Code").unwrap();
        assert_eq!(line.label, "Done");
    }

    #[test]
    fn once_the_first_message_is_in_the_status_is_the_agents_own() {
        let pane = pane(FirstPrompt::NotNeeded, true);
        let line = line_of(&pane, Shown::Reader, true, "Claude Code").unwrap();
        assert!(!line.ready);
    }

    #[test]
    fn a_plain_shell_has_no_line() {
        let pane: Pane<u32> = Pane::shell(0);
        assert_eq!(line_of(&pane, Shown::Terminal(None), false, ""), None);
    }

    #[test]
    fn the_view_switch_shows_only_when_there_is_a_reader_to_switch_to() {
        let ctx = crate::fonts::test_context();
        for available in [true, false] {
            let mut line = line_with_facts();
            line.reader_available = available;
            let (_, texts) = strip_frame(&ctx, &line, 1400.0, Vec::new());
            let drawn = texts.iter().any(|(text, _)| text == Icon::Terminal.glyph());
            assert_eq!(drawn, available);
        }
    }

    fn summary() -> tidewatch_core::pr_status::Summary {
        use tidewatch_core::pr_status::{Decision, State, SummaryChecks};
        tidewatch_core::pr_status::Summary {
            number: 42,
            title: "Retry a stage".into(),
            url: "https://github.com/acme/web/pull/42".into(),
            state: State::Open,
            checks: SummaryChecks::Failed,
            comments: 0,
            decision: Decision::None,
            conflicting: false,
        }
    }

    #[test]
    fn the_header_keeps_its_parts_apart_and_the_name_in_view_down_to_a_narrow_chat() {
        let ctx = crate::fonts::test_context();
        let summary = summary();
        let next = Next::button("Ask to fix checks", "tip".into(), Step::AskForPr);
        for width in [440.0, 520.0, 700.0, 1400.0] {
            let delivery = Delivery { next: Some(&next), pr: Some(strip(&summary)) };
            let (_, texts) = frame_with(&ctx, &line_with_facts(), &delivery, width, Vec::new());
            let at = |start: &str| {
                texts.iter().find(|(text, _)| text.starts_with(start)).map(|(_, rect)| *rect)
            };
            let (name, chip, ask) = (
                at("quick").expect("name"),
                at("#42").expect("chip"),
                at("Ask to").or_else(|| at(Icon::Wrench.glyph())).expect("ask"),
            );
            assert!(name.width() > 50.0, "{width}: {name:?}");
            assert!(name.right() < chip.left() && chip.right() < ask.left(), "{width}: {texts:?}");
            assert!(ask.right() < width, "{width}");
        }
    }

    #[test]
    fn a_click_on_the_next_step_reports_it() {
        let ctx = crate::fonts::test_context();
        let next = Next::button("Ask for a PR", "tip".into(), Step::AskForPr);
        let line = line_with_facts();
        let delivery = Delivery { next: Some(&next), pr: None };
        let (_, texts) = frame_with(&ctx, &line, &delivery, 900.0, Vec::new());
        let at = texts.iter().find(|(text, _)| text == "Ask for a PR").unwrap().1.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)]] {
            let _ = frame_with(&ctx, &line, &delivery, 900.0, events);
        }
        let (out, _) = frame_with(&ctx, &line, &delivery, 900.0, vec![press(false)]);
        assert_eq!(out.step, Some(Step::AskForPr));
    }

    #[test]
    fn the_branch_names_where_it_forked_from() {
        assert_eq!(place("agent/sunny-reef", Some("main")), "agent/sunny-reef from main");
        assert_eq!(place("agent/sunny-reef", None), "agent/sunny-reef");
    }

    #[test]
    fn the_quiet_line_drops_whole_parts_instead_of_ending_in_a_stub() {
        let ctx = crate::fonts::test_context();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let parts = ["Done", "Claude Code"];
            let wide = whole_parts(ui.painter(), &parts, 400.0).unwrap();
            assert_eq!(wide.text(), "Done \u{b7} Claude Code");
            let tight = whole_parts(ui.painter(), &parts, wide.size().x - 1.0).unwrap();
            assert_eq!((tight.text(), tight.elided), ("Done", false));
            assert!(whole_parts(ui.painter(), &parts, tight.size().x - 1.0).is_none());
        });
    }

    #[test]
    fn a_fact_without_room_is_left_out_and_a_narrower_one_after_it_still_shows() {
        let cases = [
            (vec![50.0, 50.0], 200.0, vec![true, true]),
            (vec![50.0, 50.0], 90.0, vec![true, false]),
            (vec![50.0, 200.0, 20.0], 120.0, vec![true, false, true]),
            (vec![300.0], 100.0, vec![false]),
            (vec![], 100.0, vec![]),
        ];
        for (widths, room, want) in cases {
            assert_eq!(fitting(&widths, room, 10.0), want, "{widths:?} in {room}");
        }
    }

    fn strip(summary: &tidewatch_core::pr_status::Summary) -> pr_strip::Strip<'_> {
        pr_strip::Strip {
            summary,
            policy: tidewatch_core::prefs::GithubPrefs::default(),
            dev_open_popover: false,
            updates: String::new(),
        }
    }

    fn strip_frame(
        ctx: &egui::Context,
        line: &Line,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (Out, Vec<(String, Rect)>) {
        frame_with(ctx, line, &Delivery { next: None, pr: None }, width, events)
    }

    fn frame_with(
        ctx: &egui::Context,
        line: &Line,
        delivery: &Delivery<'_>,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (Out, Vec<(String, Rect)>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(width, 200.0))),
            events,
            focused: true,
            ..egui::RawInput::default()
        };
        let mut out = Out::default();
        let shapes = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(width, HEIGHT));
            out = show(ui, rect, line, delivery);
        });
        let mut texts = Vec::new();
        for clipped in &shapes.shapes {
            crate::test_support::painted_text_rects(&clipped.shape, &mut texts);
        }
        (out, texts)
    }

    fn line_with_facts() -> Line {
        let mut pane = pane(FirstPrompt::NotNeeded, true);
        pane.agent.as_mut().unwrap().run.started(None, 0.0);
        let mut line = line_of(&pane, Shown::Reader, true, "Claude Code").unwrap();
        line.name = "quick-beacon".into();
        line.facts = vec![
            Fact::Review("Review: 2 notes".into()),
            Fact::Tokens(Mark { text: "38% context".into(), tip: "tip".into() }),
            Fact::Branch { name: "agent/quick-beacon".into(), base: Some("main".into()) },
        ];
        line
    }

    #[test]
    fn the_strip_says_the_review_tokens_and_branch_after_who_runs_the_tab() {
        let ctx = crate::fonts::test_context();
        let (_, texts) = strip_frame(&ctx, &line_with_facts(), 1400.0, Vec::new());
        let left = |want: &str| {
            texts.iter().find(|(text, _)| text.ends_with(want)).map(|(_, rect)| rect.left())
        };
        let who = left("Builder").expect("who");
        let review = left("Review: 2 notes").expect("review");
        let tokens = left("38% context").expect("tokens");
        let branch = left("agent/quick-beacon").expect("branch");
        assert!(who < review && review < tokens && tokens < branch, "{texts:?}");
        let (_, narrow) = strip_frame(&ctx, &line_with_facts(), 620.0, Vec::new());
        assert!(narrow.iter().all(|(text, _)| text != "agent/quick-beacon"), "{narrow:?}");
    }

    #[test]
    fn a_click_on_the_review_chip_asks_to_open_the_review() {
        let ctx = crate::fonts::test_context();
        let line = line_with_facts();
        let (_, texts) = strip_frame(&ctx, &line, 1400.0, Vec::new());
        let at = texts.iter().find(|(text, _)| text == "Review: 2 notes").unwrap().1.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = strip_frame(&ctx, &line, 1400.0, vec![egui::Event::PointerMoved(at)]);
        let _ = strip_frame(&ctx, &line, 1400.0, vec![press(true)]);
        let (out, _) = strip_frame(&ctx, &line, 1400.0, vec![press(false)]);
        assert!(out.open_review);
    }
}
