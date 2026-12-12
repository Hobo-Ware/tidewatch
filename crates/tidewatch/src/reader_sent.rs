//! Messages the Reader knows about before the transcript does: what Tidewatch typed into the agent
//! (so the transcript's copy is drawn as Tidewatch's, not as a "You" bubble) and what the user sent
//! while the agent was busy (so it shows at once, queued, until the transcript has it). Pure.
//! Claude Code reports every prompt it takes, so its messages are followed by these receipts and
//! matched word for word; the looser matching is for the CLIs that send none.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tidewatch_core::sent::{Reason, Record};
use tidewatch_core::text::squash;

const SLACK_MS: i64 = 60_000;
const WINDOW_MS: i64 = 10 * 60_000;
pub(crate) const NOT_SEEN_MS: i64 = 2 * 60_000;
/// Claude Code 2.1.346 reports a prompt 0.1 to 0.6 s after its Enter, in the middle of an answer or
/// a tool call too.
const RECEIPT_MS: i64 = 8_000;
const KEPT: usize = 200;
const LOOSE_PREFIX_CHARS: usize = 120;
const PASTE_NOTE: &str = "[Pasted text #";
const PASTE_NOTE_MAX_CHARS: usize = 60;
/// Characters that sat in the agent's input box before Tidewatch typed a message, such as a stray
/// `1` (seen 2026-11-01: `1You push it please.`).
const STRAY_PREFIX_CHARS: usize = 2;
const STRAY_MIN_CHARS: usize = 8;
/// Zero width characters Claude Code 2.1.346 takes out of typed text.
const INVISIBLE: [char; 3] = ['\u{200b}', '\u{2060}', '\u{feff}'];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Untracked,
    Typing,
    EnteredAt(i64),
    SentByAnotherWindow,
    Received,
    Lost,
}

/// Where a message the transcript does not have yet stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Waiting,
    Sent,
    Received,
    NotReceived,
    NotSeen,
}

impl Standing {
    pub(crate) fn needs_the_owner(self) -> bool {
        matches!(self, Self::NotReceived | Self::NotSeen)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Queued {
    pub(crate) id: u64,
    pub(crate) text: String,
    pub(crate) at_ms: i64,
    /// A user line written well after this message reached the transcript, and this one did not:
    /// the agent took its prompts past it, so it will not show up any more.
    passed: bool,
    stage: Stage,
    pub(crate) record: Option<Record>,
    /// Tidewatch pressed Up in the agent's own box to get this message back.
    asked_back: bool,
}

impl Queued {
    /// A message without receipts reads not seen after `NOT_SEEN_MS`, and any message does once the
    /// agent has taken a later one.
    pub(crate) fn standing(&self, now_ms: i64) -> Standing {
        match self.stage {
            Stage::Lost => Standing::NotReceived,
            _ if self.passed => Standing::NotSeen,
            Stage::Untracked if now_ms - self.at_ms >= NOT_SEEN_MS => Standing::NotSeen,
            Stage::Untracked => Standing::Waiting,
            Stage::Typing | Stage::EnteredAt(_) | Stage::SentByAnotherWindow => Standing::Sent,
            Stage::Received => Standing::Received,
        }
    }

    /// Whether the message waits in the agent's own queue, where Up takes it back.
    fn in_the_agents_queue(&self) -> bool {
        let entered = matches!(
            self.stage,
            Stage::EnteredAt(_) | Stage::SentByAnotherWindow | Stage::Received
        );
        entered && !self.passed
    }

    fn is_for(&self, record: Option<&Record>) -> bool {
        match (&self.record, record) {
            (Some(own), Some(claimed)) => own.id == claimed.id,
            (None, Some(claimed)) => claimed.reason == Reason::Broadcast,
            (_, None) => true,
        }
    }
}

/// What a window hands to the one that replaces it for a message still on its way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct OnItsWay {
    text: String,
    at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    record: Option<Record>,
}

/// One user line of the transcript: its row, its text and when it was written.
pub(crate) type Line<'a> = (u64, &'a str, Option<i64>);

/// Whether `seen`, a user line of the transcript, is the same message as `sent` up to spacing.
pub(crate) fn same_text(sent: &str, seen: &str) -> bool {
    squash(sent) == squash(seen)
}

/// Whether `seen` is `sent` after the agent turned its picture paths into `[Image #N]` markers:
/// the picture paths of `sent` and the markers of `seen` are set aside, and what is left matches.
fn same_pictured(sent: &str, seen: &str) -> bool {
    let unmarked = tidewatch_core::user_markup::without_image_markers(seen);
    unmarked != seen && same_text(&crate::tokens::without_picture_paths(sent), &unmarked)
}

fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_whitespace() || !(c.is_control() || INVISIBLE.contains(c)))
        .collect()
}

