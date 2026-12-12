//! The local listener (PLAN.md, D5 and D6): one HTTP server on `127.0.0.1:0` that every agent tab
//! reports to.
//!
//! - `POST /hook/<agent>` takes a hook payload and emits [`TabEvent::Hook`] when it carries a status.
//!   Claude's `PermissionRequest` is also held as [`TabEvent::Permission`] until the owner decides.
//! - `POST /github/<repo token>` takes a repo's GitHub webhook deliveries ([`crate::github_hooks`]): no bearer, the path token and the signature are the check.
//! - `POST /mcp` is the Tidewatch MCP server ([`crate::mcp`]). `GET /mcp` is its event stream, which
//!   tells an agent that its tool list changed after an update; the other methods get 405.
//! - Every request needs `Authorization: Bearer <token>`. Tokens are per tab: [`Listener::register_tab`]
//!   makes one, [`Listener::unregister_tab`] revokes it. Anything else is 401, including unknown paths.
//!
//! The server is hand-rolled on `std::net` with `httparse` for the request head: HTTP/1.1 keep-alive,
//! `Content-Length` and chunked bodies, `Expect: 100-continue`, head and body size caps, one thread per
//! connection. That is about the size of the glue a crate would need, and it keeps the unmaintained
//! `tiny_http` out. Events leave through an `mpsc` channel plus a repaint callback, so the UI never
//! waits on a socket.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agents::Level;
use crate::avatar_ask::{self, Face};
use crate::avatar_store;
use crate::background;
use crate::context_refresh::{self, Why};
use crate::events::{Repaint, RepoMessage, TabEvent, TabMessage};
use crate::github_hooks::{self, Answer, GithubHooks, RepoHook};
use crate::launch::HookListener;
use crate::mcp::{AskWait, McpReply, Offer, TOOLS_CHANGED, ToolCtx, handle_post};
use crate::paths::{
    TidewatchPaths, avatar_asked_file_beside, avatar_file_beside, progress_file_beside,
};
use crate::permission_answer::{self, Always, PermissionReply};
use crate::prompt_answer;
use crate::status::{parse_hook, scheduled_from_hook, tool_key_of};
use crate::user_markup;
use crate::workflow_detect;

/// The hook agent whose `UserPromptSubmit` answer reaches the model as context.
const PROMPT_ANSWERING_AGENT: &str = "claude";

/// Where the listener binds: loopback only, a random free port (PLAN.md, Constants).
const HOOK_BIND: &str = "127.0.0.1:0";
const MAX_HEAD_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 1024;
const MAX_CONNECTIONS: usize = 256;
const IDLE_TIMEOUT: Duration = Duration::from_secs(75);
const STREAM_PING: Duration = Duration::from_mins(1);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const TOKEN_BYTES: usize = 16;
const PORT_RETRY: Duration = Duration::from_millis(50);
/// How long a held `ask_user` call waits for the user before the agent is told to take the reversible or recommended option and list it in Needs you. A held `PermissionRequest` waits as long, then leaves Claude's own dialog to decide.
pub const ASK_TIMEOUT: Duration = Duration::from_mins(30);
const ASK_POLL: Duration = Duration::from_millis(500);

/// Who a token belongs to.
#[derive(Clone, Debug)]
pub struct TabRegistration {
    /// The app's id for the tab; every [`TabMessage`] carries it.
    pub tab_id: u64,
    /// The agent id (`claude`, `gemini`, ...). Signs the agent's replies in the notes.
    pub agent: String,
    /// The repository the tab belongs to, and the tab's state name: together they pick `notes.json`.
    pub repo: PathBuf,
    pub tab: String,
    /// The permission level the agent starts with. It decides which tools the tab gets.
    pub level: Level,
    /// Stamped on every message the token's holder sends. A tab that starts a new agent in place of
    /// the old one registers again with a higher number, so the app can tell the old agent's late
    /// messages apart. Tabs that never swap their agent use 0.
    pub generation: u64,
}

/// What a running agent holds that another process must honour for the agent to keep reporting:
/// the token its launch baked in, and what the token stands for. A restart that keeps the agent
/// running carries it to the new process, which adopts it under the tab's new id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub token: String,
    pub generation: u64,
    pub agent: String,
    pub notes_file: PathBuf,
    /// Missing in a credential an older version saved: the workflow rules are then the defaults.
    #[serde(default)]
    pub repo: PathBuf,
    /// Missing in a credential an older version saved: new commands then ask first.
    #[serde(default = "ask_level")]
    pub level: Level,
    /// The tool list the agent loaded, see [`Offer::fingerprint`]. Empty for an older version.
    #[serde(default)]
    pub tools: String,
    /// The Tidewatch version that launched the agent. Empty for an older version.
    #[serde(default)]
    pub launched_by: String,
    /// The version that last told the agent about an update. Empty when none did.
    #[serde(default)]
    pub told_by: String,
}

impl Credential {
    /// The agent runs with the arguments and launch text of another Tidewatch version.
    #[must_use]
    pub fn is_outdated(&self) -> bool {
        launched_elsewhere(&self.launched_by)
    }
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn launched_elsewhere(launched_by: &str) -> bool {
    launched_by != VERSION
}

fn ask_level() -> Level {
    Level::Ask
}

struct Entry {
    tab_id: u64,
    generation: u64,
    agent: String,
    notes_file: PathBuf,
    repo: PathBuf,
    level: Level,
    /// The fingerprint of the tool list the agent holds.
    tools: Mutex<String>,
    launched_by: String,
    told_by: Mutex<String>,
}

impl Entry {
    fn fingerprint(&self) -> String {
        Offer { agent: &self.agent, level: self.level }.fingerprint()
    }

    /// Whether the agent still holds another version's tool list. Asking marks it as told, so the
    /// agent hears about the change once.
    fn take_tools_changed(&self) -> bool {
        let today = self.fingerprint();
        let mut held = self.tools.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *held != today;
        *held = today;
        changed
    }

    /// Whether the agent runs with another version's launch text and this version has not told it
    /// yet. Asking marks it as told.
    fn take_update_news(&self) -> bool {
        let mut told = self.told_by.lock().unwrap_or_else(PoisonError::into_inner);
        let due = launched_elsewhere(&self.launched_by) && *told != VERSION;
        VERSION.clone_into(&mut told);
        due
    }
}

struct Shared {
    paths: TidewatchPaths,
    tabs: Mutex<HashMap<String, Arc<Entry>>>,
    events: Sender<TabMessage>,
    repaint: Repaint,
    notes_lock: Mutex<()>,
    ask_timeout_ms: AtomicU64,
    away: AtomicBool,
    kept_awake: AtomicBool,
    stopped: AtomicBool,
    avatar_ask_lock: Mutex<()>,
    avatar_ask_exempt: Mutex<HashSet<u64>>,
    service_lines: Mutex<HashMap<u64, String>>,
    service_told: Mutex<HashMap<u64, String>>,
    resumes_due: Mutex<HashMap<u64, Why>>,
    github: GithubHooks,
}

impl Shared {
    fn entry(&self, token: &str) -> Option<Arc<Entry>> {
        self.tabs.lock().unwrap_or_else(PoisonError::into_inner).get(token).cloned()
    }

