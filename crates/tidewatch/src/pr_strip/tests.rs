use super::*;
use egui::{Context, Event, PointerButton, Pos2, RawInput};

fn summary() -> Summary {
    Summary {
        number: 42,
        title: "Retry a stage once when its tests fail".into(),
        url: "https://github.com/acme/web/pull/42".into(),
        state: State::Open,
        checks: SummaryChecks::Running,
        comments: 1,
        decision: Decision::None,
        conflicting: false,
    }
}

fn texts(summary: &Summary) -> Vec<(String, Tone)> {
    pills(summary).into_iter().map(|pill| (pill.text, pill.tone)).collect()
}

#[test]
fn the_pills_follow_the_checks_the_review_conflicts_and_comments() {
    let mut s = summary();
    assert_eq!(
        texts(&s),
        [("Checks running".to_owned(), Tone::Warn), ("1 comment".to_owned(), Tone::Quiet)]
    );
    s.checks = SummaryChecks::Failed;
    s.decision = Decision::ChangesRequested;
    s.conflicting = true;
    s.comments = 3;
    assert_eq!(
        texts(&s),
        [
            ("Checks failed".to_owned(), Tone::Bad),
            ("Changes requested".to_owned(), Tone::Warn),
            ("Conflicts".to_owned(), Tone::Warn),
            ("3 comments".to_owned(), Tone::Quiet),
        ]
    );
    s.checks = SummaryChecks::None;
    s.decision = Decision::Approved;
    s.conflicting = false;
    s.comments = 0;
    assert_eq!(texts(&s), [("Approved".to_owned(), Tone::Good)]);
    s.decision = Decision::ReviewRequired;
    assert_eq!(texts(&s), []);
}

#[test]
fn a_merged_pull_request_leads_with_merged_and_claims_no_open_checks_or_review() {
    let mut s = summary();
    s.state = State::Merged;
    s.checks = SummaryChecks::Passed;
    s.decision = Decision::Approved;
    s.conflicting = true;
    assert_eq!(
        texts(&s),
        [("Merged".to_owned(), Tone::Good), ("1 comment".to_owned(), Tone::Quiet)]
    );
    assert!(pills(&s)[0].outlined);
    assert!(!pills(&s)[1].outlined);
}

#[test]
fn a_closed_pull_request_leads_with_closed_and_claims_no_open_checks_or_review() {
    let mut s = summary();
    s.state = State::Closed;
    s.checks = SummaryChecks::Failed;
    s.decision = Decision::ChangesRequested;
    s.comments = 0;
    assert_eq!(texts(&s), [("Closed".to_owned(), Tone::Bad)]);
}

#[test]
fn the_chip_names_the_mode_in_few_words() {
    assert_eq!(mode_label(PrMode::Ask), "Ask me");
    assert_eq!(mode_label(PrMode::Auto), "Auto");
    assert_eq!(mode_label(PrMode::Off), "Off");
    for (mode, _) in MODES {
        assert_ne!(mode_help(mode), "");
    }
}

#[test]
fn the_tones_read_apart() {
    let inks = [Tone::Bad, Tone::Warn, Tone::Good, Tone::Quiet].map(tone_ink);
    for (n, ink) in inks.iter().enumerate() {
        assert!(!inks[n + 1..].contains(ink), "{ink:?}");
    }
}

#[test]
fn a_merged_or_closed_strip_goes_an_hour_after_github_ended_it_and_an_open_one_stays() {
    const MINUTE: i64 = 60 * 1000;
    let now = 1_793_563_198_000;
    let cases = [
        ("open with no end time", State::Open, None, true),
        ("reopened after a close two hours ago", State::Open, Some(now - 120 * MINUTE), true),
        ("merged 10 minutes ago", State::Merged, Some(now - 10 * MINUTE), true),
        ("merged 59 minutes ago", State::Merged, Some(now - 59 * MINUTE), true),
        ("merged an hour ago", State::Merged, Some(now - 60 * MINUTE), false),
        ("merged 61 minutes ago", State::Merged, Some(now - 61 * MINUTE), false),
        ("closed 10 minutes ago", State::Closed, Some(now - 10 * MINUTE), true),
        ("closed 2 hours ago", State::Closed, Some(now - 120 * MINUTE), false),
        ("merged with no known time", State::Merged, None, false),
        ("closed with no known time", State::Closed, None, false),
        ("merged a few seconds ahead of this clock", State::Merged, Some(now + 5_000), true),
    ];
    for (name, state, ended_at, want) in cases {
        assert_eq!(shows(state, ended_at, now), want, "{name}");
    }
}