/// Whether `prompt` is `sent` as Claude Code took it: the same words, its pictures as markers and
/// the characters it drops left out.
fn same_prompt(sent: &str, prompt: &str) -> bool {
    let (sent, prompt) = (visible(sent), visible(prompt));
    same_text(&sent, &prompt) || same_pictured(&sent, &prompt)
}

/// Whether `prompt` holds `sent` whole, behind something that already stood in the input box.
fn behind_a_draft(sent: &str, prompt: &str) -> bool {
    let (sent, prompt) = (squash(&visible(sent)), squash(&visible(prompt)));
    sent.chars().count() >= STRAY_MIN_CHARS && prompt.ends_with(&sent)
}

fn same_queued(queued: &Queued, seen: &str, at: Option<i64>) -> bool {
    if queued.stage != Stage::Untracked {
        return same_prompt(&queued.text, seen) || behind_a_draft(&queued.text, seen);
    }
    let inside = at.is_none_or(|at| at <= queued.at_ms + WINDOW_MS);
    same_text(&queued.text, seen)
        || same_pictured(&queued.text, seen)
        || (inside && (same_paste(&queued.text, seen) || after_stray(&queued.text, seen)))
}

/// Whether `seen` is `sent` with up to `STRAY_PREFIX_CHARS` characters in front of it.
fn after_stray(sent: &str, seen: &str) -> bool {
    let (sent, seen) = (squash(sent), squash(seen));
    let Some(stray) = seen.strip_suffix(sent.as_str()) else { return false };
    sent.chars().count() >= STRAY_MIN_CHARS
        && !stray.is_empty()
        && stray.chars().count() <= STRAY_PREFIX_CHARS
}

/// Like `same_text`, and also true when the agent kept only the start of a long paste or wrote a
/// `[Pasted text #1 +40 lines]` note for it.
pub(crate) fn same_paste(sent: &str, seen: &str) -> bool {
    let (sent, seen) = (squash(sent), squash(seen));
    if sent == seen {
        return true;
    }
    let long = sent.chars().count() > LOOSE_PREFIX_CHARS;
    let head: String = sent.chars().take(LOOSE_PREFIX_CHARS).collect();
    let note = seen.starts_with(PASTE_NOTE) && seen.chars().count() <= PASTE_NOTE_MAX_CHARS;
    long && (seen.starts_with(&head) || note)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
    Exact,
    Loose,
}

fn fit(record: &Record, line: &Line<'_>, receipts: bool) -> Option<Fit> {
    let (_, seen, at) = line;
    if at.is_some_and(|at| at < record.at_ms - SLACK_MS) {
        return None;
    }
    if same_text(&record.text, seen) || (receipts && same_prompt(&record.text, seen)) {
        return Some(Fit::Exact);
    }
    if receipts && record.claimed_seq.is_none() {
        return None;
    }
    let inside = at.is_none_or(|at| at <= record.at_ms + WINDOW_MS);
    (inside && same_paste(&record.text, seen)).then_some(Fit::Loose)
}

fn distance(record: &Record, at: Option<i64>) -> i64 {
    at.map_or(WINDOW_MS, |at| (at - record.at_ms).abs())
}

#[derive(Debug, Default)]
pub(crate) struct Sent {
    records: Vec<Record>,
    queued: Vec<Queued>,
    next_queued: u64,
    claims: HashMap<u64, usize>,
    fresh: Vec<(u64, u64)>,
    receipts: bool,
}

impl Sent {
    pub(crate) fn said(&mut self, record: Record) {
        if self.records.iter().any(|known| known.id == record.id) {
            return;
        }
        let at = self.records.partition_point(|known| known.at_ms <= record.at_ms);
        self.records.insert(at, record);
        if self.records.len() > KEPT {
            self.records.remove(0);
        }
    }

    /// The CLI reports each prompt it takes, so a record claims only a line with its own words.
    pub(crate) fn expect_receipts(&mut self) {
        self.receipts = true;
    }

    pub(crate) fn queue(&mut self, text: &str, at_ms: i64) {
        self.add(text, at_ms, Stage::Untracked, None);
    }

    /// A message being typed into a CLI that sends receipts.
    pub(crate) fn track(&mut self, text: &str, at_ms: i64, record: Option<Record>) {
        self.add(text, at_ms, Stage::Typing, record);
    }

    fn add(&mut self, text: &str, at_ms: i64, stage: Stage, record: Option<Record>) {
        self.next_queued += 1;
        self.queued.push(Queued {
            id: self.next_queued,
            text: text.to_owned(),
            at_ms,
            passed: false,
            stage,
            record,
            asked_back: false,
        });
    }

    /// The Enter of the oldest message still being typed went.
    pub(crate) fn entered(&mut self, now_ms: i64) {
        if let Some(queued) = self.queued.iter_mut().find(|queued| queued.stage == Stage::Typing) {
            queued.stage = Stage::EnteredAt(now_ms);
        }
    }

