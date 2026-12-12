//! Message all agents end to end: one `reply_all` over a fleet of real ptys that record the bytes
//! typed into them, pumped the way `drive_flow` pumps a frame.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tidewatch_core::events::{TabEvent, TabMessage};
use tidewatch_core::status::Reason;

use super::*;
use crate::reader_sent::Standing;

struct Fleet {
    tabs: Tabs<Pane<PtyTerm>>,
    flow: Flow,
    ctx: Context,
    dir: TempDir,
    now: f64,
}

impl Fleet {
    fn new() -> Self {
        Self {
            tabs: Tabs::new(Pane::creating()),
            flow: Flow::new(tidewatch_core::tools::Tools::default()),
            ctx: Context::default(),
            dir: TempDir::new().unwrap(),
            now: 1.0,
        }
    }

    fn file(&self, tab: u64) -> PathBuf {
        self.dir.path().join(format!("tab-{tab}"))
    }

    fn add(&mut self, cli: &str, status: AgentStatus) -> u64 {
        let mut run = AgentRun::setting_up(cli.into(), 0.0);
        run.set_status(status);
        let agent = AgentTab::new("Builder".into(), run);
        let pane = Pane { body: Body::Shell(idle_pty()), worktree: None, agent: Some(agent) };
        let tab = self.tabs.push("agent".into(), pane);
        let script =
            format!("printf '\\033[?2004h'; stty raw -echo; cat > '{}'", self.file(tab).display());
        self.tabs.get_mut(tab).unwrap().pane.body = Body::Shell(pty_running(&script));
        tab
    }

    fn broadcast(&mut self, targets: &[u64], text: &str) -> Went {
        reply_all(&mut self.tabs, &mut self.flow, targets, text, (&self.ctx, self.now))
    }

    fn set(&mut self, tab: u64, status: AgentStatus) {
        set_status(&mut self.tabs, tab, status);
    }

