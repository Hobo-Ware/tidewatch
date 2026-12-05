//! The saved session in `.state/session.toml` (PLAN.md, D11): per window, the tabs open at the last
//! quit, in order, with what a restart needs to reopen each one.
//!
//! A bad file never stops the app: it loads as an empty session with a stderr note. `restore`
//! decides what to do with the tabs.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agents::Level;
use crate::fsutil::write_atomic;
use crate::meeseeks::Meeseeks;
use crate::meeseeks_log::Poofed;
use crate::paths::TidewatchPaths;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default, rename = "window")]
    pub windows: Vec<SavedWindow>,
}

/// One window: a git repository (worktree tabs) or, with `other`, a plain folder (the Other group).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindow {
    /// The repo root, or the folder in the Other group.
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
    /// Index into `tabs`.
    #[serde(default)]
    pub active: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focus_mode: bool,
    #[serde(default, rename = "tab")]
    pub tabs: Vec<SavedTab>,
    #[serde(default, rename = "park", skip_serializing_if = "Vec::is_empty")]
    pub parked: Vec<SavedPark>,
    /// How the main tab's terminal was split. Absent for one pane, and in a file saved before splits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_splits: Option<SavedSplit>,
    /// The sections of the Today screen left open while this repo was on show, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub today_open: Vec<String>,
    /// The owner's to-dos of this repo snoozed on Today, back the day after.
    #[serde(default, rename = "todo_snooze", skip_serializing_if = "Vec::is_empty")]
    pub todo_snoozed: Vec<SavedSnooze>,
}

/// A to-do the owner snoozed: its text and the day it was snoozed on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SavedSnooze {
    pub text: String,
    pub on: crate::civil_date::Date,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedAxis {
    /// Side by side.
    Row,
    /// Stacked.
    Column,
}

