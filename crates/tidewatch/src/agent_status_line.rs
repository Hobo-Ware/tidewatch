//! The strip above an agent tab: its state, who runs it, its pull request, review, tokens and
//! branch, and the view choice.

use egui::{Color32, Rect, Ui, pos2};
use stdusk_egui::colors;
use tidewatch_core::prefs::Density;
use tidewatch_core::status::{AgentStatus, Reason};

use crate::brand;
use crate::layout::CHROME_H;
use crate::pane::{AgentTab, FirstPrompt, Pane};
use crate::pr_strip::tone_ink;
use crate::reader::Shown;
use crate::remote_pill::{self, Pill, Popover};
use crate::screen_kit::{Size, TEXT_TAG, body, mono};
use crate::segmented;
use crate::status_view;
use crate::token_budget::Mark;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::pr_status::Tone as PrTone;

pub(crate) const HEIGHT: f32 = CHROME_H;
const LEFT_PAD: f32 = 10.0;
const RIGHT_PAD: f32 = 6.0;
const PILL_GAP: f32 = 10.0;
const CHIP_PAD: f32 = 10.0;
const CHEVRON_W: f32 = 12.0;
const FACT_GAP: f32 = 16.0;
const FACT_FONT: f32 = 13.0;
const PR_DOT: f32 = 7.0;

/// One thing the strip says about the tab after who runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// The stage the work is in: `Build 2/3`.
    Stage(String),
    /// The lead job: `21% \u{b7} 1h 39m`.
    Job(String),
    Pr(PrTone, String),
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
    /// The agent runs with remote control on.
    pub(crate) remote: Option<Pill>,
    /// How much of each turn the Reader shows; offered while the Reader is on.
    pub(crate) density: Option<Density>,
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
    /// The profile chip was pressed: open Change this tab.
    pub(crate) change: bool,
    pub(crate) remote: Option<remote_pill::Action>,
    pub(crate) density: Option<Density>,
    pub(crate) open_review: bool,
}

/// A tab that waits for its first message with its agent up, or still printing its banner.
pub(crate) fn is_ready(first_prompt: FirstPrompt, tone: Tone) -> bool {
    first_prompt == FirstPrompt::Awaiting
        && matches!(tone, Tone::Working | Tone::Done | Tone::Shell)
}