    fn emit(&self, entry: &Entry, event: TabEvent) {
        let _ = self.events.send(TabMessage {
            tab_id: entry.tab_id,
            generation: entry.generation,
            event,
        });
        (self.repaint)();
    }
}

/// The running server. Dropping it stops accepting connections.
pub struct Listener {
    shared: Arc<Shared>,
    github: Mutex<Receiver<RepoMessage>>,
    paths: TidewatchPaths,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl Listener {
    /// Binds `127.0.0.1:0` and starts serving on background threads. The returned receiver gets every
    /// event; `repaint` is called after each one is queued. An `Err` means the bind failed: the app
    /// falls back to the terminal and process layers of the status (PLAN.md, Failure model).
    pub fn start(
        paths: TidewatchPaths,
        repaint: Repaint,
    ) -> io::Result<(Self, Receiver<TabMessage>)> {
        Self::start_on(TcpListener::bind(HOOK_BIND)?, paths, repaint)
    }

    /// Binds the loopback port an earlier process served, which is the one a running agent's launch
    /// has in its hook and MCP addresses. The earlier process may still be shutting down, so a
    /// busy port is tried again until `patience` runs out.
    pub fn start_on_port(
        port: u16,
        paths: TidewatchPaths,
        repaint: Repaint,
        patience: Duration,
    ) -> io::Result<(Self, Receiver<TabMessage>)> {
        let deadline = Instant::now() + patience;
        let listener = loop {
            match TcpListener::bind(("127.0.0.1", port)) {
                Ok(listener) => break listener,
                Err(e) if Instant::now() >= deadline => return Err(e),
                Err(_) => std::thread::sleep(PORT_RETRY),
            }
        };
        Self::start_on(listener, paths, repaint)
    }

    /// How long a held `ask_user` call or Claude permission request waits from now on (30 minutes
    /// unless changed).
    pub fn set_ask_timeout(&self, timeout: Duration) {
        let millis = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.shared.ask_timeout_ms.store(millis, Ordering::SeqCst);
    }

    /// Whether the owner is away, which the question tool reads on each call.
    pub fn set_away(&self, away: bool) {
        self.shared.away.store(away, Ordering::SeqCst);
    }

    /// Whether Tidewatch keeps the Mac awake right now (an Amphetamine session runs).
    pub fn set_kept_awake(&self, kept_awake: bool) {
        self.shared.kept_awake.store(kept_awake, Ordering::SeqCst);
    }

    /// What a launching agent is told about the owner and the Mac.
    #[must_use]
    pub fn presence(&self) -> crate::house_style::Presence {
        crate::house_style::Presence {
            away: self.is_away(),
            kept_awake: self.shared.kept_awake.load(Ordering::SeqCst),
        }
    }

    #[must_use]
    pub fn is_away(&self) -> bool {
        self.shared.away.load(Ordering::SeqCst)
    }

    /// The tabs whose prompts never carry the avatar ask: a host that writes nothing must not leave a marker. Replaces the earlier list.
    pub fn exempt_from_avatar_ask(&self, tabs: &[u64]) {
        let mut exempt =
            self.shared.avatar_ask_exempt.lock().unwrap_or_else(PoisonError::into_inner);
        exempt.clear();
        exempt.extend(tabs.iter().copied());
    }

    /// What each tab's next prompt tells it about the repo's services, replacing the earlier
    /// lines. A tab hears a line once, and again only when its text changes.
    pub fn set_service_lines(&self, lines: HashMap<u64, String>) {
        replace_service_lines(&self.shared, lines);
    }

    /// Tells the tab's agent, once, why it was resumed: on Claude's `SessionStart` of the resume,
    /// or on its next prompt when no `SessionStart` arrives first.
    pub fn expect_resume(&self, tab_id: u64, why: Why) {
        self.shared.resumes_due.lock().unwrap_or_else(PoisonError::into_inner).insert(tab_id, why);
    }

    /// The port the listener serves.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    fn start_on(
        listener: TcpListener,
        paths: TidewatchPaths,
        repaint: Repaint,
    ) -> io::Result<(Self, Receiver<TabMessage>)> {
        let addr = listener.local_addr()?;
        let (events, receiver) = channel();
        let (github, github_inbox) = GithubHooks::new();
        let shared = Arc::new(Shared {
            paths: paths.clone(),
            tabs: Mutex::new(HashMap::new()),
            github,
            events,
            repaint,
            notes_lock: Mutex::new(()),
            avatar_ask_lock: Mutex::new(()),
            avatar_ask_exempt: Mutex::new(HashSet::new()),
            service_lines: Mutex::new(HashMap::new()),
            service_told: Mutex::new(HashMap::new()),
            resumes_due: Mutex::new(HashMap::new()),
            away: AtomicBool::new(false),
            kept_awake: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            ask_timeout_ms: AtomicU64::new(
                u64::try_from(ASK_TIMEOUT.as_millis()).unwrap_or(u64::MAX),
            ),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let accept = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::Builder::new()
                .name("tidewatch-listener".into())
                .spawn(move || accept_loop(&listener, &shared, &stop))?
        };
        Ok((
            Self {
                shared,
                github: Mutex::new(github_inbox),
                paths,
                addr,
                stop,
                accept: Some(accept),
            },
            receiver,
        ))
    }

    /// For example `http://127.0.0.1:51234`, no trailing slash.
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Makes a fresh token for the tab and returns what `launch_command` needs. Registering a tab
    /// that already has a token revokes the old one.
    pub fn register_tab(&self, registration: TabRegistration) -> HookListener {
        let token = new_token();
        let tools = Offer { agent: &registration.agent, level: registration.level }.fingerprint();
        let entry = Arc::new(Entry {
            tab_id: registration.tab_id,
            generation: registration.generation,
            agent: registration.agent,
            notes_file: self.paths.notes_file(&registration.repo, &registration.tab),
            repo: registration.repo,
            level: registration.level,
            tools: Mutex::new(tools),
            launched_by: VERSION.to_owned(),
            told_by: Mutex::new(VERSION.to_owned()),
        });
        let mut tabs = self.shared.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        tabs.retain(|_, existing| existing.tab_id != entry.tab_id);
        tabs.insert(token.clone(), entry);
        HookListener { base_url: self.base_url(), token }
    }

    /// The credential the tab's agent reports with, for a process that takes the agent over.
    #[must_use]
    pub fn credential_of(&self, tab_id: u64) -> Option<Credential> {
        let tabs = self.shared.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        tabs.iter().find(|(_, entry)| entry.tab_id == tab_id).map(|(token, entry)| Credential {
            token: token.clone(),
            generation: entry.generation,
            agent: entry.agent.clone(),
            notes_file: entry.notes_file.clone(),
            repo: entry.repo.clone(),
            level: entry.level,
            tools: entry.tools.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            launched_by: entry.launched_by.clone(),
            told_by: entry.told_by.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        })
    }

    /// Honours another process's credential for `tab_id`, so the agent that holds the token keeps
    /// reporting to this tab. Like [`Self::register_tab`], it revokes the tab's earlier tokens.
    pub fn adopt_tab(&self, tab_id: u64, credential: &Credential) {
        let entry = Arc::new(Entry {
            tab_id,
            generation: credential.generation,
            agent: credential.agent.clone(),
            notes_file: credential.notes_file.clone(),
            repo: credential.repo.clone(),
            level: credential.level,
            tools: Mutex::new(credential.tools.clone()),
            launched_by: credential.launched_by.clone(),
            told_by: Mutex::new(credential.told_by.clone()),
        });
        let mut tabs = self.shared.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        tabs.retain(|_, existing| existing.tab_id != tab_id);
        tabs.insert(credential.token.clone(), entry);
    }

    /// Makes the address and secret `gh webhook forward` is started with for `repo`, replacing the
    /// repo's earlier ones.
    #[must_use]
    pub fn register_repo(&self, repo: &str) -> RepoHook {
        let (token, secret) = (new_token(), new_token());
        let url = format!("{}{}{token}", self.base_url(), github_hooks::PATH_PREFIX);
        self.shared.github.register(repo, token, secret.clone());
        RepoHook { url, secret }
    }

    pub fn unregister_repo(&self, repo: &str) {
        self.shared.github.unregister(repo);
    }

    /// The GitHub deliveries that arrived since the last call, oldest first.
    #[must_use]
    pub fn drain_github(&self) -> Vec<RepoMessage> {
        self.github.lock().unwrap_or_else(PoisonError::into_inner).try_iter().collect()
    }

    /// Revokes every token of the tab. Later requests with them get 401.
    pub fn unregister_tab(&self, tab_id: u64) {
        self.shared
            .tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, entry| entry.tab_id != tab_id);
        self.shared.resumes_due.lock().unwrap_or_else(PoisonError::into_inner).remove(&tab_id);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.shared.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

fn new_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; TOKEN_BYTES];
    let from_os = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_ok();
    if !from_os {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let digest = Sha256::digest(format!(
            "{nanos}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        bytes.copy_from_slice(&digest[..TOKEN_BYTES]);
    }
    bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>, stop: &AtomicBool) {
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = ConnectionSlot(Arc::clone(&active));
        let shared = Arc::clone(shared);
        let spawned = std::thread::Builder::new().name("tidewatch-conn".into()).spawn(move || {
            serve(&shared, stream);
            drop(slot);
        });
        drop(spawned);
    }
}

fn authorised(shared: &Shared, head: &Head) -> bool {
    head.bearer.as_deref().is_some_and(|token| shared.entry(token).is_some())
        || github_token(&head.path).is_some_and(|token| shared.github.known(token))
}

fn serve(shared: &Shared, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let _ = stream.set_nodelay(true);
    let mut conn = Conn { stream, buf: Vec::new() };
    loop {
        match read_request(&mut conn, &|head| authorised(shared, head)) {
            Ok(request) => {
                if let Some(token) = stream_token(shared, &request) {
                    hold_event_stream(shared, &token, &mut conn.stream);
                    break;
                }
                let response = route(shared, &request, &conn.stream);
                if write_response(&mut conn.stream, &response, request.keep_alive).is_err()
                    || !request.keep_alive
                {
                    break;
                }
            }
            Err(Fail::Reply(response)) => {
                let _ = write_response(&mut conn.stream, &response, false);
                break;
            }
            Err(Fail::Closed) => break,
        }
    }
    let _ = conn.stream.shutdown(Shutdown::Both);
}

/// The tab token of a request for the event stream: `GET /mcp` from a client that reads one.
fn stream_token(shared: &Shared, request: &Request) -> Option<String> {
    let asks = request.method == "GET" && request.path.split('?').next() == Some("/mcp");
    let token = request.bearer.as_deref().filter(|_| asks && request.takes_events)?;
    shared.entry(token).map(|_| token.to_owned())
}

/// Keeps an agent's event stream open until it hangs up or its tab is gone. The one event it
/// carries is the change of the tool list, sent when the agent holds another version's list.
fn hold_event_stream(shared: &Shared, token: &str, stream: &mut TcpStream) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n: ready\n\n";
    let changed = shared.entry(token).is_some_and(|entry| entry.take_tools_changed());
    let news = if changed { sse_event(TOOLS_CHANGED) } else { String::new() };
    let _ = stream.set_read_timeout(Some(STREAM_PING));
    let mut open = stream.write_all(format!("{head}{news}").as_bytes()).is_ok();
    let mut ignored = [0u8; 256];
    while open {
        open = match stream.read(&mut ignored) {
            Ok(read) => read > 0,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => true,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                !shared.stopped.load(Ordering::SeqCst)
                    && shared.entry(token).is_some()
                    && stream.write_all(b": still here\n\n").is_ok()
            }
            Err(_) => false,
        };
    }
}

