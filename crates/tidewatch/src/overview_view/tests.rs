use super::*;
use crate::overview::{PlaceInput, Row, test_row};
use crate::test_support::painted_text_rects_nonblank;
use egui::{Event, PointerButton, RawInput};
use tidewatch_core::progress::{Entry, Ledger};
use tidewatch_core::progress_report::ProgressReport;
use tidewatch_core::status::{AgentStatus, Reason};

const MAC: &str = "Plug the laptop in: on battery";

fn row(id: u64, title: &str, place: &str, status: AgentStatus) -> Row {
    let mut row = test_row(id, title, place, status);
    row.detail = Some("Bash: touch hello.txt".into());
    row.elapsed = 242.0;
    row.idle_secs = 600.0;
    row
}

fn overview(rows: Vec<Row>) -> Overview {
    let mut places: Vec<PlaceInput> = Vec::new();
    for row in rows {
        match places.iter_mut().find(|place| place.label == row.place) {
            Some(place) => place.rows.push(row),
            None => places.push(PlaceInput {
                label: row.place.clone(),
                path: format!("/work/{}", row.place),
                rows: vec![row],
            }),
        }
    }
    crate::overview::build(places)
}

fn walk_boxes(shape: &egui::Shape, found: &mut Vec<Rect>) {
    match shape {
        egui::Shape::Rect(rect) => found.push(rect.rect),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk_boxes(shape, found)),
        _ => {}
    }
}

struct Screen {
    ctx: egui::Context,
    data: Overview,
    state: State,
    width: f32,
    height: f32,
    now_secs: i64,
}

impl Screen {
    fn new(data: Overview) -> Self {
        Self {
            ctx: crate::fonts::test_context(),
            data,
            state: State::default(),
            width: 1200.0,
            height: 900.0,
            now_secs: 0,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> (Out, Vec<(String, Rect)>) {
        let (out, found, _) = self.frame_drawn(events);
        (out, found)
    }

    fn frame_drawn(&mut self, events: Vec<Event>) -> (Out, Vec<(String, Rect)>, Vec<Rect>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width, self.height))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut out = Out::default();
        let sections = Sections { now_secs: self.now_secs, ..Sections::default() };
        let output = self.ctx.run_ui(raw, |ui| {
            let area = ui.max_rect();
            out = show(ui, area, &self.data, &mut self.state, &sections);
        });
        let mut found = Vec::new();
        let mut boxes = Vec::new();
        for clipped in &output.shapes {
            painted_text_rects_nonblank(&clipped.shape, &mut found);
            walk_boxes(&clipped.shape, &mut boxes);
        }
        (out, found, boxes)
    }

    fn drawn(&mut self) -> (Vec<(String, Rect)>, Vec<Rect>) {
        self.frame(vec![]);
        let (_, found, boxes) = self.frame_drawn(vec![]);
        (found, boxes)
    }

    fn texts(&mut self) -> Vec<String> {
        self.frame(vec![]);
        self.frame(vec![]).1.into_iter().map(|(text, _)| text).collect()
    }

    fn click(&mut self, label: &str) -> Out {
        self.frame(vec![]);
        let found = self.frame(vec![]).1;
        let at = found.iter().find(|(text, _)| text == label).expect(label).1.center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]).0
    }

    fn assert_no_overlap(&mut self) {
        self.frame(vec![]);
        let found = self.frame(vec![]).1;
        for (index, (a, a_rect)) in found.iter().enumerate() {
            for (b, b_rect) in &found[index + 1..] {
                assert!(
                    !a_rect.shrink(0.5).intersects(b_rect.shrink(0.5)),
                    "{a:?} {a_rect:?} overlaps {b:?} {b_rect:?} at {}x{}",
                    self.width,
                    self.height
                );
            }
        }
    }
}

fn has(texts: &[String], want: &str) -> bool {
    texts.iter().any(|text| text == want)
}

fn two_repos() -> Overview {
    overview(vec![
        row(1, "web-working", "acme-web", AgentStatus::Working),
        row(2, "web-asks", "acme-web", AgentStatus::NeedsYou(Reason::Question)),
        row(3, "api-working", "acme-api", AgentStatus::Working),
        row(4, "api-idle", "acme-api", AgentStatus::Done),
    ])
}

