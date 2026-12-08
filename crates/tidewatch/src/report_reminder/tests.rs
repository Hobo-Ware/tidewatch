use std::path::PathBuf;

use super::*;

thread_local! {
    static CLOCK_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn save_ledger(file: &std::path::Path, markdown: &str) {
    tidewatch_core::progress_store::save(file, &tidewatch_core::progress::Ledger::parse(markdown))
        .unwrap();
}

fn simulated_wall_ms() -> u64 {
    CLOCK_MS.with(std::cell::Cell::get)
}

struct Lab {
    _root: tempfile::TempDir,
    paths: TidewatchPaths,
    repo: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(&root.path().join("home"));
        let repo = root.path().join("web");
        std::fs::create_dir_all(&repo).unwrap();
        Self { _root: root, paths, repo }
    }

    fn facts_of_a_turn<'a>(
        &'a self,
        agent: &'a str,
        status: &'a AgentStatus,
        turn_started_at: Option<f64>,
        used_tools: bool,
    ) -> Vec<Facts<'a>> {
        vec![Facts {
            id: 1,
            agent_id: agent,
            status,
            repo: &self.repo,
            name: "work",
            turn_started_at,
            used_tools,
        }]
    }

    fn turn_with_tools(
        &self,
        clock: &mut (Host, u64),
        agent: &str,
        (began, ended): (f64, f64),
        during: impl FnOnce(),
    ) -> Vec<Paste> {
        let (host, start) = clock;
        let set = |seconds: f64| CLOCK_MS.with(|c| c.set(*start + (seconds * 1000.0) as u64));
        set(began);
        let working = self.facts_of_a_turn(agent, &AgentStatus::Working, Some(began), true);
        host.tick(&working, &self.paths, began);
        during();
        set(ended);
        let done = self.facts_of_a_turn(agent, &AgentStatus::Done, Some(began), true);
        host.tick(&done, &self.paths, ended)
    }
}

fn host_on_a_simulated_clock() -> (Host, u64) {
    let start = wall_ms();
    CLOCK_MS.with(|clock| clock.set(start));
    (Host { wall_ms: simulated_wall_ms, ..Host::new() }, start)
}

#[test]
fn a_turn_with_tools_and_no_ledger_gets_one_reminder_and_its_answering_turn_none() {
    let lab = Lab::new();
    let mut clock = host_on_a_simulated_clock();
    let pastes = lab.turn_with_tools(&mut clock, "gemini", (0.0, 2.0), || {});
    assert_eq!(
        pastes,
        vec![Paste {
            tab: 1,
            text: guard_ledger::MESSAGE.to_owned(),
            reason: Reason::LedgerGuard,
            because: because::LEDGER_STOP,
        }]
    );
    let answer = lab.turn_with_tools(&mut clock, "gemini", (4.0, 6.0), || {});
    assert_eq!(answer, vec![], "the turn that answers the reminder is not asked about again");
    let next = lab.turn_with_tools(&mut clock, "gemini", (30.0, 32.0), || {});
    assert_eq!(next.len(), 1, "a turn the user starts is checked again");
}

#[test]
fn no_ledger_reminder_for_claude_a_saved_ledger_or_a_turn_with_no_tools() {
    let lab = Lab::new();
    let mut clock = host_on_a_simulated_clock();
    assert_eq!(lab.turn_with_tools(&mut clock, "claude", (0.0, 2.0), || {}), vec![], "claude");

    let lab = Lab::new();
    let mut clock = host_on_a_simulated_clock();
    let ledger = lab.paths.progress_file(&lab.repo, "work");
    let save = || {
        std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
        save_ledger(&ledger, "# Goal\nx\n\n## Status\nstate: done\n");
    };
    assert_eq!(lab.turn_with_tools(&mut clock, "codex", (-5.0, 2.0), save), vec![], "saved");

    let lab = Lab::new();
    let mut quiet = Host::new();
    let working = lab.facts_of_a_turn("codex", &AgentStatus::Working, Some(0.0), false);
    quiet.tick(&working, &lab.paths, 0.0);
    let done = lab.facts_of_a_turn("codex", &AgentStatus::Done, Some(0.0), false);
    assert_eq!(quiet.tick(&done, &lab.paths, 2.0), vec![], "no tools");
}

#[test]
fn a_saved_ledger_that_still_says_working_is_asked_for_its_final_state() {
    let lab = Lab::new();
    let mut clock = host_on_a_simulated_clock();
    let ledger = lab.paths.progress_file(&lab.repo, "work");
    let save = || {
        std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
        save_ledger(&ledger, "# Goal\nx\n\n## Status\nstate: working\n");
    };
    let pastes = lab.turn_with_tools(&mut clock, "codex", (-5.0, 2.0), save);
    assert_eq!(pastes.len(), 1);
    assert_eq!(
        (pastes[0].reason, pastes[0].because, pastes[0].text.as_str()),
        (Reason::LedgerGuard, because::LEDGER_FINAL, guard_ledger::MESSAGE)
    );
}

#[test]
fn a_tab_that_closed_is_forgotten() {
    let lab = Lab::new();
    let mut host = Host::new();
    let working = lab.facts_of_a_turn("codex", &AgentStatus::Working, Some(0.0), true);
    host.tick(&working, &lab.paths, 0.0);
    assert_eq!(host.tabs.len(), 1);
    host.tick(&[], &lab.paths, 1.0);
    assert!(host.tabs.is_empty());
}

#[test]
fn a_working_agent_turning_idle_ends_a_turn_once() {
    let mut turn = Turn::default();
    let steps = [
        (AgentStatus::Done, false),
        (AgentStatus::Working, false),
        (AgentStatus::Working, false),
        (AgentStatus::Done, true),
        (AgentStatus::Done, false),
    ];
    for (status, ended) in steps {
        assert_eq!(turn.ended(&status), ended, "{status:?}");
    }
    assert!(has_no_stop_hook("codex") && !has_no_stop_hook("claude"));
}
