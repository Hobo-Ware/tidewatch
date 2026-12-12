//! The one way a choice reaches the agent (pure): every question the owner can answer, whether
//! Claude's menu, a held `ask_user` call or a Needs you line of the progress report, carries a
//! `Route`, and `deliver` turns an answer into what is sent along that route. A Claude menu or
//! permission prompt whose `PermissionRequest` hook is held answers through it (`HeldPermission`);
//! the keys are the fallback.

use serde_json::Value;
use tidewatch_core::permission_answer::{
    Always, DENIED_TEXT, Decision, PermissionReply, QUESTION_TOOL, whole_argument,
};
use tidewatch_core::question::{self, Question, Reply, answer_line, late_answer_text};

use crate::reader_keys::{self, Answer};
use crate::reader_rows::Origin;

/// The button that closes a choice so the owner can answer in their own words, and what the
/// summary card says when they sent none on the card.
pub(crate) const CHAT_LABEL: &str = "Let's chat about this";

/// How an answer to a choice gets to the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// Claude Code's own question menu: key presses, or Esc and a message.
    ClaudeMenu,
    /// Tidewatch's `ask_user` call, held open until the answer comes back as its result.
    HeldCall,
    /// A question of the progress report: the answer is a typed chat message.
    Chat,
}

impl Route {
    pub(crate) fn of(origin: &Origin) -> Self {
        match origin {
            Origin::Claude => Self::ClaudeMenu,
            Origin::Tidewatch(_) => Self::HeldCall,
        }
    }
}

/// What goes to the agent for one answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// Key presses into Claude's menu, one chunk each.
    Keys(Vec<Vec<u8>>),
    /// Nothing goes to the agent: the card just closes.
    Nothing,
    /// Esc to close Claude's menu, then this message.
    EscThen(String),
    /// The held call takes `reply`; `fallback` is typed instead when the call already ended.
    Held { reply: Reply, fallback: String },
    /// This message, typed as the owner's.
    Typed(String),
}

/// What `reply` becomes on `route`. `skip_text` is what a skip tells an agent that has no channel.
pub(crate) fn deliver(
    route: Route,
    questions: &[Question],
    reply: Reply,
    skip_text: &str,
) -> Delivery {
    match (route, reply) {
        (Route::ClaudeMenu, Reply::Answered(given)) => {
            match reader_keys::claude_question_keys(questions, &given) {
                Some(keys) => Delivery::Keys(keys),
                None => Delivery::EscThen(late_answer_text(questions, &given)),
            }
        }
        (Route::ClaudeMenu, Reply::Skipped) => Delivery::EscThen(skip_text.to_owned()),
        (Route::ClaudeMenu, Reply::Chat(text)) if text.trim().is_empty() => {
            Delivery::Keys(vec![reader_keys::CLAUDE_MENU_ESCAPE.to_vec()])
        }
        (Route::ClaudeMenu, Reply::Chat(text)) => Delivery::EscThen(text),
        (Route::HeldCall, Reply::Answered(given)) => {
            let fallback = late_answer_text(questions, &given);
            Delivery::Held { reply: Reply::Answered(given), fallback }
        }
        (Route::HeldCall, Reply::Skipped) => {
            Delivery::Held { reply: Reply::Skipped, fallback: skip_text.to_owned() }
        }
        (Route::HeldCall, Reply::Chat(text)) if text.trim().is_empty() => Delivery::Held {
            reply: Reply::Chat(question::CHAT_INSTEAD_TEXT.to_owned()),
            fallback: String::new(),
        },
        (Route::HeldCall, Reply::Chat(text)) => {
            Delivery::Held { fallback: text.clone(), reply: Reply::Chat(text) }
        }
        (Route::Chat, Reply::Chat(text)) if text.trim().is_empty() => Delivery::Nothing,
        (Route::Chat, reply) => Delivery::Typed(typed_message(questions, reply, skip_text)),
    }
}

/// The message typed to the agent for `reply` to the report's question: the answer as the owner
/// would write it, the skip text, or the chat message.
pub(crate) fn typed_message(questions: &[Question], reply: Reply, skip_text: &str) -> String {
    match reply {
        Reply::Answered(given) => questions
            .iter()
            .zip(&given)
            .map(|(question, given)| answer_line(question, given))
            .collect::<Vec<_>>()
            .join("\n"),
        Reply::Skipped => skip_text.to_owned(),
        Reply::Chat(text) => text,
    }
}

/// Claude's `PermissionRequest` hook for one tool call, held by the listener until the card answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeldPermission {
    /// The tool call's key, which its start and end hooks carry too.
    pub(crate) key: String,
    /// The questions, when the call is `AskUserQuestion`.
    questions: Option<Vec<Question>>,
    tool: String,
    argument: String,
    always: Option<Always>,
    reply: PermissionReply,
}