fn sse_event(json: &str) -> String {
    format!("data: {json}\n\n")
}

struct Request {
    method: String,
    path: String,
    bearer: Option<String>,
    github_event: Option<String>,
    signature: Option<String>,
    body: Vec<u8>,
    keep_alive: bool,
    takes_events: bool,
}

struct Response {
    status: u16,
    content_type: &'static str,
    extra: Vec<(&'static str, &'static str)>,
    body: String,
}

impl Response {
    fn json(status: u16, body: String) -> Self {
        Self { status, content_type: "application/json", extra: vec![], body }
    }

    fn empty(status: u16) -> Self {
        Self { status, content_type: "text/plain", extra: vec![], body: String::new() }
    }

    fn error(status: u16, message: &str) -> Self {
        Self::json(status, serde_json::json!({ "error": message }).to_string())
    }

    fn unauthorized() -> Self {
        Self {
            extra: vec![("WWW-Authenticate", "Bearer")],
            ..Self::error(401, "missing or unknown bearer token")
        }
    }

    fn method_not_allowed() -> Self {
        Self { extra: vec![("Allow", "POST")], ..Self::error(405, "use POST") }
    }
}

fn github_token(path: &str) -> Option<&str> {
    path.split('?').next()?.strip_prefix(github_hooks::PATH_PREFIX).filter(|t| !t.contains('/'))
}

fn github_route(shared: &Shared, token: &str, request: &Request) -> Response {
    if request.method != "POST" {
        return Response::method_not_allowed();
    }
    let answer = shared.github.deliver(
        token,
        request.github_event.as_deref(),
        request.signature.as_deref(),
        &request.body,
    );
    match answer {
        Answer::Taken => {
            (shared.repaint)();
            Response::json(200, "{}".into())
        }
        Answer::BadSignature => Response::error(401, "bad signature"),
        Answer::BadRequest(message) => Response::error(400, message),
    }
}

fn route(shared: &Shared, request: &Request, stream: &TcpStream) -> Response {
    if let Some(token) = github_token(&request.path) {
        return github_route(shared, token, request);
    }
    let Some(entry) = request.bearer.as_deref().and_then(|token| shared.entry(token)) else {
        return Response::unauthorized();
    };
    let path = request.path.split('?').next().unwrap_or_default();
    if path == "/mcp" {
        return mcp_route(shared, &entry, request, stream);
    }
    match path.strip_prefix("/hook/").filter(|agent| valid_agent_id(agent)) {
        Some(agent) => hook_route(shared, &entry, agent, request, stream),
        None => Response::error(404, "not found"),
    }
}

fn valid_agent_id(agent: &str) -> bool {
    (1..=32).contains(&agent.len())
        && agent.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn hook_route(
    shared: &Shared,
    entry: &Entry,
    agent: &str,
    request: &Request,
    stream: &TcpStream,
) -> Response {
    if request.method != "POST" {
        return Response::method_not_allowed();
    }
    let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&request.body) else {
        return Response::error(400, "the body is not JSON");
    };
    if let Some(signal) = background::from_hook(agent, &payload) {
        shared.emit(entry, TabEvent::Background(signal));
    }
    if let Some(scheduled) = scheduled_from_hook(agent, &payload) {
        shared.emit(entry, TabEvent::Scheduled(scheduled));
    }
    if let Some(event) = parse_hook(agent, &payload) {
        shared.emit(entry, TabEvent::Hook(event));
    }
    if let Some(prompt) = prompt_taken(agent, &payload) {
        shared.emit(entry, TabEvent::Receipt { prompt });
    }
    let reply = session_start_reply(shared, entry, agent, &payload)
        .or_else(|| prompt_reply(shared, entry, agent, &payload))
        .or_else(|| permission_reply(shared, entry, agent, &payload, stream));
    Response::json(200, reply.unwrap_or_else(|| "{}".into()))
}

/// Holds Claude's `PermissionRequest` until the owner decides on the card, the hold runs out, the
/// tab lets go of it or Claude hangs up. `None` (an empty answer) leaves Claude's dialog to decide.
fn permission_reply(
    shared: &Shared,
    entry: &Entry,
    agent: &str,
    payload: &serde_json::Value,
    stream: &TcpStream,
) -> Option<String> {
    let event = payload.get("hook_event_name").and_then(serde_json::Value::as_str);
    if event != Some("PermissionRequest") || agent != PROMPT_ANSWERING_AGENT {
        return None;
    }
    let tool = payload.get("tool_name")?.as_str()?.to_owned();
    let key = tool_key_of(payload)?;
    let input = payload.get("tool_input").cloned().unwrap_or(serde_json::Value::Null);
    let (sender, receiver) = channel();
    let reply = PermissionReply::new(sender);
    let end = reply.end_mark();
    let always = Always::from_payload(payload);
    shared.emit(entry, TabEvent::Permission { key, tool, input: input.clone(), always, reply });
    let hold = Duration::from_millis(shared.ask_timeout_ms.load(Ordering::SeqCst));
    let started = Instant::now();
    let answer = loop {
        match receiver.recv_timeout(ASK_POLL) {
            Ok(decision) => break Some(permission_answer::decision_json(&input, &decision)),
            Err(RecvTimeoutError::Disconnected) => break None,
            Err(RecvTimeoutError::Timeout) => {
                if started.elapsed() >= hold || !client_waits(stream) {
                    break None;
                }
            }
        }
    };
    end.mark();
    answer
}

