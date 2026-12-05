use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::{Entry, Mark, When};

use super::*;
use crate::progress_model::{ItemRow, Lane, LaneKind, LaneRow, StageRows, TagTone, lanes};

fn row<'a>(text: &'a str, mark: Mark, when: Option<&'a When>) -> ItemRow<'a> {
    ItemRow { mark, text, why: None, when, done_at: None }
}

fn in_stage<'a>(stage: &'a str, text: &'a str) -> LaneRow<'a> {
    LaneRow { stage, row: row(text, Mark::Todo, None) }
}

fn entry(text: &str, why: Option<&str>) -> Entry {
    Entry { text: text.to_owned(), why: why.map(str::to_owned), options: Vec::new() }
}

type ChipCase<'a> = (Vec<LaneRow<'a>>, Option<&'a str>, Vec<Option<&'a str>>);

fn today() -> Date {
    Date::parse("2026-12-05").unwrap()
}

#[test]
fn the_needs_you_steps_leave_the_plan_and_only_doing_and_up_next_count_for_it() {
    let you = When::You;
    let parked = When::Parked("next batch".to_owned());
    let rows = vec![
        row("doing", Mark::Doing, None),
        row("ask the owner", Mark::Todo, Some(&you)),
        row("blocked on the owner", Mark::Blocked, Some(&you)),
        row("next", Mark::Todo, None),
        row("then", Mark::Blocked, None),
        row("finished", Mark::Done, None),
        row("dropped", Mark::Skipped, None),
        row("later", Mark::Todo, Some(&parked)),
    ];
    let stages = [StageRows { title: "Build".to_owned(), over: false, current: true, rows }];
    let lanes = lanes(&stages);
    let needs: Vec<&str> = lane(&lanes, LaneKind::NeedsYou)
        .map_or_else(Vec::new, |lane| lane.rows.iter().map(|step| step.row.text).collect());
    assert_eq!(needs, ["ask the owner", "blocked on the owner"]);
    let counts = Counts::of(&lanes, &[], 0, 0);
    assert_eq!((counts.plan, counts.done, counts.parked), (3, 1, 2));
}

#[test]
fn a_tab_shows_only_with_something_behind_it_and_plan_always_does() {
    let none = Counts::default();
    let cases = [
        (none, vec![Section::Plan]),
        (Counts { parked: 1, ..none }, vec![Section::Plan, Section::Done]),
        (Counts { checked: 2, ..none }, vec![Section::Plan, Section::Done]),
        (Counts { decisions: 3, ..none }, vec![Section::Plan, Section::Decisions]),
        (
            Counts { done: 8, decisions: 8, links: 15, ..none },
            vec![Section::Plan, Section::Done, Section::Decisions, Section::Links],
        ),
    ];
    for (counts, want) in cases {
        assert_eq!(counts.sections(), want, "{counts:?}");
    }
}

#[test]
fn a_chosen_tab_that_lost_its_items_falls_back_to_plan() {
    let counts = Counts { done: 2, ..Counts::default() };
    let cases = [
        (Section::Plan, Section::Plan),
        (Section::Done, Section::Done),
        (Section::Decisions, Section::Plan),
        (Section::Links, Section::Plan),
    ];
    for (chosen, want) in cases {
        assert_eq!(section_shown(chosen, &counts), want, "{chosen:?}");
    }
}

#[test]
fn tab_labels_carry_their_count_and_decisions_the_unconfirmed_note() {
    let counts =
        Counts { plan: 6, done: 8, decisions: 8, unconfirmed: 2, links: 15, ..Counts::default() };
    let cases = [
        (Section::Plan, ("Plan 6", None)),
        (Section::Done, ("Done 8", None)),
        (Section::Decisions, ("Decisions 8", Some("\u{b7} 2 ?"))),
        (Section::Links, ("Links 15", None)),
    ];
    for (section, (label, note)) in cases {
        let (got, got_note) = counts.label(section);
        assert_eq!((got.as_str(), got_note.as_deref()), (label, note), "{section:?}");
    }
    let settled = Counts { unconfirmed: 0, ..counts };
    assert_eq!(settled.label(Section::Decisions).1, None);
}

#[test]
fn a_stage_chip_goes_on_the_heading_when_every_row_shares_it_else_on_each_run_start() {
    let cases: [ChipCase<'_>; 4] = [
        (Vec::new(), None, Vec::new()),
        (vec![in_stage("Fix", "a")], Some("Fix"), vec![None]),
        (vec![in_stage("Fix", "a"), in_stage("Fix", "b")], Some("Fix"), vec![None, None]),
        (
            vec![
                in_stage("Shadow", "a"),
                in_stage("Fix", "b"),
                in_stage("Fix", "c"),
                in_stage("Ship", "d"),
                in_stage("Fix", "e"),
            ],
            None,
            vec![Some("Shadow"), Some("Fix"), None, Some("Ship"), Some("Fix")],
        ),
    ];
    for (rows, heading, chips) in cases {
        let got = stage_chips(&rows);
        assert_eq!((got.heading, got.rows), (heading, chips), "{rows:?}");
    }
}

