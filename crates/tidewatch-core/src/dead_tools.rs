//! Tidewatch tool names that no longer exist and what took their place: one list for the dead lines
//! in the owner's `house-style.md`, the answer to a call of a removed tool and the line an agent
//! reads after an update.

use std::path::Path;

use crate::fsutil::write_atomic;

/// A tool Tidewatch used to offer, from `git log -S` on the MCP tool names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removed {
    pub name: &'static str,
    pub since: &'static str,
    pub instead: Instead,
}

/// Where the job of a removed tool went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instead {
    Tool { name: &'static str, args: &'static str },
    Said(&'static str),
}

const NOTHING: Instead = Instead::Said("Nothing took its place.");
const EIGHT_TOOLS: &str = "2026-12-12";

const fn moved(name: &'static str, to: &'static str, args: &'static str) -> Removed {
    Removed { name, since: EIGHT_TOOLS, instead: Instead::Tool { name: to, args } }
}

pub const REMOVED: [Removed; 13] = [
    Removed {
        name: "stage_done",
        since: "2026-10-27",
        instead: Instead::Tool { name: "update_progress", args: "stages, each with its status" },
    },
    Removed { name: "propose_workflow", since: "2026-10-27", instead: NOTHING },
    Removed { name: "meeseeks_done", since: "2026-12-08", instead: NOTHING },
    moved("list_notes", "notes", "action \"list\", include_resolved"),
    moved("reply_to_note", "notes", "action \"reply\", id, text"),
    moved("set_name", "update_progress", "name, beside the report's own fields"),
    moved(
        "set_avatar",
        "update_progress",
        "icon (an object: icon and color, or svg, and reason), beside the report's own fields",
    ),
    moved("list_services", "service", "action \"list\""),
    moved("add_service", "service", "action \"add\", name, command, autostart, shared"),
    moved("restart_service", "service", "action \"restart\", name"),
    moved("stop_service", "service", "action \"stop\", name"),
    moved("service_log", "service", "action \"log\", name, lines"),
    Removed {
        name: "get_workflow",
        since: EIGHT_TOOLS,
        instead: Instead::Said(
            "Its rules are in the launch text, under \"This repo's workflow\", and no tool took its place.",
        ),
    },
];

/// The answer to a call of `tool`, `None` when no removed tool had that name.
#[must_use]
pub fn answer(tool: &str) -> Option<String> {
    let removed = REMOVED.iter().find(|removed| removed.name == tool)?;
    Some(match removed.instead {
        Instead::Tool { name, args } => format!(
            "`{tool}` no longer exists: `{name}` took its place. Its arguments for this: {args}."
        ),
        Instead::Said(words) => format!("`{tool}` no longer exists. {words}"),
    })
}

/// Which tools took the place of which at the last change of the tool list, for an agent whose
/// launch text still names one of them.
#[must_use]
pub fn changes_for(launch_text: &str) -> Option<String> {
    let last = REMOVED.iter().map(|tool| tool.since).max()?;
    let gone = || REMOVED.iter().filter(move |tool| tool.since == last);
    if !launch_text.lines().any(|line| gone().any(|tool| names(line, tool.name))) {
        return None;
    }
    let moves: Vec<String> = gone()
        .map(|tool| match tool.instead {
            Instead::Tool { name, args } => format!("`{}` is now `{name}` ({args})", tool.name),
            Instead::Said(words) => {
                format!("`{}` is gone: {}", tool.name, words.trim_end_matches('.'))
            }
        })
        .collect();
    Some(format!("Its tools changed: {}.", moves.join("; ")))
}

const CLIENT_PREFIX: &str = "mcp__tidewatch__";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadLine {
    /// 1-based, as an editor counts.
    pub number: usize,
    pub text: String,
    pub tool: Removed,
}

#[must_use]
pub fn scan(text: &str) -> Vec<DeadLine> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let tool = REMOVED.iter().copied().find(|tool| names(line, tool.name))?;
            Some(DeadLine { number: index + 1, text: line.to_owned(), tool })
        })
        .collect()
}

/// `text` without line `number`, and only when that line still reads `expect`: the file may have
/// been edited since it was scanned.
#[must_use]
pub fn remove_line(text: &str, number: usize, expect: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let at = number.checked_sub(1)?;
    if lines.get(at)?.trim_end_matches(['\n', '\r']) != expect {
        return None;
    }
    Some(lines.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, line)| *line).collect())
}

pub fn remove_from_file(file: &Path, number: usize, expect: &str) -> std::io::Result<bool> {
    let text = std::fs::read_to_string(file)?;
    let Some(changed) = remove_line(&text, number, expect) else { return Ok(false) };
    write_atomic(file, &changed)?;
    Ok(true)
}

fn names(line: &str, tool: &str) -> bool {
    let mut from = 0;
    while let Some(found) = line[from..].find(tool) {
        let at = from + found;
        let before = &line[..at];
        let after = line[at + tool.len()..].chars().next();
        let word_before = before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let clean_start = !word_before || before.ends_with(CLIENT_PREFIX);
        if clean_start && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            return true;
        }
        from = at + tool.len();
    }
    false
}

#[cfg(test)]
mod tests;
