//! The Overview's cards as plain data (pure): one card per agent, in the group its state puts it in
//! (needs you, working, waiting, idle), with its live state line, its plan position from the
//! agent's report and, for an agent that needs the owner, the button that answers it.

use egui::Color32;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::text::clip;

use crate::brand;
use crate::overview::{Row, ask_button, fmt_elapsed, idle_line, needs_line};
use crate::overview_agents::{Lane, lead_of, progress_text};

pub(crate) const MIN_CARD_W: f32 = 300.0;
pub(crate) const COLUMNS_MAX: usize = 3;
pub(crate) const CARD_GAP: f32 = 14.0;
const PICK_CHARS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Needs,
    Working,
    Waiting,
    Idle,
}

impl Group {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Needs => "NEEDS YOU",
            Self::Working => "WORKING",
            Self::Waiting => "WAITING",
            Self::Idle => "IDLE",
        }
    }

    pub(crate) fn ink(self) -> Color32 {
        match self {
            Self::Needs => brand::needs(),
            Self::Working => brand::working(),
            Self::Waiting => brand::waiting(),
            Self::Idle => brand::faint(),
        }
    }
}

/// What a card's main button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    pub(crate) label: String,
    /// The place of the option it answers with; `None` opens the agent's tab.
    pub(crate) option: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub(crate) tab_id: u64,
    pub(crate) group: Group,
    pub(crate) state: String,
    pub(crate) state_ink: Color32,
    /// The goal of the agent's report.
    pub(crate) goal: Option<String>,
    /// `Build \u{b7} stage 2 of 4`, then how long it has been going or waiting.
    pub(crate) where_line: String,
    /// The share of the plan's steps done, drawn as the card's bar.
    pub(crate) steps: Option<(usize, usize)>,
    /// A card that needs the owner has its main button.
    pub(crate) pick: Option<Pick>,
}

/// How many cards share a row in `width` points.
pub(crate) fn columns(width: f32) -> usize {
    (((width + CARD_GAP) / (MIN_CARD_W + CARD_GAP)).floor() as usize).clamp(1, COLUMNS_MAX)
}

pub(crate) fn card_width(width: f32, columns: usize) -> f32 {
    (width - CARD_GAP * columns.saturating_sub(1) as f32) / columns as f32
}

fn state_of(row: &Row, group: Group) -> (String, Color32) {
    let look = row.look.as_ref();
    match group {
        Group::Needs if row.tone == Tone::Failed => (idle_line(row), brand::red()),
        Group::Needs => {
            let asked = look.map_or_default(|look| look.asked.as_slice());
            let text = match asked {
                [only] => only.clone(),
                [first, rest @ ..] => format!("{first} (+{} more)", rest.len()),
                [] => needs_line(row, &crate::overview::card_view(row).line),
            };
            (text, brand::needs())
        }
        Group::Working => {
            let (lead, ink) = lead_of(row, Lane::Working);
            match look.map(|look| look.now.as_str()).filter(|now| !now.is_empty()) {
                Some(now) if row.job_line.is_none() => (now.to_owned(), brand::teal_text()),
                _ => (lead, ink),
            }
        }
        Group::Waiting => lead_of(row, Lane::Waiting),
        Group::Idle => lead_of(row, Lane::Idle),
    }
}

fn where_line(row: &Row, group: Group) -> String {
    let position = row.look.as_ref().and_then(|look| look.position.clone());
    let time = match group {
        Group::Needs if row.tone == Tone::Failed => None,
        Group::Needs => Some(format!("waiting {}", fmt_elapsed(row.idle_secs))),
        Group::Working => Some(fmt_elapsed(row.elapsed)),
        Group::Waiting | Group::Idle => None,
    };
    let parts: Vec<String> = match (&position, group) {
        (None, Group::Needs | Group::Working) if time.is_some() => {
            progress_text(row).into_iter().chain(time).collect()
        }
        _ => position.into_iter().chain(time).collect(),
    };
    parts.join(" \u{b7} ")
}

fn pick_of(row: &Row) -> Pick {
    if row.tone == Tone::Failed {
        return Pick { label: "Open".to_owned(), option: None };
    }
    let ask = row.look.as_ref().and_then(|look| look.ask.as_ref());
    let Some(ask) = ask.filter(|ask| !ask.options.is_empty()) else {
        return Pick { label: ask_button(row).to_owned(), option: None };
    };
    let index = ask.options.iter().position(|choice| choice.recommended).unwrap_or(0);
    Pick { label: clip(&ask.options[index].text, PICK_CHARS), option: Some(index) }
}

