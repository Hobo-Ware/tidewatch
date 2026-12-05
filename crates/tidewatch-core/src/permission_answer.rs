//! The answer to Claude Code's `PermissionRequest` hook, held by the listener until the owner decides
//! on the card. Pure. Contract read in the 2.1.337 binary: `{}` leaves Claude's own dialog (shown
//! beside the hook) to decide; `AskUserQuestion` takes an allow only with `updatedInput.answers` keyed
//! by question text, several picks joined with ", " and a label holding ", " or `"` JSON-quoted.

use serde_json::{Map, Value, json};

use crate::question::{Given, Held};

/// Claude Code's question tool, whose permission request carries the questions.
pub const QUESTION_TOOL: &str = "AskUserQuestion";
/// What Claude is told when the owner denies a tool call on the card.
pub const DENIED_TEXT: &str = "The user denied this tool call.";

/// What the owner decided on a held permission request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// The answers of an `AskUserQuestion` call, one per question in the order it asked them.
    Answer(Vec<Given>),
    /// `interrupt` ends the agent's turn, as Esc in Claude's dialog does.
    Deny {
        message: String,
        interrupt: bool,
    },
}

/// A permission request held open until the owner decides.
pub type PermissionReply = Held<Decision>;

/// The hook's answer for `decision` on a call whose input is `tool_input`.
#[must_use]
pub fn decision_json(tool_input: &Value, decision: &Decision) -> String {
    let decision = match decision {
        Decision::Allow => json!({ "behavior": "allow" }),
        Decision::Answer(given) => {
            let mut input = tool_input.as_object().cloned().unwrap_or_default();
            input.insert("answers".into(), Value::Object(answers(tool_input, given)));
            json!({ "behavior": "allow", "updatedInput": input })
        }
        Decision::Deny { message, interrupt } => {
            json!({ "behavior": "deny", "message": message, "interrupt": interrupt })
        }
    };
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
        .to_string()
}

/// The questions as `question::from_claude_input` keeps them, with their raw text and labels, so
/// a `Given` index points at the label Claude knows.
fn raw_questions(tool_input: &Value) -> Vec<(&str, Vec<&str>)> {
    let shown = |text: &str| !text.trim().is_empty();
    tool_input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let text = item["question"].as_str().filter(|text| shown(text))?;
            let labels: Vec<&str> = item["options"]
                .as_array()?
                .iter()
                .filter_map(|option| option["label"].as_str().filter(|label| shown(label)))
                .collect();
            (!labels.is_empty()).then_some((text, labels))
        })
        .collect()
}

fn answers(tool_input: &Value, given: &[Given]) -> Map<String, Value> {
    raw_questions(tool_input)
        .into_iter()
        .zip(given)
        .filter_map(|((text, labels), given)| {
            let mut parts: Vec<&str> =
                given.picked.iter().filter_map(|index| labels.get(*index).copied()).collect();
            if let Some(other) = given.other.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
                parts.push(other);
            }
            (!parts.is_empty()).then(|| (text.to_owned(), Value::String(joined(&parts))))
        })
        .collect()
}

fn joined(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| {
            if part.contains(", ") || part.contains('"') {
                Value::String((*part).to_owned()).to_string()
            } else {
                (*part).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({
            "questions": [
                {"question": "Where should it run?", "header": "Target", "multiSelect": false,
                 "options": [{"label": "Staging (Recommended)", "description": "safe"}, {"label": "Live"}]},
                {"question": "Which checks?", "multiSelect": true,
                 "options": [{"label": "Unit"}, {"label": "Lint, fmt"}, {"label": "Say \"hi\""}]}
            ],
            "metadata": {"source": "test"}
        })
    }

    fn decision_of(json: &str) -> Value {
        let reply: Value = serde_json::from_str(json).unwrap();
        assert_eq!(reply["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        reply["hookSpecificOutput"]["decision"].clone()
    }

    fn given(picked: &[usize], other: Option<&str>) -> Given {
        Given { picked: picked.to_vec(), other: other.map(str::to_owned) }
    }

    #[test]
    fn each_decision_becomes_the_hook_answer_claude_reads() {
        let deny = |message: &str, interrupt| Decision::Deny { message: message.into(), interrupt };
        let cases = [
            (Decision::Allow, json!({"behavior": "allow"})),
            (
                deny(DENIED_TEXT, true),
                json!({"behavior": "deny", "message": DENIED_TEXT, "interrupt": true}),
            ),
            (
                deny("We'll just test live.", false),
                json!({"behavior": "deny", "message": "We'll just test live.", "interrupt": false}),
            ),
        ];
        for (decision, want) in cases {
            assert_eq!(decision_of(&decision_json(&json!({"command": "ls"}), &decision)), want);
        }
    }

    #[test]
    fn answers_are_merged_into_the_question_input_keyed_by_question_text() {
        let cases = [
            (
                vec![given(&[1], None), given(&[0], None)],
                json!({"Where should it run?": "Live", "Which checks?": "Unit"}),
            ),
            (
                vec![given(&[0], None), given(&[0, 1, 2], None)],
                json!({"Where should it run?": "Staging (Recommended)", "Which checks?": "Unit, \"Lint, fmt\", \"Say \\\"hi\\\"\""}),
            ),
            (
                vec![given(&[], Some(" Only on Friday ")), given(&[0], Some("docs"))],
                json!({"Where should it run?": "Only on Friday", "Which checks?": "Unit, docs"}),
            ),
            (vec![given(&[], None), given(&[9], None)], json!({})),
        ];
        for (answers, want) in cases {
            let decision = decision_of(&decision_json(&input(), &Decision::Answer(answers)));
            assert_eq!(decision["behavior"], "allow");
            let updated = &decision["updatedInput"];
            assert_eq!(updated["answers"], want);
            assert_eq!(updated["questions"], input()["questions"], "the questions stay as asked");
            assert_eq!(updated["metadata"], input()["metadata"]);
        }
    }

    #[test]
    fn a_question_that_cannot_be_shown_takes_no_answer_slot() {
        let input = json!({"questions": [
            {"question": "  ", "options": [{"label": "A"}]},
            {"question": "Kept?", "options": [{"label": ""}, {"label": "Yes"}]}
        ]});
        let decision =
            decision_of(&decision_json(&input, &Decision::Answer(vec![given(&[0], None)])));
        assert_eq!(decision["updatedInput"]["answers"], json!({"Kept?": "Yes"}));
    }
}
