//! The answer to Claude Code's `PermissionRequest` hook, held by the listener until the owner decides
//! on the card. Pure. Contract read in the 2.1.337 binary: `{}` leaves Claude's own dialog (shown
//! beside the hook) to decide; `AskUserQuestion` takes an allow only with `updatedInput.answers` keyed
//! by question text, several picks joined with ", " and a label holding ", " or `"` JSON-quoted.
//! Checked live on 2.1.346: the payload's `permission_suggestions` sent back as `updatedPermissions`
//! saves the rule (`localSettings` is the main checkout's `.claude/settings.local.json`, also from a
//! linked worktree) and the same command is not asked again; a plain allow is asked again.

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
    /// Allow, and save the rules Claude suggested.
    AllowAlways(Vec<Value>),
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

/// How far a rule Claude suggests reaches, from the narrowest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Session,
    /// This project, for the owner only.
    Project,
    /// This project's settings file that is checked in.
    Shared,
    Everywhere,
}

impl Scope {
    fn of(destination: &str) -> Option<Self> {
        match destination {
            "session" => Some(Self::Session),
            "localSettings" => Some(Self::Project),
            "projectSettings" => Some(Self::Shared),
            "userSettings" => Some(Self::Everywhere),
            _ => None,
        }
    }

    fn button_words(self) -> &'static str {
        match self {
            Self::Session => "Always in this session",
            Self::Project => "Always",
            Self::Shared => "Always, for everyone in this repo",
            Self::Everywhere => "Always, in every project",
        }
    }

    fn reach(self) -> &'static str {
        match self {
            Self::Session => "Until this session ends.",
            Self::Project => "Saved for this project, in all its worktrees.",
            Self::Shared => {
                "Saved in this project's shared settings, for everyone who uses the repo."
            }
            Self::Everywhere => "Saved in your Claude settings, for every project.",
        }
    }
}

const ACCEPT_EDITS: &str = "acceptEdits";
const ACCEPT_EDITS_WORDS: &str = "file edits";

/// What Claude offers to stop asking about: its own `permission_suggestions`, sent back unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Always {
    scope: Scope,
    covers: Vec<String>,
    edits_mode: bool,
    updates: Vec<Value>,
}

impl Always {
    /// `None` when Claude suggested nothing, or when one part cannot be named to the owner.
    #[must_use]
    pub fn from_payload(payload: &Value) -> Option<Self> {
        let updates = payload["permission_suggestions"].as_array()?.clone();
        let parts: Vec<(Scope, Vec<String>)> =
            updates.iter().map(suggestion).collect::<Option<_>>()?;
        let scope = parts.iter().map(|(scope, _)| *scope).max()?;
        let covers = parts.into_iter().flat_map(|(_, covers)| covers).collect();
        let edits_mode = updates.iter().any(|update| update["type"] == "setMode");
        Some(Self { scope, covers, edits_mode, updates })
    }

    #[must_use]
    pub fn covers(&self) -> &[String] {
        &self.covers
    }

    #[must_use]
    pub fn label(&self) -> String {
        format!("{}: {}", self.scope.button_words(), self.covers.join(", "))
    }

    /// The label when the rules are listed over the button.
    #[must_use]
    pub fn short_label(&self) -> String {
        let rules = match self.covers.len() {
            1 => "the rule above".to_owned(),
            count => format!("the {count} rules above"),
        };
        format!("{}: {rules}", self.scope.button_words())
    }

    #[must_use]
    pub fn tooltip(&self) -> String {
        let mode = if self.edits_mode {
            "\nThis is Claude's accept edits mode. It also runs simple file commands such as mkdir and mv."
        } else {
            ""
        };
        format!(
            "Claude will not ask again for:\n{}\n{}{mode}",
            self.covers.join("\n"),
            self.scope.reach()
        )
    }

    #[must_use]
    pub fn decision(&self) -> Decision {
        Decision::AllowAlways(self.updates.clone())
    }
}

