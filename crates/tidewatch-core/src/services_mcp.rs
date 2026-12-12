//! The `service` tool of the Tidewatch MCP server, one tool with an `action` (list, add, restart,
//! stop, log), and the words that tell agents what runs: the house-style block and the line a
//! prompt's answer carries. A call becomes a [`TabEvent::Services`] and is held until the app,
//! which owns the processes, answers it.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::agents::Level;
use crate::events::TabEvent;
use crate::mcp::problems_error;
use crate::question::{Question, QuestionOption, Select};
use crate::service_supervisor::Word;
use crate::services::Service;

pub const TOOL: &str = "service";

pub const DEFAULT_LOG_LINES: usize = 50;
pub const MAX_LOG_LINES: usize = 200;
pub const REPLY_WAIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    List,
    Add,
    Restart,
    Stop,
    Log,
}

impl Action {
    pub const ALL: [Self; 5] = [Self::List, Self::Add, Self::Restart, Self::Stop, Self::Log];

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Add => "add",
            Self::Restart => "restart",
            Self::Stop => "stop",
            Self::Log => "log",
        }
    }

    /// Whether the action starts or stops a process, not only reads what runs.
    #[must_use]
    pub fn changes_a_service(self) -> bool {
        matches!(self, Self::Add | Self::Restart | Self::Stop)
    }

    /// The actions a tab at `level` may use: a Read only agent runs no command.
    #[must_use]
    pub fn offered(level: Level) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|action| level != Level::Plan || !action.changes_a_service())
            .collect()
    }

    /// The action `args` name, `None` when it is missing or no such action.
    #[must_use]
    pub fn of(args: &Map<String, Value>) -> Option<Self> {
        let word = args.get(ACTION_KEY)?.as_str()?.trim();
        Self::ALL.into_iter().find(|action| action.word() == word)
    }

    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::List => &[],
            Self::Add => &["name", "command", "port", "autostart", "shared"],
            Self::Restart | Self::Stop => &["name"],
            Self::Log => &["name", "lines"],
        }
    }
}

const ACTION_KEY: &str = "action";

fn words(actions: &[Action]) -> Vec<&'static str> {
    actions.iter().copied().map(Action::word).collect()
}

/// The index of the yes option in [`approval`].
pub const APPROVED: usize = 0;

/// The question the owner answers before an agent's new service runs its command.
#[must_use]
pub fn approval(service: &Service, shared: bool) -> Question {
    let place = if shared {
        "It runs in the repo's main checkout, stays after this tab closes and is shared with every tab."
    } else {
        "It runs in this tab's folder and stops when the tab closes."
    };
    let later = if service.autostart { " It starts again whenever the repo opens." } else { "" };
    Question {
        text: format!("Start `{}` as the service {}?", service.command, service.name),
        header: Some("Service".into()),
        decision: Some(format!("{place}{later}")),
        select: Select::Single,
        options: vec![QuestionOption::new("Start it"), QuestionOption::new("Don't start it")],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    List,
    Add { service: Service, shared: bool },
    Restart(String),
    Stop(String),
    Log { name: String, lines: usize },
}

/// The answer to a held call: the text for the agent, or the reason it failed.
pub type Answer = Result<String, String>;

#[derive(Clone)]
pub struct ServiceReply(Arc<Sender<Answer>>);

impl ServiceReply {
    #[must_use]
    pub fn new(sender: Sender<Answer>) -> Self {
        Self(Arc::new(sender))
    }

    /// Whether the held call took the answer.
    #[must_use]
    pub fn send(&self, answer: Answer) -> bool {
        self.0.send(answer).is_ok()
    }
}

impl std::fmt::Debug for ServiceReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServiceReply")
    }
}