/// The answer to Claude's `SessionStart` after a resume or a compaction: the refresh line, so the
/// agent knows where it is and what changed before it reads the next message.
fn session_start_reply(
    shared: &Shared,
    entry: &Entry,
    agent: &str,
    payload: &serde_json::Value,
) -> Option<String> {
    let field = |name: &str| payload.get(name).and_then(serde_json::Value::as_str);
    if field("hook_event_name") != Some("SessionStart") || agent != PROMPT_ANSWERING_AGENT {
        return None;
    }
    let why = match field("source") {
        Some("compact") => Why::Compacted,
        Some("resume") => take_resume_due(shared, entry.tab_id).unwrap_or(Why::Resumed),
        _ => return None,
    };
    let line = refresh_line(shared, entry, payload, &why);
    prompt_answer::answer_to("SessionStart", &[&line])
}

fn take_resume_due(shared: &Shared, tab_id: u64) -> Option<Why> {
    shared.resumes_due.lock().unwrap_or_else(PoisonError::into_inner).remove(&tab_id)
}

/// The refresh line for the agent working in the payload's `cwd`, else in the tab's repo.
fn refresh_line(shared: &Shared, entry: &Entry, payload: &serde_json::Value, why: &Why) -> String {
    let folder = payload
        .get("cwd")
        .and_then(serde_json::Value::as_str)
        .map_or_else(|| entry.repo.clone(), PathBuf::from);
    let workflow = workflow_detect::profile_for(&shared.paths, &entry.repo);
    context_refresh::line(why, &context_refresh::gather(&entry.notes_file, &folder, workflow))
}

fn submitted_prompt<'a>(agent: &str, payload: &'a serde_json::Value) -> Option<&'a str> {
    let event = payload.get("hook_event_name").and_then(serde_json::Value::as_str);
    (event == Some("UserPromptSubmit") && agent == PROMPT_ANSWERING_AGENT)
        .then(|| payload.get("prompt").and_then(serde_json::Value::as_str).unwrap_or_default())
}

/// The words of a prompt someone typed, in the shape the transcript shows them. `None` for what
/// Claude Code submits itself, such as the notice of a background task that ended.
fn prompt_taken(agent: &str, payload: &serde_json::Value) -> Option<String> {
    match user_markup::classify(submitted_prompt(agent, payload)?) {
        user_markup::Record::Text(words) => Some(words),
        _ => None,
    }
}

/// The answer to a prompt: the refresh line a resume left due when no `SessionStart` took it, what
/// an update changed for an agent that ran through it, and the repo's services when they changed since the tab last heard. Nothing else rides on a prompt.
/// The owner's first prompt also writes the avatar marker, which keeps the prompt's text for the
/// fallback icon; the marker is written first, so a tab whose state folder
/// cannot be written is not marked on every prompt.
fn prompt_reply(
    shared: &Shared,
    entry: &Entry,
    agent: &str,
    payload: &serde_json::Value,
) -> Option<String> {
    let message = submitted_prompt(agent, payload)?;
    mark_first_prompt(shared, entry, message);
    let refresh =
        take_resume_due(shared, entry.tab_id).map(|why| refresh_line(shared, entry, payload, &why));
    let updated = entry.take_update_news().then(|| {
        context_refresh::line(&Why::updated(&entry.notes_file), &context_refresh::Facts::default())
    });
    let mut contexts: Vec<String> = refresh.into_iter().chain(updated).collect();
    if let Some(line) = service_line_due(shared, entry.tab_id) {
        contexts.push(line);
    }
    prompt_answer::answer(&contexts.iter().map(String::as_str).collect::<Vec<_>>())
}

fn mark_first_prompt(shared: &Shared, entry: &Entry, message: &str) {
    let exempt = shared
        .avatar_ask_exempt
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&entry.tab_id);
    let _one_at_a_time = shared.avatar_ask_lock.lock().unwrap_or_else(PoisonError::into_inner);
    let marker = avatar_asked_file_beside(&entry.notes_file);
    let face = if exempt {
        Face::Fixed
    } else if avatar_store::load(&avatar_file_beside(&entry.notes_file)).is_some() {
        Face::Picture
    } else {
        Face::Letter
    };
    if avatar_ask::due(&avatar_ask::Facts { face, asked: avatar_store::was_asked(&marker) }) {
        let _ = avatar_store::mark_asked_for(&marker, message);
    }
}

fn replace_service_lines(shared: &Shared, lines: HashMap<u64, String>) {
    let mut told = shared.service_told.lock().unwrap_or_else(PoisonError::into_inner);
    told.retain(|tab, _| lines.contains_key(tab));
    *shared.service_lines.lock().unwrap_or_else(PoisonError::into_inner) = lines;
}

fn service_line_due(shared: &Shared, tab: u64) -> Option<String> {
    let line =
        shared.service_lines.lock().unwrap_or_else(PoisonError::into_inner).get(&tab).cloned()?;
    let mut told = shared.service_told.lock().unwrap_or_else(PoisonError::into_inner);
    if told.get(&tab) == Some(&line) {
        return None;
    }
    told.insert(tab, line.clone());
    Some(line)
}

/// Whether the client of `stream` still waits for its reply: false once it has closed the
/// connection. A held `ask_user` call asks while it waits, because nothing reads the socket then.
fn client_waits(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut byte = [0u8; 1];
    let waits = match stream.peek(&mut byte) {
        Ok(read) => read > 0,
        Err(e) => matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted),
    };
    let _ = stream.set_nonblocking(false);
    waits
}

fn mcp_route(shared: &Shared, entry: &Entry, request: &Request, stream: &TcpStream) -> Response {
    if request.method != "POST" {
        return Response::method_not_allowed();
    }
    let alive = || client_waits(stream);
    let progress_file = progress_file_beside(&entry.notes_file);
    let ctx = ToolCtx {
        agent: &entry.agent,
        level: entry.level,
        notes_file: &entry.notes_file,
        notes_lock: &shared.notes_lock,
        progress_file: &progress_file,
        ask: AskWait {
            timeout: Duration::from_millis(shared.ask_timeout_ms.load(Ordering::SeqCst)),
            poll: ASK_POLL,
            alive: &alive,
            away: &|| shared.away.load(Ordering::SeqCst),
        },
    };
    if asks_for(&request.body, "tools/list") {
        entry.take_tools_changed();
    }
    match handle_post(&request.body, &ctx, &|event| shared.emit(entry, event)) {
        McpReply::Json(body)
            if request.takes_events
                && asks_for(&request.body, "tools/call")
                && entry.take_tools_changed() =>
        {
            Response {
                content_type: "text/event-stream",
                body: format!("{}{}", sse_event(TOOLS_CHANGED), sse_event(&body)),
                ..Response::empty(200)
            }
        }
        McpReply::Json(body) => Response::json(200, body),
        McpReply::Accepted => Response::empty(202),
    }
}

fn asks_for(body: &[u8], method: &str) -> bool {
    serde_json::from_slice::<serde_json::Value>(body).is_ok_and(|message| {
        message.get("method").and_then(serde_json::Value::as_str) == Some(method)
    })
}

enum Fail {
    Closed,
    Reply(Response),
}

