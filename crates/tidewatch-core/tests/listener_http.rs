//! The listener on a real random port, driven by a tiny raw HTTP client: auth, hooks, MCP over HTTP,
//! keep-alive, chunked bodies, `Expect: 100-continue`, size caps and concurrent tabs.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::{Value, json};
use tidewatch_core::agents::Level;
use tidewatch_core::events::{TabEvent, TabMessage};
use tidewatch_core::house_style::Presence;
use tidewatch_core::launch::HookListener;
use tidewatch_core::listener::{Listener, TabRegistration};
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::status::HookKind;

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("body {:?}: {e}", self.body))
    }
}

struct Client {
    stream: TcpStream,
    carry: Vec<u8>,
}

impl Client {
    fn connect(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self { stream, carry: Vec::new() }
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    fn read_reply(&mut self) -> Option<Reply> {
        loop {
            if let Some(end) = find(&self.carry, b"\r\n\r\n") {
                let head = String::from_utf8(self.carry[..end].to_vec()).unwrap();
                let mut lines = head.lines();
                let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
                let headers: Vec<(String, String)> = lines
                    .map(|l| {
                        let (k, v) = l.split_once(':').unwrap();
                        (k.trim().to_owned(), v.trim().to_owned())
                    })
                    .collect();
                let length: usize = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, v)| v.parse().unwrap());
                while self.carry.len() < end + 4 + length {
                    if !self.fill() {
                        return None;
                    }
                }
                let body =
                    String::from_utf8(self.carry[end + 4..end + 4 + length].to_vec()).unwrap();
                self.carry.drain(..end + 4 + length);
                return Some(Reply { status, headers, body });
            }
            if !self.fill() {
                return None;
            }
        }
    }

    fn fill(&mut self) -> bool {
        let mut chunk = [0u8; 4096];
        match self.stream.read(&mut chunk) {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                self.carry.extend_from_slice(&chunk[..n]);
                true
            }
        }
    }

    fn request(&mut self, method: &str, path: &str, token: Option<&str>, body: &str) -> Reply {
        let auth = token.map_or_default(|t| format!("Authorization: Bearer {t}\r\n"));
        let text = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        self.send_raw(text.as_bytes());
        self.read_reply().expect("the server answered")
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

struct Harness {
    listener: Listener,
    events: Receiver<TabMessage>,
    repaints: Arc<AtomicUsize>,
    paths: TidewatchPaths,
    _home: tempfile::TempDir,
}

const REPO: &str = "/work/web";

impl Harness {
    fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let repaints = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&repaints);
        let repaint = Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let (listener, events) = Listener::start(paths.clone(), repaint).unwrap();
        Self { listener, events, repaints, paths, _home: home }
    }

    fn addr(&self) -> SocketAddr {
        self.listener.base_url().strip_prefix("http://").unwrap().parse().unwrap()
    }

    fn client(&self) -> Client {
        Client::connect(self.addr())
    }

    fn register_asking(&self, tab_id: u64, tab: &str) -> HookListener {
        self.register_agent(tab_id, tab, 0, "gemini")
    }

    fn register(&self, tab_id: u64, tab: &str) -> HookListener {
        self.register_generation(tab_id, tab, 0)
    }

    fn register_generation(&self, tab_id: u64, tab: &str, generation: u64) -> HookListener {
        self.register_agent(tab_id, tab, generation, "claude")
    }

    fn register_agent(&self, tab_id: u64, tab: &str, generation: u64, agent: &str) -> HookListener {
        self.listener.register_tab(TabRegistration {
            tab_id,
            agent: agent.into(),
            repo: PathBuf::from(REPO),
            tab: tab.into(),
            level: Level::Auto,
            generation,
        })
    }

    fn next_event(&self) -> TabMessage {
        self.events.recv_timeout(Duration::from_secs(5)).expect("an event arrived")
    }

    fn no_more_events(&self) {
        assert_eq!(self.events.try_iter().collect::<Vec<_>>(), Vec::new());
    }

    fn notes_file(&self, tab: &str) -> PathBuf {
        self.paths.notes_file(Path::new(REPO), tab)
    }
}

fn rpc(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: u64, tool: &str, args: &Value) -> String {
    rpc(id, "tools/call", &json!({"name": tool, "arguments": args}))
}

#[test]
fn the_url_and_token_match_what_launch_expects() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    assert!(hook.base_url.starts_with("http://127.0.0.1:"), "{}", hook.base_url);
    assert!(!hook.base_url.ends_with('/'));
    assert_eq!(hook.token.len(), 32);
    assert_eq!(hook.hook_url("claude"), format!("{}/hook/claude", hook.base_url));
    assert_eq!(hook.mcp_url(), format!("{}/mcp", hook.base_url));
    assert_ne!(h.register(2, "b").token, hook.token);
}

#[test]
fn requests_without_a_valid_token_get_401() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    for token in [None, Some("wrong"), Some("")] {
        for (method, path, body) in [
            ("POST", "/hook/claude", "{}"),
            ("POST", "/mcp", "{}"),
            ("GET", "/mcp", ""),
            ("GET", "/x", ""),
        ] {
            let reply = h.client().request(method, path, token, body);
            assert_eq!(reply.status, 401, "{method} {path} {token:?}");
            assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
        }
    }
    let mut fresh = h.client();
    assert_eq!(fresh.request("POST", "/hook/claude", Some(&hook.token), "{}").status, 200);
    h.no_more_events();
}