#[test]
fn only_a_day_is_a_pill_and_any_other_wait_is_a_quiet_line() {
    let day = Date::parse("2026-12-11").unwrap();
    let on = When::On("builder agent finishes".to_owned());
    let parked = When::Parked("next batch".to_owned());
    let unknown = When::Unknown("someday".to_owned());
    let date = When::Date(day);
    let about = When::About(day);
    let late = When::Date(Date::parse("2026-12-01").unwrap());
    let cases = [
        (row("a", Mark::Todo, None), None, None),
        (row("a", Mark::Todo, Some(&When::You)), None, None),
        (row("a", Mark::Todo, Some(&date)), Some(("Fri 11", TagTone::Due)), None),
        (row("a", Mark::Todo, Some(&about)), Some(("about Fri 11", TagTone::Due)), None),
        (row("a", Mark::Blocked, Some(&late)), Some(("late \u{b7} Tue 1", TagTone::Late)), None),
        (row("a", Mark::Todo, Some(&on)), None, Some("after builder agent finishes")),
        (row("a", Mark::Doing, Some(&on)), None, Some("after builder agent finishes")),
        (row("a", Mark::Todo, Some(&parked)), None, Some("parked until next batch")),
        (row("a", Mark::Skipped, Some(&parked)), None, Some("parked until next batch")),
        (row("a", Mark::Skipped, Some(&date)), None, None),
        (row("a", Mark::Todo, Some(&unknown)), None, Some("someday")),
    ];
    for (step, pill, line) in cases {
        let look = when_look(&step, today());
        let got = look.pill.as_ref().map(|tag| (tag.text.as_str(), tag.tone));
        assert_eq!((got, look.line.as_deref()), (pill, line), "{step:?}");
    }
    let stamp = u64::try_from(today().day_number() * 86_400 + 600).unwrap();
    let ticked = ItemRow { done_at: Some(stamp), ..row("a", Mark::Done, Some(&on)) };
    let look = when_look(&ticked, today());
    assert_eq!(
        look.pill.map(|tag| (tag.text, tag.tone)),
        Some(("today".to_owned(), TagTone::Ticked))
    );
    assert_eq!(look.line, None);
}

#[test]
fn unconfirmed_decisions_come_first_and_are_counted() {
    let list = [
        entry("Encrypted sync", Some("owner said yes")),
        entry("Link a phone first", Some("unconfirmed: hobopass agreed to PRF")),
        entry("No reason", None),
        entry("Pairing per phone", Some("  Unconfirmed")),
    ];
    let refs: Vec<&Entry> = list.iter().collect();
    let order: Vec<&str> =
        decisions_in_order(&refs).iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!(order, ["Link a phone first", "Pairing per phone", "Encrypted sync", "No reason"]);
    let cases = [
        (None, false),
        (Some("owner said yes"), false),
        (Some("unconfirmed"), true),
        (Some("UNCONFIRMED: maybe"), true),
        (Some("was unconfirmed, now agreed"), false),
    ];
    for (why, want) in cases {
        assert_eq!(is_unconfirmed(why), want, "{why:?}");
    }
    assert_eq!(Counts::of(&[], &refs, 0, 0).unconfirmed, 2);
}

#[test]
fn a_long_reason_is_cut_to_one_short_line() {
    let cases = [
        ("owner said yes", "owner said yes", false),
        ("owner:\n\"yes,  encrypted\"", "owner: \"yes, encrypted\"", false),
        (
            "owner: \"she technically has 2 sections\"; card step unconfirmed",
            "owner: \"she technically has 2 sections\"; card st...",
            true,
        ),
    ];
    for (why, want, cut) in cases {
        assert_eq!(short_why(why), (want.to_owned(), cut), "{why:?}");
    }
}

#[test]
fn the_dev_switch_names_a_tab_by_its_title() {
    let cases = [
        (None, None),
        (Some("done"), Some(Section::Done)),
        (Some("Links"), Some(Section::Links)),
        (Some("decisions"), Some(Section::Decisions)),
        (Some("plan"), Some(Section::Plan)),
        (Some("nope"), None),
    ];
    for (text, want) in cases {
        assert_eq!(Section::from_dev(text), want, "{text:?}");
    }
}

#[test]
fn an_empty_lane_list_has_no_lane() {
    let none: [Lane<'_>; 0] = [];
    assert!(lane(&none, LaneKind::Doing).is_none());
}
