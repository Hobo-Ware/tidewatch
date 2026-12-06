//! `TIDEWATCH_DEV_SEE=rows`: a short chat for a capture of Tidewatch's own rows in the Reader. An
//! Auto fix with its why and the buttons under it, a reminder of the end-of-turn check, and an older
//! reminder that must leave no row. `turns` instead seeds agent turns for the turn view. Nothing is
//! saved.

use tidewatch_core::question::{Question, QuestionOption, Select};
use tidewatch_core::sent::{Cap, Reason, Record, because};
use tidewatch_core::transcript::{AskPart, Entry, Role, ToolCall, ToolPhase};

use crate::reader_rows::Rows;

const MINUTE_MS: i64 = 60_000;

fn said(rows: &mut Rows, record: Record) {
    let (text, at) = (record.text.clone(), record.at_ms);
    rows.tidewatch_said(vec![record]);
    rows.push(entry(Role::User, &text, at + 500));
}

fn entry(role: Role, text: &str, at: i64) -> Entry {
    Entry {
        role,
        text: text.to_owned(),
        tool: None,
        ts: Some(at),
        images: Vec::new(),
        end_turn: false,
    }
}

pub(crate) fn seed(rows: &mut Rows, now_ms: i64) {
    let at = |minutes: i64| now_ms - minutes * MINUTE_MS;
    rows.push(entry(Role::User, "Take the PR over the line, please.", at(30)));
    rows.push(entry(
        Role::Assistant,
        "On it. I opened the pull request and I am watching its checks.",
        at(28),
    ));
    said(
        rows,
        Record {
            typed: true,
            at_ms: at(12),
            cap: Some(Cap { n: 1, max: 10 }),
            ..Record::new(
                Reason::AutoFix,
                because::AUTO_CONFLICTS,
                "PR #2421 conflicts with main. Rebase onto origin/main, resolve the conflicts, run the tests, and push with --force-with-lease.",
                None,
            )
        },
    );
    rows.push(entry(
        Role::Assistant,
        "Rebased onto main, resolved two conflicts in the sync code and pushed. The tests pass.",
        at(9),
    ));
    said(
        rows,
        Record {
            typed: true,
            at_ms: at(7),
            ..Record::new(
                Reason::LedgerGuard,
                "you answered and the progress report should show it",
                "The user answered; call update_progress so your report shows the new state.",
                None,
            )
        },
    );
    said(
        rows,
        Record {
            typed: true,
            at_ms: at(5),
            ..Record::new(
                Reason::LedgerGuard,
                because::LEDGER_STOP,
                "Before you stop: send your progress report with the final state.",
                None,
            )
        },
    );
    rows.push(entry(Role::Assistant, "Done. The PR is green and ready for review.", at(2)));
}

fn call(id: &str, name: &str, summary: &str, phase: ToolPhase, at: i64) -> Entry {
    Entry {
        role: Role::Tool,
        text: if matches!(phase, ToolPhase::Call) { String::new() } else { "ok".to_owned() },
        tool: Some(ToolCall {
            name: name.into(),
            summary: summary.into(),
            id: Some(id.into()),
            phase,
            ask: None,
        }),
        ts: Some(at),
        images: Vec::new(),
        end_turn: false,
    }
}

fn ran(out: &mut Vec<Entry>, id: &str, (name, summary): (&str, &str), at: i64) {
    out.push(call(id, name, summary, ToolPhase::Call, at));
    out.push(call(id, name, summary, ToolPhase::Result { error: false }, at + 2_000));
}

fn asked(question: &str, options: &[&str], answer: &str, at: i64) -> [Entry; 2] {
    let ask = |phase, part| Entry {
        role: Role::Tool,
        text: String::new(),
        tool: Some(ToolCall {
            name: "AskUserQuestion".into(),
            summary: String::new(),
            id: Some("seen-q".into()),
            phase,
            ask: Some(part),
        }),
        ts: Some(at),
        images: Vec::new(),
        end_turn: false,
    };
    let question = Question {
        text: question.into(),
        header: None,
        decision: None,
        select: Select::Single,
        options: options.iter().map(|option| QuestionOption::new(*option)).collect(),
    };
    let pairs = vec![(question.text.clone(), answer.to_owned())];
    [
        ask(ToolPhase::Call, AskPart::Asked(vec![question])),
        ask(ToolPhase::Result { error: false }, AskPart::Answered(pairs)),
    ]
}