#[test]
fn claude_hook_payloads_arrive_as_events_with_a_repaint() {
    let h = Harness::start();
    let hook = h.register(7, "a");
    let mut client = h.client();
    let stop = json!({"session_id": "s", "hook_event_name": "Stop", "last_assistant_message": "hi",
        "transcript_path": "/t/s.jsonl"})
    .to_string();
    let reply = client.request("POST", "/hook/claude", Some(&hook.token), &stop);
    assert_eq!((reply.status, reply.body.as_str()), (200, "{}"));
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let message = h.next_event();
    assert_eq!(message.tab_id, 7);
    let TabEvent::Hook(event) = message.event else { panic!("not a hook event") };
    assert_eq!(event.kind, HookKind::TurnDone);
    assert_eq!(event.message.as_deref(), Some("hi"));
    assert_eq!(event.transcript_path, Some(PathBuf::from("/t/s.jsonl")));
    assert_eq!(h.repaints.load(Ordering::SeqCst), 1);
}

#[test]
fn a_background_launch_and_its_task_notification_arrive_as_background_events() {
    use tidewatch_core::background::Signal;
    use tidewatch_core::status::Scheduled;
    let h = Harness::start();
    let hook = h.register(7, "a");
    let mut client = h.client();
    let launch = json!({"session_id": "s", "hook_event_name": "PreToolUse", "tool_name": "Bash",
        "tool_input": {"command": "./run.sh", "run_in_background": true}, "tool_use_id": "toolu_9"})
    .to_string();
    client.request("POST", "/hook/claude", Some(&hook.token), &launch);
    let message = h.next_event();
    assert_eq!(
        message.event,
        TabEvent::Background(Signal::Started {
            tool_use_id: "toolu_9".into(),
            command: "./run.sh".into()
        })
    );
    assert_eq!(h.next_event().event, TabEvent::Scheduled(Scheduled::Background));
    assert!(matches!(h.next_event().event, TabEvent::Hook(_)));
    let notice = json!({"hook_event_name": "UserPromptSubmit", "prompt": "<task-notification>\n<tool-use-id>toolu_9</tool-use-id>\n<status>completed</status>\n<summary>done</summary>\n</task-notification>"})
    .to_string();
    client.request("POST", "/hook/claude", Some(&hook.token), &notice);
    assert_eq!(
        h.next_event().event,
        TabEvent::Background(Signal::Ended { tool_use_id: "toolu_9".into() })
    );
}

#[test]
fn a_prompt_claude_took_arrives_as_a_receipt_with_its_exact_words() {
    let h = Harness::start();
    let hook = h.register(7, "a");
    let mut client = h.client();
    let text = "line one\n  line two [Image #3]";
    let wrapped = format!("<pasted_content id=\"01ea\">\n{text}\n</pasted_content id=\"01ea\">\n");
    for prompt in [text, &wrapped] {
        let body = json!({"hook_event_name": "UserPromptSubmit", "prompt": prompt}).to_string();
        client.request("POST", "/hook/claude", Some(&hook.token), &body);
        assert!(matches!(h.next_event().event, TabEvent::Hook(_)));
        assert_eq!(h.next_event().event, TabEvent::Receipt { prompt: text.into() });
    }
}

#[test]
fn a_curl_style_hook_post_with_expect_continue_works() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    let mut client = h.client();
    let body = json!({"hook_event_name": "AfterAgent", "prompt_response": "ok"}).to_string();
    let head = format!(
        "POST /hook/gemini HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
        hook.token,
        body.len()
    );
    client.send_raw(head.as_bytes());
    let interim = client.read_reply().expect("100 Continue");
    assert_eq!(interim.status, 100);
    client.send_raw(body.as_bytes());
    assert_eq!(client.read_reply().unwrap().status, 200);
    let TabEvent::Hook(event) = h.next_event().event else { panic!("not a hook event") };
    assert_eq!(event.kind, HookKind::TurnDone);
}

fn finding_args(text: &str) -> serde_json::Value {
    json!({"file": "a.rs", "line": 1, "blocking": false, "text": text})
}

fn finding_event(text: &str) -> TabEvent {
    TabEvent::Finding { file: "a.rs".into(), line: 1, blocking: false, text: text.into() }
}

#[test]
fn mcp_over_http_runs_the_handshake_and_the_event_tools() {
    let h = Harness::start();
    let hook = h.register(3, "a");
    let token = Some(hook.token.as_str());
    let mut client = h.client();

    let init = client.request(
        "POST",
        "/mcp",
        token,
        &rpc(1, "initialize", &json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}})),
    );
    assert_eq!(init.status, 200);
    assert_eq!(init.json()["result"]["serverInfo"]["name"], "tidewatch");

    let note = client.request(
        "POST",
        "/mcp",
        token,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert_eq!((note.status, note.body.as_str()), (202, ""));

    let list = client.request("POST", "/mcp", token, &rpc(2, "tools/list", &json!({})));
    assert_eq!(list.json()["result"]["tools"].as_array().unwrap().len(), 8);

    let finding = client.request(
        "POST",
        "/mcp",
        token,
        &call(
            4,
            "report_finding",
            &json!({"file": "a.rs", "line": 9, "blocking": true, "text": "bug"}),
        ),
    );
    assert_eq!(finding.status, 200);

    assert_eq!(
        h.next_event(),
        TabMessage {
            tab_id: 3,
            generation: 0,
            event: TabEvent::Finding {
                file: "a.rs".into(),
                line: 9,
                blocking: true,
                text: "bug".into()
            },
        }
    );

    let job = client.request(
        "POST",
        "/mcp",
        token,
        &call(6, "report_job", &json!({"name": "PR checks", "done": 3, "total": 5})),
    );
    assert_eq!(job.json()["result"]["isError"], false);
    let TabEvent::Job { report } = h.next_event().event else { panic!("a job event") };
    assert_eq!(
        (report.name.as_str(), report.done, report.total),
        ("PR checks", Some(3.0), Some(5.0))
    );

    let get = client.request("GET", "/mcp", token, "");
    assert_eq!(get.status, 405);
    assert_eq!(get.header("allow"), Some("POST"));

    let bad = client.request("POST", "/mcp", token, "{{{");
    assert_eq!(bad.json()["error"]["code"], -32700);
    let unknown = client.request("POST", "/mcp", token, &call(5, "nope", &json!({})));
    assert_eq!(unknown.json()["error"]["code"], -32602);
    h.no_more_events();
}

