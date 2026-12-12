//! Answer and move on: once the owner answers a card, the app tells the chat who waits next and
//! what that agent asks, and opens that agent on a click. Who waits is read fresh on each frame.

use std::time::Duration;

use super::Tidewatch;
use super::chat_list::needs_you;
use crate::choice::HeldPermission;
use crate::move_on::{Click, MoveOn, Next};
use crate::pane::AgentTab;
use crate::reader_keys::Answer;
use crate::reader_view::Action;
use crate::tabs::Action as TabAction;
use tidewatch_core::question::Reply;
use tidewatch_core::text::clip;

/// How long "Nobody else is waiting" stays: it asks nothing, so it leaves by itself.
const ALL_CLEAR_SECS: f64 = 6.0;
const ASK_CHARS: usize = 160;

/// The card the owner just answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Answered {
    tab: u64,
    said: &'static str,
    at: f64,
}

fn said_by(reply: &Reply) -> Option<&'static str> {
    match reply {
        Reply::Answered(_) => Some("Answered"),
        Reply::Skipped => Some("Skipped"),
        Reply::Chat(_) => None,
    }
}

/// What the owner's click on an answer card says, in one word; `None` for every other action.
pub(super) fn said(action: &Action) -> Option<&'static str> {
    match action {
        Action::Answer(Answer::Allow) => Some("Allowed"),
        Action::Answer(Answer::Always) => Some("Always allowed"),
        Action::Answer(Answer::Deny) => Some("Denied"),
        Action::GoWithPicks => Some("Answered"),
        Action::Ask(_, reply) | Action::Ledger(reply) => said_by(reply),
        _ => None,
    }
}

fn permission_text(held: &HeldPermission) -> Option<String> {
    let (tool, argument) = held.call()?;
    let argument = argument.lines().next().unwrap_or_default().trim();
    Some(match (tool, argument.is_empty()) {
        ("Bash", false) => format!("Wants to run {argument}"),
        (_, false) => format!("Wants to use {tool}: {argument}"),
        (_, true) => format!("Wants to use {tool}"),
    })
}

fn permission_of(agent: &AgentTab) -> Option<String> {
    agent.reader.held_permission().and_then(permission_text)
}

impl Tidewatch {
    /// What the agent of `tab` waits for, in one line: its command, its question, or a reply.
    pub(super) fn ask_text(&self, tab: u64) -> String {
        let text = self
            .tabs
            .agent(tab)
            .and_then(permission_of)
            .or_else(|| self.open_tool_questions(tab).first().map(|asked| asked.text.clone()))
            .or_else(|| self.ask_of(tab).map(|ask| ask.entry.text));
        text.map_or_else(|| "Waits for your reply".to_owned(), |text| clip(&text, ASK_CHARS))
    }

    /// The chat of `tab` is on screen with an answer card over its reply box.
    pub(super) fn chat_shows_ask(&self, tab: u64) -> bool {
        self.chat_on_screen == Some(tab)
            && (self.tabs.agent(tab).and_then(permission_of).is_some()
                || !self.open_tool_questions(tab).is_empty()
                || self.ask_of(tab).is_some())
    }

    pub(super) fn note_answered(&mut self, tab: u64, said: &'static str, now: f64) {
        self.answered = Some(Answered { tab, said, at: now });
    }

    pub(super) fn forget_answered(&mut self, tab: u64) {
        self.answered = self.answered.filter(|answered| answered.tab != tab);
    }

    /// The line for the chat of `tab` after an answer there. A window with one agent has nobody to
    /// move on to, so it says nothing.
    pub(super) fn move_on_line(
        &mut self,
        tab: u64,
        ctx: &egui::Context,
        now: f64,
    ) -> Option<MoveOn> {
        let answered = self.answered.filter(|answered| answered.tab == tab)?;
        let items = self.tabs.items();
        if items.iter().filter(|item| item.pane.agent.is_some()).count() < 2 {
            return None;
        }
        let start = self.tabs.index_of(tab)?;
        let waiting: Vec<usize> = (1..items.len())
            .map(|step| (start + step) % items.len())
            .filter(|&index| needs_you(&items[index].pane))
            .collect();
        let Some(&first) = waiting.first() else {
            let left = ALL_CLEAR_SECS - (now - answered.at);
            if left <= 0.0 {
                self.answered = None;
                return None;
            }
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return Some(MoveOn { said: answered.said, next: None, more: 0 });
        };
        let next = &items[first];
        Some(MoveOn {
            said: answered.said,
            next: Some(Next {
                tab: next.id,
                name: next.title.clone(),
                ask: self.ask_text(next.id),
            }),
            more: waiting.len() - 1,
        })
    }

    pub(super) fn move_on(&mut self, click: Click, ctx: &egui::Context) {
        self.answered = None;
        if let Click::Go(tab) = click
            && let Some(index) = self.tabs.index_of(tab)
        {
            self.open_reply_box_of(tab);
            self.dispatch(TabAction::Select(index), ctx);
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_on_a_card_offers_the_next_agent() {
        let cases = [
            (Action::Answer(Answer::Allow), Some("Allowed")),
            (Action::Answer(Answer::Always), Some("Always allowed")),
            (Action::Answer(Answer::Deny), Some("Denied")),
            (Action::Ledger(Reply::Skipped), Some("Skipped")),
            (Action::GoWithPicks, Some("Answered")),
            (Action::Ledger(Reply::Chat("why?".to_owned())), None),
            (Action::Reply("hello".to_owned()), None),
            (Action::Stop, None),
        ];
        for (action, want) in cases {
            assert_eq!(said(&action), want, "{action:?}");
        }
    }
}