    fn pump_for(&mut self, secs: f64) {
        let end = self.now + secs;
        while self.now < end {
            self.now += 0.05;
            flow_glue::drain_outbox(&mut self.tabs, &mut self.flow, &self.ctx, self.now);
            release_lines(&mut self.tabs, &mut self.flow, &self.ctx, self.now);
            flow_glue::type_on(&mut self.tabs, &mut self.flow, self.now);
            let tabs = &self.tabs;
            for tab in self.flow.due_enters(self.now, |id| flow_glue::output_of(tabs, id)) {
                flow_glue::press_enter(&mut self.tabs, tab);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn typed(&self, tab: u64) -> String {
        std::thread::sleep(Duration::from_millis(150));
        let bytes = std::fs::read(self.file(tab)).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn wait_typed(&self, tab: u64, want: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let got = self.typed(tab);
            if got.contains(want) || Instant::now() > deadline {
                return got;
            }
        }
    }
}

fn once(got: &str, text: &str) -> bool {
    got.matches(text).count() == 1 && got.ends_with('\r')
}

#[test]
fn an_idle_agent_gets_the_message_once_with_its_enter() {
    let mut fleet = Fleet::new();
    let idle = fleet.add("claude", AgentStatus::Done);
    assert_eq!(fleet.broadcast(&[idle], "rebase on main"), Went { typed: 1, held: 0 });
    fleet.pump_for(1.0);
    let got = fleet.wait_typed(idle, "rebase on main");
    assert!(once(&got, "rebase on main"), "{got:?}");
}

#[test]
fn a_busy_codex_holds_the_message_until_its_turn_ends() {
    let mut fleet = Fleet::new();
    let codex = fleet.add("codex", AgentStatus::Working);
    fleet.broadcast(&[codex], "go on");
    fleet.pump_for(1.0);
    assert_eq!(fleet.typed(codex), "", "a busy codex is not typed into");
    assert_eq!(held(&mut fleet.tabs, codex), ["go on"]);
    fleet.set(codex, AgentStatus::Done);
    fleet.pump_for(1.0);
    let got = fleet.wait_typed(codex, "go on");
    assert!(once(&got, "go on"), "{got:?}");
    assert_eq!(held(&mut fleet.tabs, codex), Vec::<String>::new());
}

#[test]
fn a_tab_showing_a_menu_gets_nothing_typed_until_the_menu_is_answered() {
    let mut fleet = Fleet::new();
    for status in
        [AgentStatus::NeedsYou(Reason::Permission), AgentStatus::NeedsYou(Reason::Question)]
    {
        let menu = fleet.add("claude", status);
        fleet.broadcast(&[menu], "also run the tests");
        fleet.pump_for(1.0);
        assert_eq!(fleet.typed(menu), "", "typed into a menu");
        assert_eq!(held(&mut fleet.tabs, menu), ["also run the tests"]);
        fleet.set(menu, AgentStatus::Working);
        fleet.pump_for(1.0);
        fleet.set(menu, AgentStatus::Done);
        fleet.pump_for(1.0);
        let got = fleet.wait_typed(menu, "also run the tests");
        assert!(once(&got, "also run the tests"), "{got:?}");
    }
}

#[test]
fn a_stopped_or_failed_tab_holds_the_message_and_does_not_lose_it() {
    let mut fleet = Fleet::new();
    for status in [AgentStatus::Stopped, AgentStatus::Failed("boom".into())] {
        let dead = fleet.add("claude", status);
        fleet.broadcast(&[dead], "hello");
        fleet.pump_for(1.0);
        assert_eq!(fleet.typed(dead), "");
        assert_eq!(held(&mut fleet.tabs, dead), ["hello"]);
        fleet.set(dead, AgentStatus::Done);
        fleet.pump_for(1.0);
        let got = fleet.wait_typed(dead, "hello");
        assert!(once(&got, "hello"), "{got:?}");
    }
}

#[test]
fn a_tab_whose_agent_process_exited_cleanly_holds_the_message_instead_of_typing_into_the_dead_pty()
{
    let mut fleet = Fleet::new();
    let gone = fleet.add("claude", AgentStatus::Done);
    fleet.tabs.get_mut(gone).unwrap().pane.body = Body::Shell(pty_running("exit 0"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(&fleet.tabs.get(gone).unwrap().pane.body, Body::Shell(term) if term.exited().is_some())
    {
        assert!(Instant::now() < deadline, "the pty never exited");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(process_ended(&fleet.tabs.get(gone).unwrap().pane));
    assert_eq!(shown_status(&fleet.tabs.get(gone).unwrap().pane), AgentStatus::Stopped);
    assert_eq!(fleet.broadcast(&[gone], "anyone there"), Went { typed: 0, held: 1 });
    assert_eq!(held(&mut fleet.tabs, gone), ["anyone there"]);
    assert!(!fleet.flow.enter_pending(gone), "nothing was pasted, so no Enter is due");
    assert_eq!(fleet.flow.outbox.spoke(gone), 1);
    let told = release_lines(&mut fleet.tabs, &mut fleet.flow, &fleet.ctx, 5.0);
    assert_eq!(told, Vec::<String>::new(), "a dead tab is skipped quietly, not complained about");
    assert_eq!(held(&mut fleet.tabs, gone), ["anyone there"]);
}

#[test]
fn a_big_fleet_gets_one_copy_each_and_unticked_tabs_none() {
    let mut fleet = Fleet::new();
    let ids: Vec<u64> = (0..12)
        .map(|n| fleet.add(if n % 3 == 0 { "codex" } else { "claude" }, AgentStatus::Done))
        .collect();
    let skipped = ids[4];
    let targets: Vec<u64> = ids.iter().copied().filter(|id| *id != skipped).collect();
    assert_eq!(fleet.broadcast(&targets, "line one\nline two"), Went { typed: 11, held: 0 });
    fleet.pump_for(2.0);
    for id in &targets {
        let got = fleet.wait_typed(*id, "line two");
        assert!(once(&got, "line one\nline two"), "{id}: {got:?}");
    }
    assert_eq!(fleet.typed(skipped), "");
}

#[test]
fn each_tab_shows_the_owners_to_all_bubble_and_none_of_it_counts_against_the_auto_budget() {
    let mut fleet = Fleet::new();
    let ids = [
        fleet.add("claude", AgentStatus::Done),
        fleet.add("codex", AgentStatus::Working),
        fleet.add("claude", AgentStatus::NeedsYou(Reason::Permission)),
    ];
    fleet.broadcast(&ids, "wrap up");
    fleet.pump_for(1.0);
    let auto = crate::outbox::Send::auto("nudge", sent::Reason::AutoFix, "a check failed");
    for id in ids {
        let records = records_of(&mut fleet.tabs, id);
        assert_eq!(records.len(), 1, "{id}");
        assert_eq!(records[0].reason, sent::Reason::Broadcast);
        assert_eq!(records[0].reason.tag(), "to all");
        assert!(records[0].hand && !records[0].quiet());
        assert_eq!(fleet.flow.outbox.cap_for(id, &auto).map(|cap| cap.n), Some(1), "{id}");
        assert!(!fleet.flow.outbox.paused(id));
    }
}

#[test]
fn two_broadcasts_in_a_row_reach_an_idle_tab_once_each_and_in_order() {
    let mut fleet = Fleet::new();
    let idle = fleet.add("claude", AgentStatus::Done);
    fleet.broadcast(&[idle], "first");
    fleet.broadcast(&[idle], "second");
    assert_eq!(held(&mut fleet.tabs, idle), ["second"], "the second waits for the first's Enter");
    fleet.pump_for(crate::note_send::HOLD_SECS + 2.0);
    let got = fleet.wait_typed(idle, "second");
    assert_eq!(got.matches("first").count(), 1, "{got:?}");
    assert_eq!(got.matches("second").count(), 1, "{got:?}");
    assert!(got.find("first") < got.find("second"), "{got:?}");
    assert_eq!(got.matches('\r').count(), 2, "{got:?}");
    assert_eq!(held(&mut fleet.tabs, idle), Vec::<String>::new());
}

#[test]
fn a_slash_command_reaches_a_busy_agent_at_once() {
    let mut fleet = Fleet::new();
    let busy = fleet.add("codex", AgentStatus::Working);
    assert_eq!(fleet.broadcast(&[busy], "/compact"), Went { typed: 1, held: 0 });
    fleet.pump_for(1.0);
    let got = fleet.wait_typed(busy, "/compact");
    assert!(once(&got, "/compact"), "{got:?}");
}

#[test]
fn a_tab_that_has_not_had_its_first_prompt_takes_the_message_as_its_first() {
    let mut fleet = Fleet::new();
    let fresh = fleet.add("claude", AgentStatus::SettingUp);
    fleet.tabs.agent_mut(fresh).unwrap().first_prompt = FirstPrompt::Awaiting;
    assert_eq!(fleet.broadcast(&[fresh], "start here"), Went { typed: 1, held: 0 });
    fleet.pump_for(1.0);
    let got = fleet.wait_typed(fresh, "start here");
    assert!(once(&got, "start here"), "{got:?}");
    assert_eq!(fleet.tabs.agent(fresh).unwrap().first_prompt, FirstPrompt::Sent);
}

#[test]
fn a_tab_that_is_not_an_agent_or_is_gone_is_not_counted() {
    let mut fleet = Fleet::new();
    let shell = fleet.tabs.push("shell".into(), Pane::creating());
    let idle = fleet.add("claude", AgentStatus::Done);
    assert_eq!(fleet.broadcast(&[shell, 9999, idle], "hi"), Went { typed: 1, held: 0 });
}

const PASTE_START: &str = "\u{1b}[200~";

fn long_message() -> String {
    let lines: Vec<String> = (0..61).map(|n| format!("line {n} with some more words")).collect();
    lines.join("\n")
}

#[test]
fn a_long_message_is_typed_into_claude_with_no_paste_marks_and_one_enter() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    let text = long_message();
    fleet.broadcast(&[claude], &text);
    assert!(fleet.flow.enter_pending(claude), "the box is not free while the message goes in");
    fleet.pump_for(3.0);
    assert_eq!(fleet.wait_typed(claude, "\r"), format!("{text}\r"));
}

#[test]
fn another_cli_still_gets_the_whole_message_as_one_paste() {
    let mut fleet = Fleet::new();
    let codex = fleet.add("codex", AgentStatus::Done);
    let text = long_message();
    fleet.broadcast(&[codex], &text);
    fleet.pump_for(1.0);
    let got = fleet.wait_typed(codex, "\r");
    assert!(got.starts_with(PASTE_START) && got.ends_with("\u{1b}[201~\r"), "{got:?}");
}

#[test]
fn a_second_send_follows_the_first_with_its_enter_and_never_lands_inside_it() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    let text = long_message();
    fleet.broadcast(&[claude], &text);
    let second = Send::by_hand("second", sent::Reason::PullRequest, "because");
    flow_glue::deliver(&mut fleet.tabs, &mut fleet.flow, claude, &second, &fleet.ctx, fleet.now);
    fleet.pump_for(5.0);
    assert_eq!(fleet.wait_typed(claude, "second\r"), format!("{text}\rsecond\r"));
}

#[test]
fn stop_goes_out_at_once_between_two_pieces_of_a_message() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    let text = long_message();
    fleet.broadcast(&[claude], &text);
    fleet.set(claude, AgentStatus::Working);
    stop(&mut fleet.tabs, &mut fleet.flow, claude, fleet.now);
    fleet.pump_for(3.0);
    let got = fleet.wait_typed(claude, "\r");
    assert_eq!(got.matches('\u{1b}').count(), 1);
    assert!(got.find('\u{1b}').unwrap() < 250, "not after the whole message");
    assert_eq!(got.replace('\u{1b}', ""), format!("{text}\r"));
}

fn standing(fleet: &mut Fleet, tab: u64) -> Vec<Standing> {
    let rows = &fleet.tabs.agent_mut(tab).unwrap().reader.rows;
    rows.queued().map(|queued| queued.standing(now_ms())).collect()
}

fn hear(fleet: &mut Fleet, tab: u64, event: TabEvent) {
    let message = TabMessage { tab_id: tab, generation: 0, event };
    crate::agent_frame::route(&mut fleet.tabs, message, fleet.now);
}

#[test]
fn an_automatic_message_to_claude_shows_at_once_and_its_receipt_marks_it_received() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    let send = Send::auto("PR #4: checks failed", sent::Reason::AutoFix, "because");
    flow_glue::deliver(&mut fleet.tabs, &mut fleet.flow, claude, &send, &fleet.ctx, fleet.now);
    fleet.pump_for(1.0);
    assert_eq!(standing(&mut fleet, claude), [Standing::Sent]);
    hear(&mut fleet, claude, TabEvent::Receipt { prompt: "PR #4: checks failed".into() });
    assert_eq!(standing(&mut fleet, claude), [Standing::Received]);
}

#[test]
fn a_command_or_shell_line_waits_for_no_receipt() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    fleet.broadcast(&[claude], "/compact");
    fleet.broadcast(&[claude], "!git status");
    assert_eq!(standing(&mut fleet, claude), [Standing::Waiting], "the shell line alone is shown");
}

#[test]
fn a_resent_automatic_message_keeps_its_reason_and_replaces_the_lost_one() {
    let mut fleet = Fleet::new();
    let claude = fleet.add("claude", AgentStatus::Done);
    let send = Send::auto("PR #4: checks failed", sent::Reason::AutoFix, "because");
    flow_glue::deliver(&mut fleet.tabs, &mut fleet.flow, claude, &send, &fleet.ctx, fleet.now);
    fleet.pump_for(1.0);
    let id = fleet.tabs.agent(claude).unwrap().reader.rows.queued().next().unwrap().id;
    let again = Action::SendAgain { text: "PR #4: checks failed".into(), forget: Some(id) };
    apply(vec![again], &mut fleet.tabs, claude, &mut fleet.flow, &fleet.ctx, fleet.now);
    let rows = &fleet.tabs.agent(claude).unwrap().reader.rows;
    let waiting: Vec<_> = rows.queued().map(|q| q.record.as_ref().map(|r| r.reason)).collect();
    assert_eq!(waiting, [Some(sent::Reason::AutoFix)]);
    let history = fleet.tabs.agent(claude).unwrap().reader.view.recall.entries();
    assert_eq!(history, Vec::<String>::new());
}