/// The shape of a split terminal: panes and where their dividers were. Each pane starts a fresh
/// shell on restore, so nothing of a pane's content is saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedSplit {
    Pane,
    Split {
        axis: SavedAxis,
        /// Where the divider sits, in thousandths of the first child's share.
        permille: u16,
        a: Box<SavedSplit>,
        b: Box<SavedSplit>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Idle,
    Job,
    Waiting,
    Manual,
    Overflow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPark {
    pub tab: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    #[serde(default)]
    pub since_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
}

/// A tab as it was open. `branch` is `Some` for a tab in an agent worktree (`dir` is that
/// worktree) and `None` for a tab in a shared folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedTab {
    /// The pinned shell in the window's folder.
    Main,
    Shell {
        dir: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    Agent(Box<SavedAgentTab>),
    /// A Meeseeks that poofed: a read-only summary tab with no process and no folder of its own.
    Poofed(Box<Poofed>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAgentTab {
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub agent: String,
    /// The `profiles.toml` key, or the profile's display name.
    pub profile: String,
    /// The level the tab ran at, which may differ from the profile's default.
    pub level: Level,
    /// The id Tidewatch passed with `--session-id`. Codex takes none, so it is filled in later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Set by a session saved while workflows existed. Read so such a tab reopens as a shell; never written.
    #[serde(default, skip_serializing)]
    pub stages: Option<PathBuf>,
    /// The agent process ended abnormally while the app kept running (see
    /// `resume_mode::exit_is_abnormal`). The next launch types its resume command and leaves Enter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub crashed: bool,
    /// The agent was started with remote control on, so a resume starts it the same way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeseeks: Option<Box<Meeseeks>>,
    /// The repo the owner picked in the panel of a tab that runs in a folder holding several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_repo: Option<PathBuf>,
    /// What the agent called its tab with `set_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen_name: Option<String>,
    /// The state folder of a tab with no worktree (its notes, report and links), so a restart
    /// finds them again. A worktree tab's state folder is named after the worktree instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_key: Option<String>,
    /// The account the agent started with. Its sessions live in that account's folder, so a
    /// resume uses it even when the profile has moved to another account since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl SavedTab {
    /// The folder the tab ran in. `window_dir` stands in for the main tab.
    #[must_use]
    pub fn dir<'a>(&'a self, window_dir: &'a Path) -> &'a Path {
        match self {
            Self::Main | Self::Poofed(_) => window_dir,
            Self::Shell { dir, .. } => dir,
            Self::Agent(tab) => &tab.dir,
        }
    }

    #[must_use]
    pub fn branch(&self) -> Option<&str> {
        match self {
            Self::Main | Self::Poofed(_) => None,
            Self::Shell { branch, .. } => branch.as_deref(),
            Self::Agent(tab) => tab.branch.as_deref(),
        }
    }

    /// A short name for messages: the worktree name, else the folder name, else `main`.
    #[must_use]
    pub fn label(&self, window_dir: &Path) -> String {
        if matches!(self, Self::Main) {
            return "main".to_owned();
        }
        if let Self::Poofed(poofed) = self {
            return poofed.name.clone();
        }
        if let Some(branch) = self.branch() {
            return branch
                .strip_prefix(crate::worktree::BRANCH_PREFIX)
                .unwrap_or(branch)
                .to_owned();
        }
        let dir = self.dir(window_dir);
        dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into())
    }
}

impl Session {
    /// A missing file is an empty session. An unreadable or invalid one is too, plus a stderr note.
    #[must_use]
    pub fn load(paths: &TidewatchPaths) -> Self {
        Self::load_file(&paths.session_file())
    }

    fn load_file(file: &Path) -> Self {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("tidewatch: cannot read {} ({e}); starting empty", file.display());
                return Self::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("tidewatch: session.toml is unreadable ({e}); starting empty");
            Self::default()
        })
    }

    pub fn save(&self, paths: &TidewatchPaths) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        write_atomic(&paths.session_file(), &text)
    }

    #[must_use]
    pub fn window(&self, dir: &Path) -> Option<&SavedWindow> {
        self.windows.iter().find(|w| w.dir == dir)
    }

    /// Gathers the windows of folders that belong to one repo into one window of that repo, where
    /// `main_of` names the repo a folder belongs to (`None` keeps the window as it is). A window
    /// already at the repo's folder takes the others' tabs after its own, else the first of them
    /// moves there. Each tab keeps the folder it runs in and its state, only the main tab of a
    /// merged window is dropped. Returns whether anything changed.
    pub fn merge_linked(&mut self, main_of: impl Fn(&Path) -> Option<PathBuf>) -> bool {
        let old = std::mem::take(&mut self.windows);
        let homes: Vec<PathBuf> = old
            .iter()
            .map(|w| (!w.other).then(|| main_of(&w.dir)).flatten().unwrap_or_else(|| w.dir.clone()))
            .collect();
        let absorbs: Vec<usize> = (0..old.len())
            .map(|at| {
                let kin = |other: &usize| !old[*other].other && homes[*other] == homes[at];
                let kin_at_home = |other: &usize| kin(other) && old[*other].dir == homes[at];
                (!old[at].other)
                    .then(|| (0..old.len()).find(kin_at_home).or_else(|| (0..old.len()).find(kin)))
                    .flatten()
                    .unwrap_or(at)
            })
            .collect();
        let mut merged: Vec<SavedWindow> = Vec::new();
        let mut slots = vec![0; old.len()];
        for (at, window) in old.iter().enumerate().filter(|(at, _)| absorbs[*at] == *at) {
            slots[at] = merged.len();
            merged.push(SavedWindow { dir: homes[at].clone(), ..window.clone() });
        }
        for (at, window) in old.iter().enumerate().filter(|(at, _)| absorbs[*at] != *at) {
            let target = &mut merged[slots[absorbs[at]]];
            for (index, tab) in window.tabs.iter().enumerate() {
                if matches!(tab, SavedTab::Main) {
                    continue;
                }
                let moved = target.tabs.len();
                target.tabs.push(tab.clone());
                let parks = window.parked.iter().filter(|park| park.tab == index);
                target.parked.extend(parks.map(|park| SavedPark { tab: moved, ..*park }));
            }
        }
        let changed = merged != old;
        self.windows = merged;
        changed
    }

    /// Replaces the window of the same folder, or adds it, so a repo keeps one entry.
    pub fn replace_window(&mut self, window: SavedWindow) {
        match self.windows.iter_mut().find(|w| w.dir == window.dir) {
            Some(slot) => *slot = window,
            None => self.windows.push(window),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_tab(branch: Option<&str>) -> SavedTab {
        SavedTab::Agent(Box::new(SavedAgentTab {
            dir: PathBuf::from("/root/web-ab12cd/brave-otter"),
            branch: branch.map(str::to_owned),
            agent: "claude".into(),
            profile: "builder".into(),
            level: Level::Edits,
            session_id: Some("0c2cbc96-1111-4222-8333-444455556666".into()),
            stages: None,
            crashed: false,
            remote: false,
            meeseeks: None,
            folder_repo: None,
            chosen_name: None,
            state_key: None,
            account: None,
        }))
    }

    fn linked_window(dir: &str, tab_dirs: &[&str]) -> SavedWindow {
        let tabs = std::iter::once(SavedTab::Main).chain(
            tab_dirs.iter().map(|tab| SavedTab::Shell { dir: PathBuf::from(tab), branch: None }),
        );
        SavedWindow {
            dir: PathBuf::from(dir),
            other: false,
            active: 0,
            focus_mode: false,
            tabs: tabs.collect(),
            parked: Vec::new(),
            main_splits: None,
            today_open: Vec::new(),
            todo_snoozed: Vec::new(),
        }
    }

    fn main_of(dir: &Path) -> Option<PathBuf> {
        let name = dir.file_name()?.to_str()?;
        name.starts_with("web").then(|| PathBuf::from("/w/web"))
    }

    fn summary(session: &Session) -> Vec<(String, Vec<String>)> {
        session
            .windows
            .iter()
            .map(|w| {
                let tabs = w.tabs.iter().map(|tab| match tab {
                    SavedTab::Main => "main".to_owned(),
                    other => other.dir(&w.dir).display().to_string(),
                });
                (w.dir.display().to_string(), tabs.collect())
            })
            .collect()
    }

    fn expected(rows: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        rows.iter()
            .map(|(dir, tabs)| {
                ((*dir).to_owned(), tabs.iter().map(|tab| (*tab).to_owned()).collect())
            })
            .collect()
    }

    #[test]
    fn windows_of_one_repo_merge_into_the_window_at_its_main_folder() {
        let mut session = Session {
            windows: vec![
                linked_window("/w/web-feat-a", &["/w/web-feat-a"]),
                linked_window("/w/api", &["/w/api"]),
                linked_window("/w/web", &["/w/web/src"]),
                linked_window("/w/web-feat-b", &["/w/web-feat-b"]),
                linked_window("/w/web-empty", &[]),
            ],
        };
        assert!(session.merge_linked(main_of));
        assert_eq!(
            summary(&session),
            expected(&[
                ("/w/api", &["main", "/w/api"]),
                ("/w/web", &["main", "/w/web/src", "/w/web-feat-a", "/w/web-feat-b"]),
            ])
        );
        assert!(!session.merge_linked(main_of), "merging again changes nothing");
    }

    #[test]
    fn with_no_window_at_the_main_folder_the_first_linked_one_moves_there() {
        let mut session = Session {
            windows: vec![
                linked_window("/w/web-feat-a", &["/w/web-feat-a"]),
                linked_window("/w/web-feat-b", &["/w/web-feat-b"]),
            ],
        };
        assert!(session.merge_linked(main_of));
        assert_eq!(
            summary(&session),
            expected(&[("/w/web", &["main", "/w/web-feat-a", "/w/web-feat-b"])])
        );
    }

    #[test]
    fn folders_outside_a_repo_and_the_other_group_stay_as_they_are() {
        let mut other = linked_window("/w/web-notes", &["/w/web-notes"]);
        other.other = true;
        let mut session =
            Session { windows: vec![other.clone(), linked_window("/w/gone", &["/w/gone"])] };
        assert!(!session.merge_linked(main_of));
        assert_eq!(session.windows[0], other);
    }

    #[test]
    fn a_merged_tab_keeps_its_park_mark_at_its_new_place() {
        let mut feature = linked_window("/w/web-feat-a", &["/w/web-feat-a"]);
        feature.parked =
            vec![SavedPark { tab: 1, why: Some(Why::Manual), since_ms: 5, keep: false }];
        let mut session =
            Session { windows: vec![linked_window("/w/web", &["/w/web/src"]), feature] };
        assert!(session.merge_linked(main_of));
        assert_eq!(session.windows.len(), 1);
        assert_eq!(
            session.windows[0].parked,
            vec![SavedPark { tab: 2, why: Some(Why::Manual), since_ms: 5, keep: false }]
        );
    }

    fn window() -> SavedWindow {
        SavedWindow {
            dir: PathBuf::from("/work/web"),
            other: false,
            active: 2,
            focus_mode: true,
            tabs: vec![
                SavedTab::Main,
                SavedTab::Shell {
                    dir: PathBuf::from("/root/web-ab12cd/calm-comet"),
                    branch: Some("agent/calm-comet".into()),
                },
                agent_tab(Some("agent/brave-otter")),
                SavedTab::Agent(Box::new(SavedAgentTab {
                    dir: PathBuf::from("/work/web"),
                    branch: None,
                    agent: "codex".into(),
                    profile: "codex-builder".into(),
                    level: Level::Plan,
                    session_id: None,
                    stages: None,
                    crashed: false,
                    remote: false,
                    meeseeks: None,
                    folder_repo: None,
                    chosen_name: None,
                    state_key: None,
                    account: None,
                })),
            ],
            parked: Vec::new(),
            main_splits: None,
            today_open: Vec::new(),
            todo_snoozed: Vec::new(),
        }
    }

    fn three_panes() -> SavedSplit {
        SavedSplit::Split {
            axis: SavedAxis::Row,
            permille: 500,
            a: Box::new(SavedSplit::Pane),
            b: Box::new(SavedSplit::Split {
                axis: SavedAxis::Column,
                permille: 300,
                a: Box::new(SavedSplit::Pane),
                b: Box::new(SavedSplit::Pane),
            }),
        }
    }

    #[test]
    fn the_split_of_the_main_tab_round_trips_through_the_file() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let split = SavedWindow { main_splits: Some(three_panes()), ..window() };
        let session = Session { windows: vec![split] };
        session.save(&paths).unwrap();
        assert_eq!(Session::load(&paths), session);
    }

    #[test]
    fn a_window_saved_before_splits_loads_as_one_pane_and_writes_no_split() {
        let old = "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"main\"\n";
        let loaded: Session = toml::from_str(old).unwrap();
        assert_eq!(loaded.windows[0].main_splits, None);
        assert!(!toml::to_string(&loaded).unwrap().contains("main_splits"));
    }

    #[test]
    fn a_session_round_trips_through_the_file() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let session = Session {
            windows: vec![
                window(),
                SavedWindow {
                    dir: PathBuf::from("/scratch"),
                    other: true,
                    active: 0,
                    focus_mode: false,
                    tabs: vec![SavedTab::Main],
                    parked: Vec::new(),
                    main_splits: None,
                    today_open: Vec::new(),
                    todo_snoozed: Vec::new(),
                },
            ],
        };
        session.save(&paths).unwrap();
        assert_eq!(Session::load(&paths), session);
    }

    #[test]
    fn remote_control_is_remembered_and_a_file_without_it_loads_as_off() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut on = window();
        if let SavedTab::Agent(tab) = &mut on.tabs[2] {
            tab.remote = true;
        }
        let session = Session { windows: vec![on] };
        session.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.session_file()).unwrap();
        assert_eq!(text.matches("remote = true").count(), 1, "{text}");
        assert_eq!(Session::load(&paths), session);

        let old = "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"agent\"\ndir = \"/a\"\n\
                   agent = \"claude\"\nprofile = \"builder\"\nlevel = \"edits\"\n";
        let loaded: Session = toml::from_str(old).unwrap();
        let SavedTab::Agent(tab) = &loaded.windows[0].tabs[0] else { panic!("an agent tab") };
        assert!(!tab.remote);
        assert!(!toml::to_string(&loaded).unwrap().contains("remote"));
    }

    #[test]
    fn the_repo_picked_in_a_folder_tab_is_remembered_and_an_old_file_loads_without_one() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut picked = window();
        if let SavedTab::Agent(tab) = &mut picked.tabs[2] {
            tab.folder_repo = Some(PathBuf::from("/ws/api"));
        }
        let session = Session { windows: vec![picked] };
        session.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.session_file()).unwrap();
        assert_eq!(text.matches("folder_repo = \"/ws/api\"").count(), 1, "{text}");
        assert_eq!(Session::load(&paths), session);

        let old = "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"agent\"\ndir = \"/a\"\n\
                   agent = \"claude\"\nprofile = \"builder\"\nlevel = \"edits\"\n";
        let loaded: Session = toml::from_str(old).unwrap();
        let SavedTab::Agent(tab) = &loaded.windows[0].tabs[0] else { panic!("an agent tab") };
        assert_eq!(tab.folder_repo, None);
        assert!(!toml::to_string(&loaded).unwrap().contains("folder_repo"));
    }

    #[test]
    fn the_name_an_agent_chose_is_remembered_and_an_old_file_loads_without_one() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut named = window();
        if let SavedTab::Agent(tab) = &mut named.tabs[2] {
            tab.chosen_name = Some("fix-login-redirect".into());
        }
        let session = Session { windows: vec![named] };
        session.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.session_file()).unwrap();
        assert_eq!(text.matches("chosen_name = \"fix-login-redirect\"").count(), 1, "{text}");
        assert_eq!(Session::load(&paths), session);

        let old = "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"agent\"\ndir = \"/a\"\n\
                   agent = \"claude\"\nprofile = \"builder\"\nlevel = \"edits\"\n";
        let loaded: Session = toml::from_str(old).unwrap();
        let SavedTab::Agent(tab) = &loaded.windows[0].tabs[0] else { panic!("an agent tab") };
        assert_eq!(tab.chosen_name, None);
        assert!(!toml::to_string(&loaded).unwrap().contains("chosen_name"));
    }

    #[test]
    fn a_session_saved_with_a_workflow_tab_loads_and_never_writes_the_run_again() {
        let old = "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"agent\"\ndir = \"/a/wt\"\n\
                   branch = \"agent/otter\"\nagent = \"claude\"\nprofile = \"builder\"\n\
                   level = \"edits\"\nsession_id = \"s1\"\nstages = \"/state/otter/stages.json\"\n";
        let loaded: Session = toml::from_str(old).unwrap();
        let SavedTab::Agent(tab) = &loaded.windows[0].tabs[0] else { panic!("an agent tab") };
        assert_eq!(tab.stages.as_deref(), Some(Path::new("/state/otter/stages.json")));
        assert!(!toml::to_string(&loaded).unwrap().contains("stages"));
    }

    #[test]
    fn a_meeseeks_keeps_its_counts_through_the_file_and_an_old_file_loads_without_one() {
        use crate::meeseeks::{Criteria, Meeseeks};
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut saved = Meeseeks::summon(
            "rename the helper",
            Criteria { tests: false, committed: true, pr: true },
            1_760_000_000_000,
        );
        saved.turns = 9;
        saved.failures = 2;
        saved.name = Some("rename-helper".into());
        let mut one = window();
        if let SavedTab::Agent(tab) = &mut one.tabs[2] {
            tab.meeseeks = Some(Box::new(saved.clone()));
        }
        let session = Session { windows: vec![one] };
        session.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.session_file()).unwrap();
        for part in [
            "turns = 9",
            "failures = 2",
            "started_ms = 1760000000000",
            "tests = false",
            "name = \"rename-helper\"",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        assert_eq!(text.matches("meeseeks").count(), 2, "{text}");
        assert_eq!(Session::load(&paths), session);
        let plain = toml::to_string(&Session { windows: vec![window()] }).unwrap();
        assert!(!plain.contains("meeseeks"), "{plain}");
    }

    #[test]
    fn a_saved_meeseeks_without_a_name_loads_unnamed_and_saves_no_name() {
        use crate::meeseeks::Meeseeks;
        let old = "task = \"rename the helper\"\nturns = 3\n";
        let loaded: Meeseeks = toml::from_str(old).unwrap();
        assert_eq!((loaded.name.as_deref(), loaded.turns), (None, 3));
        assert!(!toml::to_string(&loaded).unwrap().contains("\nname"));
    }

    #[test]
    fn a_poofed_summary_tab_keeps_its_whole_record_through_the_file() {
        use crate::civil_date::Date;
        use crate::meeseeks::{CheckLine, Step, Verdict};
        use crate::meeseeks_log::{Poofed, StageLine};
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut record = Poofed::bare(
            "promo-test",
            "Added the promo test.",
            Some("https://github.com/acme/web/pull/213"),
            360,
            Date::new(2026, 10, 25).unwrap(),
        );
        record.task = "Add the promo test".into();
        record.branch = "agent/promo-test".into();
        record.ended_ms = 1_790_000_000_000;
        record.checks = vec![CheckLine {
            step: Step::Tests,
            verdict: Verdict::Passed,
            detail: "`cargo test` passed".into(),
        }];
        record.stages =
            vec![StageLine { name: "Build".into(), done: 2, total: 2, steps: Vec::new() }];
        let mut one = window();
        one.tabs.push(SavedTab::Poofed(Box::new(record.clone())));
        let session = Session { windows: vec![one] };
        session.save(&paths).unwrap();
        let loaded = Session::load(&paths);
        assert_eq!(loaded, session);
        let tab = loaded.windows[0].tabs.last().unwrap();
        assert_eq!(tab.label(Path::new("/work/web")), "promo-test");
        assert_eq!(tab.branch(), None);
    }

    #[test]
    fn parking_round_trips_and_an_old_file_loads_unparked() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let mut parked = window();
        parked.parked = vec![
            SavedPark { tab: 1, why: Some(Why::Waiting), since_ms: 42, keep: false },
            SavedPark { tab: 2, why: None, since_ms: 0, keep: true },
        ];
        let session = Session { windows: vec![parked] };
        session.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.session_file()).unwrap();
        assert!(text.contains("[[window.park]]") && text.contains("why = \"waiting\""), "{text}");
        assert_eq!(Session::load(&paths), session);

        let plain = toml::to_string(&Session { windows: vec![window()] }).unwrap();
        assert!(!plain.contains("park"), "{plain}");
        let old: Session =
            toml::from_str("[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"main\"\n").unwrap();
        assert_eq!(old.windows[0].parked, []);
    }

    #[test]
    fn every_reason_has_a_snake_case_word() {
        let cases = [
            (Why::Idle, "idle"),
            (Why::Job, "job"),
            (Why::Waiting, "waiting"),
            (Why::Manual, "manual"),
            (Why::Overflow, "overflow"),
        ];
        for (why, word) in cases {
            let text =
                toml::to_string(&SavedPark { tab: 0, why: Some(why), since_ms: 0, keep: false })
                    .unwrap();
            assert!(text.contains(&format!("why = \"{word}\"")), "{text}");
        }
    }

    #[test]
    fn tabs_are_written_as_tagged_tables() {
        let text = toml::to_string(&Session { windows: vec![window()] }).unwrap();
        assert!(text.contains("[[window.tab]]"), "{text}");
        assert!(text.contains("kind = \"main\""), "{text}");
        assert!(text.contains("kind = \"agent\""), "{text}");
        assert!(text.contains("level = \"edits\""), "{text}");
    }

    #[test]
    fn a_missing_file_is_an_empty_session() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(Session::load(&TidewatchPaths::new(home.path())), Session::default());
    }

    #[test]
    fn a_bad_file_is_an_empty_session_and_stays_on_disk() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        for bad in [
            "window = [[[",
            "[[window]]\ndir = 3\n",
            "[[window]]\ndir = \"/a\"\n[[window.tab]]\nkind = \"nope\"\n",
        ] {
            std::fs::write(paths.session_file(), bad).unwrap();
            assert_eq!(Session::load(&paths), Session::default(), "{bad}");
            assert_eq!(std::fs::read_to_string(paths.session_file()).unwrap(), bad);
        }
    }

    #[test]
    fn a_minimal_file_fills_the_defaults() {
        let session: Session = toml::from_str("[[window]]\ndir = \"/a\"\n").unwrap();
        let w = &session.windows[0];
        assert_eq!((w.other, w.active, w.focus_mode, w.tabs.len()), (false, 0, false, 0));
    }

    #[test]
    fn replacing_a_window_keeps_one_entry_per_folder() {
        let mut session = Session::default();
        session.replace_window(window());
        let mut changed = window();
        changed.active = 0;
        session.replace_window(changed.clone());
        session.replace_window(SavedWindow { dir: PathBuf::from("/other"), ..window() });
        assert_eq!(session.windows.len(), 2);
        assert_eq!(session.window(Path::new("/work/web")), Some(&changed));
    }

    #[test]
    fn labels_name_the_worktree_the_folder_or_main() {
        let dir = Path::new("/work/web");
        assert_eq!(SavedTab::Main.label(dir), "main");
        assert_eq!(agent_tab(Some("agent/brave-otter")).label(dir), "brave-otter");
        let shared = SavedTab::Shell { dir: PathBuf::from("/scratch/notes"), branch: None };
        assert_eq!(shared.label(dir), "notes");
        assert_eq!(SavedTab::Main.dir(dir), dir);
    }
}
