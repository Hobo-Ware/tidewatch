//! The panel: pure choices, and headless frames for the clicks and for text that never overlaps.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Sense, pos2, vec2};
use std::collections::HashSet;
use tidewatch_core::civil_date::Date;

use tidewatch_core::link_board::{
    Checks, Link, LinkBoard, LinkState, Status as LinkStatus, TitleFrom,
};
use tidewatch_core::panel_event::StepBy;
use tidewatch_core::panel_state::MarkSeen;
use tidewatch_core::panel_view::Why;
use tidewatch_core::progress::Ledger;

use crate::link_filter::Filter;

use super::*;
use crate::test_support::painted_text_rects_nonblank;

const PILL_H: f32 = 28.0;
const PILL_GAP: f32 = 8.0;

const LONG: &str = "# Goal\nAdd a slugify(text) function to lib.py that turns spaces and punctuation into single hyphens, with unit tests, and commit it\n\n## Status\nphase: 2 Build\nstate: working\nnote: writing the validator\n\n## Checklist\n### 1. Understand\n- [x] Restate the goal in one line\n- [x] Read the code that owns the behavior\n### 2. Build\n- [x] Smallest change that does the job -- reused two helpers\n- [~] Pure logic in its own small function with a unit test\n- [ ] Remove anything the change left unused\n- [-] Format, type check and lint on the touched files -- no formatter or linter config in this repo at all\n- [!] Wait for the database\n- [ ] Item six\n- [ ] Item seven\n- [ ] Item eight\n- [ ] Item nine\n- [ ] Item ten\n### 3. PR\n- [ ] Open the PR\n### 4. Done\n- [ ] Report\n\n## Decisions\n- Follow the unittest style of the repo -- match existing code\n- Keep accented letters\n\n## Verified\n- Ran 8 tests, OK -- python3 -m unittest -v\n- Only two files changed\n\n## Not verified\n- No formatter run\n\n## Needs you\n- Decide if accented letters should become ASCII (cafe). Current code keeps them -- it changes the output\n";

fn known(text: &str) -> TabLedger {
    TabLedger { ledger: Ledger::parse(text), updated_ms: Some(0) }
}

struct Panel {
    ctx: egui::Context,
    ledger: Option<TabLedger>,
    jobs: Vec<Card>,
    state: TabState,
    size: egui::Vec2,
    holds_keys: bool,
    stale: bool,
    shown: Option<tidewatch_core::progress::State>,
    links: Option<LinkBoard>,
    live: HashSet<String>,
    alerts: Option<u64>,
    blocks: Blocks,
    marks: Vec<MarkSeen>,
    replies: Replies,
    texts: Vec<(String, Rect)>,
    action: Option<Action>,
    opened: Vec<String>,
}

impl Panel {
    fn new(text: &str, width: f32) -> Self {
        let mut panel = Self {
            ctx: crate::fonts::test_context(),
            ledger: Some(known(text)),
            jobs: Vec::new(),
            state: TabState::default(),
            size: vec2(width, 3000.0),
            holds_keys: false,
            stale: false,
            shown: None,
            links: None,
            live: HashSet::new(),
            alerts: None,
            blocks: Blocks::default(),
            marks: Vec::new(),
            replies: Replies::default(),
            texts: Vec::new(),
            action: None,
            opened: Vec::new(),
        };
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        panel
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Action> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut action = None;
        let (ledger, jobs, state, size) =
            (self.ledger.as_ref(), &self.jobs, &mut self.state, self.size);
        let holds_keys = self.holds_keys;
        let stale = self.stale;
        let shown = self.shown;
        let links = self.links.as_ref();
        let (live, alerts) = (&self.live, self.alerts);
        let (blocks, marks, replies) = (&self.blocks, &self.marks, &self.replies);
        let output = self.ctx.run_ui(raw, |ui| {
            if holds_keys {
                let at = Rect::from_min_size(pos2(0.0, 880.0), vec2(10.0, 10.0));
                let other = ui.interact(at, egui::Id::new("terminal-grid"), Sense::click());
                other.request_focus();
            }
            let input = Input {
                ledger,
                open: &[],
                asked_in_chat: false,
                stale,
                jobs,
                lead_job: None,
                now_ms: 240_000,
                time: 1.0,
                animate: false,
                first: Side::Progress,
                shown,
                links,
                link_live: live,
                link_alerts: alerts,
                blocks: blocks.clone(),
                marks,
                checks: &[],
                replies,
            };
            action = show(ui, Rect::from_min_size(pos2(0.0, 0.0), size), &input, state);
        });
        self.opened.extend(output.platform_output.commands.iter().filter_map(
            |command| match command {
                egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
                _ => None,
            },
        ));
        self.texts.clear();
        for clipped in &output.shapes {
            painted_text_rects_nonblank(&clipped.shape, &mut self.texts);
        }
        self.action.clone_from(&action);
        action
    }

    fn center_of(&self, text: &str) -> Pos2 {
        self.texts
            .iter()
            .find(|(drawn, _)| drawn == text)
            .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", self.texts))
            .1
            .center()
    }

    fn click(&mut self, at: Pos2) -> Option<Action> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        let action = self.frame(vec![button(false)]);
        self.frame(Vec::new());
        action
    }

    fn drawn(&self, text: &str) -> bool {
        self.texts.iter().any(|(drawn, _)| drawn == text)
    }
}

#[test]
fn history_shows_until_a_ledger_arrives_then_the_choice_or_progress() {
    let cases = [
        (None, false, Side::Progress, Side::History),
        (None, false, Side::History, Side::History),
        (Some(Side::Progress), false, Side::Progress, Side::History),
        (None, true, Side::Progress, Side::Progress),
        (None, true, Side::History, Side::History),
        (Some(Side::History), true, Side::Progress, Side::History),
        (Some(Side::Progress), true, Side::History, Side::Progress),
        (Some(Side::Changes), false, Side::Progress, Side::Changes),
        (Some(Side::Changes), true, Side::History, Side::Changes),
    ];
    for (chosen, has_ledger, first, want) in cases {
        assert_eq!(
            side_shown(chosen, has_ledger, first),
            want,
            "{chosen:?} {has_ledger} {first:?}"
        );
    }
    assert_eq!(Side::from(RightPanel::Progress), Side::Progress);
    assert_eq!(Side::from(RightPanel::History), Side::History);
}

#[test]
fn the_switch_offers_progress_only_with_a_ledger_and_always_changes_before_history() {
    assert_eq!(sides(true), [Side::Progress, Side::Changes, Side::History]);
    assert_eq!(sides(false), [Side::Changes, Side::History]);
    let labels: Vec<&str> = sides(true).iter().map(|side| side.label()).collect();
    assert_eq!(labels, ["Plan", "Changes", "History"]);
}

#[test]
fn a_tab_remembers_its_choices_and_forgets_closed_tabs() {
    let mut memory = Memory::default();
    memory.tab(1).chosen = Some(Side::History);
    memory.tab(1).toggle_rows();
    memory.tab(2);
    assert_eq!(memory.tab(1).chosen, Some(Side::History));
    assert!(memory.tab(1).show_all_rows() && !memory.tab(2).show_all_rows());
    memory.forget_except(|id| id == 2);
    assert_eq!(memory.tab(1).chosen, None, "a closed tab starts over");
}

#[test]
fn tags_flow_into_rows_and_a_row_break_never_leaves_the_edge() {
    let (places, height) = flow(&[80.0, 90.0, 70.0], 300.0, PILL_H, PILL_GAP);
    assert_eq!(places, [(0.0, 0.0), (88.0, 0.0), (186.0, 0.0)]);
    assert_eq!(height, PILL_H);
    let (places, height) = flow(&[120.0, 120.0, 120.0], 260.0, PILL_H, PILL_GAP);
    assert_eq!(places, [(0.0, 0.0), (128.0, 0.0), (0.0, PILL_H + PILL_GAP)]);
    assert_eq!(height, 2.0 * PILL_H + PILL_GAP);
    assert_eq!(flow(&[], 100.0, PILL_H, PILL_GAP), (Vec::new(), 0.0));
}

#[test]
fn no_question_means_no_card_and_no_button() {
    let text = LONG.replace("## Needs you\n- Decide if accented letters should become ASCII (cafe). Current code keeps them -- it changes the output\n", "## Needs you\n- Nothing needs you.\n");
    let panel = Panel::new(&text, 420.0);
    assert!(!panel.drawn("Something else") && !panel.drawn("?"));
}

#[test]
fn a_finished_stage_hides_behind_a_link_and_it_toggles() {
    let mut panel = Panel::new(LONG, 420.0);
    assert!(panel.drawn("Show 1 finished stage"), "{:?}", panel.texts);
    assert!(panel.drawn("Item ten") && panel.drawn("Open the PR"), "open stages show every step");
    assert!(!panel.drawn("Restate the goal in one line"));
    let at = panel.center_of("Show 1 finished stage");
    panel.click(at);
    assert!(panel.state.show_all_rows());
    assert!(panel.drawn("Restate the goal in one line") && panel.drawn("Show less"));
    let at = panel.center_of("Show less");
    panel.click(at);
    assert!(!panel.drawn("Restate the goal in one line"));
}

