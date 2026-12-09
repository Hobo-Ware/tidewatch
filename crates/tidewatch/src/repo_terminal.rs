//! A repo's terminal view as plain data (pure, table-tested): its shells, where Back goes, the
//! header button's mark. The view is on show exactly while the active tab is a shell.

use std::collections::{HashMap, HashSet};

use stdusk_core::progress::Progress;
use stdusk_core::terminal::CmdState;

use crate::pane::{Body, Pane};
use crate::tabs::{Action, Step, Tabs};

/// A tab with no agent that is not the new-tab form: the pinned main shell, a shell opened with
/// the plus button, and a shell in its own worktree (also while that is made or removed).
pub(crate) fn is_shell<T>(pane: &Pane<T>) -> bool {
    pane.agent.is_none() && !matches!(pane.body, Body::Draft(_))
}

/// The positions of a group's shells, the main shell first.
pub(crate) fn shells<T>(tabs: &Tabs<Pane<T>>, group: usize) -> Vec<usize> {
    tabs.in_group(group).filter(|(_, tab)| is_shell(&tab.pane)).map(|(index, _)| index).collect()
}

/// The terminal view is on show for the active tab's group.
pub(crate) fn showing<T>(tabs: &Tabs<Pane<T>>, overview: bool) -> bool {
    !overview && is_shell(&tabs.items()[tabs.active()].pane)
}

/// The tabs of a group that are not shells, which the sidebar numbers after the main shell.
pub(crate) fn others<T>(tabs: &Tabs<Pane<T>>, group: usize) -> Vec<usize> {
    tabs.in_group(group).filter(|(_, tab)| !is_shell(&tab.pane)).map(|(index, _)| index).collect()
}

/// The tab at the n-th place of the numbered tabs of the active group: in the terminal view its
/// shells, else its terminal first and its other tabs after it.
pub(crate) fn nth<T>(tabs: &Tabs<Pane<T>>, n: usize, in_view: bool) -> Option<usize> {
    let group = tabs.active_group();
    if in_view {
        return shells(tabs, group).get(n).copied();
    }
    match n.checked_sub(1) {
        None => shells(tabs, group).first().copied(),
        Some(other) => others(tabs, group).get(other).copied(),
    }
}

/// The shell a step from the active one reaches, around the ends of the group's shells.
pub(crate) fn step_from<T>(tabs: &Tabs<Pane<T>>, step: Step) -> Option<usize> {
    let all = shells(tabs, tabs.active_group());
    let at = all.iter().position(|&index| index == tabs.active())?;
    let next = match step {
        Step::Right => (at + 1) % all.len(),
        Step::Left => (at + all.len() - 1) % all.len(),
    };
    (all.len() > 1).then(|| all[next])
}

/// Moves the tab at `index` one place among the tabs of its own kind, passing over the others: the
/// shells the list does not show, or the agents the strip does not show.
pub(crate) fn move_among_kind<T>(tabs: &mut Tabs<Pane<T>>, index: usize, step: Step) {
    let Some(tab) = tabs.items().get(index) else { return };
    let (id, shell) = (tab.id, is_shell(&tab.pane));
    let mut probe = index;
    loop {
        let Some(next) = tabs.neighbor_in_group(probe, step) else { return };
        let other = &tabs.items()[next];
        if is_shell(&other.pane) == shell {
            if other.pinned {
                return;
            }
            break;
        }
        probe = next;
    }
    let mut at = index;
    while let Some(next) = tabs.neighbor_in_group(at, step) {
        let skipped = is_shell(&tabs.items()[next].pane) != shell;
        tabs.apply(Action::Move(at, step), || unreachable!());
        if tabs.items()[next].id != id || !skipped {
            break;
        }
        at = next;
    }
}

/// A shell's tab title as stdusk makes it: the title the shell set, else the folder it is in, else
/// `fallback`.
pub(crate) fn shell_title(osc: Option<&str>, cwd: Option<&str>, fallback: &str) -> String {
    let folder = || {
        let path = cwd?.trim_end_matches('/');
        let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
        Some(name.to_owned())
    };
    match osc.map(str::trim) {
        Some(title) if !title.is_empty() => title.to_owned(),
        _ => folder().unwrap_or_else(|| fallback.to_owned()),
    }
}

/// Where the window goes back to when the terminal view closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Back {
    Overview,
    Tab(u64),
}

/// What a press of a terminal button or chord asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// Show the shell at this position of the tab list.
    Open(usize),
    Leave(Back),
}

/// A shell's signals this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Signal {
    pub(crate) id: u64,
    pub(crate) progress: Progress,
    pub(crate) cmd: CmdState,
}