    /// The agent took `prompt`. Returns whether it was one of these messages: any other is the
    /// owner's own, typed in the terminal.
    pub(crate) fn receipt(&mut self, prompt: &str) -> bool {
        let matched = |same: fn(&str, &str) -> bool| {
            self.queued.iter().position(|queued| {
                !matches!(queued.stage, Stage::Untracked | Stage::Received)
                    && same(&queued.text, prompt)
            })
        };
        let Some(at) = matched(same_prompt).or_else(|| matched(behind_a_draft)) else {
            return false;
        };
        self.queued[at].stage = Stage::Received;
        true
    }

    /// Marks each message whose receipt is overdue. `heard` is false while a receipt could not come:
    /// no hook of this agent reached this window yet, or a menu is open in the agent. Returns whether
    /// one was marked, and when the next is due.
    pub(crate) fn look_for_overdue(&mut self, now_ms: i64, heard: bool) -> (bool, Option<i64>) {
        let mut lost = false;
        let mut next: Option<i64> = None;
        for queued in &mut self.queued {
            let Stage::EnteredAt(since) = queued.stage else { continue };
            if !heard {
                queued.stage = Stage::EnteredAt(now_ms);
            } else if now_ms - since >= RECEIPT_MS {
                queued.stage = Stage::Lost;
                lost = true;
            } else {
                let due = since + RECEIPT_MS;
                next = Some(next.map_or(due, |soonest| soonest.min(due)));
            }
        }
        (lost, next)
    }

    pub(crate) fn on_their_way(&self) -> Vec<OnItsWay> {
        let tracked = self.queued.iter().filter(|queued| queued.stage != Stage::Untracked);
        tracked
            .map(|queued| OnItsWay {
                text: queued.text.clone(),
                at_ms: queued.at_ms,
                record: queued.record.clone(),
            })
            .collect()
    }

    /// Takes over the messages another window sent. No receipt for them may ever come, so none of
    /// them is called lost.
    pub(crate) fn carry(&mut self, messages: Vec<OnItsWay>) {
        for message in messages {
            self.add(&message.text, message.at_ms, Stage::SentByAnotherWindow, message.record);
        }
    }

    /// Drops the message whose text the transcript shows as something else than a user line.
    pub(crate) fn landed(&mut self, seen: &str) {
        if let Some(at) = self.queued.iter().position(|queued| same_prompt(&queued.text, seen)) {
            self.queued.remove(at);
        }
    }

    /// Whether a message of the owner's own waits in the agent's queue.
    pub(crate) fn can_take_back(&self) -> bool {
        self.queued.iter().any(|queued| queued.record.is_none() && queued.in_the_agents_queue())
    }

    /// Marks every message in the agent's queue as asked back, since one Up there takes them all,
    /// and returns the owner's own, oldest first.
    pub(crate) fn ask_back(&mut self) -> Vec<String> {
        let mut own = Vec::new();
        for queued in self.queued.iter_mut().filter(|queued| queued.in_the_agents_queue()) {
            queued.asked_back = true;
            if queued.record.is_none() {
                own.push(queued.text.clone());
            }
        }
        own
    }

    /// The agent's queue gave `text` back at `at_ms`: it is not on its way any more. Returns the
    /// record of a message Tidewatch wrote itself and asked back only with the owner's.
    pub(crate) fn taken_back(&mut self, text: &str, at_ms: Option<i64>) -> Option<Record> {
        let at = self.queued.iter().position(|queued| {
            at_ms.is_none_or(|at| at >= queued.at_ms)
                && (same_prompt(&queued.text, text) || behind_a_draft(&queued.text, text))
        })?;
        let queued = self.queued.remove(at);
        queued.record.filter(|_| queued.asked_back)
    }

    /// Stops showing queued message `id`, as when the owner sends it again.
    pub(crate) fn forget_queued(&mut self, id: u64) -> bool {
        let before = self.queued.len();
        self.queued.retain(|queued| queued.id != id);
        self.queued.len() != before
    }

    pub(crate) fn take_fresh(&mut self) -> Vec<(u64, u64)> {
        std::mem::take(&mut self.fresh)
    }