#[test]
fn decisions_not_verified_and_verified_sit_open_under_the_steps() {
    let panel = Panel::new(LONG, 420.0);
    let order = [
        "Item ten",
        "DECISIONS",
        "Keep accented letters",
        "NOT VERIFIED",
        "No formatter run",
        "VERIFIED",
    ];
    let tops: Vec<f32> = order.iter().map(|text| top_of(&panel, text)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{order:?} {tops:?}");
    assert!(panel.texts.iter().any(|(text, _)| text.starts_with("Ran 8 tests")));
    assert!(
        !panel.texts.iter().any(|(text, _)| text.starts_with("Show ") && text.contains("verified"))
    );
    for tab in ["Decisions 2", "Done 3", "Plan 10"] {
        assert!(!panel.drawn(tab), "{tab:?} is no tab: {:?}", panel.texts);
    }
}

#[test]
fn a_block_with_nothing_in_it_is_not_drawn() {
    let panel = Panel::new("# Goal\nx\n\n## Verified\n- ok\n\n## Not verified\n- nothing\n", 420.0);
    assert!(panel.drawn("VERIFIED") && panel.drawn("ok"));
    assert!(!panel.drawn("NOT VERIFIED") && !panel.drawn("DECISIONS") && !panel.drawn("LINKS"));
}

fn many(section: &str, count: usize) -> String {
    let items = (1..=count).map(|n| format!("- item {n}")).collect::<Vec<_>>().join("\n");
    format!("# Goal\nx\n\n## {section}\n{items}\n")
}

#[test]
fn every_item_of_a_long_list_is_drawn_with_no_fold() {
    for section in ["Decisions", "Not verified", "Verified"] {
        let panel = Panel::new(&many(section, 9), 420.0);
        for n in 1..=9 {
            assert!(panel.drawn(&format!("item {n}")), "{section}: item {n} in {:?}", panel.texts);
        }
        assert!(!panel.texts.iter().any(|(text, _)| text.starts_with("Show ")), "{section}");
    }
}

#[test]
fn show_less_is_offered_only_while_hiding_a_stage_can_change_what_shows() {
    let all_over = "# Goal\nx\n\n## Checklist\n### 1. A\n- [x] first\n### 2. B\n- [x] second\n";
    let mut panel = Panel::new(all_over, 420.0);
    assert!(panel.drawn("first") && panel.drawn("second"));
    assert!(!panel.drawn("Show less") && !panel.texts.iter().any(|(t, _)| t.starts_with("Show ")));
    panel.state.toggle_rows();
    panel.frame(Vec::new());
    assert!(!panel.state.show_all_rows(), "nothing to fold, so an open fold is reset");
}

#[test]
fn the_header_says_the_goal_never_a_ring_count_and_the_meta_line_says_the_reported_state() {
    let panel = Panel::new(LONG, 420.0);
    assert!(!panel.texts.iter().any(|(text, _)| text.starts_with("Step ")), "{:?}", panel.texts);
    assert!(!panel.texts.iter().any(|(text, _)| text == "3/13" || text.starts_with("0/")));
    assert!(
        panel.drawn("Needs you"),
        "a question the agent holds makes it needs you, a blocked step does not make it blocked"
    );
    assert!(!panel.texts.iter().any(|(text, _)| text.contains("updated")), "{:?}", panel.texts);
}

#[test]
fn an_old_ten_phase_ledger_still_reads_as_four_stages() {
    let text = "# Goal\nShip it\n\n## Status\nphase: 7 Review\nstate: waiting\n\n## Checklist\n### 1. Understand and decide\n- [x] a\n### 2. Build\n- [x] b\n### 3. Gate\n- [x] c\n### 4. Validate against production\n- [x] d\n### 5. Preview\n- [x] e\n### 6. PR\n- [x] Open it\n### 7. Review\n- [~] Wait for CI\n### 8. Ship\n- [ ] Merge\n### 9. Verify live\n- [ ] Errors\n### 10. Close out\n- [ ] Report\n";
    let panel = Panel::new(text, 420.0);
    for stage in ["PR", "Done"] {
        assert!(panel.drawn(stage), "{stage:?} in {:?}", panel.texts);
    }
    assert!(panel.drawn("Open it") && panel.drawn("Wait for CI") && panel.drawn("Merge"));
    assert!(panel.drawn("Show 2 finished stages"), "{:?}", panel.texts);
    assert!(!panel.drawn("Gate") && !panel.drawn("c"));
}

#[test]
fn no_text_overlaps_at_any_width_the_card_has() {
    for width in [200.0, 240.0, 300.0, 330.0, 420.0, 640.0] {
        let mut panel = Panel::new(LONG, width);
        let at = panel.center_of("Show 1 finished stage");
        panel.click(at);
        assert_clean(&panel, width);
    }
}

const LINKED: &str = "# Goal\nShip the preview at localhost:5174 today\n\n## Status\nphase: 2 Build\nstate: waiting\n\n## Checklist\n### 2. Build\n- [x] Check http://localhost:8787/jobs -- see [the PR](https://github.com/o/r/pull/12)\n- [ ] Plain item\n\n## Verified\n- Opened https://claude.ai/artifact/abc and it loaded\n\n## Needs you\n- Which base should the preview use? Notes at https://example.com/notes\n";

impl Panel {
    fn opened_by_clicking_along(&mut self, text: &str, step: usize) -> Vec<String> {
        let rect = self.texts.iter().find(|(drawn, _)| drawn.starts_with(text)).unwrap().1;
        let before = self.opened.len();
        let mut x = rect.left() + 1.0;
        while x < rect.right() {
            self.click(pos2(x, rect.center().y));
            x += step as f32;
        }
        self.opened[before..].to_vec()
    }
}

#[test]
fn a_link_in_the_goal_a_row_a_note_and_the_question_opens_and_plain_text_does_not() {
    let mut panel = Panel::new(LINKED, 640.0);
    let cases = [
        ("Ship the preview", "http://localhost:5174"),
        ("Check http://localhost:8787/jobs", "http://localhost:8787/jobs"),
        ("Opened https", "https://claude.ai/artifact/abc"),
    ];
    for (text, url) in cases {
        let opened = panel.opened_by_clicking_along(text, 3);
        assert!(opened.iter().any(|u| u == url), "{text:?} opened {opened:?}");
        assert!(opened.iter().all(|u| crate::links::is_web_url(u)), "{opened:?}");
    }
    let opened = panel.opened_by_clicking_along("Plain item", 3);
    assert_eq!(opened.len(), 0);
}

const SMALL: &str = "# Goal\nx\n\n## Status\nphase: 2 Build\nstate: working\n";

fn tall(text: &str, width: f32) -> Panel {
    let mut panel = Panel::new(text, width);
    panel.size = vec2(width, 2400.0);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel
}

#[test]
fn the_panel_copies_nothing_of_the_chats_end_block() {
    let panel = tall(SMALL, 420.0);
    for text in ["Last turn", "Done", "Next", "Done check"] {
        assert!(!panel.drawn(text), "{text:?} is the chat's, drawn in {:?}", panel.texts);
    }
    assert!(!panel.drawn("Answer"), "the Reader's card is the one place to answer");
}

#[test]
fn the_last_message_is_no_source_of_the_waiting_on_you_line() {
    let panel = tall(SMALL, 420.0);
    for text in ["Waiting on you", "Reply in the chat"] {
        assert!(!panel.drawn(text), "{text:?} drawn in {:?}", panel.texts);
    }
}

#[test]
fn a_tab_with_no_check_draws_nothing_of_the_last_turn() {
    let mut panel = Panel::new(SMALL, 420.0);
    panel.size = vec2(420.0, 2400.0);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    for text in ["Done", "Next", "Last turn", "Done check", "Waiting on you", "Answer"] {
        assert!(!panel.drawn(text), "{text:?} in {:?}", panel.texts);
    }
}

#[test]
fn a_ledger_question_sits_in_the_waiting_on_you_card_with_one_answer_button_and_no_options() {
    let panel = tall(LONG, 420.0);
    assert!(panel.drawn("WAITING ON YOU") && panel.drawn("Answer"));
    for text in ["NEEDS YOU", "Answer in the question card", "Something else", "Not now"] {
        assert!(!panel.drawn(text), "{text:?} drawn in {:?}", panel.texts);
    }
}

#[test]
fn a_question_in_the_report_alone_is_new_to_the_owner() {
    let mut panel = Panel::new(SMALL, 420.0);
    assert_eq!(panel.state.seen, None);
    panel.ledger = Some(known(&format!("{SMALL}\n## Needs you\n- Which base?\n")));
    panel.frame(Vec::new());
    assert!(panel.state.seen.is_some());
    let first = panel.state.seen;
    panel.ledger = Some(known(&format!("{SMALL}\n## Needs you\n- Which name?\n")));
    panel.frame(Vec::new());
    assert_ne!(panel.state.seen, first, "a different question is new");
}

const ASKING: &str = "# Goal\nShip it\n\n## Status\nstate: waiting\n\n## Needs you\n- Post the Slack follow-up -- the owner wanted it out today -- options: Post it | Skip it* | Draft only | Ask Sam | Later\n";

fn recap_report(state: &str) -> Ledger {
    let done = state == "done";
    let stage = |name: &str, kind: &str, status: &str| serde_json::json!({ "name": name, "kind": kind, "status": if done { "done" } else { status } });
    let step = |stage: &str, text: &str, status: &str, extra: serde_json::Value| {
        let mut step = serde_json::json!({
            "stage": stage, "text": text, "status": if done { "done" } else { status }
        });
        step.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        step
    };
    let mut args = serde_json::json!({
        "goal": "Link each season recap line to the cast it names, and backfill old rows",
        "title": "Link each recap line to its cast, and backfill old rows",
        "state": state,
        "now": "Backfill step 2 is running",
        "stages": [
            stage("Build", "build", "done"),
            stage("Ship", "ship", "done"),
            stage("Backfill", "ship", "active"),
            stage("Verify", "verify", "todo")
        ],
        "steps": [
            step("Backfill", "Live season route serves the new line format", "done", serde_json::json!({ "evidence": "200, people empty" })),
            step("Backfill", "Check links against each season's cast", "active", serde_json::json!({})),
            step("Backfill", "Guarded backfill writes", "blocked", serde_json::json!({ "reason": "waits on your answer" })),
            step("Verify", "Check one linked row on the live route", "todo", serde_json::json!({}))
        ],
        "verified": [{ "text": "Unit tests" }],
        "not_verified": [{ "text": "Live row" }],
        "decisions": [{ "text": "Batches of 500" }]
    });
    if state == "needs_you" {
        args.as_object_mut().unwrap().extend(
            serde_json::json!({
                "needs_you": {
                    "question": "When should step 3 run?",
                    "options": ["Pause after step 2", "Let it all run now", "Pause right now"],
                    "recommended": 0,
                    "why": "step 2 keeps running until you answer"
                },
                "waiting_on": { "job": "recap-people-backfill" }
            })
            .as_object()
            .unwrap()
            .clone(),
        );
    }
    tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
        .unwrap_or_else(|problems| panic!("{problems:?}"))
        .to_ledger()
}

fn backfill_job() -> Card {
    Card::Bar(crate::job_model::BarCard {
        id: 3,
        name: "recap-people-backfill".to_owned(),
        right: Some("4%".to_owned()),
        fraction: 0.04,
        detail: "people \u{b7} 2,246 of 58,650 rows".to_owned(),
        stats: "12/min \u{b7} 9h 46m left \u{b7} 30m 00s elapsed".to_owned(),
    })
}

fn recap_panel(state: &str, width: f32) -> Panel {
    let mut panel = Panel::new("# Goal\nx\n", width);
    panel.ledger = Some(TabLedger { ledger: recap_report(state), updated_ms: Some(0) });
    panel.jobs = vec![backfill_job()];
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel
}

#[test]
fn the_needs_you_report_draws_the_board_top_to_bottom() {
    let panel = recap_panel("needs_you", 520.0);
    let at = |text: &str| {
        panel
            .texts
            .iter()
            .find(|(drawn, _)| drawn == text)
            .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", panel.texts))
            .1
            .top()
    };
    let order = [
        "GOAL",
        "Link each recap line to its cast, and backfill old rows",
        "Needs you",
        "1 of 4 steps done",
        "Backfill step 2 is running",
        "WAITING ON YOU",
        "When should step 3 run?",
        "Answer",
        "Backfill",
        "Live season route serves the new line format",
        "Check links against each season's cast",
        "recap-people-backfill",
        "Guarded backfill writes",
        "Verify",
        "Check one linked row on the live route",
        "DECISIONS",
        "Batches of 500",
        "NOT VERIFIED",
        "Live row",
        "VERIFIED",
        "Unit tests",
    ];
    let tops: Vec<f32> = order.iter().map(|text| at(text)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] <= pair[1] + 0.5), "{order:?} {tops:?}");
    assert!(panel.drawn("waits on your answer"), "{:?}", panel.texts);
    assert!(panel.drawn("claimed \u{b7} 200, people empty"), "the proof is a line under its step");
    for text in
        ["Let it all run now", "Something else", "Waiting for", "Waiting on you", "NEEDS YOU"]
    {
        assert!(!panel.drawn(text), "{text:?} drawn in {:?}", panel.texts);
    }
    assert!(panel.drawn("2,246 of 58,650 rows \u{b7} 9h 46m left"), "{:?}", panel.texts);
    let jobs = panel.texts.iter().filter(|(text, _)| text == "recap-people-backfill").count();
    assert_eq!(jobs, 1, "the job the report waits on is drawn once, under the lit step");
    for lane in ["DOING NOW", "UP NEXT", "DONE", "PARKED", "Plan 3", "Done 1", "Decisions 1"] {
        assert!(!panel.drawn(lane), "{lane:?} is gone: {:?}", panel.texts);
    }
}

