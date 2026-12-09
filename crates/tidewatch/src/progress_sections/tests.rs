use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::{Entry, Mark, When};

use super::*;

fn row(mark: Mark, when: Option<&When>) -> ItemRow<'_> {
    ItemRow { mark, text: "step", why: None, when, done_at: None }
}

fn entry(text: &str, why: Option<&str>) -> Entry {
    Entry { text: text.to_owned(), why: why.map(str::to_owned), options: Vec::new() }
}

fn today() -> Date {
    Date::parse("2026-12-05").unwrap()
}

fn tag(text: &str, tone: TagTone) -> StepTag {
    StepTag { text: text.to_owned(), tone }
}

#[test]
fn every_kind_of_step_gets_one_mark_one_ink_and_its_own_tag() {
    let you = When::You;
    let parked = When::Parked("next batch".to_owned());
    let event = When::On("a reply".to_owned());
    let day = When::Date(today());
    let cases = [
        ("done", Mark::Done, None, Mark::Done, Ink::Done, None, None),
        (
            "active",
            Mark::Doing,
            None,
            Mark::Doing,
            Ink::Active,
            Some(tag("now", TagTone::Today)),
            None,
        ),
        (
            "active with a wait",
            Mark::Doing,
            Some(&event),
            Mark::Doing,
            Ink::Active,
            Some(tag("now", TagTone::Today)),
            Some("when a reply"),
        ),
        ("later", Mark::Todo, None, Mark::Todo, Ink::Open, None, None),
        (
            "a day",
            Mark::Todo,
            Some(&day),
            Mark::Todo,
            Ink::Open,
            Some(tag("today", TagTone::Today)),
            None,
        ),
        (
            "an event",
            Mark::Todo,
            Some(&event),
            Mark::Todo,
            Ink::Open,
            Some(tag("when a reply", TagTone::Quiet)),
            None,
        ),
        (
            "you",
            Mark::Todo,
            Some(&you),
            Mark::Blocked,
            Ink::Active,
            Some(tag("you", TagTone::You)),
            None,
        ),
        (
            "blocked on you",
            Mark::Blocked,
            Some(&you),
            Mark::Blocked,
            Ink::Active,
            Some(tag("you", TagTone::You)),
            None,
        ),
        ("blocked", Mark::Blocked, None, Mark::Blocked, Ink::Open, None, None),
        (
            "parked",
            Mark::Todo,
            Some(&parked),
            Mark::Todo,
            Ink::Dim,
            Some(tag("parked until next batch", TagTone::Quiet)),
            None,
        ),
        ("skipped", Mark::Skipped, Some(&you), Mark::Skipped, Ink::Dim, None, None),
    ];
    for (name, mark, when, want_mark, ink, want_tag, line) in cases {
        let look = flat_look(&row(mark, when), mark, today());
        assert_eq!(look.mark, want_mark, "{name}");
        assert_eq!(look.ink, ink, "{name}");
        assert_eq!(look.tag, want_tag, "{name}");
        assert_eq!(look.line.as_deref(), line, "{name}");
    }
}

#[test]
fn a_step_tidewatch_ticked_reads_by_its_ticked_mark() {
    let look = flat_look(&row(Mark::Doing, None), Mark::Done, today());
    assert_eq!((look.mark, look.ink), (Mark::Done, Ink::Done));
}

#[test]
fn unconfirmed_decisions_come_first() {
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