struct Conn {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl Conn {
    fn fill(&mut self) -> Result<(), Fail> {
        let mut chunk = [0u8; 8192];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Fail::Closed),
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Fail::Closed),
            }
        }
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, Fail> {
        while self.buf.len() < n {
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    fn take_line(&mut self) -> Result<String, Fail> {
        loop {
            if let Some(end) = self.buf.windows(2).position(|w| w == b"\r\n") {
                let line: Vec<u8> = self.buf.drain(..end + 2).take(end).collect();
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
            if self.buf.len() > MAX_LINE_BYTES {
                return Err(bad_request("chunk line too long"));
            }
            self.fill()?;
        }
    }
}

fn bad_request(message: &str) -> Fail {
    Fail::Reply(Response::error(400, message))
}

struct Head {
    method: String,
    path: String,
    content_length: Option<usize>,
    chunked: bool,
    expect_continue: bool,
    bearer: Option<String>,
    github_event: Option<String>,
    signature: Option<String>,
    keep_alive: bool,
    accept: String,
}

fn parse_head(buf: &[u8]) -> Result<Option<(Head, usize)>, Fail> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    let head_len = match parsed.parse(buf) {
        Ok(httparse::Status::Complete(n)) => n,
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(httparse::Error::TooManyHeaders) => {
            return Err(Fail::Reply(Response::error(431, "too many headers")));
        }
        Err(_) => return Err(bad_request("malformed request")),
    };
    let (Some(method), Some(path)) = (parsed.method, parsed.path) else {
        return Err(bad_request("malformed request"));
    };
    let mut head = Head {
        method: method.to_owned(),
        path: path.to_owned(),
        content_length: None,
        chunked: false,
        expect_continue: false,
        bearer: None,
        github_event: None,
        signature: None,
        keep_alive: parsed.version == Some(1),
        accept: String::new(),
    };
    for header in parsed.headers.iter() {
        let value = String::from_utf8_lossy(header.value);
        let value = value.trim();
        match header.name.to_ascii_lowercase().as_str() {
            "content-length" => {
                let length: usize = value.parse().map_err(|_| bad_request("bad Content-Length"))?;
                if head.content_length.is_some_and(|seen| seen != length) {
                    return Err(bad_request("conflicting Content-Length"));
                }
                head.content_length = Some(length);
            }
            "transfer-encoding" => {
                if !value.eq_ignore_ascii_case("chunked") {
                    return Err(bad_request("unsupported Transfer-Encoding"));
                }
                head.chunked = true;
            }
            "expect" => head.expect_continue = value.eq_ignore_ascii_case("100-continue"),
            "accept" => head.accept.push_str(&value.to_ascii_lowercase()),
            "authorization" => head.bearer = bearer_token(value).map(str::to_owned),
            "x-github-event" => head.github_event = Some(value.to_owned()),
            "x-hub-signature-256" => head.signature = Some(value.to_owned()),
            "connection" => {
                for token in value.split(',').map(str::trim) {
                    if token.eq_ignore_ascii_case("close") {
                        head.keep_alive = false;
                    } else if token.eq_ignore_ascii_case("keep-alive") && parsed.version == Some(0)
                    {
                        head.keep_alive = true;
                    }
                }
            }
            _ => {}
        }
    }
    if head.chunked && head.content_length.is_some() {
        return Err(bad_request("both Content-Length and chunked"));
    }
    Ok(Some((head, head_len)))
}

fn bearer_token(value: &str) -> Option<&str> {
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token.trim()).filter(|t| !t.is_empty())
}

fn read_request(conn: &mut Conn, authorised: &dyn Fn(&Head) -> bool) -> Result<Request, Fail> {
    let (head, head_len) = loop {
        if let Some(parsed) = parse_head(&conn.buf)? {
            break parsed;
        }
        if conn.buf.len() > MAX_HEAD_BYTES {
            return Err(Fail::Reply(Response::error(431, "request head too large")));
        }
        conn.fill()?;
    };
    conn.buf.drain(..head_len);
    if !authorised(&head) {
        return Err(Fail::Reply(Response::unauthorized()));
    }
    if head.expect_continue && conn.buf.is_empty() {
        conn.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(|_| Fail::Closed)?;
    }
    let body = if head.chunked {
        read_chunked(conn)?
    } else {
        let length = head.content_length.unwrap_or(0);
        if length > MAX_BODY_BYTES {
            return Err(too_large());
        }
        conn.take(length)?
    };
    Ok(Request {
        method: head.method,
        path: head.path,
        bearer: head.bearer,
        github_event: head.github_event,
        signature: head.signature,
        body,
        keep_alive: head.keep_alive,
        takes_events: head.accept.contains("text/event-stream"),
    })
}

fn too_large() -> Fail {
    Fail::Reply(Response::error(413, "request body too large"))
}

fn read_chunked(conn: &mut Conn) -> Result<Vec<u8>, Fail> {
    let mut body = Vec::new();
    loop {
        let line = conn.take_line()?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| bad_request("bad chunk size"))?;
        if size == 0 {
            while !conn.take_line()?.is_empty() {}
            return Ok(body);
        }
        if body.len() + size > MAX_BODY_BYTES {
            return Err(too_large());
        }
        body.extend(conn.take(size)?);
        if conn.take(2)? != b"\r\n" {
            return Err(bad_request("chunk not followed by CRLF"));
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    }
}

