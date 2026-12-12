//! Agent transcripts for the Reader view (PLAN.md, D12): each CLI's own session file parsed into one
//! common [`Entry`] model, and a [`Tail`] that reads only what was appended since the last look.
//!
//! Formats (versions checked 2026-10-13, real samples under `tests/fixtures/`):
//! - Claude Code 2.1.296: `~/.claude/projects/<cwd>/<session>.jsonl`. One content block per line;
//!   `user`, `assistant` lines make entries, everything else (attachments, queue operations, request
//!   blobs, hook summaries, sidechains, meta messages) is skipped.
//! - Gemini CLI 0.46.0: `~/.gemini/tmp/<slug>/chats/session-*-<id8>.jsonl`. A message id can repeat
//!   with more fields (tool calls attached later); text and each tool call are emitted once.
//! - Copilot CLI 1.0.91: `~/.copilot/session-state/<id>/events.jsonl`, one event per line.
//! - Codex 0.162.1: `~/.codex/sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`, checked on a real
//!   interactive run (`codex_live.jsonl`). The model's tools arrive as `custom_tool_call` items
//!   (a code string in `input`) with a list of text parts as `output`; `function_call` items are
//!   still read, from a hand-written sample (`codex_function_call.jsonl`).
//!
//! Pasted pictures (Claude Code 2.1.311 only): a user record's `image` content blocks, kept on the
//! `User` entry in order (see `transcript_image`). The Gemini, Copilot and Codex fixtures hold no
//! picture, so those parsers keep none.
//!
//! Session titles (Claude Code only; the Gemini, Copilot and Codex fixtures hold no title record):
//! `{"type":"custom-title","customTitle":...}` is what `/rename` writes (checked on a real 2.1.310
//! run), `{"type":"ai-title","aiTitle":...}` the title Claude generates itself and `{"type":"summary",
//! "summary":...}` the one a compaction leaves. The last record of a kind wins, and the order they
//! are shown in is Claude's own: custom, generated, summary. Their shapes come from the 2.1.310
//! binary; no real generated title could be captured without a signed-in run.
//!
//! A malformed line is skipped, never a panic. [`Tail::poll`] reads the file and blocks on disk: call
//! it off the UI thread. The parsers are pure.

use std::collections::{HashMap, HashSet};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::question::{self, Question};
use crate::rfc3339;
use crate::token_usage::{Counter, Tally};
use crate::transcript_image::{self, Picture};
use crate::transcript_marks::{Marker, TurnMark};
use crate::user_markup::{self, Record};

const SUMMARY_MAX_CHARS: usize = 120;
const TOOL_RESULT_MAX_CHARS: usize = 4000;
const HEAD_BYTES: usize = 64;
const FOLLOW_CHECK_BYTES: u64 = 256;
const PARTIAL_MAX_BYTES: usize = 16 << 20;
const CLAUDE_ASK_TOOL: &str = "AskUserQuestion";
const COMPACTED_TEXT: &str = "Conversation compacted";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
    /// A slash command the user ran; `Entry::text` is `/name args`.
    Command,
    /// What a local command printed, tags removed.
    CommandOutput,
    /// Claude Code compacted the conversation here; `Entry::text` is the marker's words.
    Compacted,
    /// A message the user took back out of Claude Code's queue before the agent saw it.
    TakenBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolPhase {
    /// The agent asked for the tool; `Entry::text` is empty.
    Call,
    /// The tool answered; `Entry::text` is its output, shortened to a few thousand characters.
    Result { error: bool },
}

/// What a question tool's call or result carries, beyond the one-line summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskPart {
    /// The call: the questions asked.
    Asked(Vec<Question>),
    /// The result: each question with the answer the user gave.
    Answered(Vec<(String, String)>),
    /// The result: the user refused to answer.
    Declined,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCall {
    pub name: String,
    /// The telling argument on one line: the command, the file, the pattern.
    pub summary: String,
    /// Pairs a result with its call, when the CLI gives ids.
    pub id: Option<String>,
    pub phase: ToolPhase,
    /// Set for Claude Code's `AskUserQuestion` call and its result.
    pub ask: Option<AskPart>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub role: Role,
    /// Markdown for `User` and `Assistant`; plain text for the rest.
    pub text: String,
    pub tool: Option<ToolCall>,
    /// Unix milliseconds.
    pub ts: Option<i64>,
    /// The pictures the user pasted into a `User` entry, in order (Claude Code only).
    pub images: Vec<Picture>,
    /// An `Assistant` text of the message Claude Code marked `stop_reason: end_turn`, the one
    /// that closed the turn; always false for the other CLIs.
    pub end_turn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Claude,
    Gemini,
    Copilot,
    Codex,
}

impl Source {
    /// The source for an agent id of the agent table (`claude`, `gemini`, `copilot`, `codex`). A
    /// custom agent has no transcript reader.
    #[must_use]
    pub fn from_agent_id(id: &str) -> Option<Self> {
        match id {
            "claude" => Some(Self::Claude),
            "gemini" => Some(Self::Gemini),
            "copilot" => Some(Self::Copilot),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }
}

/// Turns the lines of one transcript, in order, into entries. It remembers what it needs across
/// lines (tool names for results, what Gemini already showed), so one `Parser` serves one file.
#[derive(Debug)]
pub struct Parser {
    source: Source,
    tools: HashMap<String, (String, String)>,
    emitted: HashSet<String>,
    titles: SessionTitles,
    marker: Marker,
    usage: Counter,
    seen: usize,
    keep_sidechain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SessionTitles {
    custom: Option<String>,
    generated: Option<String>,
    summary: Option<String>,
}

impl SessionTitles {
    fn take(&mut self, line: &Value) {
        let (slot, key) = match line["type"].as_str() {
            Some("custom-title") => (&mut self.custom, "customTitle"),
            Some("ai-title") => (&mut self.generated, "aiTitle"),
            Some("summary") => (&mut self.summary, "summary"),
            _ => return,
        };
        *slot = line[key].as_str().map(one_line).filter(|title| !title.is_empty());
    }