/// `TIDEWATCH_DEV_SEE=turns`: three agent turns for captures of the turn view. A finished turn with
/// two updates, a question answered on the way, its report with a pull request and a text after it;
/// a short follow-up report that keeps the full one as an earlier report; an answer saved with a
/// report call and closed with a bare end block; with `live`, a turn that still runs.
pub(crate) fn turns(now_ms: i64, live: bool) -> Vec<Entry> {
    let at = |minutes: i64| now_ms - minutes * MINUTE_MS;
    let mut out = vec![entry(Role::User, "Ship step 8 of the chat redesign.", at(40))];
    out.push(entry(Role::Assistant, "Reading the reader code first, then the tests.", at(39)));
    ran(&mut out, "s1", ("Read", "crates/app/src/reader_view.rs"), at(39));
    ran(&mut out, "s2", ("Grep", "fn turn"), at(38));
    ran(&mut out, "s3", ("Bash", "cargo test -p app reader"), at(38));
    out.push(entry(Role::Assistant, "Tests pass (154). Opening the pull request.", at(37)));
    ran(&mut out, "s4", ("Bash", "gh pr create --draft"), at(37));
    out.extend(asked(
        "CI flaked once on the Linux job. Retry or skip?",
        &["Retry", "Skip"],
        "Retry",
        at(36),
    ));
    ran(&mut out, "s5", ("Bash", "gh run rerun --failed"), at(35));
    ran(&mut out, "s6", ("Edit", "crates/app/src/turn_view.rs"), at(35));
    ran(&mut out, "s7", ("Edit", "README.md"), at(34));
    ran(&mut out, "s8", ("Bash", "git push"), at(34));
    out.push(entry(
        Role::Assistant,
        "Step 8 is merged as https://github.com/acme/demo/pull/418. The fold row replaces the two chips, and the report card reads in one look.\n\n**Done**\n- Merged #418 after the Linux job passed on the retry.\n- One fold row per turn, with the updates and the work between them.\n\n**Needs you**\n- nothing\n\n**Next**\n- Step 9: the density switch in Settings.",
        at(33),
    ));
    ran(&mut out, "s9", ("Bash", "gh release view"), at(31));
    out.push(entry(Role::Assistant, "Release notes are drafted for the next version.", at(30)));
    out.push(entry(Role::User, "Anything left on it?", at(20)));
    ran(&mut out, "f1", ("Bash", "gh pr checks 418"), at(19));
    out.push(entry(
        Role::Assistant,
        "Checked the merge once more.\n\n**Done**\n- The checks on main are green.\n\n**Needs you**\n- Confirm the release date.\n\n**Next**\n- Tag the release after you confirm.",
        at(18),
    ));
    ran(&mut out, "f2", ("mcp__tidewatch__update_progress", ""), at(18));
    out.push(entry(
        Role::Assistant,
        "**Done**\n- Nothing new\n\n**Needs you**\n- nothing\n\n**Next**\n- wait",
        at(17),
    ));
    out.push(entry(Role::User, "Can a dropped title be retried?", at(12)));
    out.push(entry(
        Role::Assistant,
        "Not today: Drop skips the title for 30 days.\n\n## What I'd build\n\n1. **A Retry button** next to Keep and Drop.\n2. **A note on Drop**, saved with the decision.",
        at(11),
    ));
    ran(&mut out, "q1", ("mcp__tidewatch__update_progress", ""), at(11));
    out.push(entry(
        Role::Assistant,
        "**Done**\n- Proposed a Retry button and a note on Drop\n\n**Needs you**\n- Does the direction look right?\n\n**Next**\n- Build it as a draft PR",
        at(10),
    ));
    if live {
        out.push(entry(Role::User, "Now the docs, please.", at(3)));
        out.push(entry(Role::Assistant, "Updating the README and the showcase page.", at(2)));
        ran(&mut out, "l1", ("Edit", "README.md"), at(2));
        out.push(call("l2", "Bash", "cargo test --workspace", ToolPhase::Call, at(1)));
    }
    out
}
