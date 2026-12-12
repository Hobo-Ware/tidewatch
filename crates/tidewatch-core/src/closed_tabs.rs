//! `.state/closed-tabs.jsonl`: one JSON line for every agent tab Tidewatch closed, so the tab can
//! come back with its conversation. The session file's history is gone once the tab closes, so
//! the line keeps what a reopen needs: the worktree, its branch and commits (a tab in a task
//! folder has the folder alone), the model, effort, level, CLI, session id and title, and the avatar
//! the tab wore. The newest 100 lines stay; each rewrite is atomic.

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agents::Level;
use crate::avatar::Avatar;
use crate::fsutil::write_atomic;
use crate::paths::TidewatchPaths;
use crate::removal_log::Entry;
use crate::session::{SavedAgentTab, SavedTab, SavedWindow};
use crate::worktree::Worktree;

pub const KEEP: usize = 100;
pub const WINDOW_SECS: u64 = 14 * 24 * 60 * 60;

/// What the closing tab knows of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub title: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub level: Level,
    pub session_id: Option<String>,
    pub label: String,
    pub chosen_name: Option<String>,
    pub summary: Option<String>,
    pub avatar: Option<Avatar>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    pub at: u64,
    pub repo: PathBuf,
    pub path: PathBuf,
    /// `None` for a tab that ran in a folder with no worktree.
    pub branch: Option<String>,
    pub sha: Option<String>,
    pub head: Option<String>,
    /// The profile of a line written before providers: a `profiles.toml` key or its display name.
    /// Read so such a line reopens with that profile's model and effort; never written.
    #[serde(default, skip_serializing)]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub level: Level,
    pub agent: String,
    pub session_id: Option<String>,
    pub title: String,
    pub branch_kept: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Avatar>,
}

impl Closed {
    /// The line for a removal that was just logged.
    #[must_use]
    pub fn removed(tab: &Tab, entry: &Entry) -> Self {
        Self {
            at: entry.at,
            repo: entry.repo.clone(),
            path: entry.path.clone(),
            branch: Some(entry.branch.clone()),
            sha: entry.sha.clone(),
            head: entry.head.clone(),
            profile: None,
            model: tab.model.clone(),
            effort: tab.effort.clone(),
            level: tab.level,
            agent: tab.agent.clone(),
            session_id: tab.session_id.clone(),
            title: tab.title.clone(),
            branch_kept: entry.branch_kept,
            label: tab.label.clone(),
            chosen_name: tab.chosen_name.clone(),
            summary: tab.summary.clone(),
            avatar: tab.avatar.clone(),
        }
    }

    /// The line for a tab closed while its worktree stays.
    #[must_use]
    pub fn kept(tab: &Tab, worktree: &Worktree, sha: Option<String>, head: Option<String>) -> Self {
        Self {
            at: Entry::now(),
            repo: worktree.repo.clone(),
            path: worktree.path.clone(),
            branch: Some(worktree.branch.clone()),
            sha,
            head,
            profile: None,
            model: tab.model.clone(),
            effort: tab.effort.clone(),
            level: tab.level,
            agent: tab.agent.clone(),
            session_id: tab.session_id.clone(),
            title: tab.title.clone(),
            branch_kept: true,
            label: tab.label.clone(),
            chosen_name: tab.chosen_name.clone(),
            summary: tab.summary.clone(),
            avatar: tab.avatar.clone(),
        }
    }

    /// The line for a tab closed in a folder with no worktree: `repo` is the window's folder and
    /// `path` the folder the agent ran in.
    #[must_use]
    pub fn in_folder(tab: &Tab, repo: PathBuf, path: PathBuf) -> Self {
        Self {
            at: Entry::now(),
            repo,
            path,
            branch: None,
            sha: None,
            head: None,
            profile: None,
            model: tab.model.clone(),
            effort: tab.effort.clone(),
            level: tab.level,
            agent: tab.agent.clone(),
            session_id: tab.session_id.clone(),
            title: tab.title.clone(),
            branch_kept: false,
            label: tab.label.clone(),
            chosen_name: tab.chosen_name.clone(),
            summary: tab.summary.clone(),
            avatar: tab.avatar.clone(),
        }
    }

    /// The label the tab showed; an older line without one gives its title.
    #[must_use]
    pub fn shown(&self) -> &str {
        if self.label.trim().is_empty() { &self.title } else { &self.label }
    }

    /// The worktree the tab ran in, `None` for a tab that ran in a folder.
    #[must_use]
    pub fn worktree(&self) -> Option<Worktree> {
        let branch = self.branch.clone()?;
        Some(Worktree { repo: self.repo.clone(), path: self.path.clone(), branch })
    }

    /// The one-tab saved window the restore path plans to bring the tab back.
    #[must_use]
    pub fn saved_window(&self) -> SavedWindow {
        let tab = SavedTab::Agent(Box::new(SavedAgentTab {
            dir: self.path.clone(),
            branch: self.branch.clone(),
            agent: self.agent.clone(),
            profile: self.profile.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            level: self.level,
            session_id: self.session_id.clone(),
            stages: None,
            crashed: false,
            folder_repo: None,
            panel_folded: false,
            chosen_name: self.chosen_name.clone(),
            state_key: None,
            account: None,
        }));
        SavedWindow {
            dir: self.repo.clone(),
            other: self.branch.is_none(),
            active: 0,
            focus_mode: false,
            tabs: vec![tab],
            main_splits: None,
            today_open: Vec::new(),
        }
    }
}

/// Appends one line and keeps the newest [`KEEP`], through an atomic rewrite.
pub fn append(paths: &TidewatchPaths, closed: &Closed) -> std::io::Result<()> {
    let mut all = load(paths);
    all.push(closed.clone());
    let from = all.len().saturating_sub(KEEP);
    let mut text = String::new();
    for line in &all[from..] {
        text.push_str(&serde_json::to_string(line).map_err(std::io::Error::other)?);
        text.push('\n');
    }
    write_atomic(&paths.closed_tabs_log(), &text)
}

#[must_use]
pub fn load(paths: &TidewatchPaths) -> Vec<Closed> {
    std::fs::read_to_string(paths.closed_tabs_log())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// What the Recently closed list shows: tabs closed within [`WINDOW_SECS`] of `now` that have a
/// session id, are not open in a tab again, newest first, one per session.
#[must_use]
pub fn listing<'a>(all: &'a [Closed], now: u64, is_open: &dyn Fn(&str) -> bool) -> Vec<&'a Closed> {
    let mut newest: Vec<&Closed> = all.iter().collect();
    newest.sort_by_key(|closed| std::cmp::Reverse(closed.at));
    let mut seen = HashSet::new();
    newest
        .into_iter()
        .filter(|closed| closed.at.saturating_add(WINDOW_SECS) >= now)
        .filter_map(|closed| {
            let id = closed.session_id.as_deref().filter(|id| !id.is_empty())?;
            (seen.insert(id) && !is_open(id)).then_some(closed)
        })
        .collect()
}

#[cfg(test)]
mod tests;
