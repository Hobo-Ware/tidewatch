//! The one button at the right of the chat header: what the owner can do next about the work in
//! the tab, or that it was just asked. The pull request card and the delivery state fill it.

use crate::pr_card_model::CardAction;

/// What a click on the button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Ask the agent to open a pull request.
    AskForPr,
    /// What the newest pull request card in the chat offers.
    Card(CardAction),
    /// Open the pull request's page.
    Page(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Button { label: String, tip: String, step: Step },
    Said { text: String, tip: String },
}

impl Next {
    pub(crate) fn button(label: &str, tip: String, step: Step) -> Self {
        Self::Button { label: label.to_owned(), tip, step }
    }
}

/// The header's few words for a card's button. `None` for one that only belongs on the card.
pub(crate) fn short(verb: &str, action: &CardAction) -> Option<&'static str> {
    Some(match (action, verb) {
        (CardAction::Cleanup, _) => "Clean up",
        (CardAction::PushFix(_), _) => "Ask to push",
        (CardAction::Ask(_), "fix") => "Ask to fix checks",
        (CardAction::Ask(_), "address") => "Ask to fix review",
        (CardAction::Ask(_), "resolve") => "Ask to fix conflicts",
        (CardAction::Ask(_), _) => "Ask to answer",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_moves_the_work_on_gets_a_place_in_the_header() {
        let cases = [
            (CardAction::Ask(1), "fix", Some("Ask to fix checks")),
            (CardAction::Ask(1), "address", Some("Ask to fix review")),
            (CardAction::Ask(1), "resolve", Some("Ask to fix conflicts")),
            (CardAction::Ask(1), "answer", Some("Ask to answer")),
            (CardAction::PushFix(1), "push", Some("Ask to push")),
            (CardAction::Cleanup, "branch", Some("Clean up")),
            (CardAction::KeepIt(1), "it", None),
            (CardAction::CloseTab, "up", None),
        ];
        for (action, verb, want) in cases {
            assert_eq!(short(verb, &action), want, "{action:?}");
        }
    }
}
