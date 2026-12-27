//! What a tab's reply box has not sent yet, kept in `reply-draft.json` beside the tab's notes so a
//! restart brings it back: the half-written message, its files and the messages held for the agent.
//! An empty draft is no file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fsutil::{read_json, remove_file_if_present, save_json};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub pictures: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldMessage>,
}

/// A message the owner sent that waits for the agent to be free.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMessage {
    pub text: String,
    pub at_ms: i64,
    /// It came back with a reopened tab, so only the owner sends it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
}

impl Draft {
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.pictures.is_empty() && self.held.is_empty()
    }
}

/// The saved draft, with the files that are gone left out. None when there is nothing to bring back.
#[must_use]
pub fn load(file: &Path) -> Option<Draft> {
    let mut draft: Draft = read_json(file)?;
    draft.pictures.retain(|path| path.exists());
    (!draft.is_blank()).then_some(draft)
}

/// Writes `draft` to `file`, or removes the file when the draft is blank.
///
/// # Errors
/// When the file cannot be written or removed.
pub fn save(file: &Path, draft: &Draft) -> std::io::Result<()> {
    if draft.is_blank() {
        return remove_file_if_present(file);
    }
    save_json(file, draft)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_comes_back_with_its_text_and_the_files_that_still_exist() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tab").join("reply-draft.json");
        let kept = dir.path().join("shot.png");
        std::fs::write(&kept, b"x").unwrap();
        let draft = Draft {
            text: "check the totals".into(),
            pictures: vec![kept.clone(), dir.path().join("gone.png")],
            held: Vec::new(),
        };
        save(&file, &draft).unwrap();
        let back = load(&file).unwrap();
        let want =
            Draft { text: "check the totals".into(), pictures: vec![kept], held: Vec::new() };
        assert_eq!(back, want);
    }

    #[test]
    fn a_blank_draft_removes_the_file_and_loads_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("reply-draft.json");
        save(&file, &Draft { text: "x".into(), ..Draft::default() }).unwrap();
        assert!(file.exists());
        save(&file, &Draft { text: "  ".into(), ..Draft::default() }).unwrap();
        assert!(!file.exists());
        save(&file, &Draft::default()).unwrap();
        assert_eq!(load(&file), None);
    }

    #[test]
    fn held_messages_alone_keep_the_file_and_a_file_without_them_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("reply-draft.json");
        let held = vec![HeldMessage { text: "then push".into(), at_ms: 5, parked: false }];
        save(&file, &Draft { held: held.clone(), ..Draft::default() }).unwrap();
        assert_eq!(load(&file).map(|draft| draft.held), Some(held));
        std::fs::write(&file, r#"{"text":"old","pictures":[]}"#).unwrap();
        assert_eq!(load(&file), Some(Draft { text: "old".into(), ..Draft::default() }));
    }

    #[test]
    fn a_broken_file_is_no_draft() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("reply-draft.json");
        std::fs::write(&file, "{").unwrap();
        assert_eq!(load(&file), None);
    }
}