    /// Matches the transcript's user lines against what was sent. A queued message the transcript
    /// has is dropped for good.
    pub(crate) fn settle(&mut self, lines: &[Line<'_>]) {
        self.claims.clear();
        let mut taken: HashSet<u64> = HashSet::new();
        for (index, record) in self.records.iter_mut().enumerate() {
            if record.timed() {
                continue;
            }
            let found = match record.claimed_seq {
                Some(seq) => lines.iter().find(|line| {
                    line.0 == seq
                        && !taken.contains(&seq)
                        && fit(record, line, self.receipts).is_some()
                }),
                None => lines
                    .iter()
                    .filter(|line| !taken.contains(&line.0))
                    .filter_map(|line| Some((fit(record, line, self.receipts)?, line)))
                    .min_by_key(|(fit, line)| (*fit == Fit::Loose, distance(record, line.2)))
                    .map(|(_, line)| line),
            };
            let Some(&(seq, _, _)) = found else { continue };
            taken.insert(seq);
            self.claims.insert(seq, index);
            if record.claimed_seq != Some(seq) {
                record.claimed_seq = Some(seq);
                self.fresh.push((record.id, seq));
            }
        }
        let mut joined: HashSet<u64> = HashSet::new();
        self.queued.retain(|queued| {
            let slack = if queued.stage == Stage::Untracked { SLACK_MS } else { 0 };
            let found = lines.iter().find(|(seq, seen, at)| {
                let claimed = self.claims.get(seq).and_then(|index| self.records.get(*index));
                !joined.contains(seq)
                    && queued.is_for(claimed)
                    && at.is_none_or(|at| at >= queued.at_ms - slack)
                    && same_queued(queued, seen, *at)
            });
            if let Some((seq, _, _)) = found {
                joined.insert(*seq);
            }
            found.is_none()
        });
        for queued in &mut self.queued {
            queued.passed =
                lines.iter().any(|(_, _, at)| at.is_some_and(|at| at > queued.at_ms + SLACK_MS));
        }
    }

    pub(crate) fn records(&self) -> &[Record] {
        &self.records
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty() && self.queued.is_empty()
    }

    pub(crate) fn said_for(&self, seq: u64) -> Option<&Record> {
        self.claims.get(&seq).and_then(|index| self.records.get(*index))
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.records.iter().map(|record| record.id)
    }

    /// Whether an Auto record holds `text`, a message an older PR card also drew.
    pub(crate) fn told_auto_fix(&self, text: &str) -> bool {
        self.records
            .iter()
            .any(|record| record.reason == Reason::AutoFix && same_paste(&record.text, text))
    }

    pub(crate) fn timed(&self) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(|record| record.timed())
    }

