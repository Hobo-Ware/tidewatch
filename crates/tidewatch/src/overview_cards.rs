//! The Overview's agents as plain data (pure): one card per agent, in the group its state puts it
//! in (needs you, working, waiting, idle), with its live state line, its plan position from the
//! agent's report and, for an agent that needs the owner, what it asks and the answers.

use egui::Color32;
use tidewatch_core::panel_view::Tone;
use tidewatch_core::text::clip;

use crate::brand;
use crate::overview::{Row, ask_button, fmt_elapsed, idle_line, needs_line};
use crate::overview_agents::{Lane, lead_of, progress_text};

const PICK_CHARS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Needs,
    Working,
    Waiting,
    Idle,
}

/// What a button of a card that needs the owner does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickDoes {
    /// Answers with the option at this place.
    Option(usize),
    Allow,
    Deny,
    /// Opens the agent's tab.
    Open,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    pub(crate) label: String,
    /// The whole answer, when the label had to cut it.
    pub(crate) whole: Option<String>,
    pub(crate) does: PickDoes,
    /// The agent's own pick, or the only way on.
    pub(crate) main: bool,
}

impl Pick {
    fn new(label: &str, does: PickDoes, main: bool) -> Self {
        Self { label: label.to_owned(), whole: None, does, main }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub(crate) tab_id: u64,
    pub(crate) state: String,
    pub(crate) state_ink: Color32,
    /// Why the agent asks, in its words.
    pub(crate) why: Option<String>,
    /// The tool the agent wants to run and all of what it would do.
    pub(crate) call: Option<(String, String)>,
    /// `Build \u{b7} stage 2 of 4`, then how long it has been going.
    pub(crate) where_line: String,
    /// `waiting 9m` on a card that needs the owner.
    pub(crate) wait: Option<String>,
    /// The share of the plan's steps done, drawn as the row's bar.
    pub(crate) steps: Option<(usize, usize)>,
    /// The answers of a card that needs the owner.
    pub(crate) picks: Vec<Pick>,
}

fn state_of(row: &Row, group: Group) -> (String, Color32) {
    let look = row.look.as_ref();
    match group {
        Group::Needs if row.tone == Tone::Failed => (idle_line(row), brand::red()),
        Group::Needs if row.permission.is_some() => (permission_line(row), brand::text()),
        Group::Needs => {
            let asked = look.map_or_default(|look| look.asked.as_slice());
            let text = match asked {
                [only] => only.clone(),
                [first, rest @ ..] => format!("{first} (+{} more)", rest.len()),
                [] => needs_line(row, &crate::overview::card_view(row).line),
            };
            (text, brand::text())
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

fn permission_line(row: &Row) -> String {
    match row.permission.as_ref().map(|(tool, _)| tool.as_str()) {
        Some("Bash") => "Wants to run a command".to_owned(),
        Some(tool) => format!("Wants to use {tool}"),
        None => String::new(),
    }
}

fn where_line(row: &Row, group: Group) -> String {
    let position = row.look.as_ref().and_then(|look| look.position.clone());
    let time = (group == Group::Working).then(|| fmt_elapsed(row.elapsed));
    let start = match (position, group) {
        (None, Group::Working) => progress_text(row),
        (position, _) => position,
    };
    start.into_iter().chain(time).collect::<Vec<String>>().join(" \u{b7} ")
}

fn picks_of(row: &Row) -> Vec<Pick> {
    if row.tone == Tone::Failed {
        return vec![Pick::new("Open", PickDoes::Open, true)];
    }
    if row.permission.is_some() {
        return vec![
            Pick::new("Allow once", PickDoes::Allow, true),
            Pick::new("Deny", PickDoes::Deny, false),
        ];
    }
    let ask = row.look.as_ref().and_then(|look| look.ask.as_ref());
    let Some(ask) = ask.filter(|ask| !ask.options.is_empty()) else {
        return vec![Pick::new(ask_button(row), PickDoes::Open, true)];
    };
    let pick = |(index, choice): (usize, &tidewatch_core::progress::Choice)| {
        let label = clip(&choice.text, PICK_CHARS);
        Pick {
            whole: (label != choice.text).then(|| choice.text.clone()),
            label,
            does: PickDoes::Option(index),
            main: choice.recommended,
        }
    };
    ask.options.iter().enumerate().map(pick).collect()
}

pub(crate) fn card(row: &Row, group: Group) -> Card {
    let (state, state_ink) = state_of(row, group);
    let look = row.look.as_ref();
    let needs = group == Group::Needs;
    let asks = needs && row.tone != Tone::Failed;
    Card {
        tab_id: row.tab_id,
        state,
        state_ink: if row.tone == Tone::Failed { brand::red() } else { state_ink },
        why: look
            .and_then(|look| look.ask.as_ref())
            .filter(|_| asks && row.permission.is_none())
            .and_then(|ask| ask.why.clone()),
        call: row.permission.clone().filter(|_| asks),
        where_line: where_line(row, group),
        wait: asks.then(|| format!("waiting {}", fmt_elapsed(row.idle_secs))),
        steps: look
            .filter(|look| look.ring.total > 0)
            .map(|look| (look.ring.done, look.ring.total)),
        picks: if needs { picks_of(row) } else { Vec::new() },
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
        assert_eq!(card.picks, []);
    }

    #[test]
    fn a_running_job_leads_the_working_card_over_the_note() {
        let mut working = row(AgentStatus::Working, WORKING);
        working.job_line = Some("21% \u{b7} 1h 39m".to_owned());
        assert_eq!(card(&working, Group::Working).state, "21% \u{b7} 1h 39m");
    }

    #[test]
    fn a_needs_you_card_shows_what_is_asked_why_how_long_it_waits_and_every_answer() {
        let asking = WORKING.replace(
            "## Checklist",
            "## Needs you\n- Push now or open a draft PR first? -- it matters -- options: Draft PR* | Push only | Wait\n\n## Checklist",
        );
        let card = card(&row(AgentStatus::NeedsYou(Reason::Question), &asking), Group::Needs);
        assert_eq!(card.state, "Push now or open a draft PR first?");
        assert_eq!(card.where_line, "Build \u{b7} stage 2 of 3");
        assert_eq!(card.wait.as_deref(), Some("waiting 1h 35m"));
        assert_eq!(card.why.as_deref(), Some("it matters"));
        let picks = [("Draft PR", true), ("Push only", false), ("Wait", false)];
        let want: Vec<Pick> = picks
            .iter()
            .enumerate()
            .map(|(n, (label, main))| Pick::new(label, PickDoes::Option(n), *main))
            .collect();
        assert_eq!(card.picks, want);
    }

    #[test]
    fn an_answer_of_a_usual_length_is_never_cut() {
        let long = "Keep the new loss and rerun the whole benchmark";
        let asking = WORKING.replace(
            "## Checklist",
            &format!(
                "## Needs you\n- Which loss? -- why -- options: {long}* | Neither\n\n## Checklist"
            ),
        );
        let card = card(&row(AgentStatus::NeedsYou(Reason::Question), &asking), Group::Needs);
        assert_eq!((card.picks[0].label.as_str(), &card.picks[0].whole), (long, &None));
    }

    #[test]
    fn a_needs_you_card_without_options_opens_the_tab_and_several_questions_count_the_rest() {
        let two =
            WORKING.replace("## Checklist", "## Needs you\n- First?\n- Second?\n\n## Checklist");
        let card = card(&row(AgentStatus::NeedsYou(Reason::Question), &two), Group::Needs);
        assert_eq!(card.state, "First? (+1 more)");
        assert_eq!(card.picks, [Pick::new("Answer", PickDoes::Open, true)]);
    }

    #[test]
    fn a_held_permission_shows_the_whole_call_and_is_allowed_or_denied_from_the_card() {
        let mut asking = row(AgentStatus::NeedsYou(Reason::Permission), WORKING);
        asking.permission = Some(("Bash".to_owned(), "npm install zod".to_owned()));
        let card = card(&asking, Group::Needs);
        assert_eq!(card.state, "Wants to run a command");
        assert_eq!(card.call, asking.permission);
        let does: Vec<PickDoes> = card.picks.iter().map(|pick| pick.does).collect();
        assert_eq!(does, [PickDoes::Allow, PickDoes::Deny]);
    }

    #[test]
    fn a_card_without_a_report_has_no_position_and_no_bar() {
        let bare = test_row(1, "quiet", "web", AgentStatus::Working);
        let card = card(&bare, Group::Working);
        assert_eq!(card.where_line, "0s");
        assert_eq!(card.steps, None);
    }
}
