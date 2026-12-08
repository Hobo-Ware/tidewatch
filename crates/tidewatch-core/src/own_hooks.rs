//! What the owner already runs in Claude Code that Tidewatch would replace: the status line command,
//! found here so Tidewatch's can run it.

use std::path::Path;

use serde_json::{Number, Value};

use crate::statusline_run::STATUSLINE_FLAG;

/// The settings files Claude Code reads for a tab running in `dir`, user files first.
fn settings_files(claude_dir: &Path, dir: &Path) -> [std::path::PathBuf; 4] {
    [
        claude_dir.join("settings.json"),
        claude_dir.join("settings.local.json"),
        dir.join(".claude").join("settings.json"),
        dir.join(".claude").join("settings.local.json"),
    ]
}

/// The owner's `statusLine` setting: the command, and the padding Claude Code adds around it.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnStatusLine {
    pub command: String,
    pub padding: Option<Number>,
}

/// The `statusLine` of the Claude settings that apply to a tab in `dir`. Each key comes from the
/// most specific file that sets it, the way Claude Code merges them. A setting that is not a
/// command, and Tidewatch's own command, never count.
#[must_use]
pub fn own_status_line(claude_dir: &Path, dir: &Path) -> Option<OwnStatusLine> {
    let mut command = None;
    let mut padding = None;
    for file in settings_files(claude_dir, dir) {
        let Some(settings) = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            continue;
        };
        let Some(line) = settings.get("statusLine").and_then(Value::as_object) else { continue };
        if line.get("type").and_then(Value::as_str).is_some_and(|kind| kind != "command") {
            continue;
        }
        if let Some(text) = line.get("command").and_then(Value::as_str)
            && !text.trim().is_empty()
            && !text.contains(STATUSLINE_FLAG)
        {
            command = Some(text.to_owned());
        }
        if let Some(Value::Number(number)) = line.get("padding") {
            padding = Some(number.clone());
        }
    }
    command.map(|command| OwnStatusLine { command, padding })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn status_line(command: &str) -> String {
        format!(r#"{{"statusLine":{{"type":"command","command":"{command}"}}}}"#)
    }

    #[test]
    fn the_status_line_comes_from_the_most_specific_file_that_sets_it() {
        let home = tempfile::tempdir().unwrap();
        let tab = tempfile::tempdir().unwrap();
        assert_eq!(own_status_line(home.path(), tab.path()), None);
        write(home.path(), "settings.json", &status_line("user.sh"));
        let found = own_status_line(home.path(), tab.path()).unwrap();
        assert_eq!((found.command.as_str(), found.padding), ("user.sh", None));
        write(tab.path(), ".claude/settings.json", &status_line("project.sh"));
        assert_eq!(own_status_line(home.path(), tab.path()).unwrap().command, "project.sh");
        write(tab.path(), ".claude/settings.local.json", &status_line("local.sh"));
        assert_eq!(own_status_line(home.path(), tab.path()).unwrap().command, "local.sh");
    }

    #[test]
    fn the_padding_is_merged_key_by_key_like_claude_code_does() {
        let home = tempfile::tempdir().unwrap();
        let tab = tempfile::tempdir().unwrap();
        write(
            home.path(),
            "settings.json",
            r#"{"statusLine":{"type":"command","command":"user.sh","padding":2}}"#,
        );
        write(tab.path(), ".claude/settings.json", &status_line("project.sh"));
        let found = own_status_line(home.path(), tab.path()).unwrap();
        assert_eq!(found.command, "project.sh");
        assert_eq!(found.padding, Some(2.into()));
    }

    #[test]
    fn a_status_line_that_is_not_a_command_or_is_tidewatchs_own_is_not_the_owners() {
        let home = tempfile::tempdir().unwrap();
        let tab = tempfile::tempdir().unwrap();
        write(home.path(), "settings.json", &status_line("user.sh"));
        write(
            tab.path(),
            ".claude/settings.json",
            r#"{"statusLine":{"type":"text","command":"other.sh"}}"#,
        );
        write(
            tab.path(),
            ".claude/settings.local.json",
            &status_line("/app/tidewatch --statusline /state/tab"),
        );
        assert_eq!(own_status_line(home.path(), tab.path()).unwrap().command, "user.sh");
        write(home.path(), "settings.json", "{ not json");
        assert_eq!(own_status_line(home.path(), tab.path()), None);
        write(home.path(), "settings.json", &status_line("  "));
        assert_eq!(own_status_line(home.path(), tab.path()), None);
    }
}