#[test]
fn the_button_tip_says_what_the_badge_counts() {
    let repo = |name: &str, count: usize| (name.to_owned(), count);
    let cases = [
        (vec![], "Overview (K)"),
        (vec![repo("acme-web", 0)], "Overview (K)"),
        (vec![repo("acme-web", 1)], "Overview (K)\n1 agent needs you in acme-web"),
        (vec![repo("acme-web", 2)], "Overview (K)\n2 agents need you in acme-web"),
        (
            vec![repo("acme-web", 3), repo("acme-api", 0), repo("acme-docs", 1)],
            "Overview (K)\n4 agents need you: 3 in acme-web, 1 in acme-docs",
        ),
    ];
    for (needs, want) in cases {
        assert_eq!(button_tip("K", &needs), want, "{needs:?}");
    }
}

#[test]
fn every_agent_is_listed_once_and_the_ones_that_need_you_sit_at_the_left() {
    let mut screen = Screen::new(two_repos());
    let (found, _) = screen.drawn();
    let texts: Vec<String> = found.iter().map(|(text, _)| text.clone()).collect();
    assert!(
        has(&texts, "Needs you \u{b7} 1") && has(&texts, "Everyone else \u{b7} 3"),
        "{texts:?}"
    );
    for name in ["web-working", "web-asks", "api-working", "api-idle"] {
        assert_eq!(texts.iter().filter(|text| *text == name).count(), 1, "{name} once");
    }
    let tops = card_tops(&found, &["web-asks", "web-working", "api-idle"]);
    assert!(tops[0].0 < tops[1].0, "two columns: {tops:?}");
    assert!(tops[1].1 < tops[2].1, "working before idle: {tops:?}");
}

#[test]
fn the_header_says_how_everyone_is_doing() {
    let mut screen = Screen::new(two_repos());
    let texts = screen.texts();
    assert!(has(&texts, "Overview"), "{texts:?}");
    assert!(has(&texts, "4 agents \u{b7} 1 needs you \u{b7} 2 working \u{b7} 1 idle"), "{texts:?}");
}

#[test]
fn a_quiet_agent_is_listed_with_the_rest_and_nothing_needs_you() {
    let mut screen = Screen::new(overview(vec![
        row(1, "went-quiet", "acme-web", AgentStatus::NeedsYou(Reason::Quiet)),
        row(2, "busy", "acme-web", AgentStatus::Working),
    ]));
    let texts = screen.texts();
    assert!(has(&texts, "Agents \u{b7} 2") && has(&texts, "went-quiet"), "{texts:?}");
    assert!(!texts.iter().any(|text| text.starts_with("Needs you")), "{texts:?}");
}

fn reported_row(id: u64, title: &str, state: &str, extra: &serde_json::Value) -> Row {
    let mut args = serde_json::json!({
        "goal": "g", "state": state, "now": "doing it",
        "stages": [
            { "name": "Main", "kind": "ship", "status": "active" },
            { "name": "Verify", "kind": "verify", "status": "todo" }
        ],
        "steps": [{ "stage": "Main", "text": "a step", "status": "active" }]
    });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let ledger = ProgressReport::check(args.as_object().unwrap(), None).unwrap().to_ledger();
    let mut row = row(id, title, "acme-web", AgentStatus::Done);
    let reported = ledger.shown_state();
    row.tone = Tone::shown(&row.status, Some(reported));
    row.look = Some(crate::progress_model::look_as(&ledger, false, reported));
    row
}

#[test]
fn waiting_agents_have_their_own_group_and_blocked_ones_sit_with_what_needs_you() {
    let mut screen = Screen::new(overview(vec![
        reported_row(
            1,
            "waits-on-pr",
            "waiting",
            &serde_json::json!({ "waiting_on": { "pr": 2340 } }),
        ),
        reported_row(
            2,
            "waits-on-date",
            "waiting",
            &serde_json::json!({ "waiting_on": { "date": "2026-10-28" } }),
        ),
        reported_row(3, "is-stuck", "blocked", &serde_json::json!({})),
        row(4, "busy", "acme-web", AgentStatus::Working),
    ]));
    let texts = screen.texts();
    for want in [
        "Everyone else \u{b7} 3",
        "Waiting: PR #2340",
        "Waiting until Wed 28",
        "Needs you \u{b7} 1",
        "Open chat",
    ] {
        assert!(texts.iter().any(|text| text.contains(want)), "{want:?} not drawn in {texts:?}");
    }
    let order = |name: &str| texts.iter().position(|text| text == name).unwrap();
    assert!(order("waits-on-date") < order("waits-on-pr"), "the dated wait is soonest");
    assert_eq!(screen.click("Open chat").chat, Some(3));
}