impl PartialEq for ServiceReply {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ServiceReply {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceCall {
    pub call: Call,
    pub reply: ServiceReply,
}

/// The tool as a tab at `level` sees it: a Read only tab gets the actions that read, and nothing
/// about starting a service.
#[must_use]
pub fn tool_definition(level: Level) -> Value {
    let offered = Action::offered(level);
    let mut about = "The long-running processes Tidewatch keeps running next to you, such as a database proxy or a dev server: the repo's shared ones and your tab's own. list: each one's scope, command, port, state, uptime and last exit code. log: the last lines one printed, to see why it fails.".to_owned();
    let mut properties = json!({
        "action": { "type": "string", "enum": words(&offered) },
        "name": { "type": "string", "description": "The service's name, as list gives it. For every action but list." },
        "lines": { "type": "integer", "minimum": 1, "maximum": MAX_LOG_LINES, "description": format!("For log: how many lines, {DEFAULT_LOG_LINES} by default.") },
    });
    if offered.contains(&Action::Add) {
        about.push_str(" add: save a new one and start it, for a long-running process the work needs, instead of running it in your own shell; list first and use a shared one that already does the job. Tidewatch restarts it after a crash and shows it to the owner. It is your tab's own unless shared, and is stopped and removed when your tab closes. restart: also brings back one that stopped or gave up. stop: it stays stopped until you or the owner start it again.");
        properties["name"]["description"] = json!(
            "The service's name, as list gives it. For every action but list. For add: a short unique name, at most 40 characters, such as `db` or `api`."
        );
        properties["command"] = json!({ "type": "string", "description": "For add: the shell command to run, in your worktree for a tab service, in the repo's main checkout for a shared one." });
        properties["autostart"] = json!({ "type": "boolean", "description": "For add: start it whenever the repo opens in Tidewatch. Defaults to true." });
        properties["shared"] = json!({ "type": "boolean", "description": "For add: share it with every tab of the repo and keep it after your tab closes. Only for a service other tabs will reuse as it is, such as a database proxy; never for one tied to your branch or a port only your work uses. Defaults to false." });
    }
    json!({
        "name": TOOL,
        "description": about,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": ["action"],
            "additionalProperties": false,
        },
    })
}

struct Args<'a> {
    given: &'a Map<String, Value>,
    action: &'static str,
    problems: Vec<String>,
}

impl Args<'_> {
    fn problem(&mut self, key: &str, what: &str) {
        self.problems.push(format!("{key} {what} (action {})", self.action));
    }

    fn refuse_unknown(&mut self, allowed: &[&str]) {
        let takes = if allowed.is_empty() {
            "it takes no arguments".to_owned()
        } else {
            format!("its arguments are {}", allowed.join(", "))
        };
        let given = self.given;
        for key in given.keys().filter(|key| *key != ACTION_KEY && !allowed.contains(&key.as_str()))
        {
            self.problems
                .push(format!("{key} is not an argument of action {}; {takes}", self.action));
        }
    }

    fn text(&mut self, key: &str) -> Option<String> {
        match self.given.get(key) {
            Some(Value::String(text)) => return Some(text.trim().to_owned()),
            Some(_) => self.problem(key, "must be a string"),
            None => self.problem(key, "is required"),
        }
        None
    }

    fn name(&mut self) -> String {
        let name = self.text("name");
        if name.as_deref() == Some("") {
            self.problem("name", "must say which service, action list shows them");
        }
        name.unwrap_or_default()
    }

    fn lines(&mut self) -> usize {
        let Some(given) = self.given.get("lines") else { return DEFAULT_LOG_LINES };
        let found = given.as_u64().and_then(|n| usize::try_from(n).ok());
        found.filter(|lines| (1..=MAX_LOG_LINES).contains(lines)).unwrap_or_else(|| {
            self.problem("lines", &format!("must be a whole number from 1 to {MAX_LOG_LINES}"));
            DEFAULT_LOG_LINES
        })
    }

    fn flag(&mut self, key: &str, default: bool) -> bool {
        match self.given.get(key) {
            None | Some(Value::Null) => default,
            Some(Value::Bool(on)) => *on,
            Some(_) => {
                self.problem(key, "must be true or false");
                default
            }
        }
    }
}