#[test]
fn a_blocked_reason_is_amber_and_wraps_in_full_under_its_step() {
    let mut panel = recap_panel("needs_you", 220.0);
    panel.ledger = Some(TabLedger {
        ledger: {
            let mut ledger = recap_report("needs_you");
            let item = ledger
                .checklist
                .iter_mut()
                .flat_map(|phase| phase.items.iter_mut())
                .find(|item| item.why.as_deref() == Some("waits on your answer"))
                .unwrap();
            item.why = Some(
                "waits on your answer about the batch size, the window and the retry budget"
                    .to_owned(),
            );
            ledger
        },
        updated_ms: Some(0),
    });
    panel.frame(Vec::new());
    let rows: Vec<&String> = panel
        .texts
        .iter()
        .map(|(text, _)| text)
        .filter(|text| text.contains("retry budget"))
        .collect();
    assert_eq!(rows.len(), 1, "{:?}", panel.texts);
    assert!(rows[0].starts_with("waits on your answer about the batch size"), "{rows:?}");
}

#[test]
fn a_working_report_has_no_question_card_and_a_done_one_reads_as_a_summary_with_every_stage() {
    let working = recap_panel("working", 520.0);
    assert!(!working.drawn("WAITING ON YOU") && working.drawn("Working"));
    assert!(!working.texts.iter().any(|(text, _)| text.contains("updated")));
    let mut done = recap_panel("done", 520.0);
    done.jobs.clear();
    done.frame(Vec::new());
    assert!(done.drawn("Done") && !done.drawn("Waiting for"), "{:?}", done.texts);
    for stage in ["Backfill", "Verify"] {
        assert!(done.drawn(stage), "every finished stage is a node: {:?}", done.texts);
    }
    for step in ["Guarded backfill writes", "Check one linked row on the live route"] {
        assert!(done.drawn(step), "a finished stage shows its last step: {:?}", done.texts);
    }
    assert!(!done.drawn("Live season route serves the new line format"), "the rest is a tooltip");
}

#[test]
fn a_wait_shows_what_it_waits_for_on_its_own_line_with_or_without_a_running_job() {
    let mut panel = recap_panel("working", 520.0);
    let mut ledger = recap_report("working");
    ledger.status.state = Some(tidewatch_core::progress::State::Waiting);
    ledger.waiting_on = Some(tidewatch_core::progress_report::WaitingOn::Pr(2340));
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(panel.drawn("PR #2340") && panel.drawn("Waiting for"), "{:?}", panel.texts);
    assert!(
        panel.drawn("2,246 of 58,650 rows \u{b7} 9h 46m left"),
        "the running job does not hide it"
    );
    panel.jobs.clear();
    panel.frame(Vec::new());
    assert!(panel.drawn("PR #2340") && panel.drawn("Waiting"));
    let label = panel.texts.iter().find(|(t, _)| t == "Waiting for").unwrap().1;
    let value = panel.texts.iter().find(|(t, _)| t == "PR #2340").unwrap().1;
    assert!(value.left() > label.right(), "beside the label on a wide panel");
}

#[test]
fn in_a_narrow_panel_a_wait_stacks_its_value_under_its_label() {
    let mut panel = recap_panel("working", 340.0);
    panel.jobs.clear();
    let mut ledger = recap_report("working");
    ledger.waiting_on = Some(tidewatch_core::progress_report::WaitingOn::Pr(2340));
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    let label = panel.texts.iter().find(|(t, _)| t == "Waiting for").unwrap().1;
    let value = panel.texts.iter().find(|(t, _)| t == "PR #2340").unwrap().1;
    assert!(value.top() >= label.bottom() - 0.5 && value.left() == label.left());
}

#[test]
fn a_wait_ends_with_the_question_the_owner_answered() {
    let mut ledger = recap_report("needs_you");
    ledger.waiting_on =
        Some(tidewatch_core::progress_report::WaitingOn::Date(Date::parse("2026-11-02").unwrap()));
    let mut panel = recap_panel("needs_you", 520.0);
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(panel.drawn("WAITING ON YOU") && panel.drawn("until 2026-11-02"));
    panel.stale = true;
    panel.blocks.out_of_date = Some(Why::QuestionAnswered);
    panel.frame(Vec::new());
    assert!(!panel.drawn("WAITING ON YOU"), "{:?}", panel.texts);
    assert!(!panel.drawn("Waiting for") && !panel.drawn("until 2026-11-02"), "{:?}", panel.texts);
    assert!(panel.drawn("Working"), "{:?}", panel.texts);
}

#[test]
fn the_state_the_tab_shows_decides_the_word_even_when_the_report_says_otherwise() {
    let mut panel = recap_panel("done", 520.0);
    panel.shown = Some(tidewatch_core::progress::State::Working);
    panel.frame(Vec::new());
    assert!(panel.drawn("Working"), "{:?}", panel.texts);
    assert!(!panel.drawn("Done"), "{:?}", panel.texts);
}

#[test]
fn no_board_text_overlaps_or_leaves_the_card_at_any_width() {
    for width in [200.0, 240.0, 300.0, 420.0, 640.0] {
        let panel = recap_panel("needs_you", width);
        for (index, (a, a_rect)) in panel.texts.iter().enumerate() {
            assert!(a_rect.right() <= width + 0.5, "{a:?} runs past the card at {width}");
            for (b, b_rect) in &panel.texts[index + 1..] {
                assert!(
                    !a_rect.shrink(0.5).intersects(b_rect.shrink(0.5)),
                    "{a:?} {a_rect:?} overlaps {b:?} {b_rect:?} at {width}"
                );
            }
        }
    }
}

const AT: i64 = 240_000;
const MIN: i64 = 60_000;
const QUESTION: &str = "Post the Slack follow-up";

fn shared(url: &str, title: &str, note: Option<&str>, ago_min: i64) -> Link {
    Link {
        url: url.to_owned(),
        title: title.to_owned(),
        note: note.map(str::to_owned),
        first_seen_ms: AT - ago_min * MIN,
        title_from: TitleFrom::Agent,
        state: LinkState::Unknown,
        status: LinkStatus::default(),
    }
}

fn five_links() -> LinkBoard {
    let mut board = LinkBoard::default();
    for link in [
        shared("https://example.com/notes", "Notes on bonus pools in other teams", None, 300),
        shared("https://github.com/o/r/issues/38", "#38 Spend page loads slowly", None, 180),
        shared("https://docs.google.com/document/d/1", "Mercury spend export, October", None, 60),
        shared("https://github.com/o/r/pull/42", "#42 feat: profit and spend dashboard", None, 40),
        shared("https://claude.ai/artifact/abc", "Split options compared", Some(QUESTION), 12),
    ] {
        board.absorb(&link);
    }
    board
}

fn with_links(text: &str, width: f32, board: LinkBoard) -> Panel {
    let mut panel = Panel::new(text, width);
    panel.links = Some(board);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel
}

fn top_of(panel: &Panel, text: &str) -> f32 {
    panel
        .texts
        .iter()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", panel.texts))
        .1
        .top()
}

fn assert_clean(panel: &Panel, width: f32) {
    for (index, (a, a_rect)) in panel.texts.iter().enumerate() {
        assert!(a_rect.right() <= width + 0.5, "{a:?} runs past the card at {width}");
        for (b, b_rect) in &panel.texts[index + 1..] {
            assert!(
                !a_rect.shrink(0.5).intersects(b_rect.shrink(0.5)),
                "{a:?} {a_rect:?} overlaps {b:?} {b_rect:?} at {width}"
            );
        }
    }
}

#[test]
fn the_links_card_sits_under_the_title_and_the_waiting_on_you_card() {
    let panel = with_links(ASKING, 420.0, five_links());
    assert!(top_of(&panel, "Ship it") < top_of(&panel, "WAITING ON YOU"));
    assert!(top_of(&panel, "WAITING ON YOU") < top_of(&panel, "LINKS"));
    assert!(!panel.drawn("Skip it"), "the options are the question card's, not the panel's");
    assert!(panel.drawn("Answer"), "one button brings the question card");
    assert!(panel.drawn("5"), "the count tag");
}

#[test]
fn without_links_there_is_no_card() {
    let none = Panel::new(ASKING, 420.0);
    assert!(!none.drawn("LINKS"));
    let empty = with_links(ASKING, 420.0, LinkBoard::default());
    assert!(!empty.drawn("LINKS"));
}

#[test]
fn seven_links_list_the_newest_three_with_kind_tags_and_meta_then_show_all_expands_in_place() {
    let mut panel = with_links(ASKING, 520.0, with_archive());
    for shown in [
        "Split options compared",
        "#42 feat: profit and spend dashboard",
        "Mercury spend export, October",
    ] {
        assert!(panel.drawn(shown), "{shown}");
    }
    for hidden in ["#38 Spend page loads slowly", "Notes on bonus pools in other teams"] {
        assert!(!panel.drawn(hidden), "{hidden}");
    }
    for tag in ["Artifact", "PR", "Doc"] {
        assert!(panel.drawn(tag), "{tag}");
    }
    assert!(panel.drawn(&format!("claude.ai \u{b7} for: {QUESTION} \u{b7} 12m ago")));
    assert!(panel.drawn("o/r \u{b7} 40m ago"));
    let at = panel.center_of("Show all 7");
    panel.click(at);
    assert!(panel.state.links.all);
    for shown in ["#38 Spend page loads slowly", "Notes on bonus pools in other teams"] {
        assert!(panel.drawn(shown), "{shown}");
    }
    assert!(panel.drawn("Issue") && panel.drawn("Web"));
    assert!(!panel.drawn("Show all 7") && panel.drawn("Show less"));
    let at = panel.center_of("Show less");
    panel.click(at);
    assert!(!panel.state.links.all && !panel.drawn("#38 Spend page loads slowly"));
}

#[test]
fn six_links_or_fewer_have_no_fold() {
    let mut board = LinkBoard::default();
    for n in 0..6 {
        board.absorb(&shared(&format!("https://a.dev/{n}"), &format!("Link {n}"), None, n));
    }
    let panel = with_links(ASKING, 420.0, board);
    assert!(!panel.drawn("Show all 6") && !panel.drawn("Show less"));
    assert!(panel.drawn("Link 0") && panel.drawn("Link 5"));
}