impl HeldPermission {
    pub(crate) fn new(
        key: String,
        (tool, input): (&str, &Value),
        always: Option<Always>,
        reply: PermissionReply,
    ) -> Self {
        let questions =
            if tool == QUESTION_TOOL { question::from_claude_input(input) } else { None };
        let argument = whole_argument(tool, input);
        Self { key, questions, tool: tool.to_owned(), argument, always, reply }
    }

    /// The tool and all of what it would do. None for a question, which has its own card.
    pub(crate) fn call(&self) -> Option<(&str, &str)> {
        (!self.is_question()).then_some((self.tool.as_str(), self.argument.as_str()))
    }

    /// What Claude offers to stop asking about, while its hook still takes an answer.
    pub(crate) fn always(&self) -> Option<&Always> {
        self.always.as_ref().filter(|_| !self.is_question() && !self.reply.has_ended())
    }

    /// What `answer` on the permission card tells the held hook. Deny ends the turn, as Esc does.
    /// None for Always when Claude offered no rule.
    pub(crate) fn decision(&self, answer: Answer) -> Option<Decision> {
        match answer {
            Answer::Allow => Some(Decision::Allow),
            Answer::Always => self.always().map(Always::decision),
            Answer::Deny => {
                Some(Decision::Deny { message: DENIED_TEXT.to_owned(), interrupt: true })
            }
        }
    }

    /// Whether this is the request of the menu that asks `questions`.
    pub(crate) fn asks(&self, questions: &[Question]) -> bool {
        self.questions.as_ref().is_some_and(|held| {
            held.len() == questions.len()
                && held.iter().zip(questions).all(|(held, asked)| held.text == asked.text)
        })
    }

    pub(crate) fn is_question(&self) -> bool {
        self.questions.is_some()
    }

    /// Whether the held request took the decision; false once Claude stopped waiting.
    pub(crate) fn send(&self, decision: Decision) -> bool {
        self.reply.send(decision)
    }
}

/// What `reply` to a Claude menu tells its held hook. A skip and a chat deny the call with the
/// skip text or the owner's own words, so the agent reads them instead of an answer.
pub(crate) fn hook_decision(reply: Reply, skip_text: &str) -> Decision {
    let deny = |message: String| Decision::Deny { message, interrupt: false };
    match reply {
        Reply::Answered(given) => Decision::Answer(given),
        Reply::Skipped => deny(skip_text.to_owned()),
        Reply::Chat(text) if text.trim().is_empty() => deny(question::CHAT_INSTEAD_TEXT.to_owned()),
        Reply::Chat(text) => deny(text),
    }
}