fn action_problem(given: Option<&Value>) -> String {
    let all = words(&Action::ALL).join(", ");
    match given {
        None | Some(Value::Null) => format!("action is required: one of {all}"),
        Some(Value::String(word)) => format!("action \"{word}\" is not one of {all}"),
        Some(_) => format!("action must be a string: one of {all}"),
    }
}

/// The call the arguments stand for, or every problem with them.
pub fn parse(given: &Map<String, Value>) -> Result<Call, Vec<String>> {
    let Some(action) = Action::of(given) else {
        return Err(vec![action_problem(given.get(ACTION_KEY))]);
    };
    let mut args = Args { given, action: action.word(), problems: Vec::new() };
    args.refuse_unknown(action.arguments());
    let call = match action {
        Action::List => Call::List,
        Action::Add => {
            let name = args.name();
            let command = args.text("command").unwrap_or_default();
            let autostart = args.flag("autostart", true);
            let shared = args.flag("shared", false);
            Call::Add { service: Service::new(&name, &command, autostart), shared }
        }
        Action::Restart => Call::Restart(args.name()),
        Action::Stop => Call::Stop(args.name()),
        Action::Log => {
            let name = args.name();
            Call::Log { name, lines: args.lines() }
        }
    };
    if args.problems.is_empty() { Ok(call) } else { Err(args.problems) }
}

/// The answer to a service that could not be saved or a call with bad arguments.
#[must_use]
pub fn refused(problems: &[String]) -> String {
    problems_error(&format!("Nothing was changed. Fix these and call {TOOL} again:"), problems).0
}

/// Runs one tool call: the arguments are checked here, the rest is the app's answer.
pub fn call(args: &Map<String, Value>, emit: &dyn Fn(TabEvent)) -> (String, bool) {
    call_within(args, emit, REPLY_WAIT)
}

pub fn call_within(
    args: &Map<String, Value>,
    emit: &dyn Fn(TabEvent),
    wait: Duration,
) -> (String, bool) {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(problems) => return (refused(&problems), true),
    };
    let action = Action::of(args).map_or("", Action::word);
    let (sender, receiver) = channel();
    emit(TabEvent::Services(ServiceCall { call: parsed, reply: ServiceReply::new(sender) }));
    match receiver.recv_timeout(wait) {
        Ok(Ok(text)) => (text, false),
        Ok(Err(reason)) => (reason, true),
        Err(_) => (
            format!(
                "Tidewatch did not answer {TOOL} (action {action}) within {} seconds. Its window may be hidden or busy; call it again.",
                wait.as_secs()
            ),
            true,
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listed {
    pub name: String,
    pub scope: &'static str,
    pub command: String,
    pub port: Option<u16>,
    pub state: &'static str,
    pub uptime_secs: Option<u64>,
    pub last_exit: Option<i32>,
}

impl Listed {
    #[must_use]
    pub fn new(
        service: &Service,
        port: Option<u16>,
        word: Word,
        uptime_secs: Option<f64>,
        last_exit: Option<i32>,
    ) -> Self {
        Self {
            name: service.name.clone(),
            scope: scope_word(service),
            command: service.command.clone(),
            port,
            state: word.text(),
            uptime_secs: uptime_secs.map(|secs| secs as u64),
            last_exit,
        }
    }
}

fn scope_word(service: &Service) -> &'static str {
    if service.is_shared() { "shared" } else { "this tab" }
}

/// The answer to action `list`: the services as JSON, or a line that says there are none.
#[must_use]
pub fn list_text(listed: &[Listed]) -> String {
    if listed.is_empty() {
        return "There are no services you can use yet.".to_owned();
    }
    serde_json::to_string_pretty(&json!({ "services": listed })).unwrap_or_default()
}

/// The block of an agent's house style, `None` when the tab sees no service. A Read only tab reads
/// nothing about starting one.
#[must_use]
pub fn house_block(services: &[Service], level: Level) -> Option<String> {
    if services.is_empty() {
        return None;
    }
    let changes_allowed = Action::offered(level).contains(&Action::Add);
    let own_copy = if changes_allowed {
        " Use them; do not start a second copy in your own shell."
    } else {
        ""
    };
    let changes = if changes_allowed {
        ", `restart`, `stop` and `add` (save and start a long-running process the work needs, as your tab's own unless other tabs will reuse it as it is: then pass `shared`). A tab service runs in your worktree and is removed when your tab closes."
    } else {
        "."
    };
    let tools = format!(
        "The `{TOOL}` tool's actions: `list` (state, uptime, last exit), `log` (the last lines a service printed: read it before guessing why one fails){changes}"
    );
    let mut lines = String::new();
    for service in services {
        let _ = writeln!(
            lines,
            "- `{}` ({}): `{}`",
            service.name,
            scope_word(service),
            service.command
        );
    }
    Some(format!(
        "## Services\n\nTidewatch keeps these long-running services running next to you.{own_copy}\n\n{lines}\n{tools}\n"
    ))
}

/// One service's facts for the line a prompt carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub name: String,
    pub port: Option<u16>,
    pub word: Word,
}