impl Signal {
    fn running(self) -> bool {
        matches!(self.progress, Progress::Normal(_) | Progress::Indeterminate)
            || self.cmd == CmdState::Running
    }
}

/// What a repo's header button shows about its shells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mark {
    #[default]
    Quiet,
    Running,
    /// A command finished in a shell that was not on show, and it succeeded.
    Done,
    Failed,
}

/// The shell that was on show: its place among the group's shells.
#[derive(Clone, Copy)]
struct Seen {
    id: u64,
    group: usize,
    at: usize,
}

#[derive(Default)]
pub(crate) struct Terminals {
    seen: Option<Seen>,
    back: Option<Back>,
    last: HashMap<u64, u64>,
    running: HashSet<u64>,
    unseen: HashMap<u64, bool>,
}

impl Terminals {
    /// A press of a repo's terminal button, or of the chord for the group on show.
    pub(crate) fn toggle<T>(
        &mut self,
        tabs: &Tabs<Pane<T>>,
        group: usize,
        overview: bool,
    ) -> Option<Move> {
        let active = tabs.active();
        if showing(tabs, overview) && tabs.items()[active].group == group {
            let back = self.back.take().filter(|back| Self::valid(tabs, *back));
            return Some(Move::Leave(back.unwrap_or_else(|| Self::fallback(tabs, group))));
        }
        if !showing(tabs, overview) {
            self.back =
                Some(if overview { Back::Overview } else { Back::Tab(tabs.items()[active].id) });
        }
        let main = tabs.main_id(group)?;
        let shell =
            |id: &u64| tabs.get(*id).is_some_and(|tab| tab.group == group && is_shell(&tab.pane));
        let want = self.last.get(&main).copied().filter(shell).unwrap_or(main);
        tabs.index_of(want).map(Move::Open)
    }

    fn valid<T>(tabs: &Tabs<Pane<T>>, back: Back) -> bool {
        match back {
            Back::Overview => true,
            Back::Tab(id) => tabs.get(id).is_some_and(|tab| !is_shell(&tab.pane)),
        }
    }

    /// The group's first tab that is not a shell, else the Overview.
    fn fallback<T>(tabs: &Tabs<Pane<T>>, group: usize) -> Back {
        others(tabs, group)
            .first()
            .map_or(Back::Overview, |&index| Back::Tab(tabs.items()[index].id))
    }

    /// A shell that closed while on show leaves the view on the shell before it: the tab list
    /// would pick a neighbor of any kind. Returns that shell's position.
    pub(crate) fn settle<T>(&mut self, tabs: &Tabs<Pane<T>>, overview: bool) -> Option<usize> {
        let now = showing(tabs, overview).then(|| {
            let tab = &tabs.items()[tabs.active()];
            let at = shells(tabs, tab.group).iter().position(|&i| i == tabs.active());
            Seen { id: tab.id, group: tab.group, at: at.unwrap_or(0) }
        });
        let gone = self.seen.filter(|seen| tabs.get(seen.id).is_none());
        self.seen = now;
        let seen = gone.filter(|_| now.is_none() && !overview)?;
        let all = shells(tabs, seen.group);
        all.get(seen.at.saturating_sub(1)).or(all.last()).copied()
    }

    /// Notes the shell on show as its repo's last one, so the button opens it again.
    pub(crate) fn remember<T>(&mut self, tabs: &Tabs<Pane<T>>, overview: bool) {
        if !showing(tabs, overview) {
            return;
        }
        let tab = &tabs.items()[tabs.active()];
        if let Some(main) = tabs.main_id(tab.group) {
            self.last.insert(main, tab.id);
        }
    }

    /// Folds this frame's signals: a command that stopped in a shell off show is unseen until the
    /// shell is shown.
    pub(crate) fn tick(&mut self, signals: &[Signal], shown: Option<u64>) {
        for signal in signals {
            let running = signal.running();
            if shown == Some(signal.id) {
                self.unseen.remove(&signal.id);
            } else if self.running.contains(&signal.id) && !running {
                self.unseen.insert(signal.id, signal.cmd == CmdState::Fail);
            }
            if running {
                self.running.insert(signal.id);
            } else {
                self.running.remove(&signal.id);
            }
        }
        let alive = |id: &u64| signals.iter().any(|signal| signal.id == *id);
        self.running.retain(alive);
        self.unseen.retain(|id, _| alive(id));
    }