#[test]
fn no_links_card_text_overlaps_or_leaves_the_card_at_any_width_collapsed_or_open() {
    for width in [200.0, 240.0, 300.0, 420.0, 640.0] {
        let plain = with_links(ASKING, width, five_links());
        assert_clean(&plain, width);
        let mut panel = with_links(ASKING, width, with_archive());
        assert_clean(&panel, width);
        let at = panel.center_of("Show all 7");
        panel.click(at);
        assert_clean(&panel, width);
    }
}

#[test]
fn no_links_card_text_overlaps_with_no_ledger_either() {
    for width in [200.0, 300.0, 520.0] {
        let mut panel = Panel::new(ASKING, width);
        panel.ledger = None;
        panel.links = Some(five_links());
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        assert!(panel.drawn("LINKS") && panel.drawn("Split options compared"), "{width}");
        assert_clean(&panel, width);
    }
}

#[test]
fn a_tab_with_links_and_no_ledger_still_shows_the_card() {
    let mut panel = Panel::new(ASKING, 420.0);
    panel.ledger = None;
    panel.links = Some(five_links());
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    assert!(panel.drawn("LINKS"));
    assert!(!panel.drawn("WAITING ON YOU"));
}

#[test]
fn a_click_on_a_title_opens_the_link_and_the_copy_button_asks_for_the_address_to_be_copied() {
    let mut panel = with_links(ASKING, 520.0, five_links());
    let at = panel.center_of("Split options compared");
    assert_eq!(panel.click(at), None);
    assert_eq!(panel.opened, ["https://claude.ai/artifact/abc"]);
    let copy = panel.center_of(stdusk_egui::ui::icons::COPY);
    assert_eq!(
        panel.click(copy),
        Some(Action::CopyLink("https://claude.ai/artifact/abc".to_owned()))
    );
    assert_eq!(panel.opened.len(), 1, "copying does not open");
}

#[test]
fn a_links_card_with_a_long_title_and_meta_is_cut_not_overlapped() {
    let mut board = LinkBoard::default();
    board.absorb(&shared(
        "https://a-very-long-host-name.example.com/a/very/long/path",
        &"A title that goes on and on ".repeat(4),
        Some(&"a note that explains and explains ".repeat(4)),
        3,
    ));
    for width in [200.0, 300.0, 640.0] {
        let panel = with_links(ASKING, width, board.clone());
        assert_clean(&panel, width);
    }
}

fn archived(url: &str, title: &str, ago_min: i64, state: LinkState) -> Link {
    Link { state, ..shared(url, title, None, ago_min) }
}

fn with_archive() -> LinkBoard {
    let mut board = five_links();
    board.absorb(&archived(
        "https://github.com/o/r/pull/9",
        "#9 fix: round totals",
        700,
        LinkState::Merged,
    ));
    board.absorb(&archived(
        "https://github.com/o/r/issues/7",
        "#7 Export fails",
        900,
        LinkState::Closed,
    ));
    board
}

fn needing(url: &str, title: &str, ago_min: i64) -> Link {
    Link {
        state: LinkState::Open,
        status: LinkStatus { checks: Some(Checks::Fail), ..LinkStatus::default() },
        ..shared(url, title, None, ago_min)
    }
}

#[test]
fn seven_links_or_more_get_only_the_chips_that_split_them_and_no_search_box_under_ten() {
    let panel = with_links(ASKING, 640.0, with_archive());
    for chip in ["All", "PRs", "Issues", "Artifacts", "Docs and web", "Open", "Done"] {
        assert!(panel.drawn(chip), "{chip}");
    }
    assert!(!panel.drawn("Needs action"), "a chip with nothing behind it is left out");
    assert!(!panel.drawn("Search links"), "seven links get no search box");
    assert!(panel.drawn("7"), "everything: five open and two done, the count tag and the All chip");
    assert!(panel.drawn("2"), "the two PRs and the two done ones both count 2");
}

#[test]
fn six_links_or_fewer_have_no_chips_and_no_search_box() {
    let mut board = LinkBoard::default();
    for n in 0..3 {
        board.absorb(&shared(&format!("https://a.dev/{n}"), &format!("Link {n}"), None, n));
    }
    let panel = with_links(ASKING, 520.0, board);
    assert!(!panel.drawn("All") && !panel.drawn("Search links") && !panel.drawn("Done"));
}

#[test]
fn a_type_chip_keeps_that_kind_and_a_state_chip_toggles() {
    let mut panel = with_links(ASKING, 640.0, with_archive());
    let at = panel.center_of("Done");
    panel.click(at);
    assert!(panel.drawn("#9 fix: round totals") && panel.drawn("#7 Export fails"));
    assert!(!panel.drawn("Split options compared"), "the open ones are filtered out");
    let at = panel.center_of("PRs");
    panel.click(at);
    assert!(panel.drawn("#9 fix: round totals") && !panel.drawn("#7 Export fails"));
    let at = panel.center_of("Done");
    panel.click(at);
    assert_eq!(panel.state.links.filter.bucket, None, "a second click on the state chip clears it");
    let at = panel.center_of("All");
    panel.click(at);
    assert_eq!(panel.state.links.filter, Filter::default());
}

#[test]
fn a_filter_that_keeps_nothing_says_so_and_show_all_brings_every_link_back() {
    let mut panel = with_links(ASKING, 640.0, with_archive());
    let at = panel.center_of("Done");
    panel.click(at);
    let at = panel.center_of("Artifacts");
    panel.click(at);
    assert!(panel.drawn("Nothing is done in artifacts \u{b7} "), "{:?}", panel.texts);
    assert!(!panel.drawn("Split options compared"));
    let at = panel.center_of("Show all");
    panel.click(at);
    assert!(panel.drawn("Split options compared"));
    assert_eq!(panel.state.links.filter, Filter::default());
}

#[test]
fn typing_in_the_search_box_narrows_the_rows_to_the_matching_links() {
    let mut board = with_archive();
    for n in 50..53 {
        let url = format!("https://github.com/o/r/pull/{n}");
        board.absorb(&shared(&url, &format!("#{n} more work"), None, 400 + i64::from(n)));
    }
    let mut panel = with_links(ASKING, 640.0, board);
    let at = panel.center_of("Search links");
    panel.click(at);
    panel.frame(vec![Event::Text("split".to_owned())]);
    panel.frame(Vec::new());
    assert_eq!(panel.state.links.filter.search, "split");
    assert!(panel.drawn("Split options compared"));
    assert!(!panel.drawn("Mercury spend export, October") && !panel.drawn("Search links"));
}

#[test]
fn the_link_that_needs_action_is_the_first_row_however_old_it_is() {
    let mut board = five_links();
    board.absorb(&needing("https://github.com/o/r/pull/5", "#5 old and failing", 2_000));
    let panel = with_links(ASKING, 640.0, board);
    assert!(top_of(&panel, "#5 old and failing") < top_of(&panel, "Split options compared"));
    assert!(panel.drawn("checks failing"));
}

#[test]
fn a_row_says_live_for_a_repo_a_forwarder_delivers_for_and_when_it_was_checked_for_the_rest() {
    let mut board = LinkBoard::default();
    let looked = LinkStatus { checked_ms: Some(240_000 - 12 * 60_000), ..LinkStatus::default() };
    for (url, title) in [
        ("https://github.com/o/live/pull/1", "Live one"),
        ("https://github.com/o/polled/pull/2", "Polled one"),
    ] {
        board.absorb(&Link {
            state: LinkState::Open,
            status: looked.clone(),
            ..shared(url, title, None, 1)
        });
    }
    for n in 0..5 {
        board.absorb(&shared(&format!("https://a.dev/{n}"), &format!("Link {n}"), None, 5 + n));
    }
    let mut panel = Panel::new(ASKING, 640.0);
    panel.links = Some(board);
    panel.live = HashSet::from(["o/live".to_owned()]);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    assert!(panel.drawn("live"));
    assert!(panel.drawn("o/polled \u{b7} 1m ago \u{b7} checked 12m ago"), "{:?}", panel.texts);
    assert!(panel.drawn("o/live \u{b7} 1m ago"), "{:?}", panel.texts);
}

#[test]
fn the_progress_switch_dot_lasts_until_the_panel_shows_the_links_again() {
    let mut panel = with_links(ASKING, 420.0, five_links());
    assert!(panel.state.unseen_links(Some(1)));
    assert!(!panel.state.unseen_links(None));
    panel.alerts = Some(1);
    panel.frame(Vec::new());
    assert!(!panel.state.unseen_links(Some(1)), "the panel showed it");
    assert!(panel.state.unseen_links(Some(2)), "a newer alert is new again");
}

#[test]
fn no_card_text_overlaps_or_leaves_the_card_with_chips_search_and_rows_at_any_width() {
    for width in [200.0, 240.0, 300.0, 420.0, 640.0] {
        let mut board = with_archive();
        board.absorb(&needing("https://github.com/o/r/pull/5", "#5 failing", 20));
        let mut panel = with_links(ASKING, width, board);
        panel.live = HashSet::from(["o/r".to_owned()]);
        panel.frame(Vec::new());
        assert_clean(&panel, width);
        let at = panel.center_of("Show all 8");
        panel.click(at);
        assert_clean(&panel, width);
        let at = panel.center_of("Done");
        panel.click(at);
        assert_clean(&panel, width);
    }
}

fn aged(report: &str) -> Blocks {
    Blocks { report: Some(report.to_owned()), ..Blocks::default() }
}

fn rect_of(panel: &Panel, text: &str) -> Rect {
    panel
        .texts
        .iter()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text:?} not in {:?}", panel.texts))
        .1
}

#[test]
fn the_status_line_says_the_steps_done_and_how_old_the_report_and_the_note_is_now() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.blocks = aged("2m ago");
    panel.frame(Vec::new());
    let word = rect_of(&panel, "Needs you");
    let note = rect_of(&panel, "writing the validator");
    let meta = rect_of(&panel, "3 of 13 steps done \u{b7} 2m ago");
    assert!(word.top() < meta.bottom() && meta.left() > word.right());
    assert!(note.top() > meta.bottom(), "the note is one line under the status line");
    assert!(
        !panel.drawn("out of date")
            && !panel
                .texts
                .iter()
                .any(|(t, _)| t.contains("happened since") || t.contains("stage 2"))
    );
}

#[test]
fn a_report_the_facts_contradict_is_marked_on_the_goal_row_with_the_count_beside_the_mark() {
    let mut panel = Panel::new(SMALL, 420.0);
    panel.blocks = Blocks {
        out_of_date: Some(Why::WorkingButTurnEnded),
        since: Some("3 things happened since".to_owned()),
        ..aged("14m ago")
    };
    panel.frame(Vec::new());
    let goal = rect_of(&panel, "GOAL");
    let tag = rect_of(&panel, "out of date");
    let title = panel.texts.iter().find(|(text, _)| text == "x").unwrap().1;
    assert!((goal.center().y - tag.center().y).abs() < 6.0, "{goal:?} {tag:?}");
    assert!(tag.left() > goal.right() && title.top() > tag.bottom(), "{goal:?} {tag:?} {title:?}");
    let since = rect_of(&panel, "\u{b7} 3 since");
    assert!(since.left() > tag.right() && (since.center().y - tag.center().y).abs() < 6.0);
    assert!(panel.drawn("14m ago"), "{:?}", panel.texts);
    assert!(
        !panel.texts.iter().any(|(t, _)| t.contains("happened since")),
        "said once, in the mark"
    );
}