#[test]
fn a_picked_repo_that_loses_its_last_agent_falls_back_to_all_and_the_chips_agree() {
    let mut screen = Screen::new(two_repos());
    screen.click("acme-api");
    assert_eq!(screen.state.repo.as_deref(), Some("acme-api"));
    screen.data = crate::overview::build(vec![
        PlaceInput {
            label: "acme-web".into(),
            path: "/work/acme-web".into(),
            rows: vec![
                row(1, "web-working", "acme-web", AgentStatus::Working),
                row(2, "web-asks", "acme-web", AgentStatus::NeedsYou(Reason::Question)),
            ],
        },
        PlaceInput { label: "acme-api".into(), path: "/work/acme-api".into(), rows: vec![] },
    ]);
    let texts = screen.texts();
    assert_eq!(screen.state.repo, None);
    assert!(has(&texts, "web-working") && has(&texts, "web-asks"), "{texts:?}");
    assert!(!has(&texts, "Nothing running. Start an agent with"), "{texts:?}");
    assert!(!has(&texts, "All") && !has(&texts, "acme-api"), "one repo needs no chips: {texts:?}");
}

#[test]
fn wrapped_chips_show_three_rows_and_scroll_past_them() {
    let cap = 3.0 * CHIP_H + 2.0 * CHIP_GAP;
    let cases = [(3, 500.0, false), (8, 500.0, false), (40, 500.0, true), (200, 900.0, true)];
    for (count, width, scrolls) in cases {
        let wrapped = wrap_chips(&vec![110.0; count], width);
        assert_eq!(wrapped.scrolls, scrolls, "{count} chips in {width}");
        assert!(wrapped.shown <= cap, "{count} chips in {width}");
        assert_eq!(wrapped.at.len(), count);
        if scrolls {
            let right = wrapped.at.iter().map(|(x, _)| x + 110.0).fold(0.0, f32::max);
            assert!(right <= width - brand::SCROLL_ROOM, "the bar keeps its room");
            assert!(wrapped.full > cap);
        }
    }
}

#[test]
fn many_repos_in_a_narrow_window_leave_the_cards_on_screen() {
    let rows: Vec<Row> = (0..80)
        .map(|n| row(n, &format!("agent-{n}"), &format!("repo-{n:02}"), AgentStatus::Working))
        .collect();
    let mut screen = Screen::new(overview(rows));
    screen.width = 600.0;
    let (found, _) = screen.drawn();
    let first = found.iter().find(|(text, _)| text == "agent-0").map(|(_, rect)| *rect);
    let first = first.expect("the first card is drawn");
    assert!(first.top() < 400.0, "the chips pushed the cards down to {}", first.top());
}

#[test]
fn a_repo_chip_narrows_every_card_and_all_brings_them_back() {
    let mut screen = Screen::new(two_repos());
    let texts = screen.texts();
    for name in ["web-working", "web-asks", "api-working", "api-idle"] {
        assert!(has(&texts, name), "{name}");
    }
    assert!(has(&texts, "All") && has(&texts, "acme-api") && has(&texts, "acme-web"));
    screen.click("acme-api");
    assert_eq!(screen.state.repo.as_deref(), Some("acme-api"));
    let texts = screen.texts();
    assert!(has(&texts, "api-working") && has(&texts, "api-idle"));
    assert!(!has(&texts, "web-working") && !has(&texts, "web-asks"));
    assert!(!texts.iter().any(|text| text.starts_with("Needs you")));
    assert!(has(&texts, "Agents \u{b7} 2"));
    screen.click("All");
    assert_eq!(screen.state.repo, None);
    assert!(has(&screen.texts(), "web-asks"));
}

