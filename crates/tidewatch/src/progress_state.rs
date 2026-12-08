//! The ledger of each agent tab, as plain data: what arrived, what was read from disk and which
//! tabs still need reading (pure).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tidewatch_core::paths::progress_file_beside;
use tidewatch_core::progress::Ledger;

/// A tab's ledger and when it last changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabLedger {
    pub(crate) ledger: Ledger,
    /// Unix milliseconds: when the agent sent it, or when its file was last written.
    pub(crate) updated_ms: Option<i64>,
}

/// What one frame knows about an agent tab.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts<'a> {
    pub(crate) id: u64,
    pub(crate) notes_file: &'a Path,
}

#[derive(Default)]
pub(crate) struct State {
    ledgers: HashMap<u64, TabLedger>,
    asked: HashSet<u64>,
}

impl State {
    /// A tab's ledger, once it was read or the agent sent one.
    pub(crate) fn ledger(&self, tab: u64) -> Option<&TabLedger> {
        self.ledgers.get(&tab)
    }

    /// The tabs whose `progress.json` has not been read yet, with the file to read. `tabs` is every
    /// agent tab now open; a tab that is gone forgets its ledger.
    pub(crate) fn look(&mut self, tabs: &[Facts<'_>]) -> Vec<(u64, PathBuf)> {
        let load = tabs
            .iter()
            .filter(|facts| self.asked.insert(facts.id))
            .map(|facts| (facts.id, progress_file_beside(facts.notes_file)))
            .collect();
        self.asked.retain(|id| tabs.iter().any(|facts| facts.id == *id));
        self.ledgers.retain(|id, _| self.asked.contains(id));
        load
    }

    /// The agent sent a ledger.
    pub(crate) fn arrived(&mut self, tab: u64, ledger: Ledger, now_ms: i64) {
        self.ledgers.insert(tab, TabLedger { ledger, updated_ms: Some(now_ms) });
    }

    /// A tab's file was read. A ledger the agent sent in the meantime is newer and stays.
    pub(crate) fn loaded(&mut self, tab: u64, found: Option<TabLedger>) {
        if !self.asked.contains(&tab) || self.ledgers.contains_key(&tab) {
            return;
        }
        if let Some(found) = found {
            self.ledgers.insert(tab, found);
        }
    }

    /// A ledger the app was given for a tab (`TIDEWATCH_DEV_PROGRESS`); nothing is read for it.
    pub(crate) fn given(&mut self, tab: u64, ledger: Ledger) {
        self.asked.insert(tab);
        self.ledgers.insert(tab, TabLedger { ledger, updated_ms: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "/state/web-abc123/otter/notes.json";
    const PROGRESS: &str = "/state/web-abc123/otter/progress.json";

    fn facts(id: u64) -> Facts<'static> {
        Facts { id, notes_file: Path::new(NOTES) }
    }

    fn ledger(goal: &str) -> Ledger {
        Ledger::parse(&format!("# Goal\n{goal}\n"))
    }

    fn at(ledger: Ledger) -> TabLedger {
        TabLedger { ledger, updated_ms: Some(7) }
    }

    #[test]
    fn a_new_tab_is_read_once_from_the_file_beside_its_notes() {
        let mut state = State::default();
        assert_eq!(state.look(&[facts(1)]), [(1, PathBuf::from(PROGRESS))]);
        assert_eq!(state.look(&[facts(1)]), []);
        assert_eq!(state.look(&[facts(1), facts(2)]).len(), 1);
    }

    #[test]
    fn what_the_agent_sent_becomes_the_tabs_ledger() {
        let mut state = State::default();
        state.look(&[facts(1)]);
        state.arrived(1, ledger("Ship it"), 9);
        assert_eq!(state.ledger(1).unwrap().updated_ms, Some(9));
        assert_eq!(state.ledger(1).unwrap().ledger.goal, "Ship it");
    }

    #[test]
    fn a_file_read_late_never_replaces_what_the_agent_sent_and_a_gone_tab_is_ignored() {
        let mut state = State::default();
        state.look(&[facts(1)]);
        state.arrived(1, ledger("new"), 5);
        state.loaded(1, Some(at(ledger("old"))));
        assert_eq!(state.ledger(1).unwrap().ledger.goal, "new");

        state.look(&[facts(2)]);
        state.loaded(3, Some(at(ledger("x"))));
        assert!(state.ledger(3).is_none(), "never asked for");
        state.loaded(2, None);
        assert!(state.ledger(2).is_none());
        state.loaded(2, Some(at(ledger("from file"))));
        assert_eq!(state.ledger(2).unwrap().ledger.goal, "from file");
        assert_eq!(state.ledger(2).unwrap().updated_ms, Some(7));
    }

    #[test]
    fn a_tab_that_goes_away_forgets_its_ledger_and_is_read_again_when_it_comes_back() {
        let mut state = State::default();
        state.look(&[facts(1)]);
        state.arrived(1, ledger("A"), 1);
        assert_eq!(state.look(&[]), []);
        assert!(state.ledger(1).is_none());
        assert_eq!(state.look(&[facts(5)]).len(), 1);
    }

    #[test]
    fn a_given_ledger_needs_no_read() {
        let mut state = State::default();
        state.look(&[facts(1)]);
        state.given(1, ledger("Count"));
        assert_eq!(state.ledger(1).unwrap().updated_ms, None);
        state.loaded(1, Some(at(ledger("file"))));
        assert_eq!(state.ledger(1).unwrap().ledger.goal, "Count");
    }
}