#[test]
fn a_plan_the_agent_worked_past_says_when_it_was_updated_in_place_of_its_short_age() {
    let behind = || Some("Plan updated 12 min ago".to_owned());
    let mut panel = Panel::new(LONG, 520.0);
    panel.blocks = Blocks { behind: behind(), ..aged("12m ago") };
    panel.frame(Vec::new());
    assert!(panel.drawn("3 of 13 steps done \u{b7} Plan updated 12 min ago"), "{:?}", panel.texts);
    panel.blocks = Blocks {
        behind: behind(),
        turn: Some("no word since 14:02".to_owned()),
        ..aged("12m ago")
    };
    panel.frame(Vec::new());
    assert!(
        panel.drawn("3 of 13 steps done \u{b7} no word since 14:02 \u{b7} Plan updated 12 min ago"),
        "{:?}",
        panel.texts
    );
    for width in [200.0, 280.0, 360.0] {
        let mut narrow = Panel::new(LONG, width);
        narrow.blocks =
            Blocks { behind: behind(), out_of_date: Some(Why::OlderThanTurn), ..aged("12m ago") };
        narrow.frame(Vec::new());
        assert_clean(&narrow, width);
    }
}

#[test]
fn the_count_since_reads_short_and_an_answer_count_reads_as_it_is() {
    let cases = [
        ("8 things happened since", "8 since"),
        ("1 thing happened since", "1 since"),
        ("3 answers since", "3 answers since"),
        ("1 answer since", "1 answer since"),
    ];
    for (long, short) in cases {
        assert_eq!(since_short(long), short);
    }
}

#[test]
fn answers_since_the_report_are_what_the_status_line_counts_during_a_walk() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.blocks = Blocks { since: Some("3 answers since".to_owned()), ..aged("6m ago") };
    panel.frame(Vec::new());
    assert!(
        panel.drawn("3 of 13 steps done \u{b7} 6m ago \u{b7} 3 answers since"),
        "{:?}",
        panel.texts
    );
}

#[test]
fn the_age_the_tag_and_the_count_never_overlap_or_leave_the_card() {
    for width in [200.0, 240.0, 300.0, 420.0, 640.0] {
        let mut panel = Panel::new(LONG, width);
        panel.blocks = Blocks {
            out_of_date: Some(Why::NeedsYouNoQuestion),
            since: Some("12 things happened since".to_owned()),
            jobs: Some("no word since 14:02".to_owned()),
            turn: Some("no word since 14:02".to_owned()),
            ..aged("11h ago")
        };
        panel.jobs = vec![backfill_job()];
        panel.size = vec2(width, 2600.0);
        panel.frame(Vec::new());
        assert_clean(&panel, width);
    }
}

#[test]
fn a_step_tidewatch_ticked_reads_done_with_by_tidewatch_and_one_the_agent_finished_does_not() {
    let mut panel = Panel::new(LONG, 420.0);
    let mark = |step: &str| MarkSeen { step: step.to_owned(), by: StepBy::Tidewatch, at_ms: 0 };
    panel.marks = vec![
        mark("Pure logic in its own small function with a unit test"),
        mark("Smallest change that does the job"),
    ];
    panel.frame(Vec::new());
    let ticked = panel.texts.iter().filter(|(text, _)| text.contains("by Tidewatch")).count();
    assert_eq!(ticked, 1, "{:?}", panel.texts);
    assert!(panel.drawn("checked \u{b7} by Tidewatch"));
    let agent_done =
        panel.texts.iter().filter(|(text, _)| text == "claimed \u{b7} reused two helpers").count();
    assert_eq!(agent_done, 1, "its own note stays claimed: {:?}", panel.texts);
}

#[test]
fn the_jobs_and_the_links_each_carry_their_own_age() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.size = vec2(420.0, 2600.0);
    panel.jobs = vec![
        backfill_job(),
        Card::Quiet(crate::job_model::QuietLine {
            id: 9,
            name: "deploy".to_owned(),
            elapsed: "3m".to_owned(),
            no_total: false,
        }),
    ];
    panel.links = Some(five_links());
    panel.blocks = Blocks {
        jobs: Some("1m ago".to_owned()),
        links: Some("5m ago".to_owned()),
        ..aged("2m ago")
    };
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    for (head, age) in [("JOBS", "1m ago"), ("LINKS", "5m ago")] {
        let head = rect_of(&panel, head);
        let age = rect_of(&panel, age);
        assert!((head.center().y - age.center().y).abs() < 4.0, "{head:?} {age:?}");
        assert!(age.left() > head.right(), "{head:?} {age:?}");
    }
}

#[test]
fn a_block_with_no_age_draws_none() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.size = vec2(420.0, 2600.0);
    panel.jobs = vec![backfill_job()];
    panel.frame(Vec::new());
    assert!(!panel.drawn("Jobs"));
    assert!(
        !panel.texts.iter().any(|(text, _)| text.ends_with("ago") || text.starts_with("no word"))
    );
}

#[test]
fn a_quiet_turn_source_takes_the_age_slot_of_the_status_line_with_no_word_since() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.blocks = Blocks { turn: Some("no word since 14:02".to_owned()), ..aged("8m ago") };
    panel.frame(Vec::new());
    assert!(panel.drawn("3 of 13 steps done \u{b7} no word since 14:02"), "{:?}", panel.texts);
    assert!(!panel.texts.iter().any(|(t, _)| t.contains("8m ago")));
    panel.blocks = Blocks { turn: Some("now".to_owned()), ..aged("8m ago") };
    panel.frame(Vec::new());
    assert!(panel.drawn("3 of 13 steps done \u{b7} 8m ago"));
}

const SCHEDULED: &str = "# Goal\nShip the digest\n\n## Status\nstate: waiting\nnote: Waiting for the partner\n\n## Checklist\n### 1. Build\n- [x] Write it -- ran the suite\n- [~] Wire the opt-out\n\n## Scheduled\n- [ ] 2026-11-09 -- Retire the old flag -- after the soak\n- [ ] 2026-11-02 -- Check the opt-out counts\n- [ ] on: the partner replies -- Reconcile the list\n";