fn eight_working() -> Overview {
    overview(
        (0..8).map(|n| row(n, &format!("worker-{n}"), "acme-web", AgentStatus::Working)).collect(),
    )
}

#[test]
fn every_working_agent_is_in_the_list() {
    let mut screen = Screen::new(eight_working());
    let texts = screen.texts();
    assert!(has(&texts, "Agents \u{b7} 8"), "{texts:?}");
    assert!(!texts.iter().any(|text| text.starts_with("Show all")), "{texts:?}");
}

#[test]
fn a_permission_ask_is_a_needs_you_card_whose_review_button_opens_the_chat() {
    let waiting = row(7, "asks-a-thing", "acme-web", AgentStatus::NeedsYou(Reason::Permission));
    let mut screen = Screen::new(overview(vec![waiting]));
    let texts = screen.texts();
    for want in ["Needs you \u{b7} 1", "asks-a-thing", "Wants permission", "waiting 10m", "Review"]
    {
        assert!(has(&texts, want), "{want} in {texts:?}");
    }
    let out = screen.click("Review");
    assert_eq!((out.chat, out.jump, out.answer), (Some(7), None, None));
}

#[test]
fn an_idle_card_reads_its_idle_line() {
    let mut idle = row(1, "wakes-later", "acme-web", AgentStatus::NeedsYou(Reason::Quiet));
    idle.idle_secs = 3.0 * 3600.0;
    let mut screen = Screen::new(overview(vec![idle]));
    assert!(screen.texts().iter().any(|text| text == "Idle 3h"));
}

#[test]
fn the_overview_has_no_checklist() {
    let mut screen = Screen::new(two_repos());
    let texts = screen.texts();
    assert!(!texts.iter().any(|text| text.contains("Checklist") || text == "Edit"));
    assert!(!texts.iter().any(|text| text.contains("Four stages")));
}

#[test]
fn clicking_a_card_asks_for_its_tab_and_empty_space_asks_for_none() {
    let mut screen = Screen::new(two_repos());
    assert_eq!(screen.click("web-working").jump, Some(1));
    assert_eq!(screen.click("Overview").jump, None);
}

#[test]
fn an_empty_overview_has_nothing_to_click() {
    let mut screen = Screen::new(overview(vec![]));
    assert_eq!(screen.click("Overview"), Out::default());
}

const RETRY: &str = "# Goal\nx\n\n## Status\nstate: waiting\n\n## Needs you\n- Deploy failed twice: retry or skip? -- the second run broke too -- options: Retry* | Skip | Roll back\n";

fn asking(id: u64, title: &str, ledger: &str) -> Row {
    let mut asking = row(id, title, "acme-web", AgentStatus::NeedsYou(Reason::Question));
    asking.look = Some(crate::progress_model::look(&Ledger::parse(ledger), false));
    asking
}

#[test]
fn a_question_shows_why_and_every_answer_and_a_click_answers_that_tab() {
    let mut screen = Screen::new(overview(vec![asking(7, "deployer", RETRY)]));
    let texts = screen.texts();
    for want in [
        "Deploy failed twice: retry or skip?",
        "the second run broke too",
        "Retry",
        "Skip",
        "Roll back",
        "Open chat",
        "waiting 10m",
    ] {
        assert!(has(&texts, want), "{want} in {texts:?}");
    }
    let out = screen.click("Skip");
    assert_eq!((out.answer, out.jump, out.chat), (Some((7, 1)), None, None));
}

#[test]
fn a_permission_is_allowed_or_denied_from_its_card() {
    let mut asks = row(7, "biller", "acme-web", AgentStatus::NeedsYou(Reason::Permission));
    asks.permission = Some(("Bash".into(), "npm install zod".into()));
    let mut screen = Screen::new(overview(vec![asks]));
    let texts = screen.texts();
    assert!(has(&texts, "npm install zod") && has(&texts, "Wants to run a command"), "{texts:?}");
    for (label, allow) in [("Allow once", true), ("Deny", false)] {
        let out = screen.click(label);
        assert_eq!((out.permit, out.jump, out.chat), (Some((7, allow)), None, None));
    }
}