/// The pairs the summary card shows for a chat: every question with the owner's words, or the
/// chat label when they sent none on the card.
pub(crate) fn chat_pairs(questions: &[Question], text: &str) -> Vec<(String, String)> {
    let said = if text.trim().is_empty() { CHAT_LABEL } else { text.trim() };
    questions.iter().map(|question| (question.text.clone(), said.to_owned())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::question::{Given, QuestionOption, Select};

    fn asked() -> Vec<Question> {
        vec![Question {
            text: "Where?".into(),
            header: None,
            decision: None,
            select: Select::Single,
            options: ["Stage", "Run"].map(QuestionOption::new).to_vec(),
        }]
    }

    fn run() -> Vec<Given> {
        vec![Given { picked: vec![1], other: None }]
    }

    #[test]
    fn an_answer_goes_along_its_route() {
        let late = late_answer_text(&asked(), &run());
        let cases = [
            (Route::ClaudeMenu, Delivery::Keys(vec![b"2".to_vec()])),
            (Route::HeldCall, Delivery::Held { reply: Reply::Answered(run()), fallback: late }),
            (Route::Chat, Delivery::Typed("Run".into())),
        ];
        for (route, want) in cases {
            assert_eq!(deliver(route, &asked(), Reply::Answered(run()), "skip"), want, "{route:?}");
        }
    }

    #[test]
    fn a_menu_that_cannot_take_keys_is_closed_and_the_answer_typed() {
        let multi = vec![Question { select: Select::Multi, ..asked().remove(0) }];
        let typed = vec![Given { picked: vec![0], other: Some("Somewhere".into()) }];
        let want = Delivery::EscThen(late_answer_text(&multi, &typed));
        assert_eq!(deliver(Route::ClaudeMenu, &multi, Reply::Answered(typed), "skip"), want);
    }

    #[test]
    fn a_skip_goes_along_its_route() {
        let cases = [
            (Route::ClaudeMenu, Delivery::EscThen("skip".into())),
            (Route::HeldCall, Delivery::Held { reply: Reply::Skipped, fallback: "skip".into() }),
            (Route::Chat, Delivery::Typed("skip".into())),
        ];
        for (route, want) in cases {
            assert_eq!(deliver(route, &asked(), Reply::Skipped, "skip"), want, "{route:?}");
        }
    }

    #[test]
    fn the_owners_own_words_go_along_every_route_exactly_as_typed() {
        let text = "We'll just test live.".to_owned();
        let cases = [
            (Route::ClaudeMenu, Delivery::EscThen(text.clone())),
            (
                Route::HeldCall,
                Delivery::Held { reply: Reply::Chat(text.clone()), fallback: text.clone() },
            ),
            (Route::Chat, Delivery::Typed(text.clone())),
        ];
        for (route, want) in cases {
            assert_eq!(deliver(route, &asked(), Reply::Chat(text.clone()), "skip"), want);
        }
    }

    #[test]
    fn a_chat_with_no_words_sends_no_words_for_the_owner() {
        let cases = [
            (Route::ClaudeMenu, Delivery::Keys(vec![b"\x1b".to_vec()])),
            (
                Route::HeldCall,
                Delivery::Held {
                    reply: Reply::Chat(question::CHAT_INSTEAD_TEXT.to_owned()),
                    fallback: String::new(),
                },
            ),
            (Route::Chat, Delivery::Nothing),
        ];
        for (route, want) in cases {
            for empty in ["", "   "] {
                assert_eq!(deliver(route, &asked(), Reply::Chat(empty.into()), "skip"), want);
            }
        }
    }

    #[test]
    fn a_reply_to_a_held_claude_menu_becomes_its_hook_decision() {
        let deny = |message: &str| Decision::Deny { message: message.into(), interrupt: false };
        let cases = [
            (Reply::Answered(run()), Decision::Answer(run())),
            (Reply::Skipped, deny("skip")),
            (Reply::Chat("We'll just test live.".into()), deny("We'll just test live.")),
            (Reply::Chat("  ".into()), deny(question::CHAT_INSTEAD_TEXT)),
        ];
        for (reply, want) in cases {
            assert_eq!(hook_decision(reply.clone(), "skip"), want, "{reply:?}");
        }
    }

    #[test]
    fn the_cards_answers_tell_the_held_hook_and_always_needs_an_offered_rule() {
        let offered = Always::from_payload(&serde_json::json!({"permission_suggestions": [
            {"type": "addRules", "behavior": "allow", "destination": "session",
             "rules": [{"toolName": "Bash", "ruleContent": "ls *"}]}
        ]}));
        let input = serde_json::json!({"command": "ls -la"});
        let rule = offered.clone().unwrap().decision();
        for (always, want) in [(offered, Some(rule)), (None, None)] {
            let (sender, _receiver) = std::sync::mpsc::channel();
            let reply = PermissionReply::new(sender);
            let held = HeldPermission::new("k".into(), ("Bash", &input), always, reply);
            assert_eq!(held.call(), Some(("Bash", "ls -la")));
            assert_eq!(held.decision(Answer::Allow), Some(Decision::Allow));
            assert_eq!(held.decision(Answer::Always), want);
            assert_eq!(
                held.decision(Answer::Deny),
                Some(Decision::Deny { message: DENIED_TEXT.into(), interrupt: true })
            );
        }
    }

    #[test]
    fn a_held_request_belongs_to_the_menu_with_the_same_questions() {
        let (sender, _receiver) = std::sync::mpsc::channel();
        let input = serde_json::json!({"questions": [{"question": "Where?",
            "options": [{"label": "Stage"}, {"label": "Run"}]}]});
        let held = HeldPermission::new(
            "k".into(),
            (QUESTION_TOOL, &input),
            None,
            PermissionReply::new(sender),
        );
        assert!(held.is_question() && held.asks(&asked()));
        let other = vec![Question { text: "When?".into(), ..asked().remove(0) }];
        assert!(!held.asks(&other));
        let (sender, _receiver) = std::sync::mpsc::channel();
        let bash =
            HeldPermission::new("k".into(), ("Bash", &input), None, PermissionReply::new(sender));
        assert!(!bash.is_question() && !bash.asks(&asked()));
    }

    #[test]
    fn a_chat_shows_the_owners_words_as_the_answer_or_the_label_when_there_were_none() {
        assert_eq!(chat_pairs(&asked(), ""), [("Where?".to_owned(), CHAT_LABEL.to_owned())]);
        assert_eq!(
            chat_pairs(&asked(), " Not yet "),
            [("Where?".to_owned(), "Not yet".to_owned())]
        );
    }
}