/// The line the answer to a prompt carries; the same facts give the same line, so a tab is told
/// again only when the list or a state changed.
#[must_use]
pub fn context_line(facts: &[Fact]) -> Option<String> {
    if facts.is_empty() {
        return None;
    }
    let parts: Vec<String> = facts
        .iter()
        .map(|fact| {
            let port = fact.port.map_or_else(String::new, |port| format!(" on port {port}"));
            format!("{}{port} is {}", fact.name, fact.word.text())
        })
        .collect();
    Some(format!(
        "Services Tidewatch keeps running: {}. The {TOOL} tool's list and log actions have the detail.",
        parts.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: &Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    const READS: [&str; 2] = ["list", "log"];

    #[test]
    fn the_tool_lists_five_actions_and_a_read_only_tab_the_two_that_read() {
        let actions = |level| {
            let tool = tool_definition(level);
            assert_eq!(tool["name"], TOOL);
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
            assert_eq!(tool["inputSchema"]["required"], json!(["action"]));
            tool["inputSchema"]["properties"]["action"]["enum"].clone()
        };
        for level in [Level::Ask, Level::Edits, Level::Auto, Level::Yolo] {
            assert_eq!(actions(level), json!(["list", "add", "restart", "stop", "log"]));
        }
        assert_eq!(actions(Level::Plan), json!(READS));
        let reads = tool_definition(Level::Plan);
        for key in ["command", "autostart", "shared"] {
            assert!(reads["inputSchema"]["properties"][key].is_null(), "{key}");
        }
        let text = reads.to_string();
        assert!(!text.contains("add:") && !text.contains("restart:"), "{text}");
    }

    #[test]
    fn every_argument_an_action_takes_is_in_the_schema() {
        let tool = tool_definition(Level::Auto);
        for action in Action::ALL {
            for key in action.arguments().iter().filter(|key| **key != "port") {
                assert!(tool["inputSchema"]["properties"][key].is_object(), "{action:?} {key}");
            }
        }
    }

    #[test]
    fn arguments_parse_into_calls() {
        let cases = [
            (json!({"action": "list"}), Call::List),
            (
                json!({"action": "add", "name": " db ", "command": "pscale connect shop main", "port": 3309}),
                Call::Add {
                    service: Service::new("db", "pscale connect shop main", true),
                    shared: false,
                },
            ),
            (
                json!({"action": "add", "name": "api", "command": "npm run dev", "autostart": false}),
                Call::Add { service: Service::new("api", "npm run dev", false), shared: false },
            ),
            (
                json!({"action": "add", "name": "db", "command": "pscale connect", "shared": true}),
                Call::Add { service: Service::new("db", "pscale connect", true), shared: true },
            ),
            (json!({"action": "restart", "name": "db"}), Call::Restart("db".into())),
            (json!({"action": "stop", "name": "db"}), Call::Stop("db".into())),
            (json!({"action": "log", "name": "db"}), Call::Log { name: "db".into(), lines: 50 }),
            (
                json!({"action": "log", "name": "db", "lines": 200}),
                Call::Log { name: "db".into(), lines: 200 },
            ),
        ];
        for (given, want) in cases {
            assert_eq!(parse(&args(&given)), Ok(want), "{given}");
        }
    }

    #[test]
    fn a_port_an_older_agent_sends_is_accepted_and_ignored() {
        let add = |port: Value| {
            parse(&args(&json!({"action": "add", "name": "a", "command": "b", "port": port})))
        };
        for port in [json!(3309), json!(0), json!(70000), json!("80")] {
            let want = Call::Add { service: Service::new("a", "b", true), shared: false };
            assert_eq!(add(port.clone()), Ok(want), "{port}");
        }
        let tool = tool_definition(Level::Auto);
        assert!(tool["inputSchema"]["properties"]["port"].is_null());
    }

    #[test]
    fn every_problem_with_the_arguments_is_listed_at_once() {
        let cases = [
            (json!({"action": "list", "x": 1}), 1),
            (json!({"action": "add"}), 2),
            (json!({"action": "add", "name": "a", "command": "b", "autostart": "yes"}), 1),
            (json!({"action": "add", "name": "a", "command": "b", "shared": "no"}), 1),
            (json!({"action": "add", "name": 5, "command": ["x"], "extra": 1}), 3),
            (json!({"action": "restart"}), 1),
            (json!({"action": "stop", "name": "  "}), 1),
            (json!({"action": "log", "name": "db", "lines": 0}), 1),
            (json!({"action": "log", "name": "db", "lines": 201}), 1),
            (json!({"action": "log", "lines": -1}), 2),
            (json!({"name": "db"}), 1),
            (json!({"action": "kill", "name": "db"}), 1),
            (json!({"action": 4}), 1),
        ];
        for (given, want) in cases {
            let found = parse(&args(&given)).unwrap_err();
            assert_eq!(found.len(), want, "{given}: {found:?}");
        }
    }

    #[test]
    fn a_problem_names_the_argument_and_the_action() {
        let cases = [
            (json!({"action": "add", "name": "db"}), "command is required (action add)"),
            (json!({"action": "restart"}), "name is required (action restart)"),
            (
                json!({"action": "stop", "name": ""}),
                "name must say which service, action list shows them (action stop)",
            ),
            (
                json!({"action": "stop", "name": "db", "lines": 4}),
                "lines is not an argument of action stop; its arguments are name",
            ),
            (
                json!({"action": "log", "name": "db", "lines": "4"}),
                "lines must be a whole number from 1 to 200 (action log)",
            ),
            (json!({}), "action is required: one of list, add, restart, stop, log"),
            (
                json!({"action": "kill"}),
                "action \"kill\" is not one of list, add, restart, stop, log",
            ),
        ];
        for (given, want) in cases {
            assert_eq!(parse(&args(&given)).unwrap_err(), [want], "{given}");
        }
    }

    #[test]
    fn a_call_is_held_until_the_app_answers_and_its_failure_is_a_tool_error() {
        let answer = |reply: Answer| {
            let emit = move |event: TabEvent| {
                let TabEvent::Services(call) = event else { panic!("a service event") };
                assert_eq!(call.call, Call::Restart("db".into()));
                assert!(call.reply.send(reply.clone()));
            };
            call(&args(&json!({"action": "restart", "name": "db"})), &emit)
        };
        assert_eq!(answer(Ok("Restarted db.".into())), ("Restarted db.".to_owned(), false));
        assert_eq!(answer(Err("no such service".into())), ("no such service".to_owned(), true));
    }

    #[test]
    fn bad_arguments_emit_nothing_and_list_the_fixes() {
        let emitted = std::cell::Cell::new(false);
        let emit = |_: TabEvent| emitted.set(true);
        let (text, is_error) = call(&args(&json!({"action": "add", "name": "db"})), &emit);
        assert!(is_error);
        assert!(text.starts_with("Nothing was changed. Fix these and call service again:"));
        assert!(text.contains("- command is required"), "{text}");
        assert!(!emitted.get());
    }

    #[test]
    fn an_unanswered_call_gives_up_with_a_reason() {
        let emit = |_: TabEvent| {};
        let (text, is_error) =
            call_within(&args(&json!({"action": "list"})), &emit, Duration::from_millis(20));
        assert!(is_error);
        assert!(text.contains("did not answer service (action list)"), "{text}");
    }

    #[test]
    fn a_reply_reaches_the_held_call_only_while_it_waits() {
        let (sender, receiver) = channel();
        let reply = ServiceReply::new(sender);
        let copy = reply.clone();
        assert_eq!(reply, copy);
        assert!(reply.send(Ok("x".into())));
        assert_eq!(receiver.recv().unwrap(), Ok("x".to_owned()));
        drop(receiver);
        assert!(!copy.send(Ok("late".into())));
    }

    #[test]
    fn the_listing_is_json_with_every_field_or_a_line_when_empty() {
        let db = Service::new("db", "pscale connect shop main --port 3309", true);
        let listed = [Listed::new(&db, Some(3309), Word::Running, Some(8040.7), Some(1))];
        let value: Value = serde_json::from_str(&list_text(&listed)).unwrap();
        let first = &value["services"][0];
        assert_eq!(first["name"], "db");
        assert_eq!(first["scope"], "shared");
        assert_eq!(first["command"], "pscale connect shop main --port 3309");
        assert_eq!(first["port"], 3309);
        assert_eq!(first["state"], "running");
        assert_eq!(first["uptime_secs"], 8040);
        assert_eq!(first["last_exit"], 1);
        assert!(list_text(&[]).contains("no services"));
        let mine = db.clone().in_tab(Some("/wt/a".into()));
        let listed = [Listed::new(&mine, None, Word::Stopped, None, None)];
        let value: Value = serde_json::from_str(&list_text(&listed)).unwrap();
        assert_eq!(value["services"][0]["scope"], "this tab");
    }

    #[test]
    fn the_house_block_names_each_service_with_its_scope_and_the_tools() {
        assert_eq!(house_block(&[], Level::Auto), None);
        let services = [
            Service::new("db", "pscale connect shop main --port 3309", true),
            Service::new("api", "npm run dev", true).in_tab(Some("/wt/a".into())),
        ];
        let block = house_block(&services, Level::Auto).unwrap();
        assert!(block.contains("- `db` (shared): `pscale connect shop main --port 3309`\n"));
        assert!(block.contains("- `api` (this tab): `npm run dev`\n"));
        for action in Action::ALL {
            assert!(block.contains(&format!("`{}`", action.word())), "{action:?}");
        }
        assert!(block.contains("`service`") && block.contains("`shared`"));
        assert!(block.is_ascii());
        let reads = house_block(&services, Level::Plan).unwrap();
        assert!(reads.contains("- `db` (shared)") && reads.contains("`log`"), "{reads}");
        for word in ["`add`", "`restart`", "`stop`", "start"] {
            assert!(!reads.contains(word), "{word} in {reads}");
        }
    }

    #[test]
    fn the_prompt_line_changes_only_when_a_name_a_port_or_a_state_does() {
        let fact = |name: &str, port, word| Fact { name: name.into(), port, word };
        assert_eq!(context_line(&[]), None);
        let one = context_line(&[
            fact("db", Some(3309), Word::Running),
            fact("api", None, Word::Crashed),
        ]);
        let same = context_line(&[
            fact("db", Some(3309), Word::Running),
            fact("api", None, Word::Crashed),
        ]);
        let moved = context_line(&[
            fact("db", Some(3309), Word::Running),
            fact("api", None, Word::Restarting),
        ]);
        assert_eq!(one, same);
        assert_ne!(one, moved);
        let text = one.unwrap();
        assert!(text.contains("db on port 3309 is running; api is crashed"), "{text}");
        assert!(text.contains("service tool"));
    }
}