#[test]
fn a_report_with_an_icon_saves_it_for_a_fresh_tab_with_no_click() {
    let h = Harness::start();
    let hook = h.register(5, "tab-p");
    let report = json!({
        "goal": "Draw a dot",
        "state": "working",
        "now": "Drawing",
        "stages": [
            { "name": "Build", "kind": "build", "status": "active" },
            { "name": "Ship", "kind": "ship", "status": "todo" }
        ],
        "name": "draw-a-dot",
        "icon": {"icon": "circle", "color": "teal", "reason": "a dot"},
    });
    let reply =
        h.client().request("POST", "/mcp", Some(&hook.token), &call(2, "update_progress", &report));
    assert_eq!(reply.json()["result"]["isError"], false, "{}", reply.body);
    assert!(h.notes_file("tab-p").with_file_name("avatar.json").exists());
}

#[test]
fn a_removed_tool_answers_over_http_with_the_one_that_took_its_place() {
    let h = Harness::start();
    let hook = h.register(5, "tab-p");
    let body = call(3, "reply_to_note", &json!({"id": 1, "text": "ok"}));
    let reply = h.client().request("POST", "/mcp", Some(&hook.token), &body).json();
    assert_eq!(reply["result"]["isError"], true);
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("`notes` took its place") && text.contains("action \"reply\""), "{text}");
}

fn prompt_context(h: &Harness, token: &str) -> String {
    let body = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "prompt": "hi"});
    let reply = h.client().request("POST", "/hook/claude", Some(token), &body.to_string());
    reply.json()["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_owned()
}

#[test]
fn an_agent_that_ran_through_an_update_hears_once_what_changed_and_a_fresh_one_never() {
    let h = Harness::start();
    let fresh = h.register(1, "fresh");
    assert_eq!(prompt_context(&h, &fresh.token), "");

    let token = taken_over(&h, 2);
    let told = prompt_context(&h, &token);
    assert!(told.starts_with("Tidewatch was updated to "), "{told}");
    assert!(told.contains("`reply_to_note` is now `notes`"), "{told}");
    assert_eq!(prompt_context(&h, &token), "");

    let handed_on = h.listener.credential_of(2).unwrap();
    assert!(handed_on.is_outdated());
    h.listener.adopt_tab(2, &handed_on);
    assert_eq!(prompt_context(&h, &token), "", "a restart of the same version is no news");
}