#[test]
fn open_chat_opens_that_tab_with_its_reply_box_and_answers_nothing() {
    let mut screen = Screen::new(overview(vec![asking(7, "deployer", RETRY)]));
    let out = screen.click("Open chat");
    assert_eq!((out.answer, out.chat, out.jump), (None, Some(7), None));
}

#[test]
fn two_agents_asking_the_same_question_are_two_cards() {
    let mut screen =
        Screen::new(overview(vec![asking(7, "deployer", RETRY), asking(8, "releaser", RETRY)]));
    let texts = screen.texts();
    assert_eq!(texts.iter().filter(|text| text.starts_with("Deploy failed twice")).count(), 2);
    assert!(
        has(&texts, "Needs you \u{b7} 2") && has(&texts, "deployer") && has(&texts, "releaser")
    );
}

#[test]
fn a_failed_agent_is_a_needs_you_card_that_opens_its_chat() {
    let failed = row(3, "importer", "acme-web", AgentStatus::Failed("exit 1".into()));
    let mut screen = Screen::new(overview(vec![failed]));
    let texts = screen.texts();
    assert!(has(&texts, "Failed \u{b7} 1") && has(&texts, "Failed \u{b7} exit 1"), "{texts:?}");
    assert!(!texts.iter().any(|text| text.starts_with("Everyone else")), "{texts:?}");
    assert_eq!(screen.click("Open").chat, Some(3));
}

#[test]
fn the_needs_you_count_leaves_out_failed_agents_and_names_them_on_their_own() {
    let failed = row(3, "importer", "acme-web", AgentStatus::Failed("exit 1".into()));
    let asks = row(2, "web-asks", "acme-web", AgentStatus::NeedsYou(Reason::Question));
    let mut screen = Screen::new(overview(vec![asks, failed]));
    let texts = screen.texts();
    assert!(has(&texts, "Needs you \u{b7} 1 \u{b7} 1 failed"), "{texts:?}");
}

fn steps(done: usize, total: usize, you: bool) -> Vec<serde_json::Value> {
    (0..total)
        .map(|n| {
            let mut step = serde_json::json!({
                "stage": "Build", "text": format!("Step {}", n + 1), "status": "todo"
            });
            if n < done {
                step["status"] = "done".into();
            } else if n == done {
                step["status"] = "active".into();
            } else if you && n == total - 1 {
                step["text"] = MAC.into();
                step["when"] = serde_json::json!({ "you": true });
            }
            step
        })
        .collect()
}

fn shaped_row(
    (id, title, place, status): (u64, &str, &str, AgentStatus),
    (done, total, you): (usize, usize, bool),
    (state, asked): (&str, &[&str]),
) -> Row {
    let mut args = serde_json::json!({
        "goal": "x", "state": state, "now": "doing it",
        "stages": [
            { "name": "Build", "kind": "build", "status": "active" },
            { "name": "Wrap up", "kind": "verify", "status": "todo" }
        ],
        "steps": steps(done, total, you),
    });
    if state == "waiting" {
        args["waiting_on"] = serde_json::json!({ "event": "the deploy" });
    }
    let mut report = ProgressReport::check(args.as_object().unwrap(), None).unwrap();
    report.stamp_done(None, tidewatch_core::clock::now_secs());
    let mut ledger = report.to_ledger();
    ledger.needs_you = asked
        .iter()
        .map(|text| Entry { text: (*text).into(), why: None, options: vec![] })
        .collect();
    let mut row = row(id, title, place, status);
    row.tokens =
        Some(crate::token_budget::TabTokens { short: "567M tokens".into(), tip: String::new() });
    let reported = ledger.shown_state();
    row.tone = Tone::shown(&row.status, Some(reported));
    row.look = Some(crate::progress_model::look_as(&ledger, false, reported));
    row
}

fn owner_like() -> Overview {
    overview(vec![
        shaped_row(
            (1, "fix-login-redirect", "acme-api", AgentStatus::Working),
            (0, 5, false),
            ("working", &[]),
        ),
        shaped_row(
            (2, "album-covers", "garden", AgentStatus::Working),
            (9, 18, true),
            ("working", &[]),
        ),
        shaped_row(
            (3, "import-backfill", "garden", AgentStatus::NeedsYou(Reason::Question)),
            (4, 12, true),
            (
                "waiting",
                &["Deploy failed twice: retry or skip?", "Which client shows the missing item?"],
            ),
        ),
    ])
}

