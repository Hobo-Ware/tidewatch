//! What the flat Plan page decides as plain data (pure, table-tested): how one step reads (its
//! mark, its ink, its tag and the quiet line under it), and the decisions with the unconfirmed ones
//! first.

use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::{Entry, Mark, When};

use crate::progress_model::{ItemRow, StepTag, TagTone, step_tag};

/// How strongly a step's text reads: finished steps recede, steps in play stand out, skipped and
/// parked ones dim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    Done,
    Active,
    Open,
    Dim,
}

/// What a step of the flat plan draws: the mark, the ink of its text, the tag at the right and a
/// quiet line under the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlatLook {
    pub(crate) mark: Mark,
    pub(crate) ink: Ink,
    pub(crate) tag: Option<StepTag>,
    pub(crate) line: Option<String>,
}

/// The look of a step whose mark, after Tidewatch's own ticks, is `mark`. A finished step recedes
/// with its day. The active step is `now`, and its own tag text moves to the line under it. A step
/// only the owner can do reads `!` and `you`. A skipped or parked step dims.
pub(crate) fn flat_look(row: &ItemRow<'_>, mark: Mark, today: Date) -> FlatLook {
    let tag = step_tag(row, today);
    match mark {
        Mark::Done => FlatLook { mark, ink: Ink::Done, tag, line: None },
        Mark::Doing => FlatLook {
            mark,
            ink: Ink::Active,
            tag: Some(StepTag { text: "now".to_owned(), tone: TagTone::Today }),
            line: tag.map(|tag| tag.text),
        },
        Mark::Skipped => FlatLook { mark, ink: Ink::Dim, tag: None, line: None },
        Mark::Todo | Mark::Blocked => match row.when {
            Some(When::You) => FlatLook { mark: Mark::Blocked, ink: Ink::Active, tag, line: None },
            Some(When::Parked(_)) => FlatLook { mark, ink: Ink::Dim, tag, line: None },
            _ => FlatLook { mark, ink: Ink::Open, tag, line: None },
        },
    }
}

/// A step for the owner that they answered and the agent has not ticked: no alarm, and it says why.
pub(crate) fn replied_look() -> FlatLook {
    let tag = StepTag { text: "you replied".to_owned(), tone: TagTone::Quiet };
    FlatLook { mark: Mark::Todo, ink: Ink::Open, tag: Some(tag), line: None }
}

/// A decision whose reason says the owner has not confirmed it yet.
pub(crate) fn is_unconfirmed(why: Option<&str>) -> bool {
    why.is_some_and(|why| why.trim_start().to_lowercase().starts_with("unconfirmed"))
}

/// The decisions with the unconfirmed ones first, each group in the report's order.
pub(crate) fn decisions_in_order<'a>(list: &[&'a Entry]) -> Vec<&'a Entry> {
    let (mut open, settled): (Vec<&Entry>, Vec<&Entry>) =
        list.iter().partition(|entry| is_unconfirmed(entry.why.as_deref()));
    open.extend(settled);
    open
}

const WHY_CHARS: usize = 48;

/// A decision's reason on one short line, and whether it was cut.
pub(crate) fn short_why(why: &str) -> (String, bool) {
    let one = why.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = tidewatch_core::text::clip(&one, WHY_CHARS);
    let cut = shown != one;
    (shown, cut)
}

#[cfg(test)]
mod tests;