    /// The mark of the shells with these ids.
    pub(crate) fn mark(&self, ids: impl Iterator<Item = u64>) -> Mark {
        ids.fold(Mark::Quiet, |mark, id| {
            let own = if self.running.contains(&id) {
                Mark::Running
            } else {
                match self.unseen.get(&id) {
                    Some(true) => Mark::Failed,
                    Some(false) => Mark::Done,
                    None => Mark::Quiet,
                }
            };
            match (mark, own) {
                (Mark::Running, _) | (_, Mark::Running) => Mark::Running,
                (Mark::Failed, _) | (_, Mark::Failed) => Mark::Failed,
                (Mark::Done, _) | (_, Mark::Done) => Mark::Done,
                _ => Mark::Quiet,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Action;

    fn agent(n: u32) -> Pane<u32> {
        use crate::agent_run::AgentRun;
        use crate::pane::AgentTab;
        let mut pane = Pane::shell(n);
        pane.agent =
            Some(AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0)));
        pane
    }

    /// Group 0: main, agent a, shell, agent b. Group 1: main, agent c.
    fn window() -> Tabs<Pane<u32>> {
        let mut tabs = Tabs::new(Pane::shell(0));
        tabs.push_in(0, "a".into(), agent(1));
        tabs.push_in(0, "shell 1".into(), Pane::shell(2));
        tabs.push_in(0, "b".into(), agent(3));
        tabs.add_group(Pane::shell(10));
        tabs.push_in(1, "c".into(), agent(4));
        tabs
    }

    fn id_of(tabs: &Tabs<Pane<u32>>, title: &str) -> u64 {
        tabs.items().iter().find(|tab| tab.title == title).map(|tab| tab.id).unwrap()
    }

    fn select(tabs: &mut Tabs<Pane<u32>>, title: &str) {
        tabs.select_id(id_of(tabs, title));
    }

    #[test]
    fn shells_are_the_tabs_with_no_agent_and_not_the_form() {
        let mut tabs = window();
        let form = crate::new_tab::NewTab::open(
            crate::new_tab::Group::Repo,
            "web".into(),
            std::path::PathBuf::from("/work/web"),
            Vec::new(),
            None,
            1,
        );
        tabs.push_in(0, "new".into(), Pane::draft(form));
        let titles: Vec<&str> =
            shells(&tabs, 0).into_iter().map(|i| tabs.items()[i].title.as_str()).collect();
        assert_eq!(titles, ["main", "shell 1"]);
        let others: Vec<&str> =
            super::others(&tabs, 0).into_iter().map(|i| tabs.items()[i].title.as_str()).collect();
        assert_eq!(others, ["a", "b", "new"]);
    }

    #[test]
    fn the_view_shows_while_a_shell_is_active_and_not_over_the_overview() {
        let mut tabs = window();
        select(&mut tabs, "shell 1");
        assert!(showing(&tabs, false));
        assert!(!showing(&tabs, true));
        select(&mut tabs, "a");
        assert!(!showing(&tabs, false));
    }

    #[test]
    fn numbers_pick_the_shells_in_the_view_and_the_terminal_then_the_agents_outside_it() {
        let mut tabs = window();
        select(&mut tabs, "a");
        let at = |title: &str| tabs.index_of(id_of(&tabs, title));
        assert_eq!(nth(&tabs, 0, false), at("main"), "1 is the repo's terminal");
        assert_eq!(nth(&tabs, 1, false), at("a"), "2 is its first agent");
        assert_eq!(nth(&tabs, 2, false), at("b"), "the shell in between is not counted");
        assert_eq!(nth(&tabs, 3, false), None);
        assert_eq!(nth(&tabs, 0, true), at("main"));
        assert_eq!(nth(&tabs, 1, true), at("shell 1"));
        assert_eq!(nth(&tabs, 2, true), None);
    }

    #[test]
    fn the_header_button_opens_the_terminal_and_the_plus_button_adds_a_shell_tab_to_it() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "a");
        assert!(!showing(&tabs, false));
        let Some(Move::Open(index)) = state.toggle(&tabs, 0, false) else { panic!("opens") };
        tabs.apply(Action::Select(index), || unreachable!());
        assert!(showing(&tabs, false), "the repo's terminal is on show");
        assert_eq!(shells(&tabs, 0).len(), 2);
        tabs.apply(Action::New, || Pane::shell(30));
        assert!(showing(&tabs, false), "the new tab is a shell, so the view stays");
        assert_eq!(shells(&tabs, 0).len(), 3);
        assert_eq!(tabs.active_group(), 0);
        assert_eq!(others(&tabs, 0).len(), 2, "the agents are the same two");
    }

