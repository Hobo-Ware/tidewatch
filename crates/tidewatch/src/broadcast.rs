//! Message all agents: which tabs the sheet lists, which start ticked, what the owner changed, the
//! draft that outlives Esc and the words of the Send button. Pure.

use std::collections::HashSet;

use tidewatch_core::panel_view::Tone;
use tidewatch_core::status::AgentStatus;

use crate::review::plural;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Agent,
    Other,
}

/// What the app knows of one tab of the repo on show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) status: AgentStatus,
    /// What the sidebar shows for the tab, which its report can change.
    pub(crate) tone: Tone,
    pub(crate) repo: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Live {
    Starting,
    Working,
    Idle,
    NeedsYou,
    Waiting,
    Blocked,
    Paused,
    Failed,
    Stopped,
}

impl Live {
    fn of(candidate: &Candidate) -> Self {
        match candidate.status {
            AgentStatus::Paused => return Self::Paused,
            AgentStatus::Stopped | AgentStatus::Shell => return Self::Stopped,
            _ => {}
        }
        match candidate.tone {
            Tone::Setup => Self::Starting,
            Tone::Working => Self::Working,
            Tone::Needs => Self::NeedsYou,
            Tone::Waiting => Self::Waiting,
            Tone::Blocked => Self::Blocked,
            Tone::Failed => Self::Failed,
            Tone::Stopped | Tone::Shell => Self::Stopped,
            Tone::Done => Self::Idle,
        }
    }

    /// A stopped or failed agent cannot take a message now, so it starts unticked: a message sent
    /// to it would sit unseen until the owner resumes it.
    fn ticked_by_default(self) -> bool {
        !matches!(self, Self::Stopped | Self::Failed)
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Idle => "idle",
            Self::NeedsYou => "needs you",
            Self::Waiting => "waiting",
            Self::Blocked => "blocked",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) live: Live,
    pub(crate) ticked: bool,
    pub(crate) repo: Option<String>,
}

/// The sheet while it is open: the draft, and the tabs whose tick the owner flipped from its
/// default (ticked unless stopped or failed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sheet {
    pub(crate) draft: String,
    pub(crate) focus: bool,
    flipped: HashSet<u64>,
}

impl Sheet {
    pub(crate) fn open(draft: String) -> Self {
        Self { draft, focus: true, flipped: HashSet::new() }
    }

    pub(crate) fn rows(&self, candidates: &[Candidate]) -> Vec<Row> {
        candidates
            .iter()
            .filter(|candidate| candidate.kind == Kind::Agent)
            .map(|candidate| {
                let live = Live::of(candidate);
                Row {
                    id: candidate.id,
                    name: candidate.name.clone(),
                    live,
                    ticked: live.ticked_by_default() != self.flipped.contains(&candidate.id),
                    repo: candidate.repo.clone(),
                }
            })
            .collect()
    }

    pub(crate) fn toggle(&mut self, id: u64) {
        if !self.flipped.remove(&id) {
            self.flipped.insert(id);
        }
    }

    pub(crate) fn can_send(&self, rows: &[Row]) -> bool {
        !self.draft.trim().is_empty() && rows.iter().any(|row| row.ticked)
    }
}

pub(crate) fn ticked(rows: &[Row]) -> Vec<u64> {
    rows.iter().filter(|row| row.ticked).map(|row| row.id).collect()
}

pub(crate) fn send_label(rows: &[Row]) -> String {
    format!("Send to {}", plural(rows.iter().filter(|row| row.ticked).count(), "agent"))
}

/// How the copies went: `typed` into an agent at once, `held` in a tab's line until its agent can
/// take them. A tab whose line was full gets its copy back in its box and is in neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Went {
    pub(crate) typed: usize,
    pub(crate) held: usize,
}

