//! Undo last change for a task folder outside git: a checkpoint is taken on a `Jobs` thread when an
//! agent's turn starts, and the Files pane's button puts the newest one back, also on a thread. The
//! state per tab is what the button needs: whether a checkpoint exists, why it is off, what the last
//! undo did.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use tidewatch_core::checkpoint::{self, LIMITS, Restored, Taken};
use tidewatch_core::text::plural;

use crate::jobs::Jobs;
use crate::pane::{Body, Pane};
use crate::repo::Workspace;
use crate::tabs::Tab;

const STORE: &str = "checkpoints";

/// Where a tab keeps its checkpoints: next to its notes in the tab's state folder.
pub(crate) fn store_of(notes_file: &Path) -> Option<PathBuf> {
    Some(notes_file.parent()?.join(STORE))
}

/// The folder and the checkpoint store of an agent tab that runs in a task folder, `None` for a
/// tab in a git repo, a worktree tab, the main tab or an agent that has not started.
pub(crate) fn task_of<T>(workspace: &Workspace, tab: &Tab<Pane<T>>) -> Option<(PathBuf, PathBuf)> {
    if workspace.is_repo() || !matches!(tab.pane.body, Body::Shell(_)) {
        return None;
    }
    let folder = crate::folder_panel::folder_of(workspace, tab)?;
    let store = store_of(tab.pane.agent.as_ref()?.run.notes_file.as_deref()?)?;
    Some((folder, store))
}

enum Done {
    Taken { tab: u64, result: io::Result<Taken>, kept: usize },
    Undone { tab: u64, result: io::Result<Option<Restored>>, kept: usize },
    Counted { tab: u64, kept: usize },
}

#[derive(Default)]
struct Entry {
    kept: Option<usize>,
    too_big: bool,
    taking: bool,
    undoing: bool,
    said: Option<String>,
}

pub(crate) struct Undo {
    jobs: Jobs<Done>,
    tabs: HashMap<u64, Entry>,
}

/// Why the button is off, or `None` when it works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Working,
    Busy,
    TooBig,
    Nothing,
}

impl Refusal {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Working => "The agent is working. Undo once it has finished its turn.",
            Self::Busy => "Working on it...",
            Self::TooBig => {
                "This folder is too big to keep a copy of (over 5,000 files or 500 MB), so there is nothing to undo."
            }
            Self::Nothing => {
                "Nothing to undo yet: a copy is taken before each of the agent's turns."
            }
        }
    }
}

/// What the Files pane shows of a tab's undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct View {
    pub(crate) refusal: Option<Refusal>,
    pub(crate) said: Option<String>,
}

/// What an undo did, in words.
pub(crate) fn said(restored: &Restored) -> String {
    let put_back = plural(restored.put_back.len(), "file", "files");
    match (restored.put_back.len(), restored.set_aside.len()) {
        (0, 0) => "Nothing had changed, the folder is as it was.".to_owned(),
        (_, 0) => format!("Put back {put_back}."),
        (0, aside) => format!("Set aside {} the agent added.", plural(aside, "file", "files")),
        (_, aside) => format!(
            "Put back {put_back} and set aside {} the agent added. Nothing was deleted.",
            plural(aside, "file", "files")
        ),
    }
}

impl Undo {
    pub(crate) fn new() -> Self {
        Self { jobs: Jobs::new(), tabs: HashMap::new() }
    }

    pub(crate) fn keep(&mut self, open: &std::collections::HashSet<u64>) {
        self.tabs.retain(|tab, _| open.contains(tab));
    }

    /// An agent's turn started in `folder`: copy it first, unless a copy or an undo is under way.
    pub(crate) fn turn_started(
        &mut self,
        ctx: &egui::Context,
        tab: u64,
        (folder, store): (PathBuf, PathBuf),
    ) {
        let entry = self.tabs.entry(tab).or_default();
        if entry.taking || entry.undoing {
            return;
        }
        entry.taking = true;
        self.jobs.spawn(ctx, move || {
            let result = checkpoint::take(&folder, &store, LIMITS);
            Done::Taken { tab, result, kept: count(&store) }
        });
    }

    /// Reads how many checkpoints a restored tab already has, once.
    pub(crate) fn look(&mut self, ctx: &egui::Context, tab: u64, store: &Path) {
        if self.tabs.contains_key(&tab) {
            return;
        }
        self.tabs.insert(tab, Entry::default());
        let store = store.to_path_buf();
        self.jobs.spawn(ctx, move || Done::Counted { tab, kept: count(&store) });
    }

    /// The button was pressed: put the newest copy back.
    pub(crate) fn undo(
        &mut self,
        ctx: &egui::Context,
        tab: u64,
        (folder, store): (PathBuf, PathBuf),
    ) {
        let entry = self.tabs.entry(tab).or_default();
        if entry.undoing || entry.taking {
            return;
        }
        entry.undoing = true;
        entry.said = None;
        self.jobs.spawn(ctx, move || {
            let result = checkpoint::undo_last(&folder, &store);
            Done::Undone { tab, result, kept: count(&store) }
        });
    }

    /// Collects finished jobs; the tabs whose folder an undo just changed, for the caller to look
    /// at again.
    pub(crate) fn drain(&mut self) -> Vec<u64> {
        let mut changed = Vec::new();
        for done in self.jobs.drain() {
            match done {
                Done::Counted { tab, kept } => {
                    if let Some(entry) = self.tabs.get_mut(&tab) {
                        entry.kept = Some(kept);
                    }
                }
                Done::Taken { tab, result, kept } => {
                    let Some(entry) = self.tabs.get_mut(&tab) else { continue };
                    entry.taking = false;
                    entry.kept = Some(kept);
                    match result {
                        Ok(Taken::Saved(_)) => entry.too_big = false,
                        Ok(Taken::TooBig) => entry.too_big = true,
                        Err(error) => eprintln!("tidewatch: no undo point for tab {tab}: {error}"),
                    }
                }
                Done::Undone { tab, result, kept } => {
                    let Some(entry) = self.tabs.get_mut(&tab) else { continue };
                    entry.undoing = false;
                    entry.kept = Some(kept);
                    changed.push(tab);
                    entry.said = Some(match result {
                        Ok(Some(restored)) => said(&restored),
                        Ok(None) => "There was no copy to put back.".to_owned(),
                        Err(error) => format!("Could not undo: {error}"),
                    });
                }
            }
        }
        changed
    }

    pub(crate) fn view(&self, tab: u64, agent_working: bool) -> View {
        let Some(entry) = self.tabs.get(&tab) else {
            return View { refusal: Some(Refusal::Nothing), said: None };
        };
        let refusal = if entry.undoing || entry.taking {
            Some(Refusal::Busy)
        } else if agent_working {
            Some(Refusal::Working)
        } else if entry.kept == Some(0) && entry.too_big {
            Some(Refusal::TooBig)
        } else if entry.kept.is_none_or(|kept| kept == 0) {
            Some(Refusal::Nothing)
        } else {
            None
        };
        View { refusal, said: entry.said.clone() }
    }
}

fn count(store: &Path) -> usize {
    checkpoint::ids(store).map_or(0, |ids| ids.len())
}

#[cfg(test)]
mod tests;