/// The line of an agent tab. `None` for the rest.
/// `remote_app` is where the CLI's remote session is driven from.
pub(crate) fn line_of<T>(
    pane: &Pane<T>,
    shown: Shown,
    reader_available: bool,
    (cli_name, remote_app): (&str, Option<&'static str>),
) -> Option<Line> {
    let agent = pane.agent.as_ref()?;
    let ready = is_ready(agent.first_prompt, Tone::of(agent.run.status()));
    let tone = agent.run.shown_tone();
    let level = agent.launched.as_ref().map(|launched| launched.level.label());
    let who = [Some(agent.profile_name.as_str()), Some(cli_name), level]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    Some(Line {
        label: label_of(agent, ready, tone),
        note: None,
        tone,
        ready,
        who,
        profile: agent.profile_name.clone(),
        reader_on: shown == Shown::Reader,
        reader_available,
        remote: agent.remote.as_ref().map(|session| Pill {
            name: session.name.clone(),
            app: remote_app.unwrap_or("the app"),
            link: session.link().map(str::to_owned),
            saved_on: agent.launched.as_ref().is_some_and(|launched| launched.remote),
        }),
        density: None,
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

/// The choices the segmented control offers, left to right, and which one is on.
fn segments(line: &Line) -> (Vec<Choice>, usize) {
    if !line.reader_available {
        return (vec![Choice::Terminal], 0);
    }
    (vec![Choice::Reader, Choice::Terminal], usize::from(!line.reader_on))
}

pub(crate) fn show(ui: &mut Ui, rect: Rect, line: &Line, popover: Popover) -> Out {
    let y = rect.center().y;
    let (choices, active) = segments(line);
    let labels: Vec<&str> = choices
        .iter()
        .map(|choice| match choice {
            Choice::Reader => "Reader",
            Choice::Terminal => "Terminal",
        })
        .collect();
    let id = ui.id().with("status-line");
    let switch = segmented::show(ui, id, rect.right() - RIGHT_PAD, y, &labels, active);
    let mut text_right = switch.left;
    let mut density = None;
    if let Some(on) = line.density.filter(|_| line.reader_on) {
        let labels = Density::ALL.map(Density::label);
        let active = Density::ALL.iter().position(|density| *density == on).unwrap_or(1);
        let id = ui.id().with("reader-density");
        let shown = segmented::show(ui, id, text_right - PILL_GAP, y, &labels, active);
        text_right = shown.left;
        density = shown.clicked.map(|index| Density::ALL[index]);
    }
    let mut remote = None;
    if let Some(pill) = &line.remote {
        let shown = remote_pill::show(ui, text_right - PILL_GAP, y, pill, popover);
        text_right = shown.left;
        remote = shown.action;
    }
    let painter = ui
        .painter()
        .with_clip_rect(Rect::from_min_max(rect.min, pos2(text_right - 8.0, rect.bottom())));
    let tone = dot_color(line);
    let mut x = rect.left() + LEFT_PAD + 4.0;
    painter.circle_filled(pos2(x + 4.0, y), 8.0, tone.gamma_multiply(0.15));
    painter.circle_filled(pos2(x + 4.0, y), 4.0, tone);
    x += 18.0;
    let text = |x: &mut f32, text: &str, size: f32, color: Color32| {
        let galley = painter.layout_no_wrap(text.to_owned(), body(size), color);
        let width = galley.size().x;
        painter.galley(pos2(*x, y - galley.size().y / 2.0), galley, color);
        *x += width + 10.0;
    };
    text(&mut x, line.label, 14.0, brand::text());
    if let Some(note) = &line.note {
        text(&mut x, note, 13.0, brand::muted());
    }
    let (change, who_right) = who_chip(ui, &painter, pos2(x, y), line, text_right - 8.0);
    let open_review = draw_facts(ui, &painter, (who_right, text_right - 8.0), y, &line.facts);
    Out { choice: switch.clicked.map(|index| choices[index]), change, remote, density, open_review }
}

fn fact_galley(painter: &egui::Painter, fact: &Fact) -> std::sync::Arc<egui::Galley> {
    let (text, font, ink) = match fact {
        Fact::Stage(text) => (text.clone(), body(FACT_FONT), brand::soft()),
        Fact::Pr(_, text) => (text.clone(), body(FACT_FONT), brand::muted()),
        Fact::Review(text) | Fact::Job(text) => (text.clone(), body(FACT_FONT), brand::teal_text()),
        Fact::Tokens(mark) => (mark.text.clone(), body(FACT_FONT), brand::muted()),
        Fact::Branch { name, .. } => (name.clone(), mono(TEXT_TAG), brand::muted()),
        Fact::Hint(text) => ((*text).to_owned(), body(FACT_FONT), brand::muted()),
    };
    painter.layout_no_wrap(text, font, ink)
}

fn lead_width(fact: &Fact) -> f32 {
    match fact {
        Fact::Pr(..) => PR_DOT + 6.0,
        Fact::Review(_) | Fact::Stage(_) => 2.0 * Size::Tag.pad(),
        Fact::Job(_) | Fact::Tokens(_) | Fact::Branch { .. } | Fact::Hint(_) => 0.0,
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
            Fact::Pr(tone, _) => {
                painter.circle_filled(pos2(x + PR_DOT / 2.0, y), PR_DOT / 2.0, tone_ink(*tone));
                painter.galley(
                    pos2(x + PR_DOT + 6.0, y - galley.size().y / 2.0),
                    galley,
                    brand::muted(),
                );
            }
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
            Fact::Stage(_) => {
                let chip = Rect::from_min_size(
                    pos2(x, y - Size::Tag.height() / 2.0),
                    egui::vec2(width, Size::Tag.height()),
                );
                painter.rect_stroke(
                    chip,
                    egui::CornerRadius::same(Size::Tag.radius()),
                    egui::Stroke::new(1.0, brand::field_line()),
                    egui::StrokeKind::Inside,
                );
                painter.galley(chip.center() - galley.size() / 2.0, galley, brand::soft());
            }
            Fact::Job(_) => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::teal_text());
            }
            Fact::Hint(_) => {
                painter.galley(pos2(x, y - galley.size().y / 2.0), galley, brand::muted());
            }
        }
        x += width;
    }
    open_review
}

/// Who runs the tab as a chip with a chevron: pressing it opens Change this tab. Returns whether
/// it was pressed and where the chip ends.
fn who_chip(
    ui: &Ui,
    painter: &egui::Painter,
    at: egui::Pos2,
    line: &Line,
    right: f32,
) -> (bool, f32) {
    let text = if line.profile.is_empty() { &line.who } else { &line.profile };
    if text.is_empty() {
        return (false, at.x);
    }
    let galley = painter.layout_no_wrap(text.to_owned(), body(Size::Compact.font()), brand::soft());
    let width = (galley.size().x + 2.0 * CHIP_PAD + CHEVRON_W).min((right - at.x).max(0.0));
    let rect = Rect::from_min_size(
        pos2(at.x, at.y - Size::Compact.height() / 2.0),
        egui::vec2(width, Size::Compact.height()),
    );
    let response = ui
        .interact(rect, ui.id().with("who-chip"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{}\nChange this tab", line.who));
    let line = if response.hovered() { brand::faint() } else { brand::field_line() };
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(Size::Compact.radius()),
        egui::Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );
    let ink = if response.hovered() { brand::text() } else { brand::soft() };
    let text_at = pos2(rect.left() + CHIP_PAD, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_at, galley, ink);
    let chevron = pos2(rect.right() - CHIP_PAD - CHEVRON_W / 2.0 + 2.0, rect.center().y);
    let half = 3.5;
    let stroke = egui::Stroke::new(1.5, ink);
    painter
        .line_segment([chevron + egui::vec2(-half, -1.5), chevron + egui::vec2(0.0, 2.0)], stroke);
    painter
        .line_segment([chevron + egui::vec2(0.0, 2.0), chevron + egui::vec2(half, -1.5)], stroke);
    (response.clicked(), rect.right())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tidewatch_core::agents::Level;
    use tidewatch_core::worktree::Worktree;

    use crate::agent_run::AgentRun;
    use crate::pane::{AgentTab, Launched};
    use crate::remote_session::RemoteSession;

    fn pane(first: FirstPrompt, worktree: bool) -> Pane<u32> {
        let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
        agent.first_prompt = first;
        agent.launched = Some(Launched {
            profile_id: "builder".into(),
            level: Level::Edits,
            session_id: None,
            remote: false,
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
        let line = line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap();
        assert_eq!(line.who, "Builder \u{b7} Claude Code \u{b7} Auto edit");
        assert!(line.reader_on);
        assert_eq!((line.label, line.ready), ("Ready", true));
    }

    #[test]
    fn a_tab_still_setting_up_is_not_ready() {
        let pane = pane(FirstPrompt::Awaiting, false);
        let line = line_of(&pane, Shown::Terminal(None), false, ("Claude Code", None)).unwrap();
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
        let line = line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap();
        assert_eq!(line.label, "Quiet since the restart, auto-sends wait");
        let run = &mut pane.agent.as_mut().unwrap().run;
        run.hold(Some(AgentStatus::Done), None);
        run.refresh(601.0);
        let line = line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap();
        assert_eq!(line.label, "Done");
    }

    #[test]
    fn once_the_first_message_is_in_the_status_is_the_agents_own() {
        let pane = pane(FirstPrompt::NotNeeded, true);
        let line = line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap();
        assert!(!line.ready);
    }

    #[test]
    fn a_plain_shell_has_no_line() {
        let pane: Pane<u32> = Pane::shell(0);
        assert_eq!(line_of(&pane, Shown::Terminal(None), false, ("", None)), None);
    }

    #[test]
    fn the_control_offers_the_reader_only_when_there_is_one_and_marks_the_view_in_use() {
        let pane = pane(FirstPrompt::NotNeeded, true);
        let cases = [
            (Shown::Reader, true, vec![Choice::Reader, Choice::Terminal], 0),
            (Shown::Terminal(None), true, vec![Choice::Reader, Choice::Terminal], 1),
            (Shown::Terminal(None), false, vec![Choice::Terminal], 0),
        ];
        for (shown, available, choices, active) in cases {
            let line = line_of(&pane, shown, available, ("Claude Code", None)).unwrap();
            assert_eq!(segments(&line), (choices, active), "{shown:?} {available}");
        }
    }

    fn remote_pane(saved_on: bool) -> Pane<u32> {
        let mut pane = pane(FirstPrompt::NotNeeded, true);
        let agent = pane.agent.as_mut().unwrap();
        agent.remote = Some(RemoteSession::new("web \u{b7} otter".into()));
        agent.launched.as_mut().unwrap().remote = saved_on;
        pane
    }

    #[test]
    fn a_tab_running_with_remote_control_gets_a_pill_with_the_session_the_app_and_the_saved_setting()
     {
        let app = Some("the Claude app");
        let line = line_of(&remote_pane(true), Shown::Reader, true, ("Claude Code", app)).unwrap();
        assert_eq!(
            line.remote,
            Some(Pill {
                name: "web \u{b7} otter".into(),
                app: "the Claude app",
                link: None,
                saved_on: true
            })
        );
        let turned_off = line_of(&remote_pane(false), Shown::Reader, true, ("Claude Code", app));
        assert!(!turned_off.unwrap().remote.unwrap().saved_on);
    }

    #[test]
    fn a_link_seen_in_the_terminal_reaches_the_pill() {
        let mut pane = remote_pane(true);
        let link = "https://claude.ai/code/session_01AbCd";
        pane.agent.as_mut().unwrap().remote.as_mut().unwrap().scanned(
            1,
            0.0,
            &[format!("Remote Control: {link}")],
            80,
            "claude",
        );
        let line = line_of(&pane, Shown::Reader, true, ("Claude Code", Some("the Claude app")));
        assert_eq!(line.unwrap().remote.unwrap().link.as_deref(), Some(link));
    }

    #[test]
    fn a_tab_without_it_has_no_pill() {
        let pane = pane(FirstPrompt::NotNeeded, true);
        assert_eq!(
            line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap().remote,
            None
        );
    }

    #[test]
    fn the_branch_names_where_it_forked_from() {
        assert_eq!(place("agent/sunny-reef", Some("main")), "agent/sunny-reef from main");
        assert_eq!(place("agent/sunny-reef", None), "agent/sunny-reef");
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

    fn strip_frame(
        ctx: &egui::Context,
        line: &Line,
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
            out = show(ui, rect, line, Popover::default());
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
        let mut line = line_of(&pane, Shown::Reader, true, ("Claude Code", None)).unwrap();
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
        let left =
            |want: &str| texts.iter().find(|(text, _)| text == want).map(|(_, rect)| rect.left());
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