#[test]
fn a_report_is_saved_in_the_tab_folder_reaches_the_app_and_is_read_back_by_a_new_process() {
    let h = Harness::start();
    let hook = h.register(5, "tab-p");
    let token = Some(hook.token.as_str());
    let mut client = h.client();
    let report = json!({
        "goal": "Add search",
        "state": "working",
        "now": "Reading",
        "stages": [
            { "name": "Plan", "kind": "understand", "status": "active" },
            { "name": "Build", "kind": "build", "status": "todo" }
        ],
        "steps": [
            { "stage": "Plan", "text": "read", "status": "active" },
            { "stage": "Plan", "text": "decide", "status": "todo" }
        ],
    });
    let reply = client.request("POST", "/mcp", token, &call(1, "update_progress", &report));
    assert_eq!(reply.status, 200);
    let text = reply.json()["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "saved: phase 1 Plan, 0/2 done");
    assert_eq!(lines.len(), 1, "{text}");
    let message = h.next_event();
    assert_eq!((message.tab_id, message.generation), (5, 0));
    let TabEvent::Progress { ledger: sent } = message.event else { panic!("not a ledger") };
    assert_eq!(sent.goal, "Add search");
    assert_eq!(sent.counts().total, 2);
    let file = h.paths.progress_file(Path::new(REPO), "tab-p");
    assert!(std::fs::read_to_string(&file).unwrap().contains("Add search"));

    let credential = h.listener.credential_of(5).unwrap();
    let port = h.listener.port();
    let paths = h.paths.clone();
    drop(h.listener);
    let (listener, _events) =
        Listener::start_on_port(port, paths, Box::new(|| {}), Duration::from_secs(5)).unwrap();
    listener.adopt_tab(9, &credential);
    let mut client = Client::connect(format!("127.0.0.1:{port}").parse().unwrap());
    let read = client.request(
        "POST",
        "/mcp",
        Some(&credential.token),
        &call(2, "get_progress", &json!({})),
    );
    let report: serde_json::Value =
        serde_json::from_str(read.json()["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(report["goal"], "Add search");
    assert_eq!(report["stages"][0]["name"], "Plan");
}

#[test]
fn notes_round_trip_over_http_through_the_temp_home() {
    use kelp_core::review::{Anchor, Comment, Side};
    use tidewatch_core::notes::Notes;
    let h = Harness::start();
    let hook = h.register(1, "tab-a");
    let file = h.notes_file("tab-a");
    let mut notes = Notes::default();
    let anchor = Anchor {
        side: Side::New,
        line_hint: 4,
        text: "x".into(),
        before: vec![],
        after: vec![],
        span: 0,
        block: vec![],
    };
    let id = notes.add(
        "src/a.rs",
        None,
        anchor,
        Comment { author: "You".into(), time: 5, body: "rename".into() },
    );
    notes.save(&file).unwrap();

    let mut client = h.client();
    let token = Some(hook.token.as_str());
    let listed =
        client.request("POST", "/mcp", token, &call(1, "notes", &json!({"action": "list"})));
    let text = listed.json()["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    let threads: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(threads[0]["comments"][0]["body"], "rename");

    let reply = client.request(
        "POST",
        "/mcp",
        token,
        &call(2, "notes", &json!({"action": "reply", "id": id, "text": "renamed"})),
    );
    assert_eq!(reply.json()["result"]["isError"], false);
    assert_eq!(
        h.next_event(),
        TabMessage {
            tab_id: 1,
            generation: 0,
            event: TabEvent::NoteReply { note_id: id, text: "renamed".into() }
        }
    );
    let saved = Notes::load(&file);
    assert_eq!(saved.threads[0].comments[1].author, "claude");
    assert_eq!(saved.threads[0].comments[1].body, "renamed");

    let missing = client.request(
        "POST",
        "/mcp",
        token,
        &call(3, "notes", &json!({"action": "reply", "id": 99, "text": "x"})),
    );
    assert_eq!(missing.json()["error"]["code"], -32602);
}

#[test]
fn unregistering_a_tab_revokes_its_token_and_registering_again_rotates_it() {
    let h = Harness::start();
    let first = h.register(1, "a");
    let status = |token: &str| h.client().request("POST", "/hook/claude", Some(token), "{}").status;
    assert_eq!(status(&first.token), 200);
    let second = h.register(1, "a");
    assert_ne!(first.token, second.token);
    assert_eq!(status(&first.token), 401);
    assert_eq!(status(&second.token), 200);
    h.listener.unregister_tab(1);
    assert_eq!(status(&second.token), 401);
}

#[test]
fn messages_carry_the_generation_their_token_registered_with() {
    let h = Harness::start();
    let generation_one = h.register_generation(5, "a", 1);
    let done = |token: &str, text: &str| {
        h.client().request(
            "POST",
            "/mcp",
            Some(token),
            &call(1, "report_finding", &finding_args(text)),
        )
    };
    assert_eq!(done(&generation_one.token, "first").status, 200);
    let generation_two = h.register_generation(5, "a", 2);
    assert_eq!(done(&generation_one.token, "late").status, 401);
    assert_eq!(done(&generation_two.token, "second").status, 200);
    let seen: Vec<(u64, TabEvent)> = std::iter::repeat_with(|| h.next_event())
        .take(2)
        .map(|m| (m.generation, m.event))
        .collect();
    assert_eq!(seen, [(1, finding_event("first")), (2, finding_event("second")),]);
    h.no_more_events();
}

#[test]
fn one_connection_serves_many_requests_and_a_close_header_ends_it() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    let mut client = h.client();
    for n in 0..20 {
        let reply = client.request("POST", "/mcp", Some(&hook.token), &rpc(n, "ping", &json!({})));
        assert_eq!(reply.json()["id"], n);
        assert_eq!(reply.header("connection"), Some("keep-alive"));
    }
    let text = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{{}}",
        hook.token
    );
    client.send_raw(text.as_bytes());
    let last = client.read_reply().unwrap();
    assert_eq!(last.header("connection"), Some("close"));
    assert!(client.read_reply().is_none(), "the server closed the connection");
}

#[test]
fn pipelined_requests_in_one_write_are_answered_in_order() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    let mut client = h.client();
    let one = |id: u64| {
        let body = rpc(id, "ping", &json!({}));
        format!(
            "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            hook.token,
            body.len()
        )
    };
    client.send_raw(format!("{}{}{}", one(1), one(2), one(3)).as_bytes());
    let ids: Vec<Value> =
        (0..3).map(|_| client.read_reply().unwrap().json()["id"].clone()).collect();
    assert_eq!(ids, [json!(1), json!(2), json!(3)]);
}

#[test]
fn a_request_split_into_tiny_writes_still_parses() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    let mut client = h.client();
    let body = rpc(1, "ping", &json!({}));
    let text = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        hook.token,
        body.len()
    );
    for piece in text.as_bytes().chunks(7) {
        client.send_raw(piece);
        client.stream.flush().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(client.read_reply().unwrap().json()["result"], json!({}));
}

#[test]
fn chunked_request_bodies_are_decoded() {
    let h = Harness::start();
    let hook = h.register(1, "a");
    let mut client = h.client();
    let body = call(1, "report_finding", &finding_args("chunked hello"));
    let (first, second) = body.split_at(body.len() / 2);
    let text = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nTransfer-Encoding: chunked\r\n\r\n{:x};ext=1\r\n{first}\r\n{:X}\r\n{second}\r\n0\r\nTrailer: x\r\n\r\n",
        hook.token,
        first.len(),
        second.len()
    );
    client.send_raw(text.as_bytes());
    assert_eq!(client.read_reply().unwrap().json()["result"]["isError"], false);
    assert_eq!(h.next_event().event, finding_event("chunked hello"));
    let bad = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        hook.token
    );
    let mut second_client = h.client();
    second_client.send_raw(bad.as_bytes());
    assert_eq!(second_client.read_reply().unwrap().status, 400);
}

#[test]
fn malformed_and_oversized_requests_are_refused_without_killing_the_server() {
    let h = Harness::start();
    let hook = h.register(1, "a");

    let mut garbage = h.client();
    garbage.send_raw(b"this is not http\r\n\r\n");
    assert_eq!(garbage.read_reply().unwrap().status, 400);

    let mut huge_head = h.client();
    huge_head
        .send_raw(format!("POST /mcp HTTP/1.1\r\nX-Pad: {}\r\n", "a".repeat(20_000)).as_bytes());
    assert_eq!(huge_head.read_reply().unwrap().status, 431);

    let mut huge_body = h.client();
    huge_body.send_raw(
        format!(
            "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: 999999999\r\n\r\n",
            hook.token
        )
        .as_bytes(),
    );
    assert_eq!(huge_body.read_reply().unwrap().status, 413);

    let mut unauthorised_huge = h.client();
    unauthorised_huge.send_raw(b"POST /mcp HTTP/1.1\r\nContent-Length: 999999999\r\n\r\n");
    assert_eq!(unauthorised_huge.read_reply().unwrap().status, 401);

    let mut bad_length = h.client();
    bad_length.send_raw(
        format!(
            "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: -1\r\n\r\n",
            hook.token
        )
        .as_bytes(),
    );
    assert_eq!(bad_length.read_reply().unwrap().status, 400);

    let mut abrupt = h.client();
    abrupt.send_raw(
        format!(
            "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: 50\r\n\r\nshort",
            hook.token
        )
        .as_bytes(),
    );
    drop(abrupt);

    let mut healthy = h.client();
    assert_eq!(
        healthy.request("POST", "/mcp", Some(&hook.token), &rpc(1, "ping", &json!({}))).status,
        200
    );
    h.no_more_events();
}

