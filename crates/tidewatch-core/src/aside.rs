//! Just ask: a short-lived, read-only copy of a Claude conversation answers one question, and the
//! agent in the tab never sees it. Checked on Claude Code 2.1.346, mid-turn and on 134,000 tokens:
//! an answer in about 3 s, the session file untouched, a write refused.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agents::{Agent, Wiring};
use crate::limited::{self, Cancel, Options};

const LIMIT: Duration = Duration::from_secs(180);
const READ_TOOLS: &str = "Read,Grep,Glob";
const KEPT: usize = 50;
const FRAME: &str = "(A side question from the owner. You are a read-only copy of this conversation, \
made only to answer it: the agent itself goes on with its work and sees neither the question nor \
your answer. Answer in a few short sentences from what you know and can read, and do not go on with \
the work.)";

/// Whether the agent's CLI can answer from a copy of its conversation.
#[must_use]
pub fn supported(agent: &Agent) -> bool {
    agent.wiring == Wiring::Claude
}

#[derive(Clone, Debug)]
pub struct Ask {
    pub bin: String,
    /// The folder the session began in: Claude keeps its session files per folder.
    pub dir: PathBuf,
    pub session_id: String,
    /// The model the agent runs on, so the copy reuses what the provider has cached of the chat.
    pub model: Option<String>,
    /// The account's config folder, as the variable the CLI reads and its value.
    pub account: Option<(&'static str, PathBuf)>,
    pub question: String,
    pub path_var: OsString,
}

#[must_use]
pub fn command(ask: &Ask) -> Command {
    let mut command = Command::new(&ask.bin);
    command
        .arg("-p")
        .arg(format!("{FRAME}\n\n{}", ask.question.trim()))
        .args(["--resume", &ask.session_id, "--fork-session", "--no-session-persistence"])
        .args(["--tools", READ_TOOLS, "--strict-mcp-config"])
        .args(["--settings", r#"{"disableAllHooks":true}"#, "--output-format", "json"])
        .current_dir(&ask.dir)
        .env("PATH", &ask.path_var)
        .env_remove("CLAUDECODE");
    if let Some(model) = ask.model.as_deref().filter(|model| !model.is_empty()) {
        command.args(["--model", model]);
    }
    if let Some((var, dir)) = &ask.account {
        command.env(var, dir);
    }
    command
}

/// Asks and waits for the answer: call it off the UI thread. The error is a sentence for the owner.
pub fn run(ask: &Ask, cancel: Cancel) -> Result<String, String> {
    let options = Options { label: Some("Just ask".to_owned()), cancel: Some(cancel) };
    let output = limited::output_with(&mut command(ask), LIMIT, &options)
        .map_err(|e| limited::failure(&ask.bin, &e))?;
    read_answer(&output.stdout, &output.stderr)
}

#[derive(Deserialize)]
struct Printed {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
}

fn read_answer(stdout: &[u8], stderr: &[u8]) -> Result<String, String> {
    let printed = serde_json::from_slice::<Printed>(stdout).ok();
    match printed {
        Some(Printed { is_error: false, result: Some(text) }) if !text.trim().is_empty() => {
            Ok(text.trim().to_owned())
        }
        Some(Printed { is_error: true, result: Some(text) }) if !text.trim().is_empty() => {
            Err(text.trim().to_owned())
        }
        _ => {
            let said = String::from_utf8_lossy(stderr);
            let line = said.lines().map(str::trim).rfind(|line| !line.is_empty());
            Err(line.unwrap_or("Claude gave no answer").to_owned())
        }
    }
}

/// One question with its answer, as the tab keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aside {
    pub at_ms: i64,
    pub question: String,
    pub answer: String,
}

/// The tab's newest answered questions, oldest first. A line that cannot be read is left out.
#[must_use]
pub fn load(file: &Path) -> Vec<Aside> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let all: Vec<Aside> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let skip = all.len().saturating_sub(KEPT);
    all.into_iter().skip(skip).collect()
}

pub fn append(file: &Path, aside: &Aside) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_vec(aside)?;
    line.push(b'\n');
    std::fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(&line)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn ask(dir: &Path, bin: &str) -> Ask {
        Ask {
            bin: bin.to_owned(),
            dir: dir.to_path_buf(),
            session_id: "0c2cbc96-1111-4222-8333-444455556666".into(),
            model: Some("opus".into()),
            account: Some(("CLAUDE_CONFIG_DIR", dir.join("work"))),
            question: "  --help me: why zod?\n".into(),
            path_var: "/usr/bin:/bin".into(),
        }
    }