    fn best(&self) -> Option<&str> {
        [&self.custom, &self.generated, &self.summary]
            .into_iter()
            .flatten()
            .next()
            .map(String::as_str)
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Parser {
    #[must_use]
    pub fn new(source: Source) -> Self {
        Self {
            source,
            tools: HashMap::new(),
            emitted: HashSet::new(),
            titles: SessionTitles::default(),
            marker: Marker::default(),
            usage: Counter::default(),
            seen: 0,
            keep_sidechain: false,
        }
    }

    /// A parser for a sub-agent's own file, whose every line is a sidechain line of the session
    /// that started it: the main transcript's parser drops those.
    #[must_use]
    pub fn subagent() -> Self {
        Self { keep_sidechain: true, ..Self::new(Source::Claude) }
    }

    fn fresh(&self) -> Self {
        Self { keep_sidechain: self.keep_sidechain, ..Self::new(self.source) }
    }

    /// The turn boundaries the lines fed since the last call held, each placed by the number of
    /// entries the parser had emitted before it.
    pub fn take_marks(&mut self) -> Vec<TurnMark> {
        self.marker.take()
    }

    /// How many entries the parser has emitted so far.
    #[must_use]
    pub fn entries_seen(&self) -> usize {
        self.seen
    }

    /// The name the CLI gave the session, as of the lines fed so far.
    #[must_use]
    pub fn session_title(&self) -> Option<&str> {
        self.titles.best()
    }

    /// The name the owner gave the session with `/rename`, as of the lines fed so far; never the
    /// title Claude generated.
    #[must_use]
    pub fn custom_title(&self) -> Option<&str> {
        self.titles.custom.as_deref()
    }

    /// The tokens the lines fed so far spent.
    #[must_use]
    pub fn tokens(&self) -> Tally {
        self.usage.tally()
    }

    /// Changes whenever the tokens do; cheaper to compare than the tally.
    #[must_use]
    pub fn token_stamp(&self) -> (u32, u32) {
        self.usage.stamp()
    }

    /// The entries one line adds. A line that is not a JSON object, or that holds nothing worth
    /// showing, adds none.
    pub fn feed_line(&mut self, line: &str) -> Vec<Entry> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        if !value.is_object() {
            return Vec::new();
        }
        if self.source == Source::Claude {
            self.titles.take(&value);
        }
        let entries = match self.source {
            Source::Claude => self.claude(&value),
            Source::Gemini => self.gemini(&value),
            Source::Copilot => self.copilot(&value),
            Source::Codex => self.codex(&value),
        };
        let ts = timestamp(&value["timestamp"]);
        for said in entries.iter().filter(|entry| entry.role == Role::User) {
            self.usage.user(&said.text, said.ts);
        }
        self.usage.line(self.source, &value);
        self.marker.line(self.source, &value, &entries, ts, self.seen);
        self.seen += entries.len();
        entries
    }

    fn remember(&mut self, id: &str, name: &str, summary: &str) {
        self.tools.insert(id.to_owned(), (name.to_owned(), summary.to_owned()));
    }

    fn recall(&self, id: &str) -> (String, String) {
        self.tools.get(id).cloned().unwrap_or_else(|| ("tool".to_owned(), String::new()))
    }

    fn first_time(&mut self, key: String) -> bool {
        self.emitted.insert(key)
    }

    fn claude(&mut self, line: &Value) -> Vec<Entry> {
        let sidechain = line["isSidechain"].as_bool() == Some(true) && !self.keep_sidechain;
        if sidechain || line["isMeta"].as_bool() == Some(true) {
            return Vec::new();
        }
        let ts = timestamp(&line["timestamp"]);
        let content = &line["message"]["content"];
        match line["type"].as_str() {
            Some("user") if line["isCompactSummary"].as_bool() == Some(true) => {
                entry(Role::Compacted, Some(COMPACTED_TEXT), ts).into_iter().collect()
            }
            Some("user") => {
                let mut entries = Vec::new();
                for block in blocks(content) {
                    match block["type"].as_str() {
                        Some("text") => {
                            entries.extend(claude_user_text(block["text"].as_str(), ts));
                        }
                        Some("tool_result") => {
                            let id = block["tool_use_id"].as_str().unwrap_or_default();
                            let error = block["is_error"].as_bool() == Some(true);
                            let (name, summary) = self.recall(id);
                            let text = result_text(&block["content"]);
                            let asked = name == CLAUDE_ASK_TOOL;
                            let mut result = tool_result(name, summary, Some(id), &text, error, ts);
                            if asked {
                                set_ask(&mut result, claude_ask_result(line, &text, error));
                            }
                            entries.push(result);
                        }
                        _ => {}
                    }
                }
                if let Some(text) = content.as_str() {
                    entries.extend(claude_user_text(Some(text), ts));
                }
                let images = transcript_image::of_record(line, content);
                if let Some(said) = entries.iter_mut().find(|entry| entry.role == Role::User) {
                    said.images = images;
                }
                entries
            }
            Some("assistant") => {
                let api_error = line["isApiErrorMessage"].as_bool() == Some(true);
                let end_turn = line["message"]["stop_reason"].as_str() == Some("end_turn");
                let mut entries = Vec::new();
                for block in blocks(content) {
                    match block["type"].as_str() {
                        Some("text") if api_error => {
                            entries.extend(entry(Role::System, block["text"].as_str(), ts));
                        }
                        Some("text") => {
                            let said = entry(Role::Assistant, block["text"].as_str(), ts);
                            entries.extend(said.map(|said| Entry { end_turn, ..said }));
                        }
                        Some("tool_use") => {
                            let id = block["id"].as_str().unwrap_or_default();
                            let name = block["name"].as_str().unwrap_or("tool");
                            let summary = summary_of(&block["input"]);
                            self.remember(id, name, &summary);
                            let mut call = tool_call(name, summary, Some(id), ts);
                            if name == CLAUDE_ASK_TOOL
                                && let Some(questions) =
                                    question::from_claude_input(&block["input"])
                            {
                                set_ask(&mut call, AskPart::Asked(questions));
                            }
                            entries.push(call);
                        }
                        _ => {}
                    }
                }
                entries
            }
            Some("attachment") => claude_queued_prompt(&line["attachment"], ts),
            Some("queue-operation") if line["operation"].as_str() == Some("popAll") => {
                entry(Role::TakenBack, line["content"].as_str(), ts).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn gemini(&mut self, line: &Value) -> Vec<Entry> {
        let Some(id) = line["id"].as_str() else {
            return Vec::new();
        };
        let ts = timestamp(&line["timestamp"]);
        match line["type"].as_str() {
            Some("user") => {
                if !self.first_time(format!("{id}:text")) {
                    return Vec::new();
                }
                let text = gemini_user_text(&line["content"]);
                entry(Role::User, Some(&text), ts)
                    .filter(|e| !gemini_injected(&e.text))
                    .into_iter()
                    .collect()
            }
            Some("gemini") => {
                let mut entries = Vec::new();
                let text = line["content"].as_str();
                if text.is_some_and(|t| !t.trim().is_empty())
                    && self.first_time(format!("{id}:text"))
                {
                    entries.extend(entry(Role::Assistant, text, ts));
                }
                for call in line["toolCalls"].as_array().into_iter().flatten() {
                    entries.extend(self.gemini_tool_call(call, ts));
                }
                entries
            }
            Some("error" | "warning") => {
                if self.first_time(format!("{id}:text")) {
                    entry(Role::System, line["content"].as_str(), ts).into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn gemini_tool_call(&mut self, call: &Value, ts: Option<i64>) -> Vec<Entry> {
        let Some(id) = call["id"].as_str() else {
            return Vec::new();
        };
        let name = call["name"].as_str().unwrap_or("tool");
        let summary = summary_of(&call["args"]);
        let mut entries = Vec::new();
        if self.first_time(format!("{id}:call")) {
            self.remember(id, name, &summary);
            entries.push(tool_call(name, summary.clone(), Some(id), ts));
        }
        let status = call["status"].as_str().unwrap_or_default();
        let finished =
            !call["result"].is_null() || matches!(status, "success" | "error" | "cancelled");
        if finished && self.first_time(format!("{id}:result")) {
            let response = &call["result"][0]["functionResponse"]["response"];
            let text = response["output"]
                .as_str()
                .or_else(|| response["error"].as_str())
                .or_else(|| call["resultDisplay"].as_str())
                .unwrap_or_default();
            let ts = timestamp(&call["timestamp"]).or(ts);
            entries.push(tool_result(
                name.to_owned(),
                summary,
                Some(id),
                text,
                status != "success",
                ts,
            ));
        }
        entries
    }

    fn copilot(&mut self, line: &Value) -> Vec<Entry> {
        let ts = timestamp(&line["timestamp"]);
        let data = &line["data"];
        match line["type"].as_str() {
            Some("user.message") => {
                entry(Role::User, data["content"].as_str(), ts).into_iter().collect()
            }
            Some("assistant.message") => {
                entry(Role::Assistant, data["content"].as_str(), ts).into_iter().collect()
            }
            Some("tool.execution_start") => {
                let id = data["toolCallId"].as_str().unwrap_or_default();
                let name = data["toolName"].as_str().unwrap_or("tool");
                let summary = summary_of(&data["arguments"]);
                self.remember(id, name, &summary);
                if name == "report_intent" {
                    return Vec::new();
                }
                vec![tool_call(name, summary, Some(id), ts)]
            }
            Some("tool.execution_complete") => {
                let id = data["toolCallId"].as_str().unwrap_or_default();
                let (name, summary) = self.recall(id);
                if name == "report_intent" {
                    return Vec::new();
                }
                let text = data["result"]["content"]
                    .as_str()
                    .or_else(|| data["error"]["message"].as_str())
                    .unwrap_or_default();
                let error = data["success"].as_bool() == Some(false);
                vec![tool_result(name, summary, Some(id), text, error, ts)]
            }
            Some("session.error") => {
                entry(Role::System, data["message"].as_str(), ts).into_iter().collect()
            }
            Some("abort") => {
                let reason = data["reason"].as_str().unwrap_or("abort");
                entry(Role::System, Some(&format!("Aborted ({reason})")), ts).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn codex(&mut self, line: &Value) -> Vec<Entry> {
        if line["type"].as_str() != Some("response_item") {
            return Vec::new();
        }
        let ts = timestamp(&line["timestamp"]);
        let item = &line["payload"];
        match item["type"].as_str() {
            Some("message") => {
                let text = blocks(&item["content"])
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                match item["role"].as_str() {
                    Some("user") if !codex_injected(&text) => {
                        entry(Role::User, Some(&text), ts).into_iter().collect()
                    }
                    Some("assistant") => {
                        entry(Role::Assistant, Some(&text), ts).into_iter().collect()
                    }
                    _ => Vec::new(),
                }
            }
            Some("function_call" | "custom_tool_call" | "local_shell_call") => {
                let id = item["call_id"].as_str().unwrap_or_default();
                let name = item["name"].as_str().unwrap_or("shell");
                let args = item["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .unwrap_or_else(|| {
                        if item["action"].is_object() {
                            item["action"].clone()
                        } else {
                            item["input"].clone()
                        }
                    });
                let summary = summary_of(&args);
                self.remember(id, name, &summary);
                vec![tool_call(name, summary, Some(id), ts)]
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                let id = item["call_id"].as_str().unwrap_or_default();
                let (name, summary) = self.recall(id);
                let output = &item["output"];
                let error = output["success"].as_bool() == Some(false);
                let text = codex_output_text(output);
                vec![tool_result(name, summary, Some(id), &text, error, ts)]
            }
            _ => Vec::new(),
        }
    }
}

/// Every entry of a whole transcript. For a file that grows, use [`Tail`].
#[must_use]
pub fn parse_all(source: Source, text: &str) -> Vec<Entry> {
    let mut parser = Parser::new(source);
    text.lines().flat_map(|line| parser.feed_line(line)).collect()
}

/// Every entry of a sub-agent's file (`agent-<id>.jsonl`), sidechain lines included.
#[must_use]
pub fn parse_subagent(text: &str) -> Vec<Entry> {
    let mut parser = Parser::subagent();
    text.lines().flat_map(|line| parser.feed_line(line)).collect()
}

fn blocks(content: &Value) -> impl Iterator<Item = &Value> {
    content.as_array().into_iter().flatten()
}

fn timestamp(value: &Value) -> Option<i64> {
    value.as_str().and_then(rfc3339::unix_millis)
}

fn entry(role: Role, text: Option<&str>, ts: Option<i64>) -> Option<Entry> {
    let text = text?.trim();
    (!text.is_empty()).then(|| Entry {
        role,
        text: text.to_owned(),
        tool: None,
        ts,
        images: Vec::new(),
        end_turn: false,
    })
}

fn tool_call(name: &str, summary: String, id: Option<&str>, ts: Option<i64>) -> Entry {
    Entry {
        role: Role::Tool,
        text: String::new(),
        tool: Some(ToolCall {
            name: name.to_owned(),
            summary,
            id: id.map(str::to_owned),
            phase: ToolPhase::Call,
            ask: None,
        }),
        ts,
        images: Vec::new(),
        end_turn: false,
    }
}

fn tool_result(
    name: String,
    summary: String,
    id: Option<&str>,
    text: &str,
    error: bool,
    ts: Option<i64>,
) -> Entry {
    Entry {
        role: Role::Tool,
        text: clip(text.trim(), TOOL_RESULT_MAX_CHARS),
        tool: Some(ToolCall {
            name,
            summary,
            id: id.map(str::to_owned),
            phase: ToolPhase::Result { error },
            ask: None,
        }),
        ts,
        images: Vec::new(),
        end_turn: false,
    }
}

fn set_ask(entry: &mut Entry, part: AskPart) {
    if let Some(call) = entry.tool.as_mut() {
        call.ask = Some(part);
    }
}

fn claude_ask_result(line: &Value, text: &str, error: bool) -> AskPart {
    if error {
        AskPart::Declined
    } else {
        AskPart::Answered(question::claude_answers(&line["toolUseResult"], text))
    }
}

fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => {
            format!("{}\n... ({} more characters)", &text[..end], text[end..].chars().count())
        }
        None => text.to_owned(),
    }
}

fn result_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    blocks(content)
        .map(|b| match b["type"].as_str() {
            Some("text") => b["text"].as_str().unwrap_or_default().to_owned(),
            Some(other) => format!("[{other}]"),
            None => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A message the user sent while the agent was working: Claude Code files it as a `queued_command`
/// attachment, not as a user line. Only a typed prompt counts, not a queued task notification.
fn claude_queued_prompt(attachment: &Value, ts: Option<i64>) -> Vec<Entry> {
    let typed = attachment["type"].as_str() == Some("queued_command")
        && attachment["commandMode"].as_str() == Some("prompt")
        && attachment["origin"]["kind"].as_str() == Some("human");
    if !typed {
        return Vec::new();
    }
    let prompt = &attachment["prompt"];
    if let Some(text) = prompt.as_str() {
        return claude_user_text(Some(text), ts).into_iter().collect();
    }
    let mut entries: Vec<Entry> = blocks(prompt)
        .filter(|block| block["type"].as_str() == Some("text"))
        .filter_map(|block| claude_user_text(block["text"].as_str(), ts))
        .collect();
    if let Some(said) = entries.iter_mut().find(|entry| entry.role == Role::User) {
        said.images = transcript_image::of_record(&Value::Null, prompt);
    }
    entries
}

fn claude_user_text(text: Option<&str>, ts: Option<i64>) -> Option<Entry> {
    let trimmed = text?.trim();
    match user_markup::classify(trimmed) {
        Record::Hidden => None,
        Record::Command(line) => entry(Role::Command, Some(&line), ts),
        Record::Output(output) => entry(Role::CommandOutput, Some(&output), ts),
        Record::Background(note) => entry(Role::CommandOutput, Some(&note), ts),
        Record::Compacted => entry(Role::Compacted, Some(COMPACTED_TEXT), ts),
        Record::Text(_) if trimmed.starts_with("[Request interrupted") => {
            entry(Role::System, Some(trimmed), ts)
        }
        Record::Text(body) => entry(Role::User, Some(&body), ts),
    }
}

fn gemini_user_text(content: &Value) -> String {
    match content.as_str() {
        Some(text) => text.to_owned(),
        None => blocks(content).filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
    }
}

/// Gemini writes its own workspace summary as a user message; it is not something the user typed.
fn gemini_injected(text: &str) -> bool {
    text.starts_with("<session_context>") || text.starts_with("- **Workspace Directories:**")
}

fn codex_output_text(output: &Value) -> String {
    match output {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect(),
        other => other["content"].as_str().unwrap_or_default().to_owned(),
    }
}

fn codex_injected(text: &str) -> bool {
    let text = text.trim_start();
    [
        "<environment_context>",
        "<user_instructions>",
        "# AGENTS.md instructions",
        "<user_shell_command>",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}

/// The argument that says what a tool call does, on one line.
fn summary_of(args: &Value) -> String {
    const KEYS: [&str; 11] = [
        "command",
        "cmd",
        "file_path",
        "path",
        "dir_path",
        "pattern",
        "query",
        "url",
        "description",
        "prompt",
        "name",
    ];
    let named = KEYS.iter().find_map(|key| match &args[*key] {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(parts) => {
            let words: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
            (!words.is_empty()).then(|| words.join(" "))
        }
        _ => None,
    });
    let text = named.or_else(|| args.as_str().map(str::to_owned));
    let line = text.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SUMMARY_MAX_CHARS) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
}

/// Reads a transcript file that grows, and returns only what is new on each [`poll`](Tail::poll).
///
/// It keeps a byte offset. A last line the writer has not finished is held back until its newline
/// arrives (or until it is a complete JSON object). When the file was replaced or cut short, the
/// tail starts again from the top of the new content.
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    parser: Parser,
    offset: u64,
    partial: Vec<u8>,
    head: Vec<u8>,
    identity: (u64, u64),
    base: usize,
}

impl Tail {
    #[must_use]
    pub fn new(source: Source, path: impl Into<PathBuf>) -> Self {
        Self::with(Parser::new(source), path.into())
    }

    /// A tail over a sub-agent's file, kept with its sidechain lines (see [`Parser::subagent`]).
    #[must_use]
    pub fn subagent(path: impl Into<PathBuf>) -> Self {
        Self::with(Parser::subagent(), path.into())
    }

    fn with(parser: Parser, path: PathBuf) -> Self {
        Self {
            path,
            parser,
            offset: 0,
            partial: Vec::new(),
            head: Vec::new(),
            identity: (0, 0),
            base: 0,
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The name the CLI gave the session, as of the last poll.
    #[must_use]
    pub fn session_title(&self) -> Option<&str> {
        self.parser.session_title()
    }

    /// The name the owner gave the session with `/rename`, as of the last poll.
    #[must_use]
    pub fn custom_title(&self) -> Option<&str> {
        self.parser.custom_title()
    }

    /// Entries added since the last poll. A missing or unreadable file adds none and is tried again
    /// next time. Blocks on disk.
    pub fn poll(&mut self) -> Vec<Entry> {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return Vec::new();
        };
        let Ok(meta) = file.metadata() else {
            return Vec::new();
        };
        let identity = file_identity(&meta);
        if self.offset > 0
            && (meta.len() < self.offset
                || identity != self.identity
                || !head_matches(&mut file, &self.head))
        {
            self.restart();
        }
        self.identity = identity;
        let mut fresh = Vec::new();
        if file.seek(SeekFrom::Start(self.offset)).is_err() || file.read_to_end(&mut fresh).is_err()
        {
            return Vec::new();
        }
        self.offset += fresh.len() as u64;
        let head_len = HEAD_BYTES.min(self.offset as usize);
        if self.head.len() < head_len {
            self.head = read_prefix(&mut file, head_len);
        }
        self.base = self.parser.entries_seen();
        self.take_lines(fresh)
    }

    /// The tokens spent by the lines read so far.
    #[must_use]
    pub fn tokens(&self) -> Tally {
        self.parser.tokens()
    }

    /// Changes whenever the tokens do; cheaper to compare than the tally.
    #[must_use]
    pub fn token_stamp(&self) -> (u32, u32) {
        self.parser.token_stamp()
    }

    /// [`poll`](Self::poll) with the turn boundaries of the same lines, each placed by how many of
    /// the returned entries come before it.
    pub fn poll_marked(&mut self) -> (Vec<Entry>, Vec<TurnMark>) {
        let entries = self.poll();
        let base = self.base;
        let marks = self
            .parser
            .take_marks()
            .into_iter()
            .map(|mark| TurnMark {
                before: mark.before.saturating_sub(base).min(entries.len()),
                ..mark
            })
            .collect();
        (entries, marks)
    }

    /// Moves to `path`, a copy that goes on from what was read: false, and nothing moved, when it does not.
    pub fn follow(&mut self, path: impl Into<PathBuf>) -> bool {
        let path = path.into();
        let Ok(mut next) = std::fs::File::open(&path) else { return false };
        let Ok(meta) = next.metadata() else { return false };
        let from = self.offset.saturating_sub(FOLLOW_CHECK_BYTES);
        let before = std::fs::File::open(&self.path)
            .ok()
            .and_then(|mut old| read_span(&mut old, from, self.offset));
        let same_start = meta.len() >= self.offset
            && head_matches(&mut next, &self.head)
            && before.is_none_or(|span| Some(span) == read_span(&mut next, from, self.offset));
        if same_start {
            self.identity = file_identity(&meta);
            self.path = path;
        }
        same_start
    }

    fn restart(&mut self) {
        self.parser = self.parser.fresh();
        self.offset = 0;
        self.partial.clear();
        self.head.clear();
    }

    fn take_lines(&mut self, fresh: Vec<u8>) -> Vec<Entry> {
        let mut data = std::mem::take(&mut self.partial);
        data.extend(fresh);
        let mut entries = Vec::new();
        let mut rest: &[u8] = &data;
        while let Some(end) = rest.iter().position(|b| *b == b'\n') {
            entries.extend(self.parse_bytes(&rest[..end]));
            rest = &rest[end + 1..];
        }
        if is_complete_object(rest) {
            entries.extend(self.parse_bytes(rest));
        } else if rest.len() <= PARTIAL_MAX_BYTES {
            self.partial = rest.to_vec();
        }
        entries
    }

    fn parse_bytes(&mut self, line: &[u8]) -> Vec<Entry> {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Vec::new();
        }
        self.parser.feed_line(&String::from_utf8_lossy(line))
    }
}

fn is_complete_object(bytes: &[u8]) -> bool {
    bytes.first() == Some(&b'{')
        && serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v.is_object())
}

fn read_prefix(file: &mut std::fs::File, len: usize) -> Vec<u8> {
    let mut buf = vec![0; len];
    if file.seek(SeekFrom::Start(0)).is_err() || file.read_exact(&mut buf).is_err() {
        return Vec::new();
    }
    buf
}

fn read_span(file: &mut std::fs::File, from: u64, to: u64) -> Option<Vec<u8>> {
    let mut buf = vec![0; usize::try_from(to - from).ok()?];
    file.seek(SeekFrom::Start(from)).ok()?;
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn head_matches(file: &mut std::fs::File, head: &[u8]) -> bool {
    head.is_empty() || read_prefix(file, head.len()) == head
}

#[cfg(unix)]
fn file_identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt as _;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn file_identity(_: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const CLAUDE: &str = include_str!("../tests/fixtures/claude.jsonl");
    const GEMINI: &str = include_str!("../tests/fixtures/gemini.jsonl");
    const COPILOT: &str = include_str!("../tests/fixtures/copilot.jsonl");
    const CODEX_FUNCTION_CALL: &str = include_str!("../tests/fixtures/codex_function_call.jsonl");
    const CODEX_LIVE: &str = include_str!("../tests/fixtures/codex_live.jsonl");
    const CLAUDE_ASK: &str = include_str!("../tests/fixtures/claude_ask_user_question.jsonl");
    const CLAUDE_TITLES: &str = include_str!("../tests/fixtures/claude_titles.jsonl");
    const CLAUDE_IMAGES: &str = include_str!("../tests/fixtures/claude_images.jsonl");

    const SUBAGENT_RUNNING: &str = include_str!("../tests/fixtures/subagent_running.jsonl");
    const SUBAGENT_FINISHED: &str = include_str!("../tests/fixtures/subagent_finished.jsonl");

    type ToolShape = (String, String, ToolPhase);
    type Shaped = (Role, String, Option<ToolShape>);

    fn shape(entries: &[Entry]) -> Vec<Shaped> {
        entries
            .iter()
            .map(|e| {
                let tool = e.tool.as_ref().map(|t| (t.name.clone(), t.summary.clone(), t.phase));
                (e.role, e.text.clone(), tool)
            })
            .collect()
    }

    fn call(name: &str, summary: &str) -> ToolShape {
        (name.into(), summary.into(), ToolPhase::Call)
    }

    fn result(name: &str, summary: &str, error: bool) -> ToolShape {
        (name.into(), summary.into(), ToolPhase::Result { error })
    }

    #[test]
    fn claude_fixture_gives_prompt_tool_call_result_and_answer() {
        let entries = parse_all(Source::Claude, CLAUDE);
        assert_eq!(
            shape(&entries),
            [
                (
                    Role::User,
                    "Run the shell command 'cat notes.txt' then reply with one word.".into(),
                    None
                ),
                (Role::Tool, String::new(), Some(call("Bash", "cat notes.txt"))),
                (Role::Tool, "hello".into(), Some(result("Bash", "cat notes.txt", false))),
                (Role::Assistant, "hello".into(), None),
            ]
        );
        assert_eq!(entries[0].ts, Some(1_791_846_235_696));
        assert_eq!(
            entries[1].tool.as_ref().and_then(|t| t.id.as_deref()),
            Some("toolu_01CJPLN1Vrsb8mQ2XYzmCoXm")
        );
    }

    #[test]
    fn the_main_transcript_parser_still_drops_every_sidechain_line() {
        assert_eq!(parse_all(Source::Claude, SUBAGENT_RUNNING), []);
        assert_eq!(parse_all(Source::Claude, SUBAGENT_FINISHED), []);
    }

    #[test]
    fn a_subagent_file_keeps_its_prompt_texts_and_tool_calls_with_their_results() {
        let entries = parse_subagent(SUBAGENT_FINISHED);
        let shaped = shape(&entries);
        assert_eq!(
            shaped[..3],
            [
                (Role::User, "Read the hover toolbar code and fold the fix.".into(), None),
                (
                    Role::Tool,
                    String::new(),
                    Some(call("Read", "/Users/dev/.claude/ledgers/tidewatch/acts-brief.md"))
                ),
                (
                    Role::Tool,
                    "ok".into(),
                    Some(result(
                        "Read",
                        "/Users/dev/.claude/ledgers/tidewatch/acts-brief.md",
                        false
                    ))
                ),
            ]
        );
        let last = shaped.last().unwrap();
        assert_eq!(last.0, Role::Assistant);
        assert!(last.1.starts_with("The hovered toolbar no longer covers"), "{last:?}");
        let calls = entries
            .iter()
            .filter(|entry| entry.tool.as_ref().is_some_and(|tool| tool.phase == ToolPhase::Call))
            .count();
        assert_eq!(calls, 5);
    }

    #[test]
    fn a_subagent_tail_reads_sidechain_lines_and_keeps_doing_so_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agent-a1.jsonl");
        let line = |text: &str| {
            format!(
                "{{\"isSidechain\":true,\"type\":\"user\",\"message\":{{\"content\":\"{text}\"}}}}\n"
            )
        };
        write_file(&file, &(line("one") + &line("two")));
        let mut tail = Tail::subagent(&file);
        assert_eq!(texts(&tail.poll()), ["one", "two"]);
        write_file(&file, &line("three"));
        assert_eq!(texts(&tail.poll()), ["three"]);
    }

    fn asks(entries: &[Entry]) -> Vec<(ToolPhase, Option<AskPart>)> {
        entries
            .iter()
            .filter_map(|e| e.tool.as_ref())
            .filter(|t| t.name == "AskUserQuestion")
            .map(|t| (t.phase, t.ask.clone()))
            .collect()
    }

    #[test]
    fn claude_question_calls_carry_their_questions_and_results_their_answers() {
        let entries = parse_all(Source::Claude, CLAUDE_ASK);
        let asked = asks(&entries);
        assert_eq!(asked.len(), 7);
        let Some(AskPart::Asked(first)) = &asked[0].1 else { panic!("{:?}", asked[0]) };
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].text, "Which color?");
        assert_eq!(first[0].options[0].shown(), "Red");
        assert!(first[0].options[0].recommended());
        assert_eq!(first[1].select, question::Select::Multi);
        assert_eq!(asked[0].0, ToolPhase::Call);
        assert_eq!(
            asked[1],
            (
                ToolPhase::Result { error: false },
                Some(AskPart::Answered(vec![
                    ("Which color?".into(), "Green".into()),
                    ("Which toppings?".into(), "Salt, Sugar".into()),
                ]))
            )
        );
        assert_eq!(
            asked[3].1,
            Some(AskPart::Answered(vec![("Which mode?".into(), "turbo mode".into())]))
        );
        assert_eq!(asked[5], (ToolPhase::Result { error: true }, Some(AskPart::Declined)));
    }

    #[test]
    fn a_claude_question_without_a_result_yet_is_a_call_with_no_result() {
        let entries = parse_all(Source::Claude, CLAUDE_ASK);
        let last = entries.last().and_then(|e| e.tool.as_ref()).unwrap();
        assert_eq!(last.phase, ToolPhase::Call);
        assert_eq!(last.id.as_deref(), Some("toolu_ask4"));
        assert!(matches!(&last.ask, Some(AskPart::Asked(q)) if q[0].text == "Which season?"));
    }

    #[test]
    fn other_tools_and_unreadable_question_calls_carry_no_question() {
        let entries = parse_all(Source::Claude, CLAUDE);
        assert!(entries.iter().filter_map(|e| e.tool.as_ref()).all(|t| t.ask.is_none()));
        let broken = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{"questions":[]}}]}}"#;
        let entries = Parser::new(Source::Claude).feed_line(broken);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].tool.as_ref().unwrap().ask, None);
    }