pub(crate) fn card(row: &Row, group: Group) -> Card {
    let (state, state_ink) = state_of(row, group);
    let steps = row
        .look
        .as_ref()
        .filter(|look| look.ring.total > 0)
        .map(|look| (look.ring.done, look.ring.total));
    Card {
        tab_id: row.tab_id,
        group,
        state,
        state_ink: if row.tone == Tone::Failed { brand::red() } else { state_ink },
        goal: row.summary.clone(),
        where_line: where_line(row, group),
        steps,
        pick: (group == Group::Needs).then(|| pick_of(row)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview::test_row;
    use crate::progress_model::look;
    use tidewatch_core::progress::Ledger;
    use tidewatch_core::status::{AgentStatus, Reason};

    const WORKING: &str = "# Goal\nFix pushes on forks\n\n## Status\nstate: working\nnote: running the suite\nphase: 2 Build\n\n## Checklist\n### 1. Understand\n- [x] Reproduce\n### 2. Build\n- [x] Write a test\n- [~] Run the suite\n- [ ] Open the PR\n### 3. Ship\n- [ ] Watch CI\n";

    fn row(status: AgentStatus, markdown: &str) -> Row {
        let mut row = test_row(7, "fix-push-flow", "tidewatch", status);
        row.look = Some(look(&Ledger::parse(markdown), false));
        row.elapsed = 720.0;
        row.idle_secs = 5700.0;
        row.summary = Some("Fix pushes on forks".to_owned());
        row
    }

    #[test]
    fn a_working_card_says_what_the_agent_does_now_and_where_it_is_in_its_plan() {
        let card = card(&row(AgentStatus::Working, WORKING), Group::Working);
        assert_eq!(card.state, "running the suite");
        assert_eq!(card.where_line, "Build \u{b7} stage 2 of 3 \u{b7} 12m");
        assert_eq!(card.steps, Some((2, 5)));
        assert_eq!(card.goal.as_deref(), Some("Fix pushes on forks"));
        assert_eq!(card.pick, None);
    }

    #[test]
    fn a_running_job_leads_the_working_card_over_the_note() {
        let mut working = row(AgentStatus::Working, WORKING);
        working.job_line = Some("21% \u{b7} 1h 39m".to_owned());
        assert_eq!(card(&working, Group::Working).state, "21% \u{b7} 1h 39m");
    }

    #[test]
    fn a_needs_you_card_shows_what_is_asked_how_long_it_waits_and_its_recommended_answer() {
        let asking = WORKING.replace(
            "## Checklist",
            "## Needs you\n- Push now or open a draft PR first? -- it matters -- options: Draft PR* | Push only | Wait\n\n## Checklist",
        );
        let card = card(&row(AgentStatus::NeedsYou(Reason::Question), &asking), Group::Needs);
        assert_eq!(card.state, "Push now or open a draft PR first?");
        assert_eq!(card.where_line, "Build \u{b7} stage 2 of 3 \u{b7} waiting 1h 35m");
        assert_eq!(card.pick, Some(Pick { label: "Draft PR".to_owned(), option: Some(0) }));
    }

    #[test]
    fn a_needs_you_card_without_options_opens_the_tab_and_several_questions_count_the_rest() {
        let two =
            WORKING.replace("## Checklist", "## Needs you\n- First?\n- Second?\n\n## Checklist");
        let card = card(&row(AgentStatus::NeedsYou(Reason::Question), &two), Group::Needs);
        assert_eq!(card.state, "First? (+1 more)");
        assert_eq!(card.pick, Some(Pick { label: "Answer".to_owned(), option: None }));
    }

    #[test]
    fn a_card_without_a_report_has_no_position_and_no_bar() {
        let bare = test_row(1, "quiet", "web", AgentStatus::Working);
        let card = card(&bare, Group::Working);
        assert_eq!(card.where_line, "0s");
        assert_eq!(card.steps, None);
    }

    #[test]
    fn columns_follow_the_width_between_one_and_three() {
        let cases = [(250.0, 1), (300.0, 1), (614.0, 2), (700.0, 2), (928.0, 3), (2000.0, 3)];
        for (width, want) in cases {
            assert_eq!(columns(width), want, "{width}");
        }
        assert_eq!(card_width(928.0, 3), 300.0);
    }
}