    fn args(command: &Command) -> Vec<String> {
        command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_copy_can_only_read_and_leaves_no_session_behind() {
        let dir = tempfile::tempdir().unwrap();
        let command = command(&ask(dir.path(), "claude"));
        let args = args(&command);
        let after = |flag: &str| {
            args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).cloned()
        };
        assert_eq!(after("--resume").as_deref(), Some("0c2cbc96-1111-4222-8333-444455556666"));
        assert_eq!(after("--tools").as_deref(), Some("Read,Grep,Glob"));
        assert_eq!(after("--model").as_deref(), Some("opus"));
        for flag in ["--fork-session", "--no-session-persistence", "--strict-mcp-config"] {
            assert!(args.iter().any(|arg| arg == flag), "{flag}");
        }
        assert!(after("--settings").unwrap().contains("disableAllHooks"));
        assert!(!args.iter().any(|arg| arg.contains("dangerously") || arg == "--permission-mode"));
        let prompt = after("-p").unwrap();
        assert!(prompt.starts_with("(A side question"), "never read as a flag: {prompt}");
        assert!(prompt.ends_with("--help me: why zod?"), "{prompt}");
        assert!(command.get_envs().any(|(name, value)| {
            name == "CLAUDE_CONFIG_DIR"
                && value.is_some_and(|dir| dir.to_string_lossy().ends_with("work"))
        }));
    }

    #[test]
    fn an_answer_an_error_and_silence_are_told_apart() {
        let cases: [(&str, &str, Result<&str, &str>); 5] = [
            (
                r#"{"is_error":false,"result":" It was already used. "}"#,
                "",
                Ok("It was already used."),
            ),
            (r#"{"is_error":true,"result":"Please run /login"}"#, "", Err("Please run /login")),
            (
                "",
                "No conversation found with session ID: x\n",
                Err("No conversation found with session ID: x"),
            ),
            (r#"{"is_error":false,"result":""}"#, "", Err("Claude gave no answer")),
            ("not json", "", Err("Claude gave no answer")),
        ];
        for (stdout, stderr, want) in cases {
            let got = read_answer(stdout.as_bytes(), stderr.as_bytes());
            assert_eq!(got.as_deref().map_err(String::as_str), want, "{stdout} {stderr}");
        }
    }

    #[test]
    fn it_runs_in_the_sessions_folder_and_returns_what_was_printed() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("claude");
        std::fs::write(
            &bin,
            "#!/bin/sh\nprintf '{\"is_error\":false,\"result\":\"%s\"}' \"$(basename \"$PWD\")\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let folder = dir.path().join("web");
        std::fs::create_dir_all(&folder).unwrap();
        let asked = ask(&folder, &bin.to_string_lossy());
        assert_eq!(run(&asked, Cancel::default()), Ok("web".to_owned()));
        let missing = ask(&folder, "/nowhere/claude");
        assert!(run(&missing, Cancel::default()).unwrap_err().starts_with("cannot run"));
    }

    #[test]
    fn answers_come_back_in_order_and_a_broken_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tab").join("asides.jsonl");
        assert_eq!(load(&file), []);
        let aside = |n: i64| Aside { at_ms: n, question: format!("q{n}"), answer: "a\nb".into() };
        for n in 0..60 {
            append(&file, &aside(n)).unwrap();
            if n == 30 {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&file)
                    .unwrap()
                    .write_all(b"{oops\n")
                    .unwrap();
            }
        }
        let kept = load(&file);
        assert_eq!((kept.len(), kept[0].at_ms, kept[49].clone()), (50, 10, aside(59)));
    }
}