    #[test]
    fn a_move_passes_over_the_hidden_shells_to_the_next_agent() {
        let mut tabs = window();
        let titles = |tabs: &Tabs<Pane<u32>>| -> Vec<String> {
            tabs.in_group(0).map(|(_, tab)| tab.title.clone()).collect()
        };
        select(&mut tabs, "a");
        let at = tabs.index_of(id_of(&tabs, "a")).unwrap();
        move_among_kind(&mut tabs, at, Step::Right);
        assert_eq!(titles(&tabs), ["main", "shell 1", "b", "a"].map(String::from));
        assert_eq!(tabs.items()[tabs.active()].title, "a", "the selection follows the tab");
        let at = tabs.index_of(id_of(&tabs, "a")).unwrap();
        move_among_kind(&mut tabs, at, Step::Right);
        assert_eq!(titles(&tabs), ["main", "shell 1", "b", "a"].map(String::from), "the end");
        let at = tabs.index_of(id_of(&tabs, "b")).unwrap();
        move_among_kind(&mut tabs, at, Step::Left);
        assert_eq!(titles(&tabs), ["main", "shell 1", "b", "a"].map(String::from), "not past main");
    }

    #[test]
    fn a_closed_shell_leaves_the_view_on_the_shell_before_it_never_on_an_agent() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "shell 1");
        assert_eq!(state.settle(&tabs, false), None);
        let id = id_of(&tabs, "shell 1");
        tabs.remove_id(id);
        select(&mut tabs, "b");
        assert_eq!(state.settle(&tabs, false), Some(0), "back on main");
        assert_eq!(state.settle(&tabs, false), None, "once");
    }

    #[test]
    fn a_closed_shell_leaves_the_overview_and_another_repo_alone() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "shell 1");
        state.settle(&tabs, false);
        let id = id_of(&tabs, "shell 1");
        tabs.remove_id(id);
        assert_eq!(state.settle(&tabs, true), None);
        let mut state = Terminals::default();
        select(&mut tabs, "main");
        state.settle(&tabs, false);
        select(&mut tabs, "a");
        assert_eq!(state.settle(&tabs, false), None, "leaving by hand is not a close");
    }

    #[test]
    fn a_step_walks_the_shells_of_the_group_on_show_and_wraps() {
        let mut tabs = window();
        select(&mut tabs, "main");
        let shell = tabs.index_of(id_of(&tabs, "shell 1"));
        assert_eq!(step_from(&tabs, Step::Right), shell);
        select(&mut tabs, "shell 1");
        assert_eq!(step_from(&tabs, Step::Right), Some(0));
        assert_eq!(step_from(&tabs, Step::Left), Some(0));
        select(&mut tabs, "a");
        assert_eq!(step_from(&tabs, Step::Right), None);
    }

    #[test]
    fn one_shell_has_nothing_to_step_to() {
        let tabs = Tabs::new(Pane::shell(0u32));
        assert_eq!(step_from(&tabs, Step::Right), None);
    }

    #[test]
    fn a_title_is_the_shells_own_else_its_folder_else_the_fallback() {
        let cases = [
            (Some("vim notes"), Some("/home/me/web"), "main", "vim notes"),
            (Some(""), Some("/home/me/web"), "main", "web"),
            (None, Some("/home/me/web/"), "main", "web"),
            (Some("  "), None, "shell 2", "shell 2"),
            (None, Some("/"), "main", "main"),
        ];
        for (osc, cwd, fallback, want) in cases {
            assert_eq!(shell_title(osc, cwd, fallback), want, "{osc:?} {cwd:?}");
        }
    }

    #[test]
    fn the_button_opens_main_first_and_a_second_press_goes_back_to_the_agent() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "b");
        let Some(Move::Open(index)) = state.toggle(&tabs, 0, false) else { panic!("opens") };
        assert_eq!(index, 0);
        tabs.apply(Action::Select(index), || unreachable!());
        let b = id_of(&tabs, "b");
        assert_eq!(state.toggle(&tabs, 0, false), Some(Move::Leave(Back::Tab(b))));
    }

    #[test]
    fn the_button_opens_the_shell_that_was_on_show_last() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "shell 1");
        state.remember(&tabs, false);
        select(&mut tabs, "a");
        let want = tabs.index_of(id_of(&tabs, "shell 1")).unwrap();
        assert_eq!(state.toggle(&tabs, 0, false), Some(Move::Open(want)));
    }

    #[test]
    fn a_closed_last_shell_falls_back_to_main() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "shell 1");
        state.remember(&tabs, false);
        let id = id_of(&tabs, "shell 1");
        tabs.remove_id(id);
        select(&mut tabs, "a");
        assert_eq!(state.toggle(&tabs, 0, false), Some(Move::Open(0)));
    }

    #[test]
    fn the_button_of_another_repo_switches_terminals_and_keeps_where_back_goes() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "a");
        let a = id_of(&tabs, "a");
        let Some(Move::Open(first)) = state.toggle(&tabs, 0, false) else { panic!("opens") };
        tabs.apply(Action::Select(first), || unreachable!());
        let Some(Move::Open(second)) = state.toggle(&tabs, 1, false) else { panic!("opens") };
        assert_eq!(tabs.items()[second].group, 1);
        tabs.apply(Action::Select(second), || unreachable!());
        assert_eq!(state.toggle(&tabs, 1, false), Some(Move::Leave(Back::Tab(a))));
    }

    #[test]
    fn back_from_the_overview_goes_to_the_overview() {
        let tabs = window();
        let mut state = Terminals::default();
        assert!(matches!(state.toggle(&tabs, 0, true), Some(Move::Open(_))));
        let mut shell = window();
        select(&mut shell, "main");
        assert_eq!(state.toggle(&shell, 0, false), Some(Move::Leave(Back::Overview)));
    }

    #[test]
    fn back_to_a_tab_that_is_gone_goes_to_the_groups_first_agent() {
        let mut tabs = window();
        let mut state = Terminals::default();
        select(&mut tabs, "b");
        let Some(Move::Open(index)) = state.toggle(&tabs, 0, false) else { panic!("opens") };
        tabs.apply(Action::Select(index), || unreachable!());
        let b = id_of(&tabs, "b");
        tabs.remove_id(b);
        let a = id_of(&tabs, "a");
        assert_eq!(state.toggle(&tabs, 0, false), Some(Move::Leave(Back::Tab(a))));
    }

    #[test]
    fn a_repo_with_no_agent_goes_back_to_the_overview() {
        let mut tabs = Tabs::new(Pane::shell(0u32));
        let mut state = Terminals::default();
        assert_eq!(state.toggle(&tabs, 0, true), Some(Move::Open(0)));
        tabs.apply(Action::Select(0), || unreachable!());
        assert_eq!(state.toggle(&tabs, 0, false), Some(Move::Leave(Back::Overview)));
    }

    fn signal(id: u64, cmd: CmdState) -> Signal {
        Signal { id, progress: Progress::None, cmd }
    }

    #[test]
    fn a_running_command_marks_the_button_and_a_finished_unseen_one_keeps_it_until_shown() {
        let mut state = Terminals::default();
        state.tick(&[signal(1, CmdState::Running)], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Running);
        state.tick(&[signal(1, CmdState::Ok)], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Done);
        state.tick(&[signal(1, CmdState::Ok)], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Done);
        state.tick(&[signal(1, CmdState::Ok)], Some(1));
        assert_eq!(state.mark([1].into_iter()), Mark::Quiet);
    }

    #[test]
    fn a_failed_unseen_command_marks_the_button_as_failed() {
        let mut state = Terminals::default();
        state.tick(&[signal(1, CmdState::Running)], None);
        state.tick(&[signal(1, CmdState::Fail)], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Failed);
    }

    #[test]
    fn a_command_that_ends_in_the_shell_on_show_leaves_nothing_unseen() {
        let mut state = Terminals::default();
        state.tick(&[signal(1, CmdState::Running)], Some(1));
        state.tick(&[signal(1, CmdState::Ok)], Some(1));
        assert_eq!(state.mark([1].into_iter()), Mark::Quiet);
    }

    #[test]
    fn progress_counts_as_running_and_a_closed_shell_leaves_no_mark() {
        let mut state = Terminals::default();
        let busy = Signal { id: 1, progress: Progress::Normal(40), cmd: CmdState::Idle };
        state.tick(&[busy], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Running);
        state.tick(&[], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Quiet);
    }

    #[test]
    fn running_outranks_failed_outranks_done_across_a_repos_shells() {
        let mut state = Terminals::default();
        state.tick(&[signal(1, CmdState::Running), signal(2, CmdState::Running)], None);
        state.tick(&[signal(1, CmdState::Ok), signal(2, CmdState::Fail)], None);
        assert_eq!(state.mark([1].into_iter()), Mark::Done);
        assert_eq!(state.mark([1, 2].into_iter()), Mark::Failed);
        state.tick(&[signal(1, CmdState::Running), signal(2, CmdState::Fail)], None);
        assert_eq!(state.mark([1, 2].into_iter()), Mark::Running);
    }
}
