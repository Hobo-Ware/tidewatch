//! What waits on the owner in the Plan panel, as plain data (pure, table-tested): the open
//! question, a step only the owner can do that names a linked pull request or issue, and any other
//! such step. Each card says what to do; the texts a Reply or Ask click puts in the message box are
//! built here too.

use tidewatch_core::link_board::{Kind, LinkBoard};

use crate::progress_model::Asked;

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
    Question { text: String, more: usize },
    Linked { step: String, link: Linked },
    Waiting { step: String },
}

impl Ask {
    pub(crate) fn headline(&self) -> &str {
        match self {
            Self::Question { text, .. } => text,
            Self::Linked { step, .. } => step,
            Self::Waiting { .. } => "The agent is waiting on you",
        }
    }

    /// The muted line under the headline: how many more questions wait, or what the linked pull
    /// request or issue is called.
    pub(crate) fn sub(&self) -> Option<String> {
        match self {
            Self::Question { more: 0, .. } | Self::Waiting { .. } => None,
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

fn linked_in(step: &str, board: Option<&LinkBoard>) -> Option<Linked> {
    let board = board?;
    numbers_in(step).into_iter().find_map(|number| {
        board.links.iter().find_map(|link| {
            let kind = link.kind();
            (matches!(kind, Kind::Pr | Kind::Issue) && link.number() == Some(number)).then(|| {
                Linked { kind, number, title: link.title.trim().to_owned(), url: link.url.clone() }
            })
        })
    })
}

/// The cards of the Waiting on you block: the question first, then one per step only the owner can
/// do. Nothing when nothing waits.
pub(crate) fn asks(asked: Option<&Asked>, you: &[String], board: Option<&LinkBoard>) -> Vec<Ask> {
    let question = asked.map(|asked| Ask::Question { text: asked.text.clone(), more: asked.more });
    let steps = you.iter().map(|step| step.trim()).filter(|step| !step.is_empty()).map(|step| {
        match linked_in(step, board) {
            Some(link) => Ask::Linked { step: step.to_owned(), link },
            None => Ask::Waiting { step: step.to_owned() },
        }
    });
    question.into_iter().chain(steps).collect()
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