fn write_response(stream: &mut TcpStream, response: &Response, keep_alive: bool) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len(),
        if keep_alive { "keep-alive" } else { "close" },
    );
    for (name, value) in &response.extra {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    head.push_str(&response.body);
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::Notes;
    use crate::paths::sent_file_beside;
    use crate::{progress_store, sent};
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicUsize;

    struct Fixture {
        shared: Arc<Shared>,
        receiver: Receiver<TabMessage>,
        paths: TidewatchPaths,
        repaints: Arc<AtomicUsize>,
        peer: TcpStream,
        _server: TcpListener,
        _home: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().unwrap();
        let (events, receiver) = channel();
        let repaints = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&repaints);
        let shared = Arc::new(Shared {
            paths: TidewatchPaths::new(home.path()),
            tabs: Mutex::new(HashMap::new()),
            events,
            repaint: Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
            notes_lock: Mutex::new(()),
            avatar_ask_lock: Mutex::new(()),
            avatar_ask_exempt: Mutex::new(HashSet::new()),
            service_lines: Mutex::new(HashMap::new()),
            service_told: Mutex::new(HashMap::new()),
            resumes_due: Mutex::new(HashMap::new()),
            github: GithubHooks::new().0,
            ask_timeout_ms: AtomicU64::new(1000),
            away: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            kept_awake: AtomicBool::new(false),
        });
        let server = TcpListener::bind(HOOK_BIND).unwrap();
        let peer = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        Fixture {
            shared,
            receiver,
            paths: TidewatchPaths::new(home.path()),
            repaints,
            peer,
            _server: server,
            _home: home,
        }
    }

    impl Fixture {
        fn register(&self, tab_id: u64, tab: &str) -> String {
            let token = new_token();
            let entry = Arc::new(Entry {
                tab_id,
                generation: 0,
                agent: "claude".into(),
                notes_file: self.paths.notes_file(Path::new("/work/web"), tab),
                repo: PathBuf::from("/work/web"),
                level: Level::Auto,
                tools: Mutex::new(Offer { agent: "claude", level: Level::Auto }.fingerprint()),
                launched_by: VERSION.into(),
                told_by: Mutex::default(),
            });
            self.shared.tabs.lock().unwrap().insert(token.clone(), entry);
            token
        }

        fn send(&self, method: &str, path: &str, token: Option<&str>, body: &str) -> Response {
            let request = Request {
                method: method.into(),
                path: path.into(),
                bearer: token.map(str::to_owned),
                github_event: None,
                signature: None,
                body: body.as_bytes().to_vec(),
                keep_alive: true,
                takes_events: false,
            };
            route(&self.shared, &request, &self.peer)
        }

        fn events(&self) -> Vec<TabMessage> {
            self.receiver.try_iter().collect()
        }
    }

    fn body_json(response: &Response) -> Value {
        serde_json::from_str(&response.body).unwrap()
    }

    const STOP: &str =
        r#"{"hook_event_name":"Stop","session_id":"s1","last_assistant_message":"done"}"#;
    const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

    const PROMPT: &str =
        r#"{"hook_event_name":"UserPromptSubmit","session_id":"s1","prompt":"hi"}"#;

    fn notes_of(f: &Fixture, token: &str) -> PathBuf {
        f.shared.entry(token).unwrap().notes_file.clone()
    }

    const CALM: &str = "# Goal\nShip\n\n## Status\nstate: working\n";

    #[test]
    fn a_credential_saved_with_a_role_still_loads() {
        for role in ["Agent", "Workflow", "Meeseeks"] {
            let old = format!(
                r#"{{"token":"t","generation":1,"agent":"claude","role":"{role}","notes_file":"/n.json"}}"#
            );
            let credential: Credential = serde_json::from_str(&old).unwrap();
            assert_eq!((credential.token.as_str(), credential.generation), ("t", 1), "{role}");
        }
    }

    fn context_of(response: &Response) -> String {
        body_json(response)["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn save_ledger(f: &Fixture, token: &str, text: &str) {
        let file = progress_file_beside(&notes_of(f, token));
        progress_store::save(&file, &crate::progress::Ledger::parse(text)).unwrap();
    }

    const QUESTION: &str = "# Goal\nShip\n\n## Status\nstate: waiting\n\n## Needs you\n- Yes or changes on the board?\n";

    const NO_GOAL: &str = "# Goal\n\n## Status\nstate: working\n";

    const OPEN: &str =
        "# Goal\nShip\n\n## Status\nstate: working\n\n## Not verified\n- Verified live\n";

    fn marker_of(f: &Fixture, token: &str) -> PathBuf {
        avatar_asked_file_beside(&notes_of(f, token))
    }

    #[test]
    fn the_first_prompt_is_kept_for_the_fallback_icon_and_carries_no_context() {
        let f = fixture();
        let token = f.register(1, "a");
        let notes = notes_of(&f, &token);
        let marker = marker_of(&f, &token);
        let first = f.send("POST", "/hook/claude", Some(&token), PROMPT);
        assert_eq!(first.body, "{}", "a plain prompt adds no hidden context");
        assert_eq!(avatar_store::asked_message(&marker).as_deref(), Some("hi"));
        save_ledger(&f, &token, CALM);
        let second = f.send("POST", "/hook/claude", Some(&token), PROMPT);
        assert_eq!(second.body, "{}");
        let status = |message: &TabMessage| matches!(message.event, TabEvent::Hook(_));
        let events = f.events().iter().filter(|message| status(message)).count();
        assert_eq!(events, 2, "every prompt is still a status event");
        assert_eq!(sent::load(&sent_file_beside(&notes)), [], "no ask is recorded: none is sent");
    }

    #[test]
    fn each_tab_is_marked_on_its_own_first_prompt_only() {
        let f = fixture();
        let token = f.register(1, "a");
        let other = f.register(2, "b");
        save_ledger(&f, &other, NO_GOAL);
        let (one, two) = (marker_of(&f, &token), marker_of(&f, &other));
        assert!(!one.exists() && !two.exists());
        f.send("POST", "/hook/claude", Some(&token), PROMPT);
        assert!(one.exists() && !two.exists());
        f.send("POST", "/hook/claude", Some(&other), PROMPT);
        assert!(two.exists());
    }

    #[test]
    fn a_credential_an_older_version_saved_with_avatar_still_loads() {
        let old = r#"{"token":"t","generation":2,"agent":"claude","role":"Agent","notes_file":"/n/notes.json","repo":"/r","avatar":true}"#;
        let credential: Credential = serde_json::from_str(old).unwrap();
        assert_eq!((credential.token.as_str(), credential.generation), ("t", 2));
        assert!(!serde_json::to_string(&credential).unwrap().contains("avatar"));
    }

    #[test]
    fn a_tab_marked_before_a_tab_with_a_picture_and_a_tab_that_is_exempt_keep_their_markers() {
        let f = fixture();
        let marked = f.register(1, "marked");
        avatar_store::mark_asked_for(&marker_of(&f, &marked), "first words").unwrap();
        let drawn = f.register(2, "drawn");
        let svg = "<svg><circle cx=\"1\" cy=\"1\" r=\"1\"/></svg>";
        avatar_store::save(
            &avatar_file_beside(&notes_of(&f, &drawn)),
            &crate::avatar::clean(svg, "a dot").unwrap(),
        )
        .unwrap();
        let fixed = f.register(3, "fixed");
        f.shared.avatar_ask_exempt.lock().unwrap().extend([3]);
        for (what, token) in [("marked", &marked), ("drawn", &drawn), ("fixed", &fixed)] {
            save_ledger(&f, token, CALM);
            let response = f.send("POST", "/hook/claude", Some(token), PROMPT);
            assert_eq!(response.body, "{}", "{what}");
        }
        assert_eq!(
            avatar_store::asked_message(&marker_of(&f, &marked)).as_deref(),
            Some("first words")
        );
        assert!(!marker_of(&f, &drawn).exists(), "a tab with a picture needs no fallback");
        assert!(!marker_of(&f, &fixed).exists(), "an exempt tab leaves no marker");
    }

    #[test]
    fn only_a_claude_prompt_starts_the_clock() {
        let f = fixture();
        let token = f.register(1, "a");
        save_ledger(&f, &token, CALM);
        let marker = marker_of(&f, &token);
        let others = [
            ("/hook/claude", STOP),
            ("/hook/claude", r#"{"hook_event_name":"SessionStart"}"#),
            ("/hook/copilot", PROMPT),
            ("/hook/codex", PROMPT),
            ("/hook/gemini", r#"{"hook_event_name":"BeforeAgent"}"#),
        ];
        for (path, body) in others {
            let response = f.send("POST", path, Some(&token), body);
            assert_eq!(response.body, "{}", "{path} {body}");
        }
        assert!(!marker.exists());
    }

    #[test]
    fn a_tab_whose_marker_cannot_be_written_still_gets_a_plain_answer() {
        let f = fixture();
        let token = f.register(1, "a");
        let marker = marker_of(&f, &token);
        let state_dir = marker.parent().unwrap();
        std::fs::create_dir_all(state_dir.parent().unwrap()).unwrap();
        std::fs::write(state_dir, "not a folder").unwrap();
        let response = f.send("POST", "/hook/claude", Some(&token), PROMPT);
        assert_eq!(response.body, "{}");
    }

    #[test]
    fn a_plain_prompt_carries_no_context_whatever_the_report_holds() {
        let cases = [
            ("no report yet", None),
            ("a question", Some(QUESTION)),
            ("waiting, no question", Some("# Goal\nShip\n\n## Status\nstate: waiting\n")),
            ("blocked", Some("# Goal\nShip\n\n## Status\nstate: blocked\n")),
            ("working", Some("# Goal\nShip\n\n## Status\nstate: working\n")),
            ("open items", Some(OPEN)),
            ("no goal", Some(NO_GOAL)),
        ];
        for (what, text) in cases {
            let f = fixture();
            let token = f.register(1, "a");
            if let Some(text) = text {
                save_ledger(&f, &token, text);
            }
            for _ in 0..2 {
                let response = f.send("POST", "/hook/claude", Some(&token), PROMPT);
                assert_eq!(response.body, "{}", "{what}");
            }
            assert_eq!(sent::load(&sent_file_beside(&notes_of(&f, &token))), [], "{what}");
        }
    }

    fn start(source: &str, cwd: &Path) -> String {
        serde_json::json!({
            "hook_event_name": "SessionStart",
            "session_id": "s1",
            "source": source,
            "cwd": cwd,
        })
        .to_string()
    }

    fn prompt_in(cwd: &Path) -> String {
        serde_json::json!({ "hook_event_name": "UserPromptSubmit", "session_id": "s1", "prompt": "hi", "cwd": cwd })
            .to_string()
    }

    fn start_context(response: &Response) -> String {
        assert_eq!(body_json(response)["hookSpecificOutput"]["hookEventName"], "SessionStart");
        context_of(response)
    }

    #[test]
    fn a_compaction_hands_the_agent_its_folder_and_report_back() {
        let f = fixture();
        let token = f.register(1, "a");
        save_ledger(
            &f,
            &token,
            "# Goal\nShip\n\n## Status\nstate: working\nnow: Fixing the parser\n",
        );
        let cwd = f.paths.root();
        let context =
            start_context(&f.send("POST", "/hook/claude", Some(&token), &start("compact", cwd)));
        assert!(context.starts_with("Your context was just compacted. You are in "), "{context}");
        assert!(context.contains(&cwd.display().to_string()), "{context}");
        assert!(context.contains("Your saved report says working"), "{context}");
        for (path, body) in [
            ("/hook/claude", start("startup", cwd)),
            ("/hook/claude", start("clear", cwd)),
            ("/hook/copilot", start("compact", cwd)),
        ] {
            assert_eq!(f.send("POST", path, Some(&token), &body).body, "{}", "{path} {body}");
        }
    }

    #[test]
    fn a_resume_is_explained_once_on_session_start_or_else_on_the_next_prompt() {
        let f = fixture();
        let token = f.register(1, "a");
        let cwd = f.paths.root();
        let due = |why: Why| {
            f.shared.resumes_due.lock().unwrap().insert(1, why);
        };
        due(Why::Resumed);
        let context =
            start_context(&f.send("POST", "/hook/claude", Some(&token), &start("resume", cwd)));
        assert!(context.starts_with("Tidewatch resumed this conversation"), "{context}");
        assert_eq!(f.send("POST", "/hook/claude", Some(&token), &prompt_in(cwd)).body, "{}");
        let again =
            start_context(&f.send("POST", "/hook/claude", Some(&token), &start("resume", cwd)));
        assert!(
            again.starts_with("Tidewatch resumed this conversation"),
            "a resume nobody announced: {again}"
        );

        due(Why::Resumed);
        let context = context_of(&f.send("POST", "/hook/claude", Some(&token), &prompt_in(cwd)));
        assert!(context.starts_with("Tidewatch resumed this conversation"), "{context}");
        assert_eq!(f.send("POST", "/hook/claude", Some(&token), &prompt_in(cwd)).body, "{}");
    }

    #[test]
    fn only_a_claude_prompt_carries_a_line() {
        let f = fixture();
        let token = f.register(1, "a");
        save_ledger(&f, &token, OPEN);
        replace_service_lines(&f.shared, HashMap::from([(1, "db is running".to_owned())]));
        let others = [
            ("/hook/claude", STOP),
            ("/hook/claude", r#"{"hook_event_name":"SessionStart"}"#),
            ("/hook/copilot", PROMPT),
            ("/hook/codex", PROMPT),
            ("/hook/gemini", r#"{"hook_event_name":"BeforeAgent"}"#),
        ];
        for (path, body) in others {
            let response = f.send("POST", path, Some(&token), body);
            assert_eq!(response.body, "{}", "{path} {body}");
        }
    }

    #[test]
    fn the_service_line_rides_a_prompt_once_and_again_only_when_its_text_changes() {
        let f = fixture();
        let one = f.register(1, "a");
        let two = f.register(2, "b");
        for token in [&one, &two] {
            save_ledger(&f, token, CALM);
        }
        let line = |text: &str| HashMap::from([(1, text.to_owned()), (2, text.to_owned())]);
        let ask = |token: &str| f.send("POST", "/hook/claude", Some(token), PROMPT);
        assert_eq!(ask(&one).body, "{}", "nothing set, nothing said");
        replace_service_lines(&f.shared, line("db is running"));
        assert_eq!(context_of(&ask(&one)), "db is running");
        assert_eq!(ask(&one).body, "{}", "already told");
        assert_eq!(context_of(&ask(&two)), "db is running", "each tab is told on its own");
        replace_service_lines(&f.shared, line("db is crashed"));
        assert_eq!(context_of(&ask(&one)), "db is crashed");
        replace_service_lines(&f.shared, HashMap::new());
        assert_eq!(ask(&one).body, "{}");
        replace_service_lines(&f.shared, line("db is crashed"));
        assert_eq!(context_of(&ask(&one)), "db is crashed", "a list that came back is news");
        let told = sent::load(&sent_file_beside(&notes_of(&f, &one)));
        assert_eq!(told, [], "the service line leaves no record");
    }

    #[test]
    fn a_missing_or_unknown_token_is_401_on_every_route_and_method() {
        let f = fixture();
        let _valid = f.register(1, "a");
        for token in [None, Some(""), Some("nope"), Some("0000")] {
            for (method, path, body) in [
                ("POST", "/hook/claude", STOP),
                ("GET", "/hook/claude", ""),
                ("POST", "/mcp", INIT),
                ("GET", "/mcp", ""),
                ("DELETE", "/mcp", ""),
                ("POST", "/elsewhere", ""),
                ("GET", "/", ""),
            ] {
                let response = f.send(method, path, token, body);
                assert_eq!(response.status, 401, "{method} {path} token {token:?}");
                assert_eq!(response.extra, [("WWW-Authenticate", "Bearer")]);
            }
        }
        assert_eq!(f.events(), Vec::new());
        assert_eq!(f.repaints.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_revoked_token_stops_working() {
        let f = fixture();
        let token = f.register(1, "a");
        assert_eq!(f.send("POST", "/hook/claude", Some(&token), STOP).status, 200);
        f.shared.tabs.lock().unwrap().clear();
        assert_eq!(f.send("POST", "/hook/claude", Some(&token), STOP).status, 401);
    }

    #[test]
    fn bearer_headers_are_parsed_leniently_but_not_loosely() {
        for (value, want) in [
            ("Bearer abc", Some("abc")),
            ("bearer abc", Some("abc")),
            ("BEARER   abc  ", Some("abc")),
            ("Bearer", None),
            ("Bearer ", None),
            ("Basic abc", None),
            ("abc", None),
            ("", None),
        ] {
            assert_eq!(bearer_token(value), want, "{value:?}");
        }
    }

    #[test]
    fn a_hook_payload_becomes_an_event_for_the_tab_that_owns_the_token() {
        let f = fixture();
        let one = f.register(1, "a");
        let two = f.register(2, "b");
        let response = f.send("POST", "/hook/claude", Some(&two), STOP);
        assert_eq!((response.status, response.body.as_str()), (200, "{}"));
        assert_eq!(response.content_type, "application/json");
        let events = f.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].tab_id, 2);
        let TabEvent::Hook(hook) = &events[0].event else {
            panic!("not a hook event: {:?}", events[0])
        };
        assert_eq!(hook.message.as_deref(), Some("done"));
        assert_eq!(hook.session_id.as_deref(), Some("s1"));
        assert_eq!(f.repaints.load(Ordering::SeqCst), 1);
        f.send("POST", "/hook/gemini", Some(&one), r#"{"hook_event_name":"BeforeAgent"}"#);
        assert_eq!(f.events()[0].tab_id, 1);
    }

    #[test]
    fn hook_payloads_without_a_status_are_acknowledged_and_dropped() {
        let f = fixture();
        let token = f.register(1, "a");
        for body in [r#"{"hook_event_name":"PreToolUse"}"#, "{}", "[1]", "7", "null"] {
            assert_eq!(f.send("POST", "/hook/claude", Some(&token), body).status, 200, "{body}");
        }
        assert_eq!(f.events(), Vec::new());
    }

    #[test]
    fn hook_routing_errors() {
        let f = fixture();
        let token = f.register(1, "a");
        let t = Some(token.as_str());
        let cases = [
            ("POST", "/hook/claude", "not json", 400),
            ("POST", "/hook/claude", "", 400),
            ("GET", "/hook/claude", "", 405),
            ("PUT", "/hook/claude", STOP, 405),
            ("POST", "/hook/", STOP, 404),
            ("POST", "/hook", STOP, 404),
            ("POST", "/hook/../mcp", STOP, 404),
            ("POST", "/hook/a/b", STOP, 404),
            ("POST", "/hook/has space", STOP, 404),
            ("POST", "/hook/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", STOP, 404),
            ("POST", "/nowhere", "", 404),
            ("POST", "/mcp/", INIT, 404),
        ];
        for (method, path, body, want) in cases {
            assert_eq!(f.send(method, path, t, body).status, want, "{method} {path}");
        }
        assert_eq!(f.send("POST", "/hook/claude?x=1", t, STOP).status, 200);
        assert_eq!(f.events().len(), 1);
    }

    #[test]
    fn mcp_get_is_405_with_allow_and_post_is_json() {
        let f = fixture();
        let token = f.register(1, "a");
        for method in ["GET", "DELETE", "PUT"] {
            let response = f.send(method, "/mcp", Some(&token), "");
            assert_eq!(response.status, 405, "{method}");
            assert_eq!(response.extra, [("Allow", "POST")]);
        }
        let init = f.send("POST", "/mcp", Some(&token), INIT);
        assert_eq!(init.status, 200);
        assert_eq!(body_json(&init)["result"]["serverInfo"]["name"], "tidewatch");
        let note = f.send(
            "POST",
            "/mcp",
            Some(&token),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        );
        assert_eq!((note.status, note.body.as_str()), (202, ""));
        let garbage = f.send("POST", "/mcp", Some(&token), "}{");
        assert_eq!(garbage.status, 200);
        assert_eq!(body_json(&garbage)["error"]["code"], -32700);
    }

    fn call(tool: &str, args: &Value) -> String {
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": tool, "arguments": args}})
        .to_string()
    }

    #[test]
    fn tool_calls_are_attributed_to_the_token_s_tab() {
        let f = fixture();
        let one = f.register(1, "a");
        let two = f.register(2, "b");
        f.send(
            "POST",
            "/mcp",
            Some(&one),
            &call(
                "report_finding",
                &json!({"file": "a.rs", "line": 1, "blocking": true, "text": "from one"}),
            ),
        );
        f.send(
            "POST",
            "/mcp",
            Some(&two),
            &call(
                "report_finding",
                &json!({"file": "x.rs", "line": 3, "blocking": false, "text": "t"}),
            ),
        );
        let events: Vec<_> = f.events().into_iter().map(|m| (m.tab_id, m.event)).collect();
        assert_eq!(
            events,
            [
                (
                    1,
                    TabEvent::Finding {
                        file: "a.rs".into(),
                        line: 1,
                        blocking: true,
                        text: "from one".into(),
                    },
                ),
                (
                    2,
                    TabEvent::Finding {
                        file: "x.rs".into(),
                        line: 3,
                        blocking: false,
                        text: "t".into()
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_tab_reads_and_answers_only_its_own_notes() {
        use kelp_core::review::{Anchor, Comment, Side};
        let f = fixture();
        let one = f.register(1, "a");
        let two = f.register(2, "b");
        let seed = |tab: &str, body: &str| {
            let file = f.paths.notes_file(Path::new("/work/web"), tab);
            let mut notes = Notes::load(&file);
            let anchor = Anchor {
                side: Side::New,
                line_hint: 1,
                text: String::new(),
                before: vec![],
                after: vec![],
                span: 0,
                block: vec![],
            };
            notes.add(
                "f.rs",
                None,
                anchor,
                Comment { author: "You".into(), time: 1, body: body.into() },
            );
            notes.save(&file).unwrap();
        };
        seed("a", "note for a");
        seed("b", "note for b");
        let listed = f.send("POST", "/mcp", Some(&one), &call("notes", &json!({"action": "list"})));
        let text = body_json(&listed)["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        assert!(text.contains("note for a") && !text.contains("note for b"), "{text}");
        let reply = f.send(
            "POST",
            "/mcp",
            Some(&two),
            &call("notes", &json!({"action": "reply", "id": 1, "text": "ok"})),
        );
        assert_eq!(body_json(&reply)["result"]["isError"], false);
        let a = Notes::load(&f.paths.notes_file(Path::new("/work/web"), "a"));
        let b = Notes::load(&f.paths.notes_file(Path::new("/work/web"), "b"));
        assert_eq!((a.threads[0].comments.len(), b.threads[0].comments.len()), (1, 2));
        assert_eq!(
            f.events(),
            [TabMessage {
                tab_id: 2,
                generation: 0,
                event: TabEvent::NoteReply { note_id: 1, text: "ok".into() }
            }]
        );
    }

    #[test]
    fn each_tab_keeps_its_own_ledger() {
        let f = fixture();
        let one = f.register(1, "a");
        let two = f.register(2, "b");
        let post = |token: &String, tool: &str, args: Value| {
            body_json(&f.send("POST", "/mcp", Some(token), &call(tool, &args)))
        };
        let report = |goal: &str| {
            json!({
                "goal": goal,
                "state": "working",
                "now": "Writing",
                "stages": [
                    { "name": "Build", "kind": "build", "status": "active" },
                    { "name": "Ship", "kind": "ship", "status": "todo" }
                ],
            })
        };
        let saved = post(&one, "update_progress", report("For a"));
        assert!(saved["result"]["content"][0]["text"].as_str().unwrap().starts_with("saved"));
        post(&two, "update_progress", report("For b"));
        let file = f.paths.progress_file(Path::new("/work/web"), "a");
        assert!(std::fs::read_to_string(file).unwrap().contains("For a"));
        let read = post(&one, "get_progress", json!({}));
        let report: Value =
            serde_json::from_str(read["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(report["goal"], "For a");
        let events = f.events();
        assert_eq!(events.len(), 2);
        assert!(
            matches!(&events[0].event, TabEvent::Progress { ledger } if ledger.goal == "For a")
        );
        assert_eq!(events[1].tab_id, 2);
    }

    #[test]
    fn a_saved_report_answers_with_saved_and_nothing_else() {
        let f = fixture();
        let token = f.register(1, "a");
        let args = json!({
            "goal": "Fix the email",
            "state": "working",
            "now": "Reading",
            "stages": [
                { "name": "Build", "kind": "build", "status": "active" },
                { "name": "Ship", "kind": "ship", "status": "todo" }
            ],
        });
        for _ in 0..2 {
            let reply =
                body_json(&f.send("POST", "/mcp", Some(&token), &call("update_progress", &args)));
            let text = reply["result"]["content"][0]["text"].as_str().unwrap().to_owned();
            assert!(text.starts_with("saved"), "{text}");
            assert!(!text.contains("icon") && !text.contains("name"), "{text}");
        }
    }

    #[test]
    fn tokens_are_32_hex_characters_and_never_repeat() {
        let tokens: std::collections::HashSet<String> = (0..200).map(|_| new_token()).collect();
        assert_eq!(tokens.len(), 200);
        for token in tokens {
            assert_eq!(token.len(), TOKEN_BYTES * 2);
            assert!(token.bytes().all(|b| b.is_ascii_hexdigit()), "{token}");
        }
    }

    #[test]
    fn heads_parse_into_method_path_length_and_connection_mode() {
        let parse = |text: &str| parse_head(text.as_bytes()).ok().flatten();
        let (head, len) = parse("POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nAuthorization: Bearer t\r\n\r\nhello").unwrap();
        assert_eq!(
            (head.method.as_str(), head.path.as_str(), head.content_length),
            ("POST", "/mcp", Some(5))
        );
        assert_eq!((head.bearer.as_deref(), head.keep_alive, len), (Some("t"), true, 75));
        assert!(!parse("GET / HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap().0.keep_alive);
        assert!(!parse("GET / HTTP/1.0\r\n\r\n").unwrap().0.keep_alive);
        assert!(parse("GET / HTTP/1.0\r\nConnection: Keep-Alive\r\n\r\n").unwrap().0.keep_alive);
        assert!(parse("POST / HTTP/1.1\r\nTransfer-Encoding: Chunked\r\n\r\n").unwrap().0.chunked);
        assert!(
            parse("POST / HTTP/1.1\r\nExpect: 100-continue\r\n\r\n").unwrap().0.expect_continue
        );
        assert!(parse("GET / HTTP/1.1\r\nHost: x\r\n").is_none());
        for bad in [
            "GARBAGE\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: abc\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n",
        ] {
            assert!(matches!(parse_head(bad.as_bytes()), Err(Fail::Reply(_))), "{bad:?}");
        }
    }
}