#[test]
fn a_card_says_what_the_agent_does_now_and_where_it_is_in_its_plan() {
    let mut screen = Screen::new(owner_like());
    let texts = screen.texts();
    let says = |want: &str| texts.iter().any(|text| text.contains(want));
    assert!(says("doing it"), "the report's now line: {texts:?}");
    let places: Vec<&String> =
        texts.iter().filter(|text| text.contains("Build \u{b7} stage 1 of 2")).collect();
    assert_eq!(places.len(), 3, "every card with a report shows its position: {texts:?}");
    assert!(has(&texts, "Deploy failed twice: retry or skip? (+1 more)"), "{texts:?}");
    assert!(!has(&texts, MAC), "an owner step is no card line: {texts:?}");
}

fn card_tops(found: &[(String, Rect)], names: &[&str]) -> Vec<(f32, f32)> {
    names
        .iter()
        .map(|name| found.iter().find(|(text, _)| text == name).expect(name).1)
        .map(|rect| (rect.left(), rect.top()))
        .collect()
}

#[test]
fn the_two_columns_stack_in_a_narrow_window() {
    for (width, shared) in [(500.0, false), (700.0, false), (1000.0, true), (1920.0, true)] {
        let mut screen = Screen::new(owner_like());
        screen.width = width;
        screen.height = 1400.0;
        let (found, _) = screen.drawn();
        let heads = card_tops(&found, &["Needs you \u{b7} 1", "Everyone else \u{b7} 2"]);
        assert_eq!((heads[0].1 - heads[1].1).abs() < 1.0, shared, "{width}: {heads:?}");
    }
}

#[test]
fn no_text_overlaps_in_the_owner_shaped_overview_at_any_width() {
    for width in [700.0, 900.0, 1280.0, 1512.0, 1920.0] {
        for height in [500.0, 900.0, 1400.0] {
            let mut screen = Screen::new(owner_like());
            screen.width = width;
            screen.height = height;
            screen.assert_no_overlap();
        }
    }
}

fn ticked_steps(texts: &[String]) -> usize {
    texts.iter().filter(|text| text.starts_with("Step ") && !text.contains(" of ")).count()
}

#[test]
fn finished_today_is_folded_and_lists_steps_ticked_today_once_open() {
    let mut screen = Screen::new(owner_like());
    screen.now_secs = i64::try_from(tidewatch_core::clock::now_secs()).unwrap();
    screen.height = 1500.0;
    let texts = screen.texts();
    let head = texts.iter().find(|text| text.starts_with("Finished today \u{b7} ")).cloned();
    let head = head.expect("a folded Finished today head");
    let before = ticked_steps(&texts);
    screen.click(&head);
    let texts = screen.texts();
    assert!(ticked_steps(&texts) > before, "{texts:?}");
    assert!(!texts.iter().any(|text| text.ends_with(" more")), "{texts:?}");
    screen.click(&head);
    assert_eq!(ticked_steps(&screen.texts()), before);
}

#[test]
fn a_fold_click_is_kept_in_the_open_sections() {
    let mut screen = Screen::new(owner_like());
    screen.now_secs = i64::try_from(tidewatch_core::clock::now_secs()).unwrap();
    screen.height = 1500.0;
    let texts = screen.texts();
    let head = texts.iter().find(|text| text.starts_with("Finished today")).cloned().unwrap();
    screen.click(&head);
    assert_eq!(screen.state.opened, [Fold::Finished]);
    screen.click(&head);
    assert_eq!(screen.state.opened, []);
}

#[test]
fn no_text_overlaps_on_the_fake_screens() {
    use crate::overview_fake::{Scenario, build};
    for scenario in [Scenario::Busy(5), Scenario::Busy(8), Scenario::Triage] {
        for (width, height) in [(1512.0, 900.0), (1280.0, 800.0), (700.0, 900.0)] {
            let all_open = vec![Fold::Finished];
            for opened in [Vec::new(), all_open] {
                let mut screen = Screen::new(build(scenario).overview);
                (screen.width, screen.height) = (width, height);
                screen.state.opened = opened;
                screen.assert_no_overlap();
            }
        }
    }
}
