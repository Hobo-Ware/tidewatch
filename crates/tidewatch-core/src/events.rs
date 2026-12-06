//! What the listener tells the app: one [`TabMessage`] per hook payload or MCP tool call.

use crate::avatar::Avatar;
use crate::background::Signal;
use crate::github_hook::Hit;
use crate::job::Report;
use crate::link_board::Link;
use crate::permission_answer::PermissionReply;
use crate::progress::Ledger;
use crate::question::{AskReply, Question};
use crate::services_mcp::ServiceCall;
use crate::status::{HookEvent, Scheduled};

/// Asks the UI for a redraw from a background thread. The app passes `ctx.request_repaint`.
pub type Repaint = Box<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum TabEvent {
    /// A hook payload that carries a status (see `status::parse_hook`).
    Hook(HookEvent),
    /// The agent called `report_finding`. The app turns it into a note in the diff.
    Finding {
        file: String,
        line: u32,
        blocking: bool,
        text: String,
    },
    /// The agent called `reply_to_note` and the reply is already saved in the tab's `notes.json`.
    NoteReply {
        note_id: u64,
        text: String,
    },
    /// The agent called `update_progress`; the ledger is already saved in the tab's `progress.json`.
    Progress {
        ledger: Box<Ledger>,
    },
    /// The agent called `update_progress` with links; they are already saved in the tab's `links.json`.
    Links {
        links: Vec<Link>,
    },
    /// The agent called `set_avatar`; the cleaned avatar is already saved in the tab's state folder.
    Avatar {
        avatar: Avatar,
    },
    /// The agent called `report_job`.
    Job {
        report: Report,
    },
    /// A background Bash call started or ended (see `background::from_hook`).
    Background(Signal),
    /// The agent arranged to be woken up later (see `status::scheduled_from_hook`).
    Scheduled(Scheduled),
    MeeseeksDone {
        summary: String,
    },
    /// The agent called `show_preview`; the file is there or the address is on this machine.
    Preview {
        source: crate::preview_target::Source,
    },
    /// The agent called `set_name`; the name is already checked.
    TabName {
        name: String,
    },
    /// The agent called `ask_user` and its call is held until `reply` is used.
    Ask {
        questions: Vec<Question>,
        reply: AskReply,
    },
    /// The agent called a repo service tool and its call is held until the answer is sent.
    Services(ServiceCall),
    /// Claude's `PermissionRequest` hook, held until `reply` is used. `key` is the one its
    /// `HookKind::ToolPermission` and the tool's start and end carry.
    Permission {
        key: String,
        tool: String,
        input: serde_json::Value,
        reply: PermissionReply,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabMessage {
    pub tab_id: u64,
    /// The generation the sender registered with (see `TabRegistration::generation`).
    pub generation: u64,
    pub event: TabEvent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoEvent {
    Ping { hook_id: u64 },
    News(Hit),
}

/// A delivery for one repo, named `owner/name` as `register_repo` was given it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoMessage {
    pub repo: String,
    pub event: RepoEvent,
}
