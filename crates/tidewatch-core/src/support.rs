//! What each agent CLI can do with Tidewatch: one row per agent, and the only place that says so. A
//! yes names its proof: a check of `scripts/live-check.py`, which runs the real CLI, or the version
//! it was last seen on. `docs/agent-support.md` is this table, kept current by a test.

use crate::agents::{Agent, Wiring};
use crate::transcript::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// The check in `scripts/live-check.py` that proves it.
    Live(&'static str),
    /// Seen by hand on this version of the CLI.
    Seen(&'static str),
    NotYet(&'static str),
    No(&'static str),
}

impl Claim {
    #[must_use]
    pub fn yes(self) -> bool {
        matches!(self, Self::Live(_) | Self::Seen(_))
    }

    fn cell(self) -> String {
        match self {
            Self::Live(_) => "Yes".to_owned(),
            Self::Seen(version) => format!("Yes, seen on {version}"),
            Self::NotYet(why) => format!("Not yet: {why}"),
            Self::No(why) => format!("No: {why}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    /// Tidewatch types a message as from a keyboard, and the CLI reports the prompt it took.
    pub receipts: Claim,
    /// The CLI reports the start and the end of a turn, so silence decides nothing.
    pub turn_events: Claim,
    /// It takes a message in the middle of a turn without being stopped.
    pub mid_turn: Claim,
    /// The permission card answers the CLI itself, with no keys typed into its menu.
    pub approvals: Claim,
    /// A closed conversation can be opened again.
    pub resume: Claim,
    /// It asks with a question tool of its own that Tidewatch reads from its session file.
    pub own_questions: Claim,
    /// It has tools to schedule its own wake-up.
    pub wakes_itself: Claim,
    /// A read-only copy of the conversation can answer a question.
    pub just_ask: Claim,
}

const PLAIN: &str = "a command of your own, which Tidewatch only starts";
const NO_PROMPT_RECEIPT: Claim =
    Claim::NotYet("messages are pasted and looked up in its session file");
const KEYS: Claim = Claim::NotYet("the card types the answer into its menu");
const AFTER_THE_TURN: Claim = Claim::NotYet("a message waits for the end of the turn");
const REPORT: Claim =
    Claim::No("it has no such tool, so it writes what it waits for in its report");
const NO_COPY: Claim = Claim::NotYet("no read-only copy was tried");

const CLAUDE: Support = Support {
    receipts: Claim::Live("check_receipt_while_idle"),
    turn_events: Claim::Live("check_stop_fires"),
    mid_turn: Claim::Live("check_receipt_mid_turn"),
    approvals: Claim::Live("check_permission_hook_answers"),
    resume: Claim::Live("check_resume_keeps_the_conversation"),
    own_questions: Claim::Seen("2.1.346"),
    wakes_itself: Claim::Seen("2.1.346"),
    just_ask: Claim::Live("check_copy_leaves_the_session_alone"),
};

const CODEX: Support = Support {
    receipts: NO_PROMPT_RECEIPT,
    turn_events: Claim::Seen("0.162.1"),
    mid_turn: AFTER_THE_TURN,
    approvals: KEYS,
    resume: Claim::Seen("0.162.1"),
    own_questions: Claim::NotYet("it has one, and nothing here reads a call of it"),
    wakes_itself: REPORT,
    just_ask: NO_COPY,
};

const GEMINI: Support = Support {
    receipts: NO_PROMPT_RECEIPT,
    turn_events: Claim::Seen("0.46.0"),
    mid_turn: AFTER_THE_TURN,
    approvals: KEYS,
    resume: Claim::Seen("0.46.0"),
    own_questions: Claim::NotYet("it has one, and nothing here reads a call of it"),
    wakes_itself: REPORT,
    just_ask: NO_COPY,
};

const COPILOT: Support = Support {
    receipts: NO_PROMPT_RECEIPT,
    turn_events: Claim::Seen("1.0.91"),
    mid_turn: AFTER_THE_TURN,
    approvals: KEYS,
    resume: Claim::Seen("1.0.91"),
    own_questions: Claim::No("Tidewatch gives it the ask_user tool"),
    wakes_itself: REPORT,
    just_ask: NO_COPY,
};

const CUSTOM: Support = Support {
    receipts: Claim::No(PLAIN),
    turn_events: Claim::No(PLAIN),
    mid_turn: Claim::No(PLAIN),
    approvals: Claim::No(PLAIN),
    resume: Claim::No(PLAIN),
    own_questions: Claim::No(PLAIN),
    wakes_itself: Claim::No(PLAIN),
    just_ask: Claim::No(PLAIN),
};

const ROWS: [(&str, Support); 4] =
    [("claude", CLAUDE), ("codex", CODEX), ("gemini", GEMINI), ("copilot", COPILOT)];

/// The row of the agent with this id; any other agent is a command of the owner's own.
#[must_use]
pub fn of(id: &str) -> Support {
    ROWS.iter().find(|(known, _)| *known == id).map_or(CUSTOM, |(_, row)| *row)
}

#[must_use]
pub fn of_agent(agent: &Agent) -> Support {
    match agent.wiring {
        Wiring::Claude => CLAUDE,
        Wiring::Codex => CODEX,
        Wiring::Gemini => GEMINI,
        Wiring::Copilot => COPILOT,
        Wiring::Custom => CUSTOM,
    }
}

/// The row of the CLI whose session file is read as `source`.
#[must_use]
pub fn of_source(source: Option<Source>) -> Support {
    match source {
        Some(Source::Claude) => CLAUDE,
        Some(Source::Codex) => CODEX,
        Some(Source::Gemini) => GEMINI,
        Some(Source::Copilot) => COPILOT,
        None => CUSTOM,
    }
}

type Column = (&'static str, fn(&Support) -> Claim);

const COLUMNS: [Column; 8] = [
    ("Tells Tidewatch it received a message", |row| row.receipts),
    ("Reports the start and end of a turn", |row| row.turn_events),
    ("Takes a message while it works", |row| row.mid_turn),
    ("Permission card answers it directly", |row| row.approvals),
    ("Opens a closed conversation again", |row| row.resume),
    ("Its own questions show as a card", |row| row.own_questions),
    ("Can wake itself up", |row| row.wakes_itself),
    ("Just ask", |row| row.just_ask),
];

/// `docs/agent-support.md`.
#[must_use]
pub fn markdown() -> String {
    let names = ["Claude Code", "Codex", "Gemini CLI", "Copilot CLI"];
    let mut out = String::from(
        "# What each agent can do with Tidewatch\n\n\
         This page is made from `crates/tidewatch-core/src/support.rs`. A plain Yes is checked \
         against the real CLI by `scripts/live-check.py`: run it before a release and after a CLI \
         update.\n\n",
    );
    let head = format!("| | {} |\n| --- |{}\n", names.join(" | "), " --- |".repeat(names.len()));
    out.push_str(&head);
    for (title, pick) in COLUMNS {
        let cells: Vec<String> = ROWS.iter().map(|(_, row)| pick(row).cell()).collect();
        let line = format!("| {title} | {} |\n", cells.join(" | "));
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::AgentTable;

    fn repo_file(path: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
    }

    #[test]
    fn every_live_yes_has_its_check_in_the_script() {
        let script = std::fs::read_to_string(repo_file("scripts/live-check.py")).unwrap();
        for (id, row) in ROWS {
            for (title, pick) in COLUMNS {
                let Claim::Live(check) = pick(&row) else { continue };
                assert!(script.contains(&format!("def {check}(")), "{id}: {title}: {check}");
                let listed = script.matches(check).count() > 1;
                assert!(listed, "{id}: {check} is written and never run");
            }
        }
    }

    #[test]
    fn the_table_agrees_with_how_each_agent_is_started() {
        let table = AgentTable::builtin();
        for agent in table.iter() {
            let row = of(&agent.id);
            assert_eq!(row, of_agent(agent), "{}", agent.id);
            assert_eq!(row, of_source(Source::from_agent_id(&agent.id)), "{}", agent.id);
            assert_eq!(row.resume.yes(), agent.resume.is_some(), "{}", agent.id);
            assert_eq!(row.turn_events.yes(), agent.wiring != Wiring::Custom, "{}", agent.id);
        }
    }

    #[test]
    fn an_agent_tidewatch_does_not_know_promises_nothing() {
        for (title, pick) in COLUMNS {
            assert!(!pick(&of("aider")).yes(), "{title}");
        }
    }

    #[test]
    fn the_page_in_docs_is_current() {
        let path = repo_file("docs/agent-support.md");
        if std::env::var_os("TIDEWATCH_BLESS").is_some() {
            std::fs::write(&path, markdown()).unwrap();
        }
        let found = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(found, markdown(), "out of date: run with TIDEWATCH_BLESS=1");
    }
}
