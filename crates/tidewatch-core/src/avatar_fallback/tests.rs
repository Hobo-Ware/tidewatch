use std::path::PathBuf;

use super::*;
use crate::progress::Ledger;

#[test]
fn goal_words_pick_the_icon_of_their_group_and_anything_else_gets_the_generic_one() {
    let cases = [
        ("Add tests for the parser", "flask-conical"),
        ("Fix the flaky login test", "flask-conical"),
        ("Fix the crash on startup", "bug"),
        ("Release 0.1.54", "rocket"),
        ("Deploy the worker", "rocket"),
        ("Write the docs for profiles", "book-open"),
        ("Polish the settings screen UI", "layout-dashboard"),
        ("Migrate the database schema", "database"),
        ("Show the usage meter", "gauge"),
        ("Harden security of the listener", "shield"),
        ("Refactor the parser glue", "refresh-cw"),
        ("Refactor the reader glue", "message-square"),
        ("Performance of the graph pane", "layout-dashboard"),
        ("Performance of the graph", "zap"),
        ("Rebase the branch onto main", "git-branch"),
        ("Avatar fallback", "image"),
        ("Quick-reply chips in the chat", "message-square"),
        ("A shell prompt glitch", "terminal"),
        ("Plan the next quarter", GENERIC),
        ("", GENERIC),
        ("attestation", GENERIC),
    ];
    for (goal, want) in cases {
        assert_eq!(pick(goal).0, want, "{goal}");
    }
}

#[test]
fn every_icon_the_picker_can_name_is_in_the_bundled_set_and_draws_a_readable_face() {
    let icons = KEYWORDS.iter().map(|(_, icon)| *icon).chain([GENERIC]);
    for icon in icons {
        assert!(avatar_icons::names().contains(&icon), "{icon} is not in the pack");
        for color in avatar_icons::color_names() {
            let svg = avatar_icons::svg(icon, &avatar_icons::color_hex(color).unwrap()).unwrap();
            let avatar = clean(&svg, REASON).unwrap();
            assert_eq!(avatar_check::check(&avatar.svg), Ok(()), "{icon} in {color}");
        }
    }
}

#[test]
fn the_color_is_from_the_list_and_stays_the_same_for_the_same_goal() {
    let names = avatar_icons::color_names();
    let goals = ["Fix the crash", "Release 0.1.54", "Plan the next quarter", "a", ""];
    for goal in goals {
        let (_, color) = pick(goal);
        assert!(names.contains(&color), "{goal}: {color}");
        assert_eq!(pick(goal), pick(goal));
        assert_eq!(pick(goal).1, pick(&format!("  {goal} ")).1, "trimmed");
    }
    let spread: std::collections::HashSet<&str> =
        (0..40).map(|n| pick(&format!("goal {n}")).1).collect();
    assert!(spread.len() > 3, "{spread:?}");
}

#[test]
fn the_icon_is_due_at_once_and_never_touches_a_fixed_or_settled_tab() {
    let ready = Facts { face: Face::Letter, settled: false, has_words: true };
    let cases = [
        ("a letter with words", ready, Due::Now),
        ("a fixed face", Facts { face: Face::Fixed, ..ready }, Due::Never),
        ("settled", Facts { settled: true, ..ready }, Due::Never),
        ("an icon is there", Facts { face: Face::Picture, ..ready }, Due::Later),
        ("no words to pick from", Facts { has_words: false, ..ready }, Due::Later),
    ];
    for (what, facts, want) in cases {
        assert_eq!(due(&facts), want, "{what}");
    }
}

struct Tab {
    _dir: tempfile::TempDir,
    notes: PathBuf,
}

fn tab(goal: &str) -> Tab {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes.json");
    let text = format!("# Goal\n{goal}\n\n## Status\nstate: working\n");
    progress_store::save(&progress_file_beside(&notes), &Ledger::parse(&text)).unwrap();
    Tab { _dir: dir, notes }
}

#[test]
fn the_picked_icon_is_saved_at_once_and_only_once() {
    let tab = tab("Fix the crash on startup");
    let file = avatar_file_beside(&tab.notes);
    let Outcome::Saved(avatar) = apply(&tab.notes, false, None) else { panic!("the icon is due") };
    assert_eq!(Some(avatar.clone()), face("Fix the crash on startup"));
    assert_eq!(avatar.reason, REASON);
    assert_eq!(avatar_store::load(&file), Some(avatar));
    assert_eq!(apply(&tab.notes, false, None), Outcome::Never);
}

#[test]
fn an_icon_the_agent_set_is_never_replaced_and_a_later_one_replaces_the_fallback() {
    let tab = tab("Fix the crash on startup");
    let file = avatar_file_beside(&tab.notes);
    let own = face("Release it").unwrap();
    let own = Avatar { reason: "the agent's own".into(), ..own };
    avatar_store::save(&file, &own).unwrap();
    assert_eq!(apply(&tab.notes, false, None), Outcome::Later);
    assert_eq!(avatar_store::load(&file), Some(own.clone()));

    avatar_store::clear(&file).unwrap();
    assert!(matches!(apply(&tab.notes, false, None), Outcome::Saved(_)));
    avatar_store::save(&file, &own).unwrap();
    assert_eq!(apply(&tab.notes, false, None), Outcome::Never);
    assert_eq!(avatar_store::load(&file), Some(own));
}

#[test]
fn a_fixed_face_a_settled_tab_and_a_tab_with_no_words_get_nothing() {
    let fixed = tab("Fix the crash");
    assert_eq!(apply(&fixed.notes, true, None), Outcome::Never);

    let letter = tab("Fix the crash");
    settle(&letter.notes).unwrap();
    assert_eq!(apply(&letter.notes, false, Some("Fix the crash")), Outcome::Never);

    let wordless = tab("");
    avatar_store::mark_asked(&avatar_asked_file_beside(&wordless.notes)).unwrap();
    assert_eq!(apply(&wordless.notes, false, Some("  ")), Outcome::Later);

    for tab in [fixed, letter, wordless] {
        assert!(!avatar_file_beside(&tab.notes).exists());
    }
}

#[test]
fn with_no_goal_yet_the_icon_is_picked_from_the_first_message_the_app_or_the_marker_holds() {
    let want = face("Fix the crash on startup").unwrap();
    let seen = tab("");
    let words = Some("Fix the crash on startup");
    assert_eq!(apply(&seen.notes, false, words), Outcome::Saved(want.clone()));

    let marked = tab("");
    let marker = avatar_asked_file_beside(&marked.notes);
    avatar_store::mark_asked_for(&marker, "Fix the crash on startup").unwrap();
    assert_eq!(apply(&marked.notes, false, None), Outcome::Saved(want.clone()));

    let with_goal = tab("Fix the crash on startup");
    assert_eq!(apply(&with_goal.notes, false, Some("hello")), Outcome::Saved(want));
}
