use tidewatch_core::link_board::{Link, LinkState, Status, TitleFrom};

use super::*;

fn link(url: &str, title: &str) -> Link {
    Link {
        url: url.to_owned(),
        title: title.to_owned(),
        note: None,
        first_seen_ms: 0,
        title_from: TitleFrom::Agent,
        state: LinkState::Open,
        status: Status::default(),
    }
}

fn board() -> LinkBoard {
    let mut board = LinkBoard::default();
    for link in [
        link("https://github.com/o/r/pull/3516", "One play per new title"),
        link("https://github.com/o/r/issues/3324", "Runaway syncs"),
        link("https://example.com/notes/77", "Notes"),
    ] {
        board.absorb(&link);
    }
    board
}

fn asked(text: &str, more: usize) -> Asked {
    Asked { text: text.to_owned(), more }
}

fn steps(list: &[&str]) -> Vec<String> {
    list.iter().map(|step| (*step).to_owned()).collect()
}

#[test]
fn each_kind_of_wait_becomes_the_card_that_says_what_to_do() {
    let board = board();
    let pr = Linked {
        kind: Kind::Pr,
        number: 3516,
        title: "One play per new title".to_owned(),
        url: "https://github.com/o/r/pull/3516".to_owned(),
    };
    let cases: [(Option<Asked>, Vec<String>, Vec<Ask>); 7] = [
        (
            Some(asked("Which base?", 0)),
            Vec::new(),
            vec![Ask::Question { text: "Which base?".to_owned(), more: 0 }],
        ),
        (
            None,
            steps(&["Review and approve PR #3516"]),
            vec![Ask::Linked { step: "Review and approve PR #3516".to_owned(), link: pr.clone() }],
        ),
        (
            None,
            steps(&["Review and approve PR #9999"]),
            vec![Ask::Waiting { step: "Review and approve PR #9999".to_owned() }],
        ),
        (
            None,
            steps(&["Owner approves, auto-merge"]),
            vec![Ask::Waiting { step: "Owner approves, auto-merge".to_owned() }],
        ),
        (None, Vec::new(), Vec::new()),
        (
            None,
            steps(&["Check #77 and then #3516"]),
            vec![Ask::Linked { step: "Check #77 and then #3516".to_owned(), link: pr.clone() }],
        ),
        (
            Some(asked("Which base?", 2)),
            steps(&["  ", "Merge it #3516"]),
            vec![
                Ask::Question { text: "Which base?".to_owned(), more: 2 },
                Ask::Linked { step: "Merge it #3516".to_owned(), link: pr },
            ],
        ),
    ];
    for (question, you, want) in cases {
        assert_eq!(asks(question.as_ref(), &you, Some(&board)), want, "{question:?} {you:?}");
    }
}

#[test]
fn a_number_of_a_link_that_is_not_a_pull_request_or_issue_is_not_a_link_to_open() {
    let step = steps(&["Read the notes #77"]);
    assert_eq!(
        asks(None, &step, Some(&board())),
        vec![Ask::Waiting { step: "Read the notes #77".to_owned() }]
    );
}

#[test]
fn without_a_board_a_numbered_step_is_a_plain_wait() {
    let step = steps(&["Approve PR #3516"]);
    assert_eq!(asks(None, &step, None), vec![Ask::Waiting { step: "Approve PR #3516".to_owned() }]);
}

#[test]
fn an_issue_says_issue_and_a_pull_request_says_pr() {
    let board = board();
    let labels: Vec<String> = ["Look at #3324", "Look at #3516"]
        .iter()
        .filter_map(|step| match asks(None, &steps(&[step]), Some(&board)).remove(0) {
            Ask::Linked { link, .. } => Some(link.open_label()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ["Open issue #3324", "Open PR #3516"]);
}

#[test]
fn numbers_are_read_in_order_and_a_bare_hash_is_ignored() {
    assert_eq!(numbers_in("see # then #12 and #7x, not 5"), vec![12, 7]);
    assert_eq!(numbers_in("none"), Vec::<u64>::new());
}

#[test]
fn the_headline_of_a_wait_with_no_link_is_the_fixed_line_and_the_others_say_their_own() {
    assert_eq!(Ask::Waiting { step: "x".to_owned() }.headline(), "The agent is waiting on you");
    assert_eq!(Ask::Question { text: "Q?".to_owned(), more: 0 }.headline(), "Q?");
}

#[test]
fn reply_quotes_the_step_and_leaves_a_line_to_write_on() {
    assert_eq!(reply_text("  Owner approves, auto-merge "), "> Owner approves, auto-merge\n\n");
    assert_eq!(reply_text("one\ntwo"), "> one\n> two\n\n");
}

#[test]
fn ask_what_it_needs_names_the_step_in_quotes() {
    assert_eq!(
        ask_text("Owner approves, auto-merge"),
        "What do you need from me for \"Owner approves, auto-merge\"?"
    );
}

#[test]
fn a_prefill_keeps_what_the_owner_already_typed_above_it() {
    let cases = [
        ("", "> a\n\n", "> a\n\n"),
        ("  \n", "> a\n\n", "> a\n\n"),
        ("hello", "> a\n\n", "hello\n\n> a\n\n"),
        ("hello\n\n", "> a\n\n", "hello\n\n> a\n\n"),
    ];
    for (reply, text, want) in cases {
        assert_eq!(prefilled(reply, text), want, "{reply:?}");
    }
}

#[test]
fn the_muted_line_counts_more_questions_or_names_the_linked_title() {
    let linked = Ask::Linked {
        step: "Review #1".to_owned(),
        link: Linked {
            kind: Kind::Pr,
            number: 1,
            title: "One play per title".to_owned(),
            url: "https://github.com/o/r/pull/1".to_owned(),
        },
    };
    let untitled = Ask::Linked {
        step: "Review #1".to_owned(),
        link: Linked {
            title: String::new(),
            ..match &linked {
                Ask::Linked { link, .. } => link.clone(),
                _ => unreachable!("built as linked above"),
            }
        },
    };
    let question = |more| Ask::Question { text: "Q?".to_owned(), more };
    let cases = [
        (question(0), None),
        (question(1), Some("1 more question")),
        (question(3), Some("3 more questions")),
        (Ask::Waiting { step: "x".to_owned() }, None),
        (linked, Some("One play per title")),
        (untitled, None),
    ];
    for (ask, want) in cases {
        assert_eq!(ask.sub().as_deref(), want, "{ask:?}");
    }
}
