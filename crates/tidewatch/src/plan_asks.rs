//! What waits on the owner in the Plan panel, as plain data (pure, table-tested): the open
//! question, a step only the owner can do that names a linked pull request or issue, and any other
//! such step. A step the owner answered, or whose pull request is merged or closed, asks nothing
//! any more (`step_replies`). Each card says what to do; the texts a Reply or Ask click puts in the
//! message box are built here too.

use tidewatch_core::link_board::{Kind, Link, LinkBoard};

use crate::progress_model::{Asked, YouStep};
use crate::step_replies::Replies;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Linked {
    pub(crate) kind: Kind,
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) url: String,
}

impl Linked {
    /// `Open PR #3516`, `Open issue #3324`.
    pub(crate) fn open_label(&self) -> String {
        match self.kind {
            Kind::Issue => format!("Open issue #{}", self.number),
            _ => format!("Open PR #{}", self.number),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Question {
        text: String,
        more: usize,
    },
    Linked {
        step: String,
        link: Linked,
    },
    /// `asked` once the owner asked what the agent needs.
    Waiting {
        step: String,
        asked: bool,
    },
    /// A step that follows what the agent is waiting on.
    Later {
        step: String,
    },
}

impl Ask {
    /// Whether it wants the owner now.
    pub(crate) fn is_due(&self) -> bool {
        !matches!(self, Self::Later { .. })
    }

    pub(crate) fn headline(&self) -> &str {
        match self {
            Self::Question { text, .. } => text,
            Self::Linked { step, .. } | Self::Later { step } => step,
            Self::Waiting { .. } => "The agent is waiting on you",
        }
    }

    /// The muted line under the headline: how many more questions wait, or what the linked pull
    /// request or issue is called.
    pub(crate) fn sub(&self) -> Option<String> {
        match self {
            Self::Question { more: 0, .. } | Self::Waiting { .. } => None,
            Self::Later { .. } => Some("The agent has something else to wait for first".to_owned()),
            Self::Question { more: 1, .. } => Some("1 more question".to_owned()),
            Self::Question { more, .. } => Some(format!("{more} more questions")),
            Self::Linked { link, .. } => Some(link.title.clone()).filter(|title| !title.is_empty()),
        }
    }
}

/// The numbers written as `#3516` in `text`, in reading order.
fn numbers_in(text: &str) -> Vec<u64> {
    text.split('#')
        .skip(1)
        .filter_map(|after| {
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

fn links_in<'b>(step: &str, board: Option<&'b LinkBoard>) -> Vec<&'b Link> {
    let Some(board) = board else { return Vec::new() };
    numbers_in(step)
        .into_iter()
        .filter_map(|number| {
            board.links.iter().find(|link| {
                matches!(link.kind(), Kind::Pr | Kind::Issue) && link.number() == Some(number)
            })
        })
        .collect()
}

fn linked(link: &Link) -> Option<Linked> {
    Some(Linked {
        kind: link.kind(),
        number: link.number()?,
        title: link.title.trim().to_owned(),
        url: link.url.clone(),
    })
}

/// Whether `step` is work on the linked pull request or issue itself (`Review and merge PR #418`),
/// so it is over once that is, unlike work that waits for it (`Run the migration after #418`).
fn is_about_its_link(step: &str) -> bool {
    const WORK_ON_IT: [&str; 8] =
        ["review", "merge", "approve", "undraft", "close", "land", "look", "read"];
    const WAITS_FOR_IT: [&str; 4] = ["after", "once", "when", "until"];
    let before = step.split('#').next().unwrap_or_default().to_lowercase();
    let mut words = before.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.next().is_some_and(|first| WORK_ON_IT.contains(&first))
        && !words.any(|word| WAITS_FOR_IT.contains(&word))
}

fn step_ask(you: &YouStep, board: Option<&LinkBoard>, replies: &Replies) -> Option<Ask> {
    let step = you.text.trim();
    if step.is_empty() || replies.spoke_since || replies.answered(step) {
        return None;
    }
    let links = links_in(step, board);
    if let Some(open) = links.iter().find(|link| !link.state.archived()) {
        return linked(open).map(|link| Ask::Linked { step: step.to_owned(), link });
    }
    let over = !links.is_empty() && is_about_its_link(step);
    let step = step.to_owned();
    match (over, you.due) {
        (true, _) => None,
        (false, true) => Some(Ask::Waiting { asked: replies.asked(&step), step }),
        (false, false) => Some(Ask::Later { step }),
    }
}

/// The cards of the Waiting on you block: the question first, then one per step only the owner can
/// do, the ones that wait now before the later ones. Nothing when nothing waits.
pub(crate) fn asks(
    asked: Option<&Asked>,
    you: &[YouStep],
    board: Option<&LinkBoard>,
    replies: &Replies,
) -> Vec<Ask> {
    let question = asked.map(|asked| Ask::Question { text: asked.text.clone(), more: asked.more });
    let steps = you.iter().filter_map(|step| step_ask(step, board, replies));
    let mut asks: Vec<Ask> = question.into_iter().chain(steps).collect();
    asks.sort_by_key(|ask| !ask.is_due());
    asks
}

/// What Reply puts in the message box: the step quoted, then an empty line to write under it.
pub(crate) fn reply_text(step: &str) -> String {
    let quoted: Vec<String> = step.trim().lines().map(|line| format!("> {line}")).collect();
    format!("{}\n\n", quoted.join("\n"))
}

/// What Ask what it needs puts in the message box.
pub(crate) fn ask_text(step: &str) -> String {
    format!("What do you need from me for \"{}\"?", step.trim())
}

/// The box with `text` added on a line of its own after what the owner already typed.
pub(crate) fn prefilled(reply: &str, text: &str) -> String {
    if reply.trim().is_empty() {
        text.to_owned()
    } else {
        format!("{}\n\n{text}", reply.trim_end())
    }
}

#[cfg(test)]
mod tests;
