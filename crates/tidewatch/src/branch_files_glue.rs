//! The files each worktree's branch changed against its base, for the footer of the newest report:
//! read on a job thread when the Reader first shows a folder, again once a finished turn is newer
//! than the read, and again when the read is more than `STALE` old.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tidewatch_core::branch_files::{self, FileStat};
use tidewatch_core::tools::Tools;

use crate::jobs::Jobs;

const STALE: Duration = Duration::from_secs(60);
const READ_LIMIT: Duration = Duration::from_secs(10);

type Read = (PathBuf, Option<u64>, Arc<Vec<FileStat>>);

struct Known {
    at: Instant,
    turn: Option<u64>,
    files: Arc<Vec<FileStat>>,
}

pub(crate) struct Host {
    jobs: Jobs<Read>,
    loaded: HashMap<PathBuf, Known>,
    loading: HashSet<PathBuf>,
}

/// Whether the files of a folder are read again: never read, read before the newest finished turn
/// `turn`, or read too long ago.
fn due(known: Option<&Known>, turn: Option<u64>) -> bool {
    known.is_none_or(|known| (turn.is_some() && known.turn != turn) || known.at.elapsed() > STALE)
}

impl Host {
    pub(crate) fn new() -> Self {
        Self { jobs: Jobs::new(), loaded: HashMap::new(), loading: HashSet::new() }
    }

    /// The changed files of `folder` as last read. `turn` names the newest finished turn, so a
    /// turn that ends brings a fresh read.
    pub(crate) fn files(
        &mut self,
        ctx: &egui::Context,
        folder: &Path,
        turn: Option<u64>,
    ) -> Arc<Vec<FileStat>> {
        for (folder, turn, files) in self.jobs.drain() {
            self.loading.remove(&folder);
            self.loaded.insert(folder, Known { at: Instant::now(), turn, files });
        }
        let known = self.loaded.get(folder);
        if due(known, turn) && self.loading.insert(folder.to_path_buf()) {
            let folder = folder.to_path_buf();
            self.jobs.spawn(ctx, move || {
                let tools = Tools::system().with_limit(READ_LIMIT);
                let files = branch_files::read(&tools, &folder).unwrap_or_default();
                (folder, turn, Arc::new(files))
            });
        }
        known.map_or_else(Arc::default, |known| Arc::clone(&known.files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_read_once_then_again_after_a_newer_finished_turn_or_when_stale() {
        let fresh = Known { at: Instant::now(), turn: Some(4), files: Arc::default() };
        assert!(due(None, None));
        assert!(!due(Some(&fresh), Some(4)));
        assert!(!due(Some(&fresh), None), "a running turn reads nothing new");
        assert!(due(Some(&fresh), Some(9)));
        let at = Instant::now()
            .checked_sub(STALE + Duration::from_secs(1))
            .expect("the clock runs past a minute");
        let old = Known { at, ..fresh };
        assert!(due(Some(&old), Some(4)));
    }
}