/// What the toast says once the copies are in: `Sent to 3 agents`, `Sent to 2 of 3 agents` when a
/// tab's line was full and its copy went back to that tab's box, and `, 1 waiting until the agent
/// is free` for the held ones.
pub(crate) fn sent_toast(went: Went, asked: usize) -> String {
    let took = went.typed + went.held;
    let sent = if took == asked {
        format!("Sent to {}", plural(took, "agent"))
    } else {
        format!("Sent to {took} of {}", plural(asked, "agent"))
    };
    match went.held {
        0 => sent,
        held => format!("{sent}, {held} waiting until the agent is free"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64, kind: Kind, status: AgentStatus) -> Candidate {
        let tone = Tone::of(&status);
        Candidate { id, name: format!("tab-{id}"), kind, status, tone, repo: None }
    }

    fn mixed() -> Vec<Candidate> {
        vec![
            tab(1, Kind::Agent, AgentStatus::Working),
            tab(2, Kind::Agent, AgentStatus::Done),
            tab(3, Kind::Other, AgentStatus::Shell),
            tab(5, Kind::Agent, AgentStatus::NeedsYou(tidewatch_core::status::Reason::Input)),
        ]
    }

    #[test]
    fn only_agent_tabs_are_listed_and_every_one_starts_ticked() {
        let rows = Sheet::open(String::new()).rows(&mixed());
        let seen: Vec<_> = rows.iter().map(|row| (row.id, row.live, row.ticked)).collect();
        assert_eq!(
            seen,
            [(1, Live::Working, true), (2, Live::Idle, true), (5, Live::NeedsYou, true)]
        );
    }

    #[test]
    fn each_state_has_its_word() {
        let cases = [
            (AgentStatus::Working, "working"),
            (AgentStatus::Done, "idle"),
            (AgentStatus::NeedsYou(tidewatch_core::status::Reason::Quiet), "idle"),
            (AgentStatus::NeedsYou(tidewatch_core::status::Reason::Permission), "needs you"),
            (AgentStatus::Paused, "paused"),
            (AgentStatus::SettingUp, "starting"),
            (AgentStatus::Failed("x".into()), "failed"),
            (AgentStatus::Stopped, "stopped"),
        ];
        for (status, word) in cases {
            let rows = Sheet::open(String::new()).rows(&[tab(1, Kind::Agent, status.clone())]);
            assert_eq!(rows[0].live.word(), word, "{status:?}");
        }
    }

    #[test]
    fn an_agent_reads_as_the_sidebar_shows_it_not_as_its_hooks_alone_say() {
        let cases = [
            (AgentStatus::Done, Tone::Needs, "needs you"),
            (AgentStatus::Done, Tone::Waiting, "waiting"),
            (AgentStatus::Done, Tone::Blocked, "blocked"),
            (AgentStatus::Working, Tone::Needs, "needs you"),
            (AgentStatus::Paused, Tone::Waiting, "paused"),
            (AgentStatus::Stopped, Tone::Done, "stopped"),
        ];
        for (status, tone, word) in cases {
            let candidate = Candidate { tone, ..tab(1, Kind::Agent, status.clone()) };
            let rows = Sheet::open(String::new()).rows(&[candidate]);
            assert_eq!(rows[0].live.word(), word, "{status:?} shown as {tone:?}");
        }
    }

    #[test]
    fn a_flipped_tick_inverts_its_default_and_flips_back() {
        let mut sheet = Sheet::open(String::new());
        sheet.toggle(1);
        sheet.toggle(2);
        let ticks: Vec<_> = sheet.rows(&mixed()).iter().map(|row| row.ticked).collect();
        assert_eq!(ticks, [false, false, true]);
        sheet.toggle(1);
        let ticks: Vec<_> = sheet.rows(&mixed()).iter().map(|row| row.ticked).collect();
        assert_eq!(ticks, [true, false, true]);
    }

    #[test]
    fn send_needs_text_and_a_ticked_agent() {
        let mut sheet = Sheet::open("  ".into());
        let rows = sheet.rows(&mixed());
        assert!(!sheet.can_send(&rows), "blank text");
        sheet.draft = "rebase on main".into();
        assert!(sheet.can_send(&rows));
        let none: Vec<Row> = rows.iter().cloned().map(|row| Row { ticked: false, ..row }).collect();
        assert!(!sheet.can_send(&none), "nobody ticked");
        assert_eq!(ticked(&none), Vec::<u64>::new());
    }

    #[test]
    fn the_button_and_the_toast_count_the_ticked_agents() {
        let rows = Sheet::open(String::new()).rows(&mixed());
        assert_eq!(send_label(&rows), "Send to 3 agents");
        assert_eq!(ticked(&rows), [1, 2, 5]);
        assert_eq!(send_label(&rows[..1]), "Send to 1 agent");
        let off = Row { ticked: false, ..rows[1].clone() };
        assert_eq!(send_label(&[off]), "Send to 0 agents");
    }

    #[test]
    fn the_toast_counts_what_went_and_what_waits() {
        let cases = [
            (Went { typed: 3, held: 0 }, 3, "Sent to 3 agents"),
            (Went { typed: 1, held: 0 }, 1, "Sent to 1 agent"),
            (Went { typed: 2, held: 0 }, 3, "Sent to 2 of 3 agents"),
            (Went { typed: 1, held: 2 }, 3, "Sent to 3 agents, 2 waiting until the agent is free"),
            (
                Went { typed: 0, held: 1 },
                2,
                "Sent to 1 of 2 agents, 1 waiting until the agent is free",
            ),
        ];
        for (went, asked, want) in cases {
            assert_eq!(sent_toast(went, asked), want, "{went:?} of {asked}");
        }
    }

    #[test]
    fn a_stopped_or_failed_agent_starts_unticked_and_a_flip_ticks_it() {
        let tabs = [
            tab(1, Kind::Agent, AgentStatus::Stopped),
            tab(2, Kind::Agent, AgentStatus::Failed("x".into())),
            tab(3, Kind::Agent, AgentStatus::Paused),
            tab(4, Kind::Agent, AgentStatus::SettingUp),
        ];
        let mut sheet = Sheet::open(String::new());
        let ticks: Vec<_> = sheet.rows(&tabs).iter().map(|row| row.ticked).collect();
        assert_eq!(ticks, [false, false, true, true]);
        sheet.toggle(1);
        let ticks: Vec<_> = sheet.rows(&tabs).iter().map(|row| row.ticked).collect();
        assert_eq!(ticks, [true, false, true, true]);
    }

    #[test]
    fn a_row_keeps_the_repo_of_its_tab() {
        let other =
            Candidate { repo: Some("kelp".into()), ..tab(7, Kind::Agent, AgentStatus::Done) };
        let rows = Sheet::open(String::new()).rows(&[other]);
        assert_eq!(rows[0].repo.as_deref(), Some("kelp"));
    }
}