    #[test]
    fn geminis_own_workspace_summary_is_not_a_user_turn() {
        let line = r#"{"id":"u1","timestamp":"2026-10-12T23:04:25.176Z","type":"user","content":[{"text":"- **Workspace Directories:**\n  - /work"}]}"#;
        assert_eq!(Parser::new(Source::Gemini).feed_line(line), Vec::new());
    }

    #[test]
    fn gemini_fixture_gives_prompt_tool_call_result_and_answer_once_each() {
        let entries = parse_all(Source::Gemini, GEMINI);
        assert_eq!(
            shape(&entries),
            [
                (
                    Role::User,
                    "Read the file notes.txt and reply with only its content.".into(),
                    None
                ),
                (Role::Tool, String::new(), Some(call("read_file", "notes.txt"))),
                (Role::Tool, "hello".into(), Some(result("read_file", "notes.txt", false))),
                (Role::Assistant, "hello".into(), None),
            ]
        );
    }

    #[test]
    fn copilot_fixture_gives_prompt_tool_call_result_and_answer() {
        let entries = parse_all(Source::Copilot, COPILOT);
        assert_eq!(
            shape(&entries),
            [
                (
                    Role::User,
                    "Run the shell command 'cat notes.txt' then reply with one word.".into(),
                    None
                ),
                (Role::Tool, String::new(), Some(call("bash", "cat notes.txt"))),
                (
                    Role::Tool,
                    "hello\n<shellId: 0 completed with exit code 0>".into(),
                    Some(result("bash", "cat notes.txt", false))
                ),
                (Role::Assistant, "Hello".into(), None),
            ]
        );
    }

