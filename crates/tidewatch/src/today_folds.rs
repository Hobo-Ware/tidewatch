//! The sections of the Today screen that fold, and which of them are open for each repo. The open
//! ones of a repo are saved with it in `session.toml` (`SavedWindow::today_open`), so a restart
//! finds them as they were; every section starts folded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A part of the Today screen that folds its rest in or out in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Fold {
    /// Working agents past the first six.
    Working,
    Idle,
    Poofed,
    Finished,
    Events,
    Parked,
    Todos,
    FinishedTodos,
}

impl Fold {
    const ALL: [Self; 8] = [
        Self::Working,
        Self::Idle,
        Self::Poofed,
        Self::Finished,
        Self::Events,
        Self::Parked,
        Self::Todos,
        Self::FinishedTodos,
    ];

    /// The name the session file keeps.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Idle => "idle",
            Self::Poofed => "poofed",
            Self::Finished => "finished",
            Self::Events => "events",
            Self::Parked => "parked",
            Self::Todos => "todos",
            Self::FinishedTodos => "finished_todos",
        }
    }

    pub(crate) fn of_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fold| fold.name() == name)
    }
}

/// The open sections of each repo, by the repo's folder.
#[derive(Debug, Default)]
pub(crate) struct Folds {
    open: HashMap<PathBuf, Vec<Fold>>,
}

impl Folds {
    pub(crate) fn of(&self, repo: &Path) -> &[Fold] {
        self.open.get(repo).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn set(&mut self, repo: &Path, open: Vec<Fold>) {
        self.open.insert(repo.to_path_buf(), open);
    }

    /// What a restored repo saved, unless the owner already folded something there since the
    /// launch. A name this version does not know is skipped.
    pub(crate) fn restore(&mut self, repo: &Path, saved: &[String]) {
        if self.open.contains_key(repo) {
            return;
        }
        let open: Vec<Fold> = saved.iter().filter_map(|name| Fold::of_name(name)).collect();
        if !open.is_empty() {
            self.set(repo, open);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fold_reads_back_from_its_saved_name() {
        for fold in Fold::ALL {
            assert_eq!(Fold::of_name(fold.name()), Some(fold), "{fold:?}");
        }
        assert_eq!(Fold::of_name("sideways"), None);
    }

    #[test]
    fn each_repo_keeps_its_own_open_sections() {
        let (web, api) = (Path::new("/work/web"), Path::new("/work/api"));
        let mut folds = Folds::default();
        folds.set(web, vec![Fold::Todos]);
        assert_eq!(folds.of(web), [Fold::Todos]);
        assert_eq!(folds.of(api), []);
        folds.set(web, Vec::new());
        assert_eq!(folds.of(web), []);
    }

    #[test]
    fn a_restore_reads_the_saved_names_and_never_undoes_a_fold_made_since_launch() {
        type Case = (Option<Vec<Fold>>, &'static [&'static str], Vec<Fold>);
        let cases: [Case; 5] = [
            (None, &["todos", "poofed"], vec![Fold::Todos, Fold::Poofed]),
            (None, &["todos", "unknown"], vec![Fold::Todos]),
            (None, &[], vec![]),
            (Some(vec![Fold::Idle]), &["todos"], vec![Fold::Idle]),
            (Some(vec![]), &["todos"], vec![]),
        ];
        let repo = Path::new("/work/web");
        for (before, saved, want) in cases {
            let mut folds = Folds::default();
            if let Some(before) = before.clone() {
                folds.set(repo, before);
            }
            let saved: Vec<String> = saved.iter().map(|name| (*name).to_owned()).collect();
            folds.restore(repo, &saved);
            assert_eq!(folds.of(repo), want, "{before:?} {saved:?}");
        }
    }
}
