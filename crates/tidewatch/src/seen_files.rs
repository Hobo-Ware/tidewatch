//! Which changed files the owner has read in the review. A tick belongs to what the file said when
//! it was ticked, so a file the agent edits again is unread again.

use std::collections::HashMap;

use kelp_core::ObjectId;
use kelp_core::commit::FileChange;

/// A number that changes when the file's diff does, `None` while it is not known.
pub(crate) type Print = Option<u64>;

/// The ticks per commit, `None` for the uncommitted changes.
#[derive(Debug, Default)]
pub(crate) struct SeenFiles(HashMap<Option<ObjectId>, HashMap<String, Print>>);

impl SeenFiles {
    pub(crate) fn toggle(&mut self, commit: Option<ObjectId>, path: &str, print: Print) {
        let files = self.0.entry(commit).or_default();
        if files.remove(path).is_none() {
            files.insert(path.to_owned(), print);
        }
    }

    pub(crate) fn has(&self, commit: Option<ObjectId>, path: &str) -> bool {
        self.0.get(&commit).is_some_and(|files| files.contains_key(path))
    }

    pub(crate) fn count(&self, commit: Option<ObjectId>) -> usize {
        self.0.get(&commit).map_or(0, HashMap::len)
    }

    pub(crate) fn paths(&self, commit: Option<ObjectId>) -> Vec<String> {
        self.0.get(&commit).map_or_else(Vec::new, |files| files.keys().cloned().collect())
    }

    /// Takes the files as they are now: a tick goes when its file is gone or says something else.
    pub(crate) fn refresh(
        &mut self,
        commit: Option<ObjectId>,
        list: &[FileChange],
        prints: &[Print],
    ) {
        let Some(files) = self.0.get_mut(&commit) else { return };
        let now: HashMap<&str, Print> =
            list.iter().zip(prints).map(|(file, print)| (file.path.as_str(), *print)).collect();
        files.retain(|path, ticked| {
            let Some(print) = now.get(path.as_str()) else { return false };
            match (*ticked, *print) {
                (Some(then), Some(now)) => then == now,
                (None, Some(_)) => {
                    *ticked = *print;
                    true
                }
                (_, None) => true,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kelp_core::commit::ChangeKind;

    fn list(paths: &[&str]) -> Vec<FileChange> {
        paths
            .iter()
            .map(|path| FileChange { path: (*path).to_owned(), kind: ChangeKind::Modified })
            .collect()
    }

    #[test]
    fn a_tick_stays_until_the_file_is_edited_again_or_gone() {
        let files = list(&["a", "b", "c"]);
        let mut seen = SeenFiles::default();
        seen.toggle(None, "a", Some(1));
        seen.toggle(None, "b", Some(2));
        seen.toggle(None, "c", Some(3));
        seen.refresh(None, &files, &[Some(1), Some(9), Some(3)]);
        assert_eq!((seen.has(None, "a"), seen.has(None, "b"), seen.count(None)), (true, false, 2));
        seen.refresh(None, &files[..1], &[Some(1)]);
        assert_eq!(seen.paths(None), ["a"]);
    }

    #[test]
    fn a_tick_set_before_the_file_was_read_takes_its_first_print() {
        let files = list(&["a"]);
        let mut seen = SeenFiles::default();
        seen.toggle(None, "a", None);
        seen.refresh(None, &files, &[None]);
        assert!(seen.has(None, "a"));
        seen.refresh(None, &files, &[Some(4)]);
        assert!(seen.has(None, "a"));
        seen.refresh(None, &files, &[Some(5)]);
        assert!(!seen.has(None, "a"));
    }

    #[test]
    fn a_second_click_takes_the_tick_away_and_commits_keep_their_own() {
        let commit = ObjectId::from_hex(b"298061d0000000000000000000000000000000aa").ok();
        let mut seen = SeenFiles::default();
        seen.toggle(commit, "a", Some(1));
        assert!(seen.has(commit, "a") && !seen.has(None, "a"));
        seen.toggle(commit, "a", Some(1));
        assert_eq!(seen.count(commit), 0);
    }
}