    #[test]
    fn only_a_claude_text_whose_message_ended_the_turn_is_marked_end_turn() {
        let lines = [
            r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"text","text":"Checking."},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
            r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"All done."}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"No reason yet."}]}}"#,
        ];
        let mut parser = Parser::new(Source::Claude);
        let marked: Vec<(Role, String, bool)> = lines
            .iter()
            .flat_map(|line| parser.feed_line(line))
            .map(|entry| (entry.role, entry.text, entry.end_turn))
            .collect();
        assert_eq!(
            marked,
            [
                (Role::Assistant, "Checking.".to_owned(), false),
                (Role::Tool, String::new(), false),
                (Role::Assistant, "All done.".to_owned(), true),
                (Role::Assistant, "No reason yet.".to_owned(), false),
            ]
        );
        let fixture = parse_all(Source::Claude, CLAUDE);
        assert!(fixture.last().is_some_and(|entry| entry.text == "hello" && entry.end_turn));
        for (source, text) in [
            (Source::Codex, CODEX_LIVE),
            (Source::Codex, CODEX_FUNCTION_CALL),
            (Source::Gemini, GEMINI),
            (Source::Copilot, COPILOT),
        ] {
            assert!(parse_all(source, text).iter().all(|entry| !entry.end_turn), "{source:?}");
        }
    }

    #[test]
    fn codex_sample_gives_prompt_tool_call_result_and_answer() {
        let entries = parse_all(Source::Codex, CODEX_FUNCTION_CALL);
        assert_eq!(
            shape(&entries),
            [
                (Role::User, "Run cat notes.txt then reply with one word.".into(), None),
                (Role::Tool, String::new(), Some(call("shell", "bash -lc cat notes.txt"))),
                (
                    Role::Tool,
                    "{\"output\":\"hello\\n\",\"metadata\":{\"exit_code\":0}}".into(),
                    Some(result("shell", "bash -lc cat notes.txt", false))
                ),
                (Role::Assistant, "hello".into(), None),
            ]
        );
    }

    #[test]
    fn codex_live_rollout_gives_prompts_code_tool_calls_and_answers() {
        let entries = parse_all(Source::Codex, CODEX_LIVE);
        let roles: Vec<Role> = entries.iter().map(|e| e.role).collect();
        assert_eq!(
            roles,
            [
                Role::User,
                Role::Assistant,
                Role::Tool,
                Role::Tool,
                Role::Tool,
                Role::Tool,
                Role::Assistant,
                Role::User,
                Role::Assistant,
            ]
        );
        let shaped = shape(&entries);
        let stage_done =
            "const r = await tools.mcp__tidewatch__stage_done({summary:\"done\"}); text(r);";
        assert_eq!(shaped[4].2, Some(call("exec", stage_done)));
        assert_eq!(shaped[5].2, Some(result("exec", stage_done, false)));
        assert_eq!(
            shaped[5].1,
            "Script completed\nWall time 0.0 seconds\nOutput:\n{\"content\":[{\"type\":\"text\",\"text\":\"Recorded. Tidewatch has your summary.\"}],\"isError\":false}"
        );
        assert!(shaped[3].1.contains("\nhi\n"));
        assert_eq!(shaped[8].1, "kiwi");
        assert!(entries.iter().all(|e| e.ts.is_some()));
    }

    #[test]
    fn agent_ids_map_to_sources() {
        assert_eq!(Source::from_agent_id("claude"), Some(Source::Claude));
        assert_eq!(Source::from_agent_id("copilot"), Some(Source::Copilot));
        assert_eq!(Source::from_agent_id("my-agent"), None);
    }

    #[test]
    fn claude_interactive_shapes() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Fix the bug"}]},"timestamp":"2026-10-13T10:00:00Z"}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Stop hook feedback: x"}}"#,
            r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"sub agent prompt"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<local-command-caveat>Caveat: x</local-command-caveat>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
            r#"{"type":"assistant","isApiErrorMessage":true,"message":{"role":"assistant","content":[{"type":"text","text":"API Error: overloaded"}]}}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/work/a.rs"}},{"type":"text","text":"Reading."}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":[{"type":"text","text":"no such file"},{"type":"image"}]}]}}"#,
        ];
        let mut parser = Parser::new(Source::Claude);
        let entries: Vec<Entry> = lines.iter().flat_map(|l| parser.feed_line(l)).collect();
        assert_eq!(
            shape(&entries),
            [
                (Role::User, "Fix the bug".into(), None),
                (Role::Command, "/clear".into(), None),
                (Role::System, "[Request interrupted by user]".into(), None),
                (Role::System, "API Error: overloaded".into(), None),
                (Role::Tool, String::new(), Some(call("Read", "/work/a.rs"))),
                (Role::Assistant, "Reading.".into(), None),
                (
                    Role::Tool,
                    "no such file\n[image]".into(),
                    Some(result("Read", "/work/a.rs", true))
                ),
            ]
        );
    }

    #[test]
    fn claude_internal_records_become_commands_output_or_nothing() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/rate-limit-options</command-name>\n<command-message>rate-limit-options</command-message>\n<command-args></command-args>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Claude Code will continue automatically at 3pm</local-command-stdout>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout></local-command-stdout>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<pasted_content id=\"e482\">\n1. one\n2. two\n</pasted_content id=\"e482\">"},{"type":"text","text":"[Image #1]"}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":"why does <command-name> show up here?"}}"#,
            r#"{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<summary>Monitor event: \"pull\"</summary>\n<event>33% 104/314</event>\n</task-notification>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"why does <task-notification> show up here?"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<bash-input> pscale branch list db</bash-input>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<bash-stdout>\u001b[1mmain\u001b[22m</bash-stdout><bash-stderr></bash-stderr>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<bash-stdout></bash-stdout><bash-stderr></bash-stderr>"}}"#,
        ];
        let mut parser = Parser::new(Source::Claude);
        let entries: Vec<Entry> = lines.iter().flat_map(|l| parser.feed_line(l)).collect();
        assert_eq!(
            shape(&entries),
            [
                (Role::Command, "/rate-limit-options".into(), None),
                (
                    Role::CommandOutput,
                    "Claude Code will continue automatically at 3pm".into(),
                    None
                ),
                (Role::User, "1. one\n2. two".into(), None),
                (Role::User, "[Image #1]".into(), None),
                (Role::User, "why does <command-name> show up here?".into(), None),
                (
                    Role::CommandOutput,
                    "Background task - Monitor event: \"pull\"\n33% 104/314".into(),
                    None
                ),
                (Role::User, "why does <task-notification> show up here?".into(), None),
                (Role::Command, "! pscale branch list db".into(), None),
                (Role::CommandOutput, "main".into(), None),
            ]
        );
    }

    #[test]
    fn claude_queued_prompts_become_user_messages() {
        let cases = [
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"also add a test","commandMode":"prompt","origin":{"kind":"human"}},"timestamp":"2026-10-13T10:00:05Z"}"#,
                vec![(Role::User, "also add a test")],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":[{"type":"text","text":"see [Image #1]"},{"type":"image","source":{}},{"type":"text","text":"and then ship it"}],"commandMode":"prompt","origin":{"kind":"human"}}}"#,
                vec![(Role::User, "see [Image #1]"), (Role::User, "and then ship it")],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"/rate-limit-options","commandMode":"prompt","origin":{"kind":"human"}}}"#,
                vec![(Role::User, "/rate-limit-options")],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification>done</task-notification>","commandMode":"task-notification","origin":{"kind":"task-notification"}}}"#,
                vec![],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"from a hook","commandMode":"prompt","origin":{"kind":"system"}}}"#,
                vec![],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"no origin","commandMode":"prompt"}}"#,
                vec![],
            ),
            (
                r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"  ","commandMode":"prompt","origin":{"kind":"human"}}}"#,
                vec![],
            ),
            (r#"{"type":"attachment","attachment":{"type":"hook_success"}}"#, vec![]),
            (
                r#"{"type":"queue-operation","operation":"popAll","timestamp":"2026-12-12T21:03:07Z","content":"message B"}"#,
                vec![(Role::TakenBack, "message B")],
            ),
            (r#"{"type":"queue-operation","operation":"enqueue","content":"message B"}"#, vec![]),
            (r#"{"type":"queue-operation","operation":"remove","content":"message B"}"#, vec![]),
        ];
        for (line, want) in &cases {
            let entries = Parser::new(Source::Claude).feed_line(line);
            let got: Vec<(Role, &str)> =
                entries.iter().map(|e| (e.role, e.text.as_str())).collect();
            assert_eq!(&got, want, "line {line}");
        }
        let stamped = Parser::new(Source::Claude).feed_line(cases[0].0);
        assert_eq!(stamped[0].ts, rfc3339::unix_millis("2026-10-13T10:00:05Z"));
    }

    #[test]
    fn a_queued_message_sits_between_the_agent_lines_it_arrived_during() {
        let mut parser = Parser::new(Source::Claude);
        let entries: Vec<Entry> = include_str!("../tests/fixtures/claude_queued.jsonl")
            .lines()
            .flat_map(|line| parser.feed_line(line))
            .collect();
        let roles: Vec<(Role, &str)> = entries
            .iter()
            .filter(|e| e.tool.is_none())
            .map(|e| (e.role, e.text.as_str()))
            .collect();
        assert_eq!(
            roles,
            [
                (Role::User, "Build the thing"),
                (Role::Assistant, "Working on it."),
                (Role::User, "Also keep the old API"),
                (Role::Assistant, "Kept the old API."),
            ]
        );
        assert_eq!(entries[3].ts, rfc3339::unix_millis("2026-10-13T10:00:04Z"));
    }

    #[test]
    fn a_compaction_summary_becomes_one_marker_in_the_middle_of_a_turn() {
        let mut parser = Parser::new(Source::Claude);
        let entries: Vec<Entry> = include_str!("../tests/fixtures/claude_compacted.jsonl")
            .lines()
            .flat_map(|line| parser.feed_line(line))
            .collect();
        let roles: Vec<(Role, &str)> = entries.iter().map(|e| (e.role, e.text.as_str())).collect();
        assert_eq!(
            roles,
            [
                (Role::User, "Start the migration"),
                (Role::Assistant, "Running it."),
                (Role::Compacted, "Conversation compacted"),
                (Role::Compacted, "Conversation compacted"),
                (Role::Assistant, "Carrying on."),
            ]
        );
    }

    #[test]
    fn gemini_repeated_ids_do_not_repeat_entries() {
        let lines = [
            r#"{"id":"m1","type":"gemini","content":"","thoughts":[{"subject":"x"}]}"#,
            r#"{"id":"m1","type":"gemini","content":"","toolCalls":[{"id":"c1","name":"run_shell_command","args":{"command":"ls"},"status":"executing"}]}"#,
            r#"{"id":"m1","type":"gemini","content":"","toolCalls":[{"id":"c1","name":"run_shell_command","args":{"command":"ls"},"status":"error","result":[{"functionResponse":{"response":{"error":"denied"}}}]}]}"#,
            r#"{"id":"m1","type":"gemini","content":"Done.","toolCalls":[{"id":"c1","name":"run_shell_command","args":{"command":"ls"},"status":"error"}]}"#,
            r#"{"id":"m1","type":"gemini","content":"Done."}"#,
            r#"{"id":"e1","type":"error","content":"quota exceeded"}"#,
            r#"{"id":"i1","type":"info","content":"MCP issues detected."}"#,
            r#"{"$set":{"lastUpdated":"2026-10-13T10:00:00Z"}}"#,
        ];
        let mut parser = Parser::new(Source::Gemini);
        let entries: Vec<Entry> = lines.iter().flat_map(|l| parser.feed_line(l)).collect();
        assert_eq!(
            shape(&entries),
            [
                (Role::Tool, String::new(), Some(call("run_shell_command", "ls"))),
                (Role::Tool, "denied".into(), Some(result("run_shell_command", "ls", true))),
                (Role::Assistant, "Done.".into(), None),
                (Role::System, "quota exceeded".into(), None),
            ]
        );
    }

    #[test]
    fn copilot_errors_aborts_and_intents() {
        let lines = [
            r#"{"type":"tool.execution_start","data":{"toolCallId":"i","toolName":"report_intent","arguments":{"intent":"Exploring"}}}"#,
            r#"{"type":"tool.execution_complete","data":{"toolCallId":"i","success":true,"result":{"content":"Intent logged"}}}"#,
            r#"{"type":"tool.execution_start","data":{"toolCallId":"v","toolName":"view","arguments":{"path":"/work/a.rs"}}}"#,
            r#"{"type":"tool.execution_complete","data":{"toolCallId":"v","success":false,"error":{"message":"not found"}}}"#,
            r#"{"type":"session.error","data":{"message":"Not authenticated"}}"#,
            r#"{"type":"abort","data":{"reason":"user_abort"}}"#,
            r#"{"type":"permission.requested","data":{}}"#,
        ];
        let mut parser = Parser::new(Source::Copilot);
        let entries: Vec<Entry> = lines.iter().flat_map(|l| parser.feed_line(l)).collect();
        assert_eq!(
            shape(&entries),
            [
                (Role::Tool, String::new(), Some(call("view", "/work/a.rs"))),
                (Role::Tool, "not found".into(), Some(result("view", "/work/a.rs", true))),
                (Role::System, "Not authenticated".into(), None),
                (Role::System, "Aborted (user_abort)".into(), None),
            ]
        );
    }

    #[test]
    fn malformed_lines_are_skipped_for_every_source() {
        let junk = [
            "",
            "   ",
            "not json",
            "[1,2]",
            "42",
            "null",
            "{",
            r#"{"type":5}"#,
            r#"{"type":"user","message":7}"#,
            "\u{0}\u{1}",
        ];
        for source in [Source::Claude, Source::Gemini, Source::Copilot, Source::Codex] {
            let mut parser = Parser::new(source);
            for line in junk {
                assert_eq!(parser.feed_line(line), [], "{source:?} {line:?}");
            }
        }
    }

    #[test]
    fn long_tool_output_and_summaries_are_shortened() {
        let big = "x".repeat(10_000);
        let line = format!(
            r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"z","content":"{big}"}}]}}}}"#
        );
        let entries = Parser::new(Source::Claude).feed_line(&line);
        assert!(entries[0].text.ends_with("... (6000 more characters)"));
        assert_eq!(
            entries[0].text.chars().count(),
            4000 + "\n... (6000 more characters)".chars().count()
        );
        let long_command = format!("echo {}", "ab ".repeat(100));
        assert_eq!(
            summary_of(&serde_json::json!({ "command": long_command })).chars().count(),
            123
        );
        assert_eq!(summary_of(&serde_json::json!({ "command": "a\n  b\tc" })), "a b c");
        assert_eq!(summary_of(&serde_json::json!({ "other": 1 })), "");
    }

    fn write_file(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
    }

    fn append(path: &Path, bytes: &[u8]) {
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn texts(entries: &[Entry]) -> Vec<String> {
        entries.iter().map(|e| e.text.clone()).collect()
    }

    fn user_line(text: &str) -> String {
        format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{text}\"}}}}\n")
    }

    #[test]
    fn tail_returns_only_new_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, &user_line("one"));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["one"]);
        assert_eq!(tail.poll(), []);
        append(&file, user_line("two").as_bytes());
        append(&file, user_line("three").as_bytes());
        assert_eq!(texts(&tail.poll()), ["two", "three"]);
        assert_eq!(tail.poll(), []);
    }

    #[test]
    fn tail_waits_for_the_end_of_a_partial_line() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        let line = user_line("héllo wörld");
        let (first, second) = line.as_bytes().split_at(line.find('ö').unwrap() + 1);
        write_file(&file, "");
        let mut tail = Tail::new(Source::Claude, &file);
        append(&file, first);
        assert_eq!(tail.poll(), []);
        append(&file, second);
        assert_eq!(texts(&tail.poll()), ["héllo wörld"]);
        assert_eq!(tail.poll(), []);
    }

    #[test]
    fn tail_accepts_a_finished_last_line_without_a_newline_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, user_line("one").trim_end());
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["one"]);
        append(&file, b"\n");
        assert_eq!(tail.poll(), []);
        append(&file, user_line("two").as_bytes());
        assert_eq!(texts(&tail.poll()), ["two"]);
    }

    #[test]
    fn tail_starts_over_after_a_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, &(user_line("first long line one") + &user_line("first long line two")));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(tail.poll().len(), 2);
        write_file(&file, &user_line("new"));
        assert_eq!(texts(&tail.poll()), ["new"]);
        write_file(&file, "");
        assert_eq!(tail.poll(), []);
        append(&file, user_line("again").as_bytes());
        assert_eq!(texts(&tail.poll()), ["again"]);
    }

    #[test]
    fn tail_starts_over_when_the_file_was_replaced_by_a_longer_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, &user_line("aaa"));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["aaa"]);
        let other = dir.path().join("other.jsonl");
        write_file(&other, &(user_line("bbb") + &user_line("ccc") + &user_line("ddd")));
        std::fs::rename(&other, &file).unwrap();
        assert_eq!(texts(&tail.poll()), ["bbb", "ccc", "ddd"]);
    }

    #[test]
    fn tail_follows_a_longer_copy_without_reading_the_start_again() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("stale.jsonl");
        let live = dir.path().join("live.jsonl");
        write_file(&stale, &(user_line("one") + &user_line("two")));
        let mut tail = Tail::new(Source::Claude, &stale);
        assert_eq!(texts(&tail.poll()), ["one", "two"]);
        write_file(&live, &(user_line("one") + &user_line("two") + &user_line("three")));
        assert!(tail.follow(&live));
        assert_eq!(tail.path(), live);
        assert_eq!(texts(&tail.poll()), ["three"]);
        append(&live, user_line("four").as_bytes());
        assert_eq!(texts(&tail.poll()), ["four"]);
    }

    #[test]
    fn tail_does_not_follow_a_file_that_is_not_a_continuation() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("stale.jsonl");
        write_file(&stale, &(user_line("one") + &user_line("two")));
        let mut tail = Tail::new(Source::Claude, &stale);
        assert_eq!(tail.poll().len(), 2);
        let shorter = dir.path().join("shorter.jsonl");
        write_file(&shorter, &user_line("one"));
        let other = dir.path().join("other.jsonl");
        write_file(&other, &(user_line("uno") + &user_line("dos") + &user_line("tres")));
        let diverged = dir.path().join("diverged.jsonl");
        write_file(&diverged, &(user_line("one") + &user_line("TWO") + &user_line("three")));
        let missing = dir.path().join("missing.jsonl");
        for file in [shorter, other, diverged, missing] {
            assert!(!tail.follow(&file), "{file:?}");
            assert_eq!(tail.path(), stale);
        }
    }

    #[test]
    fn tail_notices_a_rewrite_in_place_that_grew() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, &user_line("aaa"));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["aaa"]);
        write_file(&file, &(user_line("zzz") + &user_line("yyy") + &user_line("xxx")));
        assert_eq!(texts(&tail.poll()), ["zzz", "yyy", "xxx"]);
    }

    #[test]
    fn tail_keeps_noticing_in_place_rewrites_once_its_head_is_full() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        let long = |word: &str| user_line(&word.repeat(40));
        write_file(&file, &long("a"));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(tail.poll().len(), 1);
        assert_eq!(tail.head.len(), HEAD_BYTES);
        assert_eq!(tail.poll(), []);
        append(&file, long("b").as_bytes());
        assert_eq!(tail.poll().len(), 1);
        write_file(&file, &(long("c") + &long("d") + &long("e")));
        assert_eq!(tail.poll().len(), 3);
        assert_eq!(tail.poll(), []);
        write_file(&file, &(long("f") + &long("g") + &long("h") + &long("i")));
        assert_eq!(tail.poll().len(), 4);
        assert_eq!(tail.poll(), []);
    }

    #[test]
    fn tail_of_a_file_that_does_not_exist_yet_adds_nothing_then_follows_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("later.jsonl");
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(tail.poll(), []);
        write_file(&file, &user_line("hi"));
        assert_eq!(texts(&tail.poll()), ["hi"]);
        assert_eq!(tail.path(), file);
    }

    #[test]
    fn tail_skips_garbage_between_good_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        write_file(&file, &format!("{}garbage\n\r\n{{\"half\n{}", user_line("a"), user_line("b")));
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["a", "b"]);
    }

    #[test]
    fn feeding_a_file_in_two_appends_equals_feeding_it_whole_at_every_cut() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (Source::Claude, CLAUDE),
            (Source::Gemini, GEMINI),
            (Source::Copilot, COPILOT),
            (Source::Codex, CODEX_FUNCTION_CALL),
            (Source::Codex, CODEX_LIVE),
        ];
        for (source, text) in cases {
            let whole = parse_all(source, text);
            assert_ne!(whole, []);
            let bytes = text.as_bytes();
            let near_a_line_end =
                |cut: usize| cut > 0 && bytes[cut - 1] == b'\n' || bytes.get(cut) == Some(&b'\n');
            let cuts = (0..=bytes.len())
                .filter(|cut| bytes.len() <= 3000 || cut % 7 == 0 || near_a_line_end(*cut));
            for cut in cuts {
                let file = dir.path().join("split.jsonl");
                write_file(&file, "");
                let mut tail = Tail::new(source, &file);
                append(&file, &bytes[..cut]);
                let mut split = tail.poll();
                append(&file, &bytes[cut..]);
                split.extend(tail.poll());
                assert_eq!(split, whole, "{source:?} cut at {cut}");
            }
        }
    }

    fn title_after(source: Source, lines: &[&str]) -> Option<String> {
        let mut parser = Parser::new(source);
        for line in lines {
            parser.feed_line(line);
        }
        parser.session_title().map(str::to_owned)
    }

    const GENERATED: &str =
        r#"{"type":"ai-title","aiTitle":"Add retry to the sync job","sessionId":"s"}"#;
    const RENAMED: &str =
        r#"{"type":"custom-title","customTitle":"  Sync\nretries  ","sessionId":"s"}"#;
    const SUMMARY: &str = r#"{"type":"summary","summary":"Sync job work","leafUuid":"l"}"#;

    #[test]
    fn a_claude_title_comes_from_the_last_record_and_a_rename_beats_a_generated_one() {
        let cases: [(&[&str], Option<&str>); 8] = [
            (&[], None),
            (&[SUMMARY], Some("Sync job work")),
            (&[SUMMARY, GENERATED], Some("Add retry to the sync job")),
            (&[GENERATED, RENAMED], Some("Sync retries")),
            (&[RENAMED, GENERATED], Some("Sync retries")),
            (
                &[GENERATED, r#"{"type":"ai-title","aiTitle":"Newer","sessionId":"s"}"#],
                Some("Newer"),
            ),
            (
                &[
                    RENAMED,
                    GENERATED,
                    r#"{"type":"custom-title","customTitle":"  ","sessionId":"s"}"#,
                ],
                Some("Add retry to the sync job"),
            ),
            (&["not json", r#"{"type":"ai-title","aiTitle":5}"#, "[]"], None),
        ];
        for (lines, want) in cases {
            assert_eq!(title_after(Source::Claude, lines).as_deref(), want, "{lines:?}");
        }
    }

    #[test]
    fn a_rename_is_told_apart_from_a_generated_title() {
        let cases: [(&[&str], Option<&str>); 6] = [
            (&[], None),
            (&[GENERATED], None),
            (&[SUMMARY], None),
            (&[GENERATED, RENAMED], Some("Sync retries")),
            (&[RENAMED, GENERATED], Some("Sync retries")),
            (&[RENAMED, r#"{"type":"custom-title","customTitle":"  ","sessionId":"s"}"#], None),
        ];
        for (lines, want) in cases {
            let mut parser = Parser::new(Source::Claude);
            for line in lines {
                parser.feed_line(line);
            }
            assert_eq!(parser.custom_title(), want, "{lines:?}");
        }
        let mut other = Parser::new(Source::Codex);
        other.feed_line(RENAMED);
        assert_eq!(other.custom_title(), None);
    }

    #[test]
    fn only_claude_records_name_a_session() {
        for source in [Source::Gemini, Source::Copilot, Source::Codex] {
            assert_eq!(title_after(source, &[GENERATED, RENAMED, SUMMARY]), None, "{source:?}");
        }
    }

    #[test]
    fn the_titles_fixture_ends_on_the_rename_and_still_reads_the_prompt() {
        let mut parser = Parser::new(Source::Claude);
        let mut seen = Vec::new();
        for line in CLAUDE_TITLES.lines() {
            seen.push(parser.session_title().map(str::to_owned));
            parser.feed_line(line);
        }
        assert_eq!(
            seen,
            [
                None,
                None,
                Some("Fix login redirect".into()),
                Some("Fix login redirect".into()),
                Some("Send people back to their page after login".into()),
                Some("Fix the login redirect".into()),
            ]
        );
        let entries = parse_all(Source::Claude, CLAUDE_TITLES);
        assert_eq!(entries.iter().filter(|e| e.role == Role::User).count(), 1);
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn a_tail_reports_the_title_it_has_read_so_far() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, format!("{GENERATED}\n")).unwrap();
        let mut tail = Tail::new(Source::Claude, &path);
        assert_eq!(tail.session_title(), None);
        tail.poll();
        assert_eq!(tail.session_title(), Some("Add retry to the sync job"));
        assert_eq!(tail.custom_title(), None);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{RENAMED}").unwrap();
        tail.poll();
        assert_eq!(tail.session_title(), Some("Sync retries"));
        assert_eq!(tail.custom_title(), Some("Sync retries"));
    }

    #[test]
    fn a_claude_user_entry_keeps_its_pictures_in_order_and_nothing_else_has_any() {
        let entries = parse_all(Source::Claude, CLAUDE_IMAGES);
        let roles: Vec<Role> = entries.iter().map(|entry| entry.role).collect();
        assert_eq!(roles, [Role::User, Role::Assistant, Role::User]);
        let first = &entries[0];
        assert_eq!(first.text, "[Image #1]Compare [Image #2] with the old one");
        let numbers: Vec<Option<u32>> = first.images.iter().map(|picture| picture.number).collect();
        assert_eq!(numbers, [Some(1), Some(2)]);
        assert_ne!(first.images[0].hash, first.images[1].hash);
        assert_eq!(&first.images[0].bytes().unwrap()[..4], b"\x89PNG");
        assert_eq!(entries[1].images, Vec::new());
        let second = &entries[2];
        assert_eq!(second.images.len(), 1);
        assert_eq!(second.images[0].number, Some(5));
        assert_eq!(second.images[0].hash, first.images[0].hash, "the same picture has one name");
        for (source, text) in
            [(Source::Claude, CLAUDE), (Source::Gemini, GEMINI), (Source::Copilot, COPILOT)]
        {
            assert!(parse_all(source, text).iter().all(|entry| entry.images.is_empty()));
        }
    }

    #[test]
    fn a_message_queued_with_a_picture_keeps_the_picture() {
        let line = r#"{"type":"attachment","timestamp":"2026-10-27T10:00:00Z","attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":"human"},"prompt":[{"type":"text","text":"also [Image #3]"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"AAAA"}}]}}"#;
        let entries = parse_all(Source::Claude, line);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].images.len(), 1);
        assert_eq!(entries[0].images[0].number, Some(3));
        assert_eq!(entries[0].images[0].media_type, "image/jpeg");
    }

    fn blob_line(bytes: usize) -> String {
        format!(
            r#"{{"type":"api-request-blob","sessionId":"s","hash":"h","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"ok"}},{{"type":"text","text":"sent with the request"}},{{"type":"image","source":{{"type":"base64","media_type":"image/jpeg","data":"{}"}}}}]}}}}"#,
            "A".repeat(bytes)
        )
    }

    fn queued_with_pictures(bytes: usize) -> String {
        let image = format!(
            r#"{{"type":"image","source":{{"type":"base64","media_type":"image/jpeg","data":"{}"}}}}"#,
            "A".repeat(bytes)
        );
        format!(
            r#"{{"type":"attachment","timestamp":"2026-10-28T10:00:00Z","attachment":{{"type":"queued_command","commandMode":"prompt","origin":{{"kind":"human"}},"prompt":[{{"type":"text","text":"[Image #3] [Image #4] [Image #5]Why these picks?"}},{image},{image},{image}]}}}}"#
        )
    }

    fn assistant_line(text: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}]}}}}\n"
        )
    }

    #[test]
    fn a_queued_prompt_with_pictures_is_one_user_entry_that_keeps_them() {
        let entries = parse_all(Source::Claude, &queued_with_pictures(8));
        assert_eq!(texts(&entries), ["[Image #3] [Image #4] [Image #5]Why these picks?"]);
        assert_eq!(entries[0].role, Role::User);
        let numbers: Vec<Option<u32>> = entries[0].images.iter().map(|p| p.number).collect();
        assert_eq!(numbers, [Some(3), Some(4), Some(5)]);
    }

    #[test]
    fn records_that_are_not_messages_add_nothing() {
        let blob = blob_line(64);
        let cases = [
            blob.as_str(),
            r#"{"type":"api-request","sessionId":"s","id":"r1","params":{"model":"m"}}"#,
            r#"{"type":"some-record-from-the-future","message":{"role":"user","content":"hi"}}"#,
            r#"{"message":{"role":"user","content":"no type at all"}}"#,
            r#"{"type":"user"}"#,
            r#"{"type":"attachment"}"#,
        ];
        for line in cases {
            assert_eq!(Parser::new(Source::Claude).feed_line(line), [], "line {line}");
        }
    }

    #[test]
    fn a_request_blob_between_a_queued_prompt_and_the_reply_does_not_hide_the_reply() {
        let text = [
            user_line("start"),
            format!("{}\n", blob_line(32)),
            format!("{}\n", queued_with_pictures(32)),
            format!("{}\n", blob_line(32)),
            assistant_line("here is the answer"),
        ]
        .concat();
        let entries = parse_all(Source::Claude, &text);
        let roles: Vec<(Role, &str)> = entries.iter().map(|e| (e.role, e.text.as_str())).collect();
        assert_eq!(
            roles,
            [
                (Role::User, "start"),
                (Role::User, "[Image #3] [Image #4] [Image #5]Why these picks?"),
                (Role::Assistant, "here is the answer"),
            ]
        );
    }

    #[test]
    fn ten_megabyte_lines_are_read_whole_and_skipped_or_kept_and_the_tail_goes_on() {
        let big = 10 << 20;
        let lines = [
            user_line("start"),
            format!("{}\n", blob_line(big)),
            format!("{}\n", queued_with_pictures(big / 3)),
            assistant_line("after the big lines"),
        ]
        .concat();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        let want =
            ["start", "[Image #3] [Image #4] [Image #5]Why these picks?", "after the big lines"];
        write_file(&file, &lines);
        assert_eq!(texts(&Tail::new(Source::Claude, &file).poll()), want);
        let cut = lines.find("sent with the request").unwrap() + big / 2;
        write_file(&file, &lines[..cut]);
        let mut tail = Tail::new(Source::Claude, &file);
        assert_eq!(texts(&tail.poll()), ["start"]);
        append(&file, &lines.as_bytes()[cut..]);
        assert_eq!(texts(&tail.poll()), want[1..]);
        assert_eq!(tail.poll(), []);
    }
}