/// Runs the chip over a few frames of pointer events and returns the action each one reported
/// and the texts of the last.
fn frames(
    events: Vec<Vec<Event>>,
    strip: &Strip<'_>,
    room: f32,
) -> (Vec<Option<Action>>, Vec<(String, Rect)>) {
    let ctx = Context::default();
    crate::fonts::install(&ctx);
    let mut seen = Vec::new();
    let mut texts = Vec::new();
    for batch in [Vec::new(), Vec::new()].into_iter().chain(events) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
            events: batch,
            focused: true,
            ..RawInput::default()
        };
        let mut action = None;
        let out = ctx.run_ui(raw, |ui| action = show_chip(ui, (880.0, 24.0), room, strip).1);
        seen.push(action);
        texts = crate::screen_kit::painted_texts(&out);
    }
    (seen, texts)
}

fn click_at(pos: Pos2) -> Vec<Vec<Event>> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]]
}

#[test]
fn the_popover_holds_the_title_the_pills_the_page_and_the_mode() {
    let summary = summary();
    let strip = Strip {
        summary: &summary,
        policy: GithubPrefs::default(),
        dev_open_popover: true,
        updates: updates_line(false, None),
    };
    let (quiet, texts) = frames(vec![vec![]], &strip, 400.0);
    assert!(quiet.iter().all(Option::is_none));
    let at = |want: &str| {
        let found = texts.iter().find(|(text, _)| text.contains(want));
        found.unwrap_or_else(|| panic!("{want} in {texts:?}")).1
    };
    for want in ["#42 Retry a stage", "Checks running", "1 comment", "Auto", "Fix failed checks"] {
        let _ = at(want);
    }
    let (clicked, _) = frames(click_at(at("Open on GitHub").center()), &strip, 400.0);
    assert_eq!(clicked.last().cloned().flatten(), Some(Action::Open(summary.url.clone())));
}

#[test]
fn the_chip_says_the_state_and_keeps_only_the_number_when_room_is_short() {
    let mut s = summary();
    let cases = [
        (State::Open, 400.0, "#42 checks running"),
        (State::Merged, 400.0, "#42 merged"),
        (State::Closed, 400.0, "#42 closed"),
        (State::Open, 60.0, "#42"),
    ];
    for (state, room, want) in cases {
        s.state = state;
        let strip = Strip {
            summary: &s,
            policy: GithubPrefs::default(),
            dev_open_popover: false,
            updates: updates_line(true, None),
        };
        let (_, texts) = frames(vec![], &strip, room);
        assert!(texts.iter().any(|(text, _)| text == want), "{want}: {texts:?}");
    }
}

#[test]
fn the_popover_says_auto_and_lists_the_three_fix_jobs_and_never_a_push() {
    let labels: Vec<&str> = MODES.iter().map(|(_, label)| *label).collect();
    assert_eq!(labels, ["Ask me", "Auto", "Off"]);
    assert!(mode_help(PrMode::Auto).starts_with("Auto does the ticked jobs by itself"));
    let jobs: Vec<&str> = JOBS.iter().map(|job| job.label).collect();
    assert_eq!(
        jobs,
        [
            "Fix failed checks, with the failing log lines",
            "Answer review comments and requested changes",
            "Fix merge conflicts with the base branch",
        ]
    );
}

#[test]
fn the_number_tooltip_says_live_or_how_often_tidewatch_looks_and_why_not_live() {
    let cases = [
        (true, None, "Live from GitHub"),
        (false, None, "Checking every 2 min"),
        (
            false,
            Some(Why::NoAdmin),
            "Checking every 2 min (it needs admin rights on the repository)",
        ),
        (
            false,
            Some(Why::HookTaken),
            "Checking every 2 min (another forwarder holds the repository's webhook)",
        ),
    ];
    for (live, why, want) in cases {
        assert_eq!(updates_line(live, why), want);
    }
}
