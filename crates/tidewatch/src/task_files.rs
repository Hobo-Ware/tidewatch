//! The Files list of a task folder (pure): what the agent made or changed, newest first. Files
//! changed in the last hour come from the folder look; files the agent's own Write and Edit calls
//! named, and that are still there, are added after them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tidewatch_core::folder_repos::RecentFile;

pub(crate) const MAX_ROWS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileRow {
    pub(crate) path: PathBuf,
    /// The path inside the folder, as the row shows it.
    pub(crate) name: String,
    /// `None` for a file known only from the agent's call.
    pub(crate) modified_ms: Option<i64>,
}

fn hidden(relative: &Path) -> bool {
    relative.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

pub(crate) fn rows(folder: &Path, recent: &[RecentFile], edits: &[PathBuf]) -> Vec<FileRow> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut rows: Vec<FileRow> = recent
        .iter()
        .map(|file| FileRow {
            path: folder.join(&file.path),
            name: file.path.clone(),
            modified_ms: Some(file.modified_ms),
        })
        .inspect(|row| {
            seen.insert(row.path.clone());
        })
        .collect();
    for path in edits.iter().rev() {
        let Ok(relative) = path.strip_prefix(folder) else { continue };
        if hidden(relative) || !seen.insert(path.clone()) {
            continue;
        }
        rows.push(FileRow {
            path: path.clone(),
            name: relative.to_string_lossy().into_owned(),
            modified_ms: None,
        });
    }
    rows.truncate(MAX_ROWS);
    rows
}

/// The three letters a row's plate shows: the extension, or `FILE` without one.
pub(crate) fn kind_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|ext| ext.to_string_lossy().chars().take(4).collect::<String>().to_uppercase())
        .filter(|ext| !ext.is_empty())
        .unwrap_or_else(|| "FILE".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recent(path: &str, modified_ms: i64) -> RecentFile {
        RecentFile { path: path.to_owned(), modified_ms }
    }

    #[test]
    fn recent_files_come_first_then_the_agents_other_edits_newest_call_first() {
        let folder = Path::new("/tasks/trip");
        let recent = [recent("hotels.md", 9_000), recent("notes/day1.md", 5_000)];
        let edits = [
            PathBuf::from("/tasks/trip/old.md"),
            PathBuf::from("/tasks/trip/hotels.md"),
            PathBuf::from("/tasks/trip/flights.md"),
        ];
        let got = rows(folder, &recent, &edits);
        let names: Vec<_> = got.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["hotels.md", "notes/day1.md", "flights.md", "old.md"]);
        assert_eq!(got[0].path, PathBuf::from("/tasks/trip/hotels.md"));
        assert_eq!(
            got.iter().map(|row| row.modified_ms).collect::<Vec<_>>(),
            [Some(9_000), Some(5_000), None, None]
        );
    }

    #[test]
    fn an_edit_outside_the_folder_or_in_a_hidden_place_is_not_listed() {
        let folder = Path::new("/tasks/trip");
        let edits = [
            PathBuf::from("/elsewhere/a.md"),
            PathBuf::from("/tasks/trip/.hidden/b.md"),
            PathBuf::from("/tasks/trip/ok.md"),
        ];
        let got = rows(folder, &[], &edits);
        assert_eq!(got.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["ok.md"]);
    }

    #[test]
    fn the_list_stops_at_its_cap() {
        let recent: Vec<_> = (0..MAX_ROWS + 20).map(|n| recent(&format!("f{n}"), 1)).collect();
        assert_eq!(rows(Path::new("/t"), &recent, &[]).len(), MAX_ROWS);
    }

    #[test]
    fn a_row_plate_names_the_kind_of_file() {
        let cases = [
            ("flights.md", "MD"),
            ("budget.xlsx", "XLSX"),
            ("README", "FILE"),
            ("a.markdown", "MARK"),
        ];
        for (name, want) in cases {
            assert_eq!(kind_of(name), want, "{name}");
        }
    }
}
