//! What the owner wrote back about the steps only they can do (pure): a message that quotes a step
//! answers it, one that ends in a question mark or `Ask what it needs` asks about it, and any other message is the owner's word after
//! the report. The Plan panel stops asking for what was answered (`plan_asks`).

use tidewatch_core::panel_state::StepReply;
use tidewatch_core::text::squash;

use crate::plan_asks::ask_text;
use crate::reader_rows::{Kind, Rows};

/// What `plan_asks` weighs a step against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Replies {
    pub(crate) steps: Vec<StepReply>,
    /// The owner wrote something else after the report was saved, so its steps are old news until
    /// the agent saves again.
    pub(crate) spoke_since: bool,
}

impl Replies {
    pub(crate) fn answered(&self, step: &str) -> bool {
        self.find(step).is_some_and(|reply| reply.answered)
    }

    pub(crate) fn asked(&self, step: &str) -> bool {
        self.find(step).is_some_and(|reply| !reply.answered)
    }

    fn find(&self, step: &str) -> Option<&StepReply> {
        self.steps.iter().find(|reply| same(&reply.step, step))
    }

    fn add(&mut self, reply: StepReply) {
        match self.steps.iter_mut().find(|known| same(&known.step, &reply.step)) {
            Some(known) => known.answered |= reply.answered,
            None => self.steps.push(reply),
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    squash(a) == squash(b)
}

/// Every run of `> ` lines in `message`, without the marks.
fn quotes(message: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for line in message.lines() {
        let Some(text) = line.trim_start().strip_prefix('>') else {
            open = false;
            continue;
        };
        match out.last_mut().filter(|_| open) {
            Some(last) => {
                last.push('\n');
                last.push_str(text);
            }
            None => out.push(text.to_owned()),
        }
        open = true;
    }
    out
}

/// What `message` says about `steps`.
pub(crate) fn in_message(message: &str, steps: &[String]) -> Vec<StepReply> {
    let quoted = quotes(message);
    let flat = squash(message);
    steps
        .iter()
        .filter_map(|step| {
            let quotes_it = quoted.iter().any(|quote| same(quote, step));
            let asks = || flat.contains(&squash(&ask_text(step)));
            let answered = quotes_it && !message.trim_end().ends_with('?');
            (quotes_it || asks()).then(|| StepReply { step: step.clone(), answered })
        })
        .collect()
}

/// What the messages the agent has say about `steps`.
pub(crate) fn written(rows: &Rows, steps: &[String]) -> Vec<StepReply> {
    let mut replies = Replies::default();
    for row in rows.iter().filter(|row| row.kind == Kind::User) {
        for reply in in_message(&row.text, steps) {
            replies.add(reply);
        }
    }
    replies.steps
}

/// The owner's messages in `rows`, the ones on their way included, read against `steps`. `kept` is
/// what the tab's log already knows, which outlives the rows.
pub(crate) fn read(
    rows: &Rows,
    steps: &[String],
    saved_ms: Option<i64>,
    kept: &[StepReply],
) -> Replies {
    let mut replies = Replies { steps: kept.to_vec(), spoke_since: false };
    let written = rows
        .stamped()
        .filter(|(row, _)| row.kind == Kind::User)
        .map(|(row, at)| (row.text.as_str(), at));
    let on_their_way = rows
        .queued()
        .filter(|message| message.record.is_none())
        .map(|message| (message.text.as_str(), Some(message.at_ms)));
    for (text, at) in written.chain(on_their_way) {
        let found = in_message(text, steps);
        if found.is_empty() {
            replies.spoke_since |= at.zip(saved_ms).is_some_and(|(at, saved)| at > saved);
        }
        for reply in found {
            replies.add(reply);
        }
    }
    replies
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_asks::reply_text;

    const STEP: &str = "Approve both banners in admin under /shop/banners";

    fn steps() -> Vec<String> {
        vec![STEP.to_owned(), "Review and merge PR #418".to_owned()]
    }

    #[test]
    fn a_message_is_read_as_an_answer_a_question_or_neither() {
        let answer = |step: &str, answered| StepReply { step: step.to_owned(), answered };
        let cases = [
            (format!("{}I will once both are up.", reply_text(STEP)), vec![answer(STEP, true)]),
            (format!("First this\n\n{}Yes", reply_text(STEP)), vec![answer(STEP, true)]),
            (
                format!("{}Yes\n\n{}Later", reply_text(STEP), reply_text(&steps()[1])),
                vec![answer(STEP, true), answer(&steps()[1], true)],
            ),
            (format!("{}Not yet, which URL?", reply_text(STEP)), vec![answer(STEP, false)]),
            (ask_text(STEP), vec![answer(STEP, false)]),
            ("> Something else\n\nYes".to_owned(), Vec::new()),
            (format!("I did: {STEP}"), Vec::new()),
            ("Also rename the button".to_owned(), Vec::new()),
        ];
        for (message, want) in cases {
            assert_eq!(in_message(&message, &steps()), want, "{message:?}");
        }
    }

    #[test]
    fn a_step_of_two_lines_is_found_in_its_quote() {
        let step = "Say yes to the rows\nand the switch".to_owned();
        let message = format!("{}Yes", reply_text(&step));
        assert!(in_message(&message, std::slice::from_ref(&step))[0].answered);
    }

    #[test]
    fn a_reply_counts_while_it_is_on_its_way_and_goes_when_it_is_dropped() {
        let mut rows = Rows::default();
        rows.queue_user(&format!("{}Yes", reply_text(STEP)), 5);
        assert!(read(&rows, &steps(), Some(1), &[]).answered(STEP));
        let id = rows.queued().next().expect("queued above").id;
        rows.forget_queued(id);
        assert!(!read(&rows, &steps(), Some(1), &[]).answered(STEP));
    }

    #[test]
    fn a_message_about_something_else_counts_only_after_the_save() {
        let cases = [(Some(4), true), (Some(5), false), (Some(9), false), (None, false)];
        for (saved, want) in cases {
            let mut rows = Rows::default();
            rows.queue_user("Also rename the button", 5);
            assert_eq!(read(&rows, &steps(), saved, &[]).spoke_since, want, "{saved:?}");
        }
    }

    #[test]
    fn answering_one_step_is_not_a_word_about_the_others() {
        let mut rows = Rows::default();
        rows.queue_user(&format!("{}Yes", reply_text(STEP)), 5);
        let replies = read(&rows, &steps(), Some(1), &[]);
        assert!(!replies.spoke_since);
        assert!(!replies.answered(&steps()[1]));
    }

    #[test]
    fn what_the_log_kept_holds_without_the_rows_and_a_later_answer_beats_a_question() {
        let kept = [StepReply { step: STEP.to_owned(), answered: false }];
        let mut rows = Rows::default();
        assert!(read(&rows, &steps(), Some(1), &kept).asked(STEP));
        rows.queue_user(&format!("{}Done", reply_text(STEP)), 5);
        let replies = read(&rows, &steps(), Some(1), &kept);
        assert!(replies.answered(STEP) && !replies.asked(STEP));
    }
}