fn suggestion(update: &Value) -> Option<(Scope, Vec<String>)> {
    let scope = Scope::of(update["destination"].as_str()?)?;
    let covers: Vec<String> = match update["type"].as_str()? {
        "addRules" if update["behavior"] == "allow" => {
            update["rules"].as_array()?.iter().map(rule_words).collect::<Option<_>>()?
        }
        "setMode" if update["mode"] == ACCEPT_EDITS => vec![ACCEPT_EDITS_WORDS.to_owned()],
        "addDirectories" => update["directories"]
            .as_array()?
            .iter()
            .map(|folder| Some(format!("the folder {}", folder.as_str()?)))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    (!covers.is_empty()).then_some((scope, covers))
}

fn rule_words(rule: &Value) -> Option<String> {
    let tool = rule["toolName"].as_str()?;
    Some(match (tool, rule["ruleContent"].as_str()) {
        ("Bash", Some(content)) => content.to_owned(),
        ("Bash", None) => "every command".to_owned(),
        (_, Some(content)) => format!("{tool}({content})"),
        (_, None) => tool.to_owned(),
    })
}

/// All of what `tool` would do, uncut: the command, the file or the address of the tools Claude
/// ships, and every argument on its own line for any other tool.
#[must_use]
pub fn whole_argument(tool: &str, input: &Value) -> String {
    let main = match tool {
        "Bash" | "PowerShell" => "command",
        "Edit" | "MultiEdit" | "Write" | "Read" => "file_path",
        "NotebookEdit" => "notebook_path",
        "WebFetch" => "url",
        "WebSearch" => "query",
        _ => "",
    };
    if let Some(text) = input[main].as_str().filter(|text| !text.trim().is_empty()) {
        return text.trim_end().to_owned();
    }
    let words = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    input
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{name}: {}", words(value)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The hook's answer for `decision` on a call whose input is `tool_input`.
#[must_use]
pub fn decision_json(tool_input: &Value, decision: &Decision) -> String {
    let decision = match decision {
        Decision::Allow => json!({ "behavior": "allow" }),
        Decision::AllowAlways(updates) => {
            json!({ "behavior": "allow", "updatedPermissions": updates })
        }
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

    fn live_requests() -> Vec<Value> {
        include_str!("../tests/fixtures/claude_permission_requests.jsonl")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn always_names_the_rules_of_real_requests_and_sends_them_back_unchanged() {
        let want = [
            "Always: mkdir -p spike_dir, touch spike_dir/a.txt",
            "Always: npm install *",
            "Always in this session: file edits",
            "Always in this session: file edits",
            "Always: WebFetch(domain:example.com)",
            "Always in this session: file edits, the folder /work/out",
        ];
        let requests = live_requests();
        assert_eq!(requests.len(), want.len());
        for (request, want) in requests.iter().zip(want) {
            let always = Always::from_payload(request).unwrap();
            assert_eq!(always.label(), want);
            let sent = decision_of(&decision_json(&request["tool_input"], &always.decision()));
            let same = &request["permission_suggestions"];
            assert_eq!(sent, json!({"behavior": "allow", "updatedPermissions": same}));
        }
    }

    #[test]
    fn a_rule_wider_than_the_project_says_so_on_the_button_and_one_that_cannot_be_named_is_not_offered()
     {
        let rule = |tool: &str, content: Option<&str>, destination: &str| {
            let rule = match content {
                Some(content) => json!({"toolName": tool, "ruleContent": content}),
                None => json!({"toolName": tool}),
            };
            json!({"type": "addRules", "behavior": "allow", "destination": destination, "rules": [rule]})
        };
        let mode = |mode: &str| json!({"type": "setMode", "mode": mode, "destination": "session"});
        let cases = [
            (
                vec![rule("Bash", Some("ls *"), "userSettings")],
                Some("Always, in every project: ls *"),
            ),
            (
                vec![rule("Bash", Some("ls *"), "projectSettings")],
                Some("Always, for everyone in this repo: ls *"),
            ),
            (vec![rule("Bash", None, "localSettings")], Some("Always: every command")),
            (
                vec![rule("mcp__docs__search", None, "localSettings")],
                Some("Always: mcp__docs__search"),
            ),
            (
                vec![mode("acceptEdits"), rule("Bash", Some("ls *"), "userSettings")],
                Some("Always, in every project: file edits, ls *"),
            ),
            (vec![], None),
            (vec![mode("bypassPermissions")], None),
            (vec![rule("Bash", Some("ls *"), "elsewhere")], None),
            (vec![rule("Bash", Some("ls *"), "localSettings"), mode("other")], None),
            (
                vec![json!({"type": "addRules", "behavior": "deny", "destination": "session",
                "rules": [{"toolName": "Bash"}]})],
                None,
            ),
        ];
        for (suggestions, want) in cases {
            let payload = json!({"permission_suggestions": suggestions});
            let label = Always::from_payload(&payload).map(|always| always.label());
            assert_eq!(label.as_deref(), want, "{payload}");
        }
        assert_eq!(Always::from_payload(&json!({})), None);
    }

    #[test]
    fn the_tooltip_says_what_the_rule_covers_and_for_how_long() {
        let tips: Vec<String> = live_requests()
            .iter()
            .map(|request| Always::from_payload(request).unwrap().tooltip())
            .collect();
        assert!(tips[0].contains("mkdir -p spike_dir\ntouch spike_dir/a.txt\n"), "{}", tips[0]);
        assert!(tips[0].ends_with("Saved for this project, in all its worktrees."), "{}", tips[0]);
        assert!(tips[2].contains("Until this session ends.") && tips[2].contains("mkdir"));
    }

    #[test]
    fn the_whole_argument_of_every_tool_is_kept() {
        let long = format!("echo {}\ngit push --force", "x".repeat(900));
        let cases = [
            ("Bash", json!({"command": long, "description": "d"}), long.clone()),
            ("Write", json!({"file_path": "/a/b.rs", "content": "x"}), "/a/b.rs".to_owned()),
            (
                "WebFetch",
                json!({"url": "https://a.b/c", "prompt": "p"}),
                "https://a.b/c".to_owned(),
            ),
            (
                "mcp__db__run",
                json!({"query": "select 1", "limit": 5}),
                "limit: 5\nquery: select 1".to_owned(),
            ),
            ("Bash", Value::Null, String::new()),
        ];
        for (tool, input, want) in cases {
            let shown = whole_argument(tool, &input);
            let sorted = |text: &str| {
                let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
                lines.sort();
                lines
            };
            assert_eq!(sorted(&shown), sorted(&want), "{tool}");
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