#[test]
fn many_tabs_talking_at_once_keep_their_events_apart() {
    let h = Harness::start();
    let addr = h.addr();
    let hooks: Vec<(u64, HookListener)> =
        (0..8).map(|n| (n, h.register(n, &format!("tab-{n}")))).collect();
    std::thread::scope(|scope| {
        for (tab_id, hook) in &hooks {
            scope.spawn(move || {
                let mut client = Client::connect(addr);
                for round in 0..10 {
                    let text = format!("tab {tab_id} round {round}");
                    let reply = client.request(
                        "POST",
                        "/mcp",
                        Some(&hook.token),
                        &call(round, "report_finding", &finding_args(&text)),
                    );
                    assert_eq!(reply.status, 200);
                }
            });
        }
    });
    let mut per_tab = std::collections::BTreeMap::<u64, Vec<String>>::new();
    for _ in 0..80 {
        let message = h.next_event();
        let TabEvent::Finding { text, .. } = message.event else { panic!("unexpected event") };
        per_tab.entry(message.tab_id).or_default().push(text);
    }
    assert_eq!(per_tab.len(), 8);
    for (tab_id, summaries) in per_tab {
        let want: Vec<String> =
            (0..10).map(|round| format!("tab {tab_id} round {round}")).collect();
        assert_eq!(summaries, want, "tab {tab_id}");
    }
    assert_eq!(h.repaints.load(Ordering::SeqCst), 80);
}

#[test]
fn dropping_the_listener_stops_it_from_accepting() {
    let h = Harness::start();
    let addr = h.addr();
    assert!(TcpStream::connect(addr).is_ok());
    drop(h);
    assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err());
}

#[test]
fn a_new_process_serves_the_old_port_and_honours_the_old_tokens_under_new_tab_ids() {
    let old = Harness::start();
    let hook = old.register_generation(3, "a", 4);
    let credential = old.listener.credential_of(3).unwrap();
    assert_eq!(credential.token, hook.token);
    assert_eq!((credential.generation, credential.agent.as_str()), (4, "claude"));
    assert_eq!(credential.notes_file, old.notes_file("a"));
    let port = old.listener.port();

    let busy = Listener::start_on_port(port, old.paths.clone(), Box::new(|| {}), Duration::ZERO);
    assert!(busy.is_err(), "the old process still holds the port");

    let paths = old.paths.clone();
    drop(old.listener);
    let (listener, events) =
        Listener::start_on_port(port, paths, Box::new(|| {}), Duration::from_secs(5)).unwrap();
    listener.adopt_tab(11, &credential);
    let mut client = Client::connect(format!("127.0.0.1:{port}").parse().unwrap());
    let reply = client.request("POST", "/hook/claude", Some(&hook.token), STOP_HOOK);
    assert_eq!(reply.status, 200);
    let message = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((message.tab_id, message.generation), (11, 4));
    assert_eq!(listener.credential_of(11), Some(credential));
}

#[test]
fn adopting_a_credential_replaces_the_tabs_earlier_token() {
    let h = Harness::start();
    let first = h.register(1, "a");
    let credential = tidewatch_core::listener::Credential {
        token: "feedface".into(),
        generation: 0,
        agent: "claude".into(),
        notes_file: h.notes_file("a"),
        repo: PathBuf::new(),
        level: Level::Auto,
        tools: String::new(),
        launched_by: String::new(),
        told_by: String::new(),
    };
    h.listener.adopt_tab(1, &credential);
    let status = |token: &str| h.client().request("POST", "/hook/claude", Some(token), "{}").status;
    assert_eq!(status(&first.token), 401);
    assert_eq!(status("feedface"), 200);
}

fn read_until(client: &mut Client, wanted: &str) -> String {
    let mut seen = std::mem::take(&mut client.carry);
    let mut chunk = [0u8; 1024];
    while !String::from_utf8_lossy(&seen).contains(wanted) {
        let read = client.stream.read(&mut chunk).expect("more of the event stream");
        assert!(read > 0, "closed after {}", String::from_utf8_lossy(&seen));
        seen.extend_from_slice(&chunk[..read]);
    }
    String::from_utf8(seen).unwrap()
}