    /// The messages the transcript does not have yet, oldest first. One the agent never showed
    /// stays, marked by [`Queued::standing`], until it is sent again or the transcript has it.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = &Queued> {
        self.queued.iter()
    }

    pub(crate) fn waiting_len(&self) -> usize {
        self.queued.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO_FIX: &str = "@codex commented on PR #7. Answer it.\n\n> <!-- codex-review-state -->\n> | a | b |\n> |---|---|\n> <details>\n> <summary>x</summary>\n> a very long comment line that goes on and on and on and on and on and on and on";

    fn lines<'a>(rows: &'a [(&'a str, Option<i64>)]) -> Vec<Line<'a>> {
        rows.iter().enumerate().map(|(n, (text, at))| (n as u64, *text, *at)).collect()
    }

    fn record(text: &str, at_ms: i64) -> Record {
        Record { at_ms, ..Record::new(Reason::AutoFix, "a rule fired", text, None) }
    }

    fn sent_with(records: Vec<Record>) -> Sent {
        let mut sent = Sent::default();
        for record in records {
            sent.said(record);
        }
        sent
    }

    #[test]
    fn the_same_words_with_other_spacing_match() {
        assert!(same_text("a  b\n\nc", "a b c\n"));
        assert!(same_text("tab\there", "tab here"));
        assert!(!same_text("a b", "a b c"));
    }

    #[test]
    fn a_long_paste_matches_by_its_start_or_its_paste_note() {
        assert!(same_paste(AUTO_FIX, &AUTO_FIX.replace('\n', "\r\n")));
        assert!(same_paste(AUTO_FIX, "[Pasted text #1 +8 lines]"));
        let head: String = AUTO_FIX.chars().take(150).collect();
        assert!(same_paste(AUTO_FIX, &head));
        assert!(!same_paste("short one", "[Pasted text #1 +8 lines]"));
        assert!(!same_paste(AUTO_FIX, "something else entirely"));
    }

    #[test]
    fn a_record_claims_the_exact_line_written_after_it() {
        let mut sent = sent_with(vec![record(AUTO_FIX, 1_000)]);
        let rows = [("fix the build", Some(500)), (AUTO_FIX, Some(2_000)), (AUTO_FIX, Some(3_000))];
        sent.settle(&lines(&rows));
        assert_eq!(sent.said_for(0), None);
        assert_eq!(sent.said_for(1).map(|said| said.reason), Some(Reason::AutoFix));
        assert_eq!(sent.said_for(2), None);
    }

    #[test]
    fn exact_words_win_over_a_nearer_cut_copy_and_the_nearest_exact_line_wins() {
        let cut: String = AUTO_FIX.chars().take(150).collect();
        let mut sent = sent_with(vec![record(AUTO_FIX, 1_000)]);
        sent.settle(&lines(&[(&cut, Some(1_100)), (AUTO_FIX, Some(9_000))]));
        assert_eq!(sent.said_for(0), None);
        assert!(sent.said_for(1).is_some());
        let mut sent = sent_with(vec![record("again", 10_000)]);
        sent.settle(&lines(&[("again", Some(9_500)), ("again", Some(10_100))]));
        assert!(sent.said_for(1).is_some());
        assert_eq!(sent.said_for(0), None);
    }

    #[test]
    fn a_cut_or_placeholder_copy_counts_only_inside_the_window_after_the_record() {
        let cut: String = AUTO_FIX.chars().take(150).collect();
        let mut sent = sent_with(vec![record(AUTO_FIX, 1_000)]);
        sent.settle(&lines(&[(&cut, Some(1_000 + WINDOW_MS + 1))]));
        assert_eq!(sent.said_for(0), None);
        let mut sent = sent_with(vec![record(AUTO_FIX, 1_000)]);
        let placeholder = format!("{PASTE_NOTE}1 +8 lines]");
        sent.settle(&lines(&[(&placeholder, Some(1_000 + WINDOW_MS - 1))]));
        assert!(sent.said_for(0).is_some());
    }

    #[test]
    fn a_line_older_than_the_record_is_not_claimed() {
        let mut sent = sent_with(vec![record("hello there", 200_000)]);
        sent.settle(&lines(&[("hello there", Some(1_000))]));
        assert_eq!(sent.said_for(0), None);
    }

    #[test]
    fn what_the_user_typed_stays_theirs() {
        let mut sent = sent_with(vec![record(AUTO_FIX, 1_000)]);
        sent.settle(&lines(&[("please also fix the docs", Some(2_000))]));
        assert_eq!(sent.said_for(0), None);
    }

    #[test]
    fn a_claim_is_kept_and_never_taken_again_after_a_replay() {
        let mut sent = sent_with(vec![record("fix it", 1_000)]);
        let rows = [("fix it", Some(1_100)), ("fix it", Some(1_200))];
        sent.settle(&lines(&rows));
        let fresh = sent.take_fresh();
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].1, 0);
        sent.settle(&lines(&rows));
        assert_eq!(sent.take_fresh(), []);
        let mut replayed =
            sent_with(vec![Record { claimed_seq: Some(1), ..record("fix it", 1_000) }]);
        replayed.settle(&lines(&rows));
        assert_eq!(replayed.said_for(0), None);
        assert!(replayed.said_for(1).is_some());
        assert_eq!(replayed.take_fresh(), []);
    }

    #[test]
    fn a_record_whose_row_was_dropped_does_not_claim_a_later_copy() {
        let mut sent = sent_with(vec![Record { claimed_seq: Some(3), ..record("fix it", 1_000) }]);
        sent.settle(&lines(&[("fix it", Some(1_500))]));
        assert_eq!(sent.said_for(0), None);
    }

    #[test]
    fn two_records_with_one_text_take_one_line_each() {
        let mut sent = sent_with(vec![record("again", 1_000), record("again", 2_000)]);
        sent.settle(&lines(&[("again", Some(1_100)), ("again", Some(2_100))]));
        assert!(sent.said_for(0).is_some());
        assert!(sent.said_for(1).is_some());
        assert_ne!(sent.said_for(0), sent.said_for(1));
    }

    #[test]
    fn a_record_told_through_a_hook_claims_no_line_and_is_listed_as_timed() {
        let told = Record {
            at_ms: 1_000,
            ..Record::new(Reason::LedgerGuard, "the ledger was not updated", "update it", None)
        };
        let mut sent = sent_with(vec![told, record("fix it", 2_000)]);
        sent.settle(&lines(&[("update it", Some(1_100))]));
        assert_eq!(sent.said_for(0), None);
        let timed: Vec<Reason> = sent.timed().map(|record| record.reason).collect();
        assert_eq!(timed, [Reason::LedgerGuard]);
    }

    #[test]
    fn a_ledger_reminder_typed_into_the_terminal_claims_its_transcript_line() {
        let typed = Record {
            at_ms: 1_000,
            typed: true,
            ..Record::new(Reason::LedgerGuard, "the ledger was not updated", "update it", None)
        };
        let mut sent = sent_with(vec![typed]);
        sent.settle(&lines(&[("update it", Some(1_100))]));
        assert_eq!(sent.said_for(0).map(|record| record.reason), Some(Reason::LedgerGuard));
        assert_eq!(sent.timed().count(), 0);
    }

    #[test]
    fn the_same_record_added_twice_is_one_record() {
        let one = record("fix it", 1_000);
        let mut sent = sent_with(vec![one.clone()]);
        sent.said(one);
        sent.settle(&lines(&[("fix it", Some(1_100)), ("fix it", Some(1_200))]));
        assert!(sent.said_for(0).is_some());
        assert_eq!(sent.said_for(1), None);
    }

    #[test]
    fn a_queued_message_waits_until_the_transcript_has_it() {
        let mut sent = Sent::default();
        sent.queue("do the thing", 1_000);
        sent.queue("and then this", 1_500);
        sent.settle(&lines(&[("something old", Some(10))]));
        assert_eq!(sent.waiting_len(), 2);
        sent.settle(&lines(&[("do the thing", Some(5_000))]));
        let waiting: Vec<&str> = sent.waiting().map(|q| q.text.as_str()).collect();
        assert_eq!(waiting, ["and then this"]);
        sent.settle(&lines(&[("do the thing", Some(5_000)), ("and  then this", Some(6_000))]));
        assert_eq!(sent.waiting_len(), 0);
    }

    fn in_claudes_queue(texts: &[(&str, Option<Record>)]) -> Sent {
        let mut sent = Sent::default();
        for (text, record) in texts {
            sent.track(text, 1_000, record.clone());
            sent.entered(1_100);
            sent.receipt(text);
        }
        sent
    }

    #[test]
    fn a_message_taken_back_out_of_claudes_queue_is_never_called_not_seen() {
        let mut sent = in_claudes_queue(&[("first", None), ("second", None)]);
        assert_eq!(sent.taken_back("second", Some(900)), None, "an older copy of the same words");
        assert_eq!(sent.waiting_len(), 2);
        sent.taken_back("second", Some(2_000));
        sent.settle(&[(1, "something else", Some(500_000))]);
        let left: Vec<&str> = sent.waiting().map(|queued| queued.text.as_str()).collect();
        assert_eq!(left, ["first"]);
        assert!(!sent.can_take_back(), "the agent went past it");
    }

    #[test]
    fn asking_back_returns_the_owners_messages_and_hands_tidewatchs_own_over_to_go_again() {
        let told = Record::new(Reason::AutoFix, "checks failed", "PR #4: checks failed", None);
        let mut sent = in_claudes_queue(&[("first", None), (&told.text, Some(told.clone()))]);
        sent.track("still being typed", 1_200, None);
        assert!(sent.can_take_back());
        assert_eq!(sent.ask_back(), ["first"]);
        assert_eq!(sent.taken_back("first", Some(2_000)), None);
        assert_eq!(sent.taken_back(&told.text, Some(2_000)), Some(told.clone()));
        assert!(!sent.can_take_back());

        let mut by_hand = in_claudes_queue(&[(&told.text, Some(told.clone()))]);
        assert!(!by_hand.can_take_back(), "nothing of the owner's is in the queue");
        assert_eq!(by_hand.taken_back(&told.text, Some(2_000)), None, "taken in the terminal");
    }

    #[test]
    fn a_message_sent_to_all_leaves_the_queue_when_its_record_claims_the_line() {
        let to_all = |at_ms| Record {
            at_ms,
            ..Record::new(Reason::Broadcast, "sent to all", "resume", None)
        };
        let mut sent = sent_with(vec![to_all(1_000), to_all(2_000)]);
        sent.queue("resume", 1_000);
        sent.queue("resume", 2_000);
        sent.settle(&lines(&[("resume", Some(3_000))]));
        assert_eq!(sent.waiting_len(), 1, "one line is one copy");
        assert_eq!(sent.said_for(0).map(|said| said.reason), Some(Reason::Broadcast));
        sent.settle(&lines(&[("resume", Some(3_000)), ("resume", Some(4_000))]));
        assert_eq!(sent.waiting_len(), 0);
    }

    #[test]
    fn a_line_another_sender_claimed_does_not_clear_the_owners_queued_copy() {
        let mut sent = sent_with(vec![record("resume", 1_000)]);
        sent.queue("resume", 1_000);
        sent.settle(&lines(&[("resume", Some(1_100))]));
        assert_eq!(sent.waiting_len(), 1);
    }

    #[test]
    fn the_same_text_sent_twice_is_matched_one_row_each() {
        let mut sent = Sent::default();
        sent.queue("again", 1_000);
        sent.queue("again", 2_000);
        sent.settle(&lines(&[("again", Some(3_000))]));
        assert_eq!(sent.waiting_len(), 1);
    }

    #[test]
    fn a_queued_message_nobody_recorded_stays_and_reads_as_not_seen_after_two_minutes() {
        let mut sent = Sent::default();
        sent.queue("lost", 0);
        let states: Vec<bool> = [NOT_SEEN_MS - 1, NOT_SEEN_MS, 60 * 60_000]
            .iter()
            .map(|now| sent.waiting().all(|queued| queued.standing(*now) == Standing::NotSeen))
            .collect();
        assert_eq!(states, [false, true, true]);
        assert_eq!(sent.waiting_len(), 1);
    }

    #[test]
    fn a_long_queued_paste_matches_the_start_the_agent_kept_or_its_paste_note() {
        let long = format!("{} {}", "please read this whole log".repeat(8), "end");
        let kept: String = long.chars().take(150).collect();
        for seen in [kept.as_str(), "[Pasted text #1 +40 lines]"] {
            let mut sent = Sent::default();
            sent.queue(&long, 1_000);
            sent.settle(&lines(&[(seen, Some(5_000))]));
            assert_eq!(sent.waiting_len(), 0, "{seen:?}");
        }
        let mut sent = Sent::default();
        sent.queue(&long, 1_000);
        sent.settle(&lines(&[("[Pasted text #1 +40 lines]", Some(1_000 + WINDOW_MS + 1))]));
        assert_eq!(sent.waiting_len(), 1, "a placeholder long after does not count");
    }

    #[test]
    fn a_queued_message_matches_its_line_with_a_stray_character_or_two_in_front() {
        let cases = [
            ("You push it please.", "1You push it please.", 0),
            ("You push it please.", "12You push it please.", 0),
            ("You push it please.", "abcYou push it please.", 1),
            ("ok", "1ok", 1),
            ("You push it please.", "You push it please.!", 1),
        ];
        for (typed, seen, left) in cases {
            let mut sent = Sent::default();
            sent.queue(typed, 1_000);
            sent.settle(&lines(&[(seen, Some(5_000))]));
            assert_eq!(sent.waiting_len(), left, "{typed:?} vs {seen:?}");
        }
    }

    #[test]
    fn a_queued_message_reads_not_seen_at_once_when_a_later_line_reached_the_transcript() {
        let mut sent = Sent::default();
        sent.queue("lost one", 1_000);
        sent.settle(&lines(&[("something else", Some(1_000 + SLACK_MS))]));
        assert!(!sent.waiting().all(|queued| queued.standing(1_001) == Standing::NotSeen));
        sent.settle(&lines(&[("a later one", Some(1_000 + SLACK_MS + 1))]));
        assert!(sent.waiting().all(|queued| queued.standing(1_001) == Standing::NotSeen));
        assert_eq!(sent.waiting_len(), 1);
    }

    #[test]
    fn a_queued_message_sent_again_is_forgotten_by_its_id() {
        let mut sent = Sent::default();
        sent.queue("a", 0);
        sent.queue("b", 0);
        let ids: Vec<u64> = sent.waiting().map(|queued| queued.id).collect();
        assert!(sent.forget_queued(ids[0]));
        assert!(!sent.forget_queued(ids[0]));
        let left: Vec<&str> = sent.waiting().map(|queued| queued.text.as_str()).collect();
        assert_eq!(left, ["b"]);
    }

    #[test]
    fn a_queued_message_with_pictures_matches_the_line_that_has_markers_for_them() {
        let cases = [
            ("why these picks?\n/tmp/a.png\n/tmp/b.png", "[Image #3] [Image #4]why these picks?"),
            ("see this\n/tmp/a.png", "see [Image #1] this"),
            ("/tmp/a.png\n/tmp/b.png", "[Image #1] [Image #2]"),
            ("see\n'/My Pics/a b.png'", "[Image #7]see"),
            ("plain words", "plain words"),
            ("pasted in the terminal", "[Image #2]pasted in the terminal"),
            ("look at /tmp/a.png please", "look at [Image #1] please"),
            ("look at /tmp/a.png please", "[Image #1]look at please"),
        ];
        for (typed, seen) in cases {
            let mut sent = Sent::default();
            sent.queue(typed, 1_000);
            sent.settle(&lines(&[(seen, Some(5_000))]));
            assert_eq!(sent.waiting_len(), 0, "{typed:?} vs {seen:?}");
        }
    }

    #[test]
    fn a_queued_message_does_not_match_another_one_that_only_has_markers() {
        let cases = [
            ("why these picks?\n/tmp/a.png", "[Image #3]something else"),
            ("why these picks?\n/tmp/a.png", "why these picks?"),
            ("/tmp/a.png", "[Image #1] and words"),
        ];
        for (typed, seen) in cases {
            let mut sent = Sent::default();
            sent.queue(typed, 1_000);
            sent.settle(&lines(&[(seen, Some(5_000))]));
            assert_eq!(sent.waiting_len(), 1, "{typed:?} vs {seen:?}");
        }
    }

    fn tracked(texts: &[&str]) -> Sent {
        let mut sent = Sent::default();
        sent.expect_receipts();
        for text in texts {
            sent.track(text, 1_000, None);
            sent.entered(1_500);
        }
        sent
    }

    fn standings(sent: &Sent, now_ms: i64) -> Vec<Standing> {
        sent.waiting().map(|queued| queued.standing(now_ms)).collect()
    }

    #[test]
    fn a_message_reads_sent_then_received_then_leaves_once_the_transcript_has_it() {
        let mut sent = tracked(&["fix it"]);
        assert_eq!(standings(&sent, 1_600), [Standing::Sent]);
        assert!(sent.receipt("fix it"));
        sent.look_for_overdue(60_000, true);
        assert_eq!(standings(&sent, 60_000), [Standing::Received], "a long tool call runs first");
        sent.settle(&lines(&[("fix it", Some(50_000))]));
        assert_eq!(sent.waiting_len(), 0);
    }

    #[test]
    fn a_receipt_matches_the_same_words_after_what_claude_does_to_them() {
        let cases = [
            ("a\tb\n\tc", "a    b\n    c", true),
            ("look in C:\\", "look in C:\\", true),
            (
                "zero\u{200b}width \u{1f468}\u{200d}\u{1f469}",
                "zerowidth \u{1f468}\u{200d}\u{1f469}",
                true,
            ),
            ("match /tmp/a.png and go", "match [Image #4] and go", true),
            ("also run the tests", "half a draft also run the tests", true),
            ("yes", "no, yes", false),
            ("fix it", "fix it now", false),
            ("fix it", "something the owner typed", false),
        ];
        for (text, prompt, want) in cases {
            assert_eq!(tracked(&[text]).receipt(prompt), want, "{text:?} vs {prompt:?}");
        }
        let long = "word ".repeat(100);
        assert!(!tracked(&[&format!("{long} one")]).receipt(&format!("{long} two")), "no guessing");
    }

    #[test]
    fn the_same_words_sent_twice_get_one_receipt_each() {
        let mut sent = tracked(&["go on", "go on"]);
        assert!(sent.receipt("go on"));
        assert_eq!(standings(&sent, 2_000), [Standing::Received, Standing::Sent]);
        assert!(sent.receipt("go on"));
        assert!(!sent.receipt("go on"), "a third one is the owner's own");
    }

    #[test]
    fn a_message_with_no_receipt_reads_not_received_after_the_wait_and_a_late_one_clears_it() {
        let mut sent = tracked(&["fix it"]);
        assert_eq!(sent.look_for_overdue(1_500, true), (false, Some(1_500 + RECEIPT_MS)));
        assert_eq!(sent.look_for_overdue(1_500 + RECEIPT_MS, true), (true, None));
        assert_eq!(standings(&sent, 99_000), [Standing::NotReceived]);
        assert_eq!(sent.look_for_overdue(99_000, true), (false, None), "said once");
        assert!(sent.receipt("fix it"));
        assert_eq!(standings(&sent, 99_000), [Standing::Received]);
    }

    #[test]
    fn the_wait_only_runs_while_a_receipt_could_come() {
        let mut sent = tracked(&["fix it"]);
        assert_eq!(sent.look_for_overdue(60_000, false), (false, None));
        assert_eq!(sent.look_for_overdue(60_001, true), (false, Some(60_000 + RECEIPT_MS)));
        let mut typing = Sent::default();
        typing.track("still being typed", 1_000, None);
        assert_eq!(typing.look_for_overdue(60_000, true), (false, None));
        assert_eq!(standings(&typing, 60_000), [Standing::Sent]);
    }

    #[test]
    fn a_message_another_window_sent_is_never_called_lost() {
        let mut old = tracked(&["fix it", "and this"]);
        old.receipt("fix it");
        old.queue("no receipts here", 1_000);
        let mut new = Sent::default();
        new.carry(old.on_their_way());
        assert_eq!(new.look_for_overdue(999_000, true), (false, None));
        assert_eq!(standings(&new, 999_000), [Standing::Sent, Standing::Sent]);
        new.settle(&lines(&[("fix it", Some(5_000)), ("and this", Some(6_000))]));
        assert_eq!(new.waiting_len(), 0);
    }

    #[test]
    fn an_older_line_with_the_same_words_does_not_swallow_a_new_message() {
        let mut sent = Sent::default();
        sent.track("go on", 50_000, None);
        sent.settle(&lines(&[("go on", Some(20_000))]));
        assert_eq!(sent.waiting_len(), 1);
    }

    #[test]
    fn a_cli_with_receipts_claims_no_line_by_a_shared_start() {
        let start = "word ".repeat(60);
        let mut sent = sent_with(vec![record(&format!("{start} one"), 1_000)]);
        let seen = format!("{start} two");
        sent.expect_receipts();
        sent.settle(&lines(&[(&seen, Some(2_000))]));
        assert!(sent.said_for(0).is_none());
        let mut loose = sent_with(vec![record(&format!("{start} one"), 1_000)]);
        loose.settle(&lines(&[(&seen, Some(2_000))]));
        assert!(loose.said_for(0).is_some(), "a CLI without receipts still matches by the start");
    }

    #[test]
    fn a_message_tidewatch_wrote_shows_once_and_leaves_when_its_record_has_the_line() {
        let told = record("PR #4: checks failed", 1_000);
        let mut sent = Sent::default();
        sent.expect_receipts();
        sent.track(&told.text, 1_000, Some(told.clone()));
        sent.track("PR #4: checks failed", 1_100, None);
        sent.said(told);
        sent.settle(&lines(&[("PR #4: checks failed", Some(2_000))]));
        assert_eq!(sent.waiting_len(), 1, "the owner's own copy still waits for its line");
        assert!(sent.waiting().all(|queued| queued.record.is_none()));
    }
}
