//! The report check for a CLI with no stop hook: when a turn that used tools ends with no progress
//! report saved, or one that still says working, the window pastes the line the Claude Stop hook
//! would have sent, once per turn.

use std::collections::HashMap;

use tidewatch_core::guard_ledger::{self, Ask, Reminders, ledger_says_working, modified_ms};
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::sent::{Reason, because};
use tidewatch_core::status::AgentStatus;

pub(crate) struct Facts<'a> {
    pub(crate) id: u64,
    pub(crate) agent_id: &'a str,
    pub(crate) status: &'a AgentStatus,
    pub(crate) repo: &'a std::path::Path,
    pub(crate) name: &'a str,
    /// When the last turn started, in the egui clock.
    pub(crate) turn_started_at: Option<f64>,
    pub(crate) used_tools: bool,
}

/// A note to paste into a tab's idle agent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Paste {
    pub(crate) tab: u64,
    pub(crate) text: String,
    pub(crate) reason: Reason,
    pub(crate) because: &'static str,
}

/// Every CLI but Claude, which has the Stop hook.
fn has_no_stop_hook(agent_id: &str) -> bool {
    agent_id != "claude"
}

#[derive(Default)]
struct Turn {
    working: bool,
}

impl Turn {
    /// Sees the status of this frame. True once, when a working agent becomes idle (`Done`).
    fn ended(&mut self, status: &AgentStatus) -> bool {
        let was = self.working;
        self.working = matches!(status, AgentStatus::Working);
        was && matches!(status, AgentStatus::Done)
    }
}

#[derive(Default)]
struct TabState {
    turn: Turn,
    reminders: Reminders,
}

pub(crate) struct Host {
    tabs: HashMap<u64, TabState>,
    wall_ms: fn() -> u64,
}

fn wall_ms() -> u64 {
    u64::try_from(tidewatch_core::clock::now_ms()).unwrap_or(0)
}

impl Host {
    pub(crate) fn new() -> Self {
        Self { tabs: HashMap::new(), wall_ms }
    }

    pub(crate) fn forget(&mut self, tab: u64) {
        self.tabs.remove(&tab);
    }

    /// One look at every agent tab: a note for each idle agent whose turn just ended with no report.
    pub(crate) fn tick(
        &mut self,
        facts: &[Facts<'_>],
        paths: &TidewatchPaths,
        now: f64,
    ) -> Vec<Paste> {
        self.tabs.retain(|id, _| facts.iter().any(|fact| fact.id == *id));
        let mut pastes = Vec::new();
        for fact in facts {
            let state = self.tabs.entry(fact.id).or_default();
            if state.turn.ended(fact.status) && has_no_stop_hook(fact.agent_id) {
                pastes.extend(state.remind(fact, paths, now, (self.wall_ms)()));
            }
        }
        pastes
    }
}

impl TabState {
    fn remind(
        &mut self,
        fact: &Facts<'_>,
        paths: &TidewatchPaths,
        now: f64,
        at: u64,
    ) -> Option<Paste> {
        let started = fact
            .turn_started_at
            .map(|began| at.saturating_sub(((now - began).max(0.0) * 1000.0) as u64));
        let ledger = paths.progress_file(fact.repo, fact.name);
        let ask = self.reminders.at_turn_end(
            fact.used_tools,
            modified_ms(&ledger),
            ledger_says_working(&ledger),
            started,
            at,
        )?;
        let because = match ask {
            Ask::Ledger => because::LEDGER_STOP,
            Ask::FinalState => because::LEDGER_FINAL,
        };
        Some(Paste {
            tab: fact.id,
            text: guard_ledger::MESSAGE.to_owned(),
            reason: Reason::LedgerGuard,
            because,
        })
    }
}

#[cfg(test)]
mod tests;