#[test]
fn a_dated_step_shows_its_tag_on_its_own_row_and_the_panel_has_no_second_list() {
    let report =
        tidewatch_core::progress_report::ProgressReport::from_ledger(&Ledger::parse(SCHEDULED));
    let mut panel = Panel::new("# Goal\nx\n", 420.0);
    panel.ledger = Some(TabLedger { ledger: report.to_ledger(), updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(!panel.drawn("Coming up"), "{:?}", panel.texts);
    let row = |text: &str| panel.texts.iter().find(|(t, _)| t.starts_with(text)).unwrap().1;
    let (step, wait) = (row("Reconcile the list"), row("when the partner replies"));
    assert!(
        (wait.center().y - step.center().y).abs() < 6.0,
        "a wait is a tag on its row: {wait:?}"
    );
    assert!(wait.left() > step.right(), "at the right of the step: {step:?} {wait:?}");
    assert!(panel.drawn("Retire the old flag") && panel.drawn("Check the opt-out counts"));
}

#[test]
fn a_report_older_than_the_turn_that_runs_is_marked_out_of_date_without_a_heading_or_its_note() {
    let mut panel = Panel::new(LONG, 420.0);
    panel.stale = true;
    panel.blocks = Blocks { out_of_date: Some(Why::DoneButTurnRunning), ..aged("1h ago") };
    panel.frame(Vec::new());
    assert!(panel.drawn("out of date"), "{:?}", panel.texts);
    assert!(!panel.drawn("From the last turn"), "the mark replaces the heading");
    let top = |text: &str| panel.texts.iter().find(|(t, _)| t.starts_with(text)).unwrap().1.top();
    assert!(top("Working") < top("Smallest change"));
    assert!(!panel.drawn("writing the validator"), "the note belongs to the last turn");
    panel.blocks = aged("1h ago");
    panel.stale = false;
    panel.frame(Vec::new());
    assert!(!panel.drawn("out of date") && panel.drawn("writing the validator"));
}

#[test]
fn a_done_report_with_nothing_under_the_goal_draws_no_step_blocks() {
    let mut panel = Panel::new("# Goal\nx\n\n## Status\nstate: done\n", 420.0);
    panel.stale = true;
    panel.blocks = Blocks { out_of_date: Some(Why::OlderThanTurn), ..aged("1h ago") };
    panel.frame(Vec::new());
    assert!(!panel.drawn("From the last turn"), "{:?}", panel.texts);
    assert!(!panel.drawn("Last turn") && !panel.drawn("Done check"));
}

#[test]
fn nothing_overlaps_or_runs_off_a_panel_from_200_to_360_wide_with_every_block_on() {
    for width in [200.0, 280.0, 360.0] {
        let mut panel = Panel::new(SCHEDULED, width);
        panel.size = vec2(width, 6000.0);
        panel.jobs = vec![
            backfill_job(),
            Card::Quiet(crate::job_model::QuietLine {
                id: 9,
                name: "deploy-the-staging-environment".to_owned(),
                elapsed: "3m".to_owned(),
                no_total: false,
            }),
        ];
        panel.links = Some(with_archive());
        panel.blocks = Blocks {
            out_of_date: Some(Why::NeedsYouNoQuestion),
            since: Some("3 answers since".to_owned()),
            jobs: Some("1m ago".to_owned()),
            links: Some("5m ago".to_owned()),
            turn: Some("3m ago".to_owned()),
            ..aged("11h ago")
        };
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        assert_clean(&panel, width);
        let at = panel.center_of("Show all 7");
        panel.click(at);
        assert_clean(&panel, width);
    }
}

#[test]
fn a_label_and_its_value_stack_below_360_and_sit_side_by_side_from_360_up() {
    let mut panel = Panel::new(SCHEDULED, 340.0);
    panel.jobs = vec![backfill_job()];
    panel.frame(Vec::new());
    let name = rect_of(&panel, "recap-people-backfill");
    let right = rect_of(&panel, "2,246 of 58,650 rows \u{b7} 9h 46m left");
    assert!(right.top() >= name.bottom() - 0.5, "{name:?} {right:?}");
    let mut wide = Panel::new(SCHEDULED, 520.0);
    wide.jobs = vec![backfill_job()];
    wide.frame(Vec::new());
    let name = rect_of(&wide, "recap-people-backfill");
    let right = rect_of(&wide, "2,246 of 58,650 rows \u{b7} 9h 46m left");
    assert!((right.center().y - name.center().y).abs() < 2.0);
}

#[test]
fn one_step_reads_as_one_step() {
    let panel = Panel::new("# Goal\nx\n\n## Checklist\n### 1. Build\n- [~] only\n", 420.0);
    assert!(panel.drawn("0 of 1 step done"), "{:?}", panel.texts);
}

#[test]
fn a_long_goal_wraps_under_the_goal_row_that_holds_the_out_of_date_mark() {
    let mut panel = Panel::new(LONG, 200.0);
    panel.blocks = Blocks { out_of_date: Some(Why::OlderThanTurn), ..aged("1h ago") };
    panel.frame(Vec::new());
    let title = panel.texts.iter().find(|(t, _)| t.starts_with("Add a slugify")).unwrap().1;
    let tag = rect_of(&panel, "out of date");
    let goal = rect_of(&panel, "GOAL");
    assert!(title.height() > 30.0, "wrapped: {title:?}");
    assert!(tag.bottom() <= title.top() && (tag.center().y - goal.center().y).abs() < 6.0);
    assert!(!panel.texts.iter().any(|(t, _)| t.ends_with("...") || t.ends_with('\u{2026}')));
}

#[test]
fn a_job_bar_keeps_its_place_when_a_turn_starts_or_the_tone_flips() {
    use tidewatch_core::progress::State;
    let checks = Card::Bar(crate::job_model::BarCard {
        id: 1,
        name: "checks".to_owned(),
        right: Some("50%".to_owned()),
        fraction: 0.5,
        detail: String::new(),
        stats: String::new(),
    });
    let mut panel = recap_panel("working", 520.0);
    let mut ledger = recap_report("working");
    ledger.status.state = Some(State::Waiting);
    ledger.waiting_on =
        Some(tidewatch_core::progress_report::WaitingOn::Job("recap-people-backfill".to_owned()));
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.jobs = vec![checks, backfill_job()];
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    let before = panel.center_of("recap-people-backfill");
    let steps: [(&str, bool, Option<State>); 4] = [
        ("a prompt starts a turn", true, None),
        ("the agent finishes its turn, the job runs on", false, Some(State::Done)),
        ("the next prompt", true, Some(State::Working)),
        ("the report is saved again", false, None),
    ];
    for (name, stale, shown) in steps {
        panel.stale = stale;
        panel.shown = shown;
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        assert_eq!(panel.center_of("recap-people-backfill"), before, "{name}");
    }
}

const REDO: &str = "Rebuild a minimal redo path (refs, render, upload)";
const DARK: &str = "One folder per album, then generate";
const BATCH_4_REVIEW: &str = "Owner reviews batch 4 (40 covers)";
const ROUND_3: &str = "Round 3 live";
const BATCH_4: &str = "Batch 4 live";
const PARKED_PHOTOS: &str = "Three missing cover photos: find sources";

fn long_run_report() -> Ledger {
    let today = crate::progress_glue::today();
    let step = |stage: &str, text: &str, status: &str, extra: serde_json::Value| {
        let mut step = serde_json::json!({ "stage": stage, "text": text, "status": status });
        step.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        step
    };
    let none = || serde_json::json!({});
    let stage = |name: &str, status: &str| serde_json::json!({ "name": name, "kind": "build", "status": status });
    let args = serde_json::json!({
        "goal": "Generate and review the album covers",
        "state": "working",
        "now": "Rebuilding the redo path",
        "stages": [
            stage("Generate", "active"),
            stage("Review", "active"),
            stage("Sign and upload", "active")
        ],
        "steps": [
            step("Generate", REDO, "active", none()),
            step("Generate", "Redo one cover with better refs", "todo", serde_json::json!({ "when": { "event": "redo path rebuilt" } })),
            step("Generate", DARK, "done", none()),
            step("Generate", "Plug the laptop in: on battery", "todo", serde_json::json!({ "when": { "you": true } })),
            step("Generate", PARKED_PHOTOS, "todo", serde_json::json!({ "when": { "parked": "next batch" } })),
            step("Review", BATCH_4_REVIEW, "done", none()),
            step("Review", "Owner reviews the cover redo", "todo", serde_json::json!({ "when": { "event": "redo made" } })),
            step("Review", "Hourly review page watch", "active", serde_json::json!({ "when": { "event": "owner says stop" } })),
            step("Sign and upload", ROUND_3, "done", serde_json::json!({ "evidence": "200 OK" })),
            step("Sign and upload", BATCH_4, "done", none()),
            step("Sign and upload", "Upload the approved redo", "todo", serde_json::json!({ "when": { "event": "owner reviews the redo" } })),
            step("Sign and upload", "Old folders check at 18:00", "todo", serde_json::json!({ "when": { "date": today.to_string() } }))
        ]
    });
    let mut ledger =
        tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
            .unwrap_or_else(|problems| panic!("{problems:?}"))
            .to_ledger();
    let stamp =
        |days_ago: i64| u64::try_from((today.day_number() - days_ago) * 86_400 + 43_200).unwrap();
    for item in ledger.checklist.iter_mut().flat_map(|phase| phase.items.iter_mut()) {
        item.done_at = match item.text.as_str() {
            DARK => Some(stamp(3)),
            BATCH_4_REVIEW => Some(stamp(2)),
            ROUND_3 => Some(stamp(1)),
            BATCH_4 => Some(stamp(0)),
            _ => None,
        };
    }
    ledger
}

fn long_run_panel(width: f32) -> Panel {
    let mut panel = Panel::new("# Goal\nx\n", width);
    panel.ledger = Some(TabLedger { ledger: long_run_report(), updated_ms: Some(0) });
    panel.size = vec2(width, 4000.0);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel
}

fn top(panel: &Panel, text: &str) -> f32 {
    panel
        .texts
        .iter()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", panel.texts))
        .1
        .top()
}

fn last_top(panel: &Panel, text: &str) -> f32 {
    panel
        .texts
        .iter()
        .rev()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text:?} not drawn in {:?}", panel.texts))
        .1
        .top()
}

#[test]
fn a_long_run_reads_the_goal_the_ask_then_every_step_in_plan_order() {
    let panel = long_run_panel(520.0);
    let order = [
        "GOAL",
        "Generate and review the album covers",
        "Rebuilding the redo path",
        "WAITING ON YOU",
        "The agent is waiting on you",
        REDO,
        "Redo one cover with better refs",
        DARK,
        "Plug the laptop in: on battery",
        PARKED_PHOTOS,
        BATCH_4_REVIEW,
        "Owner reviews the cover redo",
        "Hourly review page watch",
        ROUND_3,
        BATCH_4,
        "Upload the approved redo",
        "Old folders check at 18:00",
    ];
    let head: Vec<f32> = order[..5].iter().map(|text| top(&panel, text)).collect();
    assert!(head.windows(2).all(|pair| pair[0] <= pair[1] + 0.5), "{:?} {head:?}", &order[..5]);
    let steps: Vec<f32> = order[5..].iter().map(|text| last_top(&panel, text)).collect();
    assert!(steps.windows(2).all(|pair| pair[0] < pair[1]), "plan order: {order:?} {steps:?}");
    assert!(head[4] < steps[0], "the card sits above the steps");
    for gone in ["NEEDS YOU", "DOING NOW", "UP NEXT", "DONE", "PARKED", "Plan 6", "Done 4"] {
        assert!(!panel.drawn(gone), "{gone:?} is gone: {:?}", panel.texts);
    }
}

#[test]
fn a_done_a_now_a_you_and_a_later_step_all_show_at_once_with_their_mark_and_tag() {
    let panel = long_run_panel(520.0);
    for (step, tag) in [
        (REDO, "now"),
        ("Plug the laptop in: on battery", "you"),
        ("Old folders check at 18:00", "today"),
        ("Upload the approved redo", "when owner reviews the redo"),
        (PARKED_PHOTOS, "parked until next batch"),
    ] {
        let step_rect = panel.texts.iter().rev().find(|(drawn, _)| drawn == step).unwrap().1;
        let tag_rect = panel
            .texts
            .iter()
            .filter(|(drawn, _)| drawn == tag)
            .map(|(_, rect)| *rect)
            .min_by(|a, b| {
                let gap = |rect: &Rect| (rect.center().y - step_rect.center().y).abs();
                gap(a).total_cmp(&gap(b))
            })
            .unwrap();
        assert!(
            (step_rect.center().y - tag_rect.center().y).abs() < 14.0,
            "{tag:?} sits on the row of {step:?}: {step_rect:?} {tag_rect:?}"
        );
        assert!(tag_rect.left() > step_rect.right(), "{tag:?} is at the right of {step:?}");
    }
    for stage in ["Generate", "Review", "Sign and upload"] {
        assert_eq!(panel.texts.iter().filter(|(text, _)| text == stage).count(), 1, "{stage:?}");
    }
    assert!(
        rect_of(&panel, "Generate").bottom() <= rect_of(&panel, REDO).top(),
        "the stage name is a node of its own above its steps"
    );
    assert!(
        !panel.drawn("claimed \u{b7} 200 OK"),
        "a finished step of a later stage keeps its proof for the tooltip"
    );
}

#[test]
fn a_finished_step_of_the_current_stage_says_on_one_line_how_it_was_proven() {
    let stage = |name: &str, status: &str| serde_json::json!({ "name": name, "kind": "verify", "status": status });
    let long = format!("npm test: 212 passed, then {}", "a much longer story ".repeat(20));
    let args = serde_json::json!({
        "goal": "Move billing", "state": "working", "now": "Comparing totals",
        "stages": [stage("Build", "done"), stage("Verify", "active"), stage("Ship", "todo")],
        "steps": [
            { "stage": "Build", "text": "Add the client", "status": "done", "evidence": "commit abc" },
            { "stage": "Verify", "text": "Run the billing tests", "status": "done", "evidence": long },
            { "stage": "Verify", "text": "Try a refund", "status": "done", "evidence": "the refund\nwent through" },
            { "stage": "Verify", "text": "Say hello", "status": "done" },
            { "stage": "Verify", "text": "Read the docs", "status": "todo" },
            { "stage": "Verify", "text": "Compare totals", "status": "active" },
            { "stage": "Ship", "text": "Open the pull request", "status": "todo" }
        ]
    });
    let ledger =
        tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
            .unwrap_or_else(|problems| panic!("{problems:?}"))
            .to_ledger();
    for width in [240.0, 420.0] {
        let mut panel = Panel::new(LONG, width);
        panel.ledger = Some(TabLedger { ledger: ledger.clone(), updated_ms: Some(0) });
        panel.marks =
            vec![MarkSeen { step: "Read the docs".to_owned(), by: StepBy::Tidewatch, at_ms: 0 }];
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        assert!(panel.drawn("claimed \u{b7} the refund went through"), "{:?}", panel.texts);
        assert!(panel.drawn("checked \u{b7} by Tidewatch"), "{:?}", panel.texts);
        assert!(!panel.texts.iter().any(|(text, _)| text.contains("commit abc")));
        let proofs = panel
            .texts
            .iter()
            .filter(|(text, _)| text.starts_with("claimed") || text.starts_with("checked"));
        assert_eq!(proofs.count(), 3, "a step with no evidence has no line: {:?}", panel.texts);
        let proof = panel.texts.iter().find(|(text, _)| text.starts_with("claimed \u{b7} npm"));
        let (_, cut) = proof.unwrap_or_else(|| panic!("{:?}", panel.texts));
        assert!(cut.height() < 24.0 && cut.right() <= width, "one line in the pane: {cut:?}");
        assert!(cut.top() >= rect_of(&panel, "Run the billing tests").bottom() - 1.0);
        assert!(cut.bottom() <= rect_of(&panel, "Try a refund").top() + 1.0);
    }
}

#[test]
fn the_waiting_on_you_card_is_absent_when_nothing_needs_the_owner_and_the_step_stays_in_the_list() {
    let mut ledger = long_run_report();
    for item in ledger.checklist.iter_mut().flat_map(|phase| phase.items.iter_mut()) {
        if item.when == Some(tidewatch_core::progress::When::You) {
            item.when = None;
        }
    }
    let mut panel = long_run_panel(520.0);
    let with_card = top(&panel, REDO);
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    assert!(!panel.drawn("WAITING ON YOU"), "{:?}", panel.texts);
    assert!(top(&panel, REDO) < with_card, "the steps move up");
    assert!(panel.drawn("Plug the laptop in: on battery") && !panel.drawn("you"));
}

#[test]
fn a_you_step_is_in_the_card_and_in_the_list_and_nothing_is_hidden_behind_a_click() {
    let panel = long_run_panel(520.0);
    let lines: Vec<&(String, Rect)> =
        panel.texts.iter().filter(|(text, _)| text == "Plug the laptop in: on battery").collect();
    assert_eq!(lines.len(), 2, "once in the card, once in the plan: {:?}", panel.texts);
    assert!(
        !panel.texts.iter().any(|(text, _)| text.starts_with("Show ")),
        "no fold on the steps: {:?}",
        panel.texts
    );
    for step in [DARK, BATCH_4_REVIEW, ROUND_3, BATCH_4, PARKED_PHOTOS, REDO] {
        assert!(panel.drawn(step), "{step:?} drawn with no click: {:?}", panel.texts);
    }
}

#[test]
fn a_report_from_the_last_turn_draws_its_whole_plan_dimmed_under_the_out_of_date_mark() {
    let mut panel = long_run_panel(420.0);
    panel.stale = true;
    panel.blocks = Blocks { out_of_date: Some(Why::DoneButTurnRunning), ..aged("1h ago") };
    panel.frame(Vec::new());
    assert!(!panel.drawn("From the last turn"), "{:?}", panel.texts);
    assert!(top(&panel, "out of date") < top(&panel, REDO));
    assert!(panel.drawn(DARK) && panel.drawn("Upload the approved redo"));
}

#[test]
fn a_long_run_never_overlaps_or_leaves_the_card_from_200_up() {
    for width in [200.0, 240.0, 300.0, 360.0, 420.0, 640.0] {
        let panel = long_run_panel(width);
        assert_clean(&panel, width);
        assert!(panel.drawn(PARKED_PHOTOS) && panel.drawn(DARK), "every step at {width}");
    }
}

#[test]
fn decisions_list_the_unconfirmed_ones_first_in_orange() {
    let args = serde_json::json!({
        "goal": "Cut posters", "state": "working", "now": "cutting",
        "stages": [
            { "name": "Build", "kind": "build", "status": "active" },
            { "name": "Ship", "kind": "ship", "status": "todo" }
        ],
        "steps": [{ "stage": "Build", "text": "Cut", "status": "active" }],
        "decisions": [
            { "text": "Encrypted copy", "why": "owner said yes" },
            { "text": "Newer cut wins", "why": "unconfirmed" }
        ]
    });
    let ledger =
        tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
            .unwrap_or_else(|problems| panic!("{problems:?}"))
            .to_ledger();
    let mut panel = Panel::new("# Goal\nx\n", 420.0);
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(panel.drawn("DECISIONS"), "{:?}", panel.texts);
    let first = rect_of(&panel, "Newer cut wins  unconfirmed");
    assert!(first.bottom() <= rect_of(&panel, "Encrypted copy  owner said yes").top());
}

const YOU_STEP: &str = "Review and approve PR #3516";
const LIT_STEP: &str = "Switch delete to natural key, trial, full commit, VIP months";
const LAST_DONE: &str = "15,772,306 duplicate plays deleted";
const FIRST_DONE: &str = "Count the duplicates";
const PR_TITLE: &str = "PR #3516: one play per new title for watch-only-once";

fn board_report(you: &str, lit: bool) -> Ledger {
    let today = crate::progress_glue::today();
    let step = |stage: &str, text: &str, status: &str, extra: serde_json::Value| {
        let mut step = serde_json::json!({ "stage": stage, "text": text, "status": status });
        step.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        step
    };
    let none = || serde_json::json!({});
    let stage = |name: &str, status: &str| serde_json::json!({ "name": name, "kind": "build", "status": status });
    let mut steps = vec![
        step("Full delete", FIRST_DONE, "done", none()),
        step("Full delete", LAST_DONE, "done", serde_json::json!({ "evidence": "count query" })),
        step("VIP stats rebuild", "Rebuild months for 22,671 VIPs", "done", none()),
        step("Older episode cleanup", "Dry run: episode plays before 2026-08-16", "done", none()),
    ];
    if lit {
        let when = serde_json::json!({ "when": { "event": "#3414 rebuild cut-over" } });
        steps.push(step("Older episode cleanup", LIT_STEP, "todo", when));
    }
    steps.extend([
        step("Watch-only-once", "Draft PR #3516 and Codex review", "done", none()),
        step(
            "Watch-only-once",
            "CI on ready PR",
            "todo",
            serde_json::json!({ "when": { "event": "CI finishes" } }),
        ),
        step("Watch-only-once", you, "todo", serde_json::json!({ "when": { "you": true } })),
    ]);
    let args = serde_json::json!({
        "goal": "Root cause issue #3324: runaway syncs adding thousands of duplicate plays",
        "state": "working",
        "now": "CI on ready PR",
        "stages": [
            stage("Full delete", "done"),
            stage("VIP stats rebuild", "done"),
            stage("Older episode cleanup", "active"),
            stage("Watch-only-once", "todo")
        ],
        "steps": steps
    });
    let mut ledger =
        tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
            .unwrap_or_else(|problems| panic!("{problems:?}"))
            .to_ledger();
    let stamp =
        |days_ago: i64| u64::try_from((today.day_number() - days_ago) * 86_400 + 43_200).unwrap();
    for item in ledger.checklist.iter_mut().flat_map(|phase| phase.items.iter_mut()) {
        item.done_at = match item.text.as_str() {
            FIRST_DONE => Some(stamp(3)),
            LAST_DONE | "Rebuild months for 22,671 VIPs" => Some(stamp(2)),
            _ => None,
        };
    }
    ledger
}

fn board_links() -> LinkBoard {
    let mut board = LinkBoard::default();
    for (url, title, ago) in [
        ("https://github.com/o/r/pull/3516", PR_TITLE, 1),
        ("https://github.com/o/r/issues/3324", "Issue #3324", 2),
        (
            "https://github.com/o/r/pull/3475",
            "PR #3475: page movies before building play arrays",
            3,
        ),
        ("https://github.com/o/r/pull/3414", "PR #3414: rebuild cut-over", 4),
    ] {
        board.absorb(&Link { state: LinkState::Open, ..shared(url, title, None, ago) });
    }
    board
}

fn stuck(id: u64, line: &str) -> Card {
    Card::Stalled(crate::job_model::StalledCard {
        id,
        line: line.to_owned(),
        ask: crate::job_model::StalledAsk::Offer(format!("job {id} has not moved. Check on it.")),
    })
}

fn board_panel(you: &str, lit: bool, width: f32, jobs: Vec<Card>) -> Panel {
    let mut panel = Panel::new("# Goal\nx\n", width);
    panel.ledger = Some(TabLedger { ledger: board_report(you, lit), updated_ms: Some(0) });
    panel.links = Some(board_links());
    panel.jobs = jobs;
    panel.size = vec2(width, 4000.0);
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel
}

#[test]
fn a_you_step_naming_a_linked_pull_request_opens_it_or_quotes_the_step_in_the_reply_box() {
    let mut panel = board_panel(YOU_STEP, true, 440.0, Vec::new());
    for text in ["WAITING ON YOU", "Open PR #3516", "Reply", PR_TITLE] {
        assert!(panel.drawn(text), "{text:?} in {:?}", panel.texts);
    }
    assert!(!panel.drawn("The agent is waiting on you") && !panel.drawn("Ask what it needs"));
    let at = panel.center_of("Open PR #3516");
    assert_eq!(panel.click(at), None, "opening is the link's own path, nothing goes to the app");
    assert_eq!(panel.opened, ["https://github.com/o/r/pull/3516"]);
    let at = panel.center_of("Reply");
    assert_eq!(panel.click(at), Some(Action::Prefill(format!("> {YOU_STEP}\n\n"))));
    assert_eq!(panel.opened.len(), 1, "Reply does not open the link");
}

#[test]
fn a_you_step_with_nothing_attached_says_the_agent_waits_and_offers_to_ask_what_it_needs() {
    let step = "Owner approves, auto-merge";
    let mut panel = board_panel(step, true, 440.0, Vec::new());
    for text in ["The agent is waiting on you", "Ask what it needs", "Reply"] {
        assert!(panel.drawn(text), "{text:?} in {:?}", panel.texts);
    }
    assert!(!panel.texts.iter().any(|(text, _)| text.starts_with("Open ")), "{:?}", panel.texts);
    let at = panel.center_of("Ask what it needs");
    assert_eq!(
        panel.click(at),
        Some(Action::Prefill(format!("What do you need from me for \"{step}\"?")))
    );
    let at = panel.center_of("Reply");
    assert_eq!(panel.click(at), Some(Action::Prefill(format!("> {step}\n\n"))));
}

#[test]
fn a_you_step_naming_a_number_that_is_not_linked_is_the_plain_wait() {
    let panel = board_panel("Review and approve PR #9999", true, 440.0, Vec::new());
    assert!(panel.drawn("The agent is waiting on you") && !panel.drawn("Open PR #9999"));
}

#[test]
fn an_open_question_has_one_answer_button_that_brings_the_question_card() {
    let mut panel = Panel::new(ASKING, 440.0);
    assert!(panel.drawn("Post the Slack follow-up") && panel.drawn("Answer"));
    for option in ["Post it", "Skip it", "Draft only", "Reply", "Ask what it needs"] {
        assert!(!panel.drawn(option), "{option:?} in {:?}", panel.texts);
    }
    let at = panel.center_of("Answer");
    assert_eq!(panel.click(at), Some(Action::Answer));
}

#[test]
fn with_nothing_waiting_on_the_owner_the_card_is_gone() {
    let mut ledger = board_report(YOU_STEP, true);
    for item in ledger.checklist.iter_mut().flat_map(|phase| phase.items.iter_mut()) {
        if item.when == Some(tidewatch_core::progress::When::You) {
            item.when = None;
        }
    }
    let mut panel = board_panel(YOU_STEP, true, 440.0, Vec::new());
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(!panel.drawn("WAITING ON YOU") && !panel.drawn("Reply"), "{:?}", panel.texts);
    assert!(panel.drawn(LIT_STEP), "the lit step stays in the rail");
}

#[test]
fn a_finished_stage_is_one_node_with_its_last_step_and_the_open_stages_list_every_step() {
    let panel = board_panel(YOU_STEP, true, 440.0, Vec::new());
    for stage in ["Full delete", "VIP stats rebuild", "Older episode cleanup", "Watch-only-once"] {
        assert!(panel.drawn(stage), "{stage:?} in {:?}", panel.texts);
    }
    assert!(panel.drawn(LAST_DONE) && !panel.drawn(FIRST_DONE), "{:?}", panel.texts);
    for step in [
        "Dry run: episode plays before 2026-08-16",
        LIT_STEP,
        "Draft PR #3516 and Codex review",
        "CI on ready PR",
    ] {
        assert!(panel.drawn(step), "{step:?} in {:?}", panel.texts);
    }
    let order =
        ["Full delete", "VIP stats rebuild", "Older episode cleanup", LIT_STEP, "Watch-only-once"];
    let tops: Vec<f32> = order.iter().map(|text| top(&panel, text)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{order:?} {tops:?}");
    assert!(panel.drawn("you"), "a you step keeps its small tag");
}

#[test]
fn a_stuck_job_is_an_orange_row_under_the_lit_step_and_two_stuck_jobs_are_two_rows() {
    let jobs = vec![
        stuck(1, "Job race measurement (episodes) has sat at 99% for 14 min"),
        stuck(2, "Job race measurement episodes has sat at 94% for 15 min"),
    ];
    let mut panel = board_panel(YOU_STEP, true, 440.0, jobs);
    let (one, two) = (
        "Job race measurement (episodes) has sat at 99% for 14 min",
        "Job race measurement episodes has sat at 94% for 15 min",
    );
    let order = [LIT_STEP, one, two, "Watch-only-once"];
    let tops: Vec<f32> = order.iter().map(|text| top(&panel, text)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{order:?} {tops:?}");
    let buttons = panel.texts.iter().filter(|(text, _)| text == "Ask agent to check").count();
    assert_eq!(buttons, 2, "{:?}", panel.texts);
    assert!(!panel.drawn("Ask agent"), "the old card button is gone");
    assert!(top(&panel, "WAITING ON YOU") < top(&panel, "Full delete"), "not in the top card");
    let second = panel
        .texts
        .iter()
        .filter(|(text, _)| text == "Ask agent to check")
        .map(|(_, rect)| rect.center())
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    assert_eq!(
        panel.click(second),
        Some(Action::Ask { job: 2, message: "job 2 has not moved. Check on it.".to_owned() })
    );
}

#[test]
fn with_no_lit_step_the_stuck_jobs_sit_at_the_top_of_the_timeline() {
    let jobs = vec![stuck(1, "Job race measurement has sat at 99% for 14 min")];
    let panel = board_panel(YOU_STEP, false, 440.0, jobs);
    let row = "Job race measurement has sat at 99% for 14 min";
    assert!(top(&panel, "WAITING ON YOU") < top(&panel, row), "under the top card");
    assert!(top(&panel, row) < top(&panel, "Full delete"), "above the first node");
}

#[test]
fn the_wait_line_and_a_running_job_sit_under_the_lit_step_and_the_now_card_is_gone() {
    let mut panel = board_panel(YOU_STEP, true, 440.0, vec![backfill_job()]);
    let mut ledger = board_report(YOU_STEP, true);
    ledger.waiting_on = Some(tidewatch_core::progress_report::WaitingOn::Pr(3516));
    panel.ledger = Some(TabLedger { ledger, updated_ms: Some(0) });
    panel.frame(Vec::new());
    assert!(!panel.drawn("Now"), "{:?}", panel.texts);
    let order = [LIT_STEP, "Waiting for", "recap-people-backfill", "Watch-only-once"];
    let tops: Vec<f32> = order.iter().map(|text| top(&panel, text)).collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{order:?} {tops:?}");
}

#[test]
fn the_board_panel_never_overlaps_or_leaves_the_card_at_200_320_and_440() {
    for width in [200.0, 320.0, 440.0] {
        let jobs = vec![
            stuck(1, "Job race measurement (episodes) has sat at 99% for 14 min"),
            stuck(2, "Job race measurement episodes has sat at 94% for 15 min"),
            backfill_job(),
        ];
        let mut panel = board_panel(YOU_STEP, true, width, jobs);
        panel.blocks = Blocks {
            out_of_date: Some(Why::OlderThanTurn),
            since: Some("8 things happened since".to_owned()),
            jobs: Some("1m ago".to_owned()),
            ..aged("4m ago")
        };
        panel.frame(Vec::new());
        panel.frame(Vec::new());
        assert_clean(&panel, width);
        for text in [LIT_STEP, LAST_DONE, "Open PR #3516", "Reply"] {
            assert!(panel.drawn(text), "{text:?} at {width}: {:?}", panel.texts);
        }
        let mut plain = board_panel("Owner approves, auto-merge", true, width, Vec::new());
        plain.frame(Vec::new());
        assert_clean(&plain, width);
    }
}

#[test]
fn the_board_header_is_one_goal_row_the_title_and_one_short_status_line() {
    let mut panel = board_panel(YOU_STEP, true, 440.0, Vec::new());
    panel.blocks = Blocks {
        out_of_date: Some(Why::OlderThanTurn),
        since: Some("8 things happened since".to_owned()),
        ..aged("4m ago")
    };
    panel.frame(Vec::new());
    assert!(panel.drawn("5 of 8 steps done \u{b7} 4m ago"), "{:?}", panel.texts);
    assert!(panel.drawn("Working") && panel.drawn("\u{b7} 8 since") && panel.drawn("out of date"));
    assert!(!panel.texts.iter().any(|(t, _)| t.contains("stage ") && t.contains(" of ")));
    assert!(!panel.drawn("From the last turn"));
}

#[test]
fn six_links_are_plain_lines_with_no_chips_and_seven_get_the_chips() {
    let mut board = five_links();
    board.absorb(&archived(
        "https://github.com/o/r/pull/9",
        "#9 fix: round totals",
        700,
        LinkState::Merged,
    ));
    assert_eq!(board.len(), 6);
    let plain = with_links(ASKING, 440.0, board.clone());
    for chip in ["All", "PRs", "Issues", "Artifacts", "Open", "Done"] {
        assert!(!plain.drawn(chip), "{chip:?} in {:?}", plain.texts);
    }
    assert!(!plain.texts.iter().any(|(text, _)| text.starts_with("Show all")), "{:?}", plain.texts);
    for title in
        ["Split options compared", "Notes on bonus pools in other teams", "#9 fix: round totals"]
    {
        assert!(plain.drawn(title), "{title:?}");
    }
    assert!(plain.drawn("merged"), "the state sits at the right: {:?}", plain.texts);
    board.absorb(&archived(
        "https://github.com/o/r/issues/7",
        "#7 Export fails",
        900,
        LinkState::Closed,
    ));
    let chipped = with_links(ASKING, 440.0, board);
    for chip in ["All", "PRs", "Open", "Done"] {
        assert!(chipped.drawn(chip), "{chip:?} in {:?}", chipped.texts);
    }
}

#[test]
fn a_plain_link_row_is_one_line_with_its_state_at_the_right_of_its_title() {
    let panel = with_links(ASKING, 440.0, board_links());
    let title = rect_of(&panel, PR_TITLE);
    let kind = panel.texts.iter().filter(|(t, _)| t == "PR").map(|(_, r)| *r).next().unwrap();
    let state = panel.texts.iter().find(|(t, _)| t == "open").unwrap().1;
    assert!((title.center().y - kind.center().y).abs() < 4.0 && kind.right() < title.left());
    assert!(state.left() > title.right() && (state.center().y - title.center().y).abs() < 4.0);
}

const LISTS: &str = "Approve both banners in admin";

fn waiting_report() -> TabLedger {
    let step = |stage: &str, text: &str, status: &str| serde_json::json!({ "stage": stage, "text": text, "status": status });
    let mut mine = step("Turn on", LISTS, "todo");
    mine["when"] = serde_json::json!({ "you": true });
    let report = serde_json::json!({
        "goal": "Add the lists", "state": "waiting", "now": "Waiting for the deploy", "waiting_on": { "event": "the deploy finishes" },
        "stages": [
            { "name": "Ship", "kind": "ship", "status": "active" },
            { "name": "Turn on", "kind": "ship", "status": "todo" },
        ],
        "steps": [step("Ship", "Merge", "done"), mine],
    });
    let ledger =
        tidewatch_core::progress_report::ProgressReport::check(report.as_object().unwrap(), None)
            .unwrap_or_else(|problems| panic!("{problems:?}"))
            .to_ledger();
    TabLedger { ledger, updated_ms: Some(0) }
}

fn answered(step: &str) -> Replies {
    let steps =
        vec![tidewatch_core::panel_state::StepReply { step: step.to_owned(), answered: true }];
    Replies { steps, spoke_since: false }
}

#[test]
fn the_card_and_its_buttons_go_once_the_owner_replied_and_the_step_says_so() {
    let mut panel = Panel::new(SMALL, 520.0);
    panel.ledger = Some(waiting_report());
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    for text in ["WAITING ON YOU", "Reply", "Ask what it needs", "you"] {
        assert!(panel.drawn(text), "{text}: {:?}", panel.texts);
    }
    panel.replies = answered(LISTS);
    panel.frame(Vec::new());
    for text in ["WAITING ON YOU", "Reply", "Ask what it needs", "you"] {
        assert!(!panel.drawn(text), "{text}: {:?}", panel.texts);
    }
    assert!(panel.drawn(LISTS) && panel.drawn("you replied"), "{:?}", panel.texts);
}

#[test]
fn a_status_line_that_wraps_breaks_only_between_its_parts() {
    let ctx = crate::fonts::test_context();
    let parts = ["3 of 3 steps done", "Plan updated 3 min ago", "1 thing happened since"]
        .map(str::to_owned);
    let _ = ctx.run_ui(RawInput::default(), |ui| {
        for width in [180.0, 220.0, 260.0, 300.0, 340.0] {
            let text = crate::progress_now_view::dotted(&parts);
            let galley =
                ui.painter().layout(text, body(TEXT_SECONDARY), egui::Color32::WHITE, width);
            let rows: Vec<String> = galley.rows.iter().map(|row| row.text()).collect();
            for row in rows {
                let row = row.replace('\u{a0}', " ");
                let whole = |part: &str| parts.iter().any(|known| known == part.trim());
                let mut shown = row.trim_end_matches(['\u{b7}', ' ']).split('\u{b7}');
                assert!(shown.all(whole), "{width}: {row:?}");
            }
        }
    });
}
