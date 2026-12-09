//! The folder of a task that starts from a name: `~/Tidewatch/<name>`, made when the task is
//! created and never reused for another one.

use std::io;
use std::path::{Path, PathBuf};

use crate::paths::home_dir;
use crate::text::squash;

const ROOT: &str = "Tidewatch";
const MAX_CHARS: usize = 60;
const FALLBACK: &str = "Task";

/// The folder name a task name makes: whitespace squashed, no path separators or control
/// characters, no leading dots, at most `MAX_CHARS` characters. A name with nothing left is `Task`.
#[must_use]
pub fn folder_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':') { ' ' } else { c })
        .collect();
    let squashed = squash(&plain);
    let trimmed: String = squashed.trim_start_matches('.').chars().take(MAX_CHARS).collect();
    let trimmed = trimmed.trim();
    if trimmed.is_empty() { FALLBACK.to_owned() } else { trimmed.to_owned() }
}

/// Where tasks live: `~/Tidewatch`. `None` when `HOME` is unset.
#[must_use]
pub fn root() -> Option<PathBuf> {
    home_dir().map(|home| home.join(ROOT))
}

/// Makes the folder for `name` under `root`, the first of `<name>`, `<name> 2`, `<name> 3`, ...
/// that does not exist yet.
pub fn create_in(root: &Path, name: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let base = folder_name(name);
    let mut attempt = 1u32;
    loop {
        let folder =
            root.join(if attempt == 1 { base.clone() } else { format!("{base} {attempt}") });
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Makes the folder for `name` under `~/Tidewatch`.
pub fn create(name: &str) -> io::Result<PathBuf> {
    let root = root().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    create_in(&root, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_plain_folder_name() {
        let cases = [
            ("Lisbon trip", "Lisbon trip"),
            ("  Lisbon \t trip  ", "Lisbon trip"),
            ("taxes/2026", "taxes 2026"),
            ("..hidden", "hidden"),
            ("a:b\\c", "a b c"),
            ("", "Task"),
            ("   ", "Task"),
            ("...", "Task"),
            ("line\nbreak", "line break"),
        ];
        for (name, want) in cases {
            assert_eq!(folder_name(name), want, "{name:?}");
        }
        assert_eq!(folder_name(&"x".repeat(200)).chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_task_gets_its_own_folder_and_a_second_with_the_same_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Tidewatch");
        let first = create_in(&root, "Lisbon trip").unwrap();
        let second = create_in(&root, "Lisbon trip").unwrap();
        let third = create_in(&root, "Lisbon trip").unwrap();
        assert_eq!(first, root.join("Lisbon trip"));
        assert_eq!(second, root.join("Lisbon trip 2"));
        assert_eq!(third, root.join("Lisbon trip 3"));
        assert!(first.is_dir() && second.is_dir() && third.is_dir());
    }

    #[test]
    fn an_existing_folder_is_never_entered_or_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join("Notes")).unwrap();
        std::fs::write(root.join("Notes").join("a.txt"), "kept").unwrap();
        let made = create_in(&root, "Notes").unwrap();
        assert_eq!(made, root.join("Notes 2"));
        assert_eq!(std::fs::read_to_string(root.join("Notes").join("a.txt")).unwrap(), "kept");
    }
}