fn open_event_stream(h: &Harness, token: &str) -> Client {
    let mut client = h.client();
    client.send_raw(
        format!(
            "GET /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nAccept: text/event-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    client
}

fn call_reading_events(h: &Harness, token: &str) -> Reply {
    let body = call(1, "get_progress", &json!({}));
    let mut client = h.client();
    client.send_raw(
        format!(
            "POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
    client.read_reply().expect("a reply")
}

const CHANGED: &str = "notifications/tools/list_changed";

/// An agent that ran through an update: its credential carries another version's tool list.
fn taken_over(h: &Harness, tab_id: u64) -> String {
    let token = h.register(tab_id, &format!("tab-{tab_id}")).token;
    let older = h.listener.credential_of(tab_id).unwrap();
    assert!(!older.is_outdated());
    let older = tidewatch_core::listener::Credential {
        tools: String::new(),
        launched_by: String::new(),
        told_by: String::new(),
        ..older
    };
    assert!(older.is_outdated());
    h.listener.adopt_tab(tab_id, &older);
    token
}

#[test]
fn an_agent_that_ran_through_an_update_is_told_once_on_its_event_stream() {
    let h = Harness::start();
    let token = taken_over(&h, 1);
    let mut stream = open_event_stream(&h, &token);
    let news = read_until(&mut stream, CHANGED);
    assert!(news.starts_with("HTTP/1.1 200"), "{news}");
    assert!(news.contains("Content-Type: text/event-stream"), "{news}");

    let mut again = open_event_stream(&h, &token);
    assert!(!read_until(&mut again, ": ready\n\n").contains(CHANGED));
    assert_eq!(call_reading_events(&h, &token).header("content-type"), Some("application/json"));
}

#[test]
fn an_agent_without_an_event_stream_is_told_in_its_next_tool_reply() {
    let h = Harness::start();
    let token = taken_over(&h, 1);
    let told = call_reading_events(&h, &token);
    assert_eq!(told.header("content-type"), Some("text/event-stream"));
    let events: Vec<Value> = told
        .body
        .split("\n\n")
        .filter_map(|event| event.strip_prefix("data: "))
        .map(|json| serde_json::from_str(json).unwrap())
        .collect();
    assert_eq!(events[0]["method"], CHANGED);
    assert_eq!(events[1]["id"], 1, "the answer itself still arrives");
    let next = call_reading_events(&h, &token);
    assert_eq!(
        (next.header("content-type"), &next.json()["id"]),
        (Some("application/json"), &json!(1))
    );
}

#[test]
fn a_freshly_started_agent_hears_of_no_tool_change() {
    let h = Harness::start();
    let token = h.register(1, "a").token;
    let mut stream = open_event_stream(&h, &token);
    assert!(!read_until(&mut stream, ": ready\n\n").contains(CHANGED));
    assert_eq!(call_reading_events(&h, &token).header("content-type"), Some("application/json"));
}

const STOP_HOOK: &str =
    r#"{"hook_event_name":"Stop","session_id":"s1","last_assistant_message":"x"}"#;

fn ask_args() -> Value {
    json!({"questions": [
        {"question": "Where should the retry count live?", "options": [
            {"label": "On the stage (Recommended)"}, {"label": "On the run"}]},
        {"question": "Which tests should retry?", "multi_select": true, "options": [
            {"label": "Unit"}, {"label": "Integration"}]},
    ]})
}

fn ask_in_background(
    h: &Harness,
    token: &str,
    id: u64,
) -> std::thread::JoinHandle<(Client, Reply)> {
    let (addr, token) = (h.addr(), token.to_owned());
    std::thread::spawn(move || {
        let mut client = Client::connect(addr);
        let reply =
            client.request("POST", "/mcp", Some(&token), &call(id, "ask_user", &ask_args()));
        (client, reply)
    })
}

#[test]
fn a_held_ask_user_call_answers_when_the_user_does_and_the_connection_lives_on() {
    use tidewatch_core::question::{Given, Reply as Answer};
    let h = Harness::start();
    let hook = h.register_asking(11, "tab-ask");
    let waiting = ask_in_background(&h, &hook.token, 1);
    let message = h.next_event();
    assert_eq!(message.tab_id, 11);
    let TabEvent::Ask { questions, reply } = message.event else { panic!("not an ask") };
    assert_eq!(questions.len(), 2);
    std::thread::sleep(Duration::from_millis(700));
    assert!(!waiting.is_finished(), "the call is held until the user answers");
    let given = vec![
        Given { picked: vec![0], other: None },
        Given { picked: vec![1], other: Some("doc tests".into()) },
    ];
    assert!(reply.send(Answer::Answered(given)));
    let (mut client, answered) = waiting.join().unwrap();
    assert_eq!(answered.status, 200);
    assert_eq!(
        answered.json()["result"]["content"][0]["text"],
        "Q: Where should the retry count live?\nA: On the stage\n\nQ: Which tests should retry?\nA: Integration, doc tests"
    );
    let ping = client.request("POST", "/mcp", Some(&hook.token), &rpc(2, "ping", &json!({})));
    assert_eq!(ping.status, 200);
}

#[test]
fn an_ask_user_call_nobody_answers_ends_at_the_timeout_and_the_card_can_still_send_a_late_answer() {
    use tidewatch_core::question::Reply as Answer;
    let h = Harness::start();
    h.listener.set_ask_timeout(Duration::from_millis(600));
    let hook = h.register_asking(12, "tab-late");
    let waiting = ask_in_background(&h, &hook.token, 1);
    let TabEvent::Ask { reply, questions } = h.next_event().event else { panic!("not an ask") };
    let (_, timed_out) = waiting.join().unwrap();
    assert_eq!(timed_out.status, 200);
    assert_eq!(timed_out.json()["result"]["isError"], false);
    assert_eq!(
        timed_out.json()["result"]["content"][0]["text"],
        tidewatch_core::question::TIMED_OUT_TEXT
    );
    assert!(!reply.send(Answer::Skipped), "the call is over, so the app types the answer instead");
    assert_eq!(questions.len(), 2);
}

#[test]
fn an_ask_user_call_whose_client_hung_up_stops_waiting() {
    use tidewatch_core::question::Reply as Answer;
    let h = Harness::start();
    let hook = h.register_asking(13, "tab-gone");
    let mut client = h.client();
    let body = call(1, "ask_user", &ask_args());
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        hook.token,
        body.len()
    );
    client.send_raw(request.as_bytes());
    let TabEvent::Ask { reply, .. } = h.next_event().event else { panic!("not an ask") };
    drop(client);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!reply.send(Answer::Skipped), "the listener never noticed the hang-up");
}

fn permission_in_background(
    h: &Harness,
    token: &str,
    agent: &str,
    payload: &Value,
) -> std::thread::JoinHandle<Reply> {
    let (addr, token, path, body) =
        (h.addr(), token.to_owned(), format!("/hook/{agent}"), payload.to_string());
    std::thread::spawn(move || Client::connect(addr).request("POST", &path, Some(&token), &body))
}

fn question_request() -> Value {
    json!({"session_id": "s", "hook_event_name": "PermissionRequest", "transcript_path": "/t/s.jsonl",
        "tool_name": "AskUserQuestion", "permission_suggestions": [],
        "tool_input": {"questions": [{"question": "Where?", "multiSelect": false,
            "options": [{"label": "Stage"}, {"label": "Live"}]}]}})
}

#[test]
fn a_held_claude_permission_request_answers_with_what_the_owner_decided() {
    use tidewatch_core::permission_answer::Decision;
    use tidewatch_core::question::Given;
    let h = Harness::start();
    let hook = h.register(21, "tab-perm");
    let waiting = permission_in_background(&h, &hook.token, "claude", &question_request());
    let status = h.next_event();
    let TabEvent::Hook(status) = status.event else { panic!("the status comes first") };
    assert!(matches!(status.kind, HookKind::ToolPermission(_)));
    let TabEvent::Permission { key, tool, input, reply, always } = h.next_event().event else {
        panic!("not a held permission")
    };
    assert_eq!(tool, "AskUserQuestion");
    assert_eq!(always, None, "Claude suggested no rule");
    assert!(key.starts_with("AskUserQuestion\n"));
    std::thread::sleep(Duration::from_millis(700));
    assert!(!waiting.is_finished(), "the hook is held until the owner decides");
    assert!(reply.send(Decision::Answer(vec![Given { picked: vec![1], other: None }])));
    let answered = waiting.join().unwrap();
    assert_eq!(answered.status, 200);
    let decision = &answered.json()["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "allow");
    assert_eq!(decision["updatedInput"]["answers"], json!({"Where?": "Live"}));
    assert_eq!(decision["updatedInput"]["questions"], input["questions"]);
    assert!(!reply.send(Decision::Allow), "the request is over");
}

#[test]
fn always_answers_the_held_request_with_the_rule_claude_suggested() {
    let h = Harness::start();
    let hook = h.register(25, "tab-perm-always");
    let npm = include_str!("fixtures/claude_permission_requests.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|request| request["tool_input"]["command"] == "npm install --dry-run ./nothing")
        .unwrap();
    let waiting = permission_in_background(&h, &hook.token, "claude", &npm);
    let _status = h.next_event();
    let TabEvent::Permission { always, reply, .. } = h.next_event().event else {
        panic!("not held")
    };
    let always = always.expect("Claude suggested a rule");
    assert_eq!(always.label(), "Always: npm install *");
    assert!(reply.send(always.decision()));
    let decision = &waiting.join().unwrap().json()["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "allow");
    assert_eq!(decision["updatedPermissions"], npm["permission_suggestions"]);
}

#[test]
fn a_held_permission_request_nobody_answers_leaves_claudes_dialog_to_decide() {
    use tidewatch_core::permission_answer::Decision;
    let h = Harness::start();
    h.listener.set_ask_timeout(Duration::from_millis(600));
    let hook = h.register(22, "tab-perm-late");
    let bash = json!({"session_id": "s", "hook_event_name": "PermissionRequest",
        "tool_name": "Bash", "tool_input": {"command": "rm -rf build"}});
    let waiting = permission_in_background(&h, &hook.token, "claude", &bash);
    let _status = h.next_event();
    let TabEvent::Permission { reply, .. } = h.next_event().event else { panic!("not held") };
    let timed_out = waiting.join().unwrap();
    assert_eq!((timed_out.status, timed_out.body.as_str()), (200, "{}"));
    assert!(!reply.send(Decision::Allow), "the app falls back to the keys");
}

#[test]
fn a_permission_request_the_tab_lets_go_of_answers_at_once() {
    let h = Harness::start();
    let hook = h.register(23, "tab-perm-drop");
    let waiting = permission_in_background(&h, &hook.token, "claude", &question_request());
    let _status = h.next_event();
    let TabEvent::Permission { reply, .. } = h.next_event().event else { panic!("not held") };
    drop(reply);
    let dropped = waiting.join().unwrap();
    assert_eq!((dropped.status, dropped.body.as_str()), (200, "{}"));
}

#[test]
fn only_claudes_permission_request_is_held() {
    let h = Harness::start();
    let hook = h.register_agent(24, "tab-codex", 0, "codex");
    let bash = json!({"session_id": "s", "hook_event_name": "PermissionRequest",
        "tool_name": "Bash", "tool_input": {"command": "ls"}});
    let reply = h.client().request("POST", "/hook/codex", Some(&hook.token), &bash.to_string());
    assert_eq!((reply.status, reply.body.as_str()), (200, "{}"));
    let TabEvent::Hook(_) = h.next_event().event else { panic!("only the status") };
    h.no_more_events();
}

#[test]
fn links_sent_with_a_report_are_saved_in_the_tab_folder_and_reach_the_app() {
    use tidewatch_core::link_store;
    use tidewatch_core::paths::links_file_beside;
    let h = Harness::start();
    let hook = h.register(6, "tab-l");
    let token = Some(hook.token.as_str());
    let mut client = h.client();
    let report = |links: serde_json::Value| {
        json!({
            "goal": "Pick a split",
            "state": "working",
            "now": "Comparing",
            "stages": [
                { "name": "Compare", "kind": "research", "status": "active" },
                { "name": "Build", "kind": "build", "status": "todo" }
            ],
            "steps": [{ "stage": "Compare", "text": "Read", "status": "active" }],
            "links": links,
        })
    };
    let first = report(json!([
        { "url": "https://claude.ai/artifact/abc", "title": "Split options", "for": "the pick" },
        { "url": "https://github.com/o/r/pull/42", "title": "#42 dashboard" },
    ]));
    let reply = client.request("POST", "/mcp", token, &call(1, "update_progress", &first));
    assert_eq!(reply.json()["result"]["isError"], false, "{}", reply.json());
    let TabEvent::Links { links } = h.next_event().event else { panic!("not links") };
    assert_eq!(links.len(), 2);
    assert!(matches!(h.next_event().event, TabEvent::Progress { .. }));

    let file = links_file_beside(&h.paths.progress_file(Path::new(REPO), "tab-l"));
    let saved = link_store::load(&file).unwrap();
    assert_eq!(saved.links[0].url, "https://claude.ai/artifact/abc");
    assert_eq!(saved.links[0].note.as_deref(), Some("the pick"));

    let second =
        report(json!([{ "url": "https://docs.google.com/document/d/1", "title": "Export" }]));
    client.request("POST", "/mcp", token, &call(2, "update_progress", &second));
    assert_eq!(link_store::load(&file).unwrap().len(), 3, "a later report drops nothing");

    let bad = report(json!([{ "url": "javascript:alert(1)", "title": "x" }]));
    let reply = client.request("POST", "/mcp", token, &call(3, "update_progress", &bad));
    assert_eq!(reply.json()["result"]["isError"], true);
    let text = reply.json()["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    assert!(
        text.contains("links[0].url \"javascript:alert(1)\" must be an http or https link"),
        "{text}"
    );
    assert_eq!(link_store::load(&file).unwrap().len(), 3);
}

fn github_request(
    client: &mut Client,
    method: &str,
    path: &str,
    event: &str,
    signature: Option<&str>,
    body: &str,
) -> Reply {
    let signature = signature.map_or_default(|s| format!("X-Hub-Signature-256: {s}\r\n"));
    let text = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-GitHub-Event: {event}\r\n{signature}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    client.send_raw(text.as_bytes());
    client.read_reply().expect("the server answered")
}

#[test]
fn github_deliveries_need_the_repo_token_in_the_path_and_a_good_signature() {
    use tidewatch_core::events::RepoEvent;
    use tidewatch_core::github_hook::signature_header;

    let h = Harness::start();
    let hook = h.listener.register_repo("acme/web");
    let path = hook.url.strip_prefix(&h.listener.base_url()).unwrap().to_owned();
    let body = r#"{"pull_request": {"number": 3, "head": {"ref": "agent/calm"}}}"#;
    let good = signature_header(&hook.secret, body.as_bytes());
    let mut client = h.client();

    let unknown = github_request(&mut client, "POST", "/github/nope", "push", Some(&good), body);
    assert_eq!(unknown.status, 401);
    let mut client = h.client();
    let bearer = client.request("POST", &path, Some("x"), body);
    assert_eq!(bearer.status, 401, "a bearer token never opens the path route when unsigned");

    let mut client = h.client();
    let get = github_request(&mut client, "GET", &path, "push", Some(&good), "");
    assert_eq!(get.status, 405);
    let bad = github_request(&mut client, "POST", &path, "pull_request", Some("sha256=00"), body);
    assert_eq!(bad.status, 401);
    let none = github_request(&mut client, "POST", &path, "pull_request", None, body);
    assert_eq!(none.status, 401);
    assert_eq!(h.listener.drain_github().len(), 0);

    let ok = github_request(&mut client, "POST", &path, "pull_request", Some(&good), body);
    assert_eq!(ok.status, 200);
    let got = h.listener.drain_github();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].repo, "acme/web");
    assert!(matches!(&got[0].event, RepoEvent::News(hit) if hit.numbers == [3]));
    assert!(h.events.try_recv().is_err(), "no tab hears a repo delivery");

    h.listener.unregister_repo("acme/web");
    let mut client = h.client();
    let revoked = github_request(&mut client, "POST", &path, "pull_request", Some(&good), body);
    assert_eq!(revoked.status, 401);
}

#[test]
fn the_listener_remembers_whether_the_owner_is_away() {
    let h = Harness::start();
    assert!(!h.listener.is_away());
    h.listener.set_away(true);
    assert!(h.listener.is_away());
    h.listener.set_away(false);
    assert!(!h.listener.is_away());
}

#[test]
fn the_presence_a_launching_agent_is_told_follows_away_and_the_kept_awake_mac() {
    let h = Harness::start();
    assert_eq!(h.listener.presence(), Presence::default());
    h.listener.set_away(true);
    h.listener.set_kept_awake(true);
    assert_eq!(h.listener.presence(), Presence { away: true, kept_awake: true });
    h.listener.set_away(false);
    assert_eq!(h.listener.presence(), Presence { away: false, kept_awake: true });
}

#[test]
fn ask_user_while_away_answers_at_once_and_a_flip_during_a_wait_ends_the_held_call() {
    use tidewatch_core::question::AWAY_TEXT;
    let h = Harness::start();
    let hook = h.register_asking(13, "tab-away");
    h.listener.set_away(true);
    let (_, at_once) = ask_in_background(&h, &hook.token, 1).join().unwrap();
    assert_eq!(at_once.json()["result"]["content"][0]["text"], AWAY_TEXT);

    h.listener.set_away(false);
    let waiting = ask_in_background(&h, &hook.token, 2);
    let TabEvent::Ask { reply, .. } = h.next_event().event else { panic!("not an ask") };
    std::thread::sleep(Duration::from_millis(300));
    assert!(!waiting.is_finished(), "held while the owner is here");
    h.listener.set_away(true);
    let (_, ended) = waiting.join().unwrap();
    assert_eq!(ended.json()["result"]["content"][0]["text"], AWAY_TEXT);
    assert!(reply.has_ended());
}
