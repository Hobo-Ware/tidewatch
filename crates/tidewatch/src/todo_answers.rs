//! The owner's answers to the To-dos of the Today screen (pure). Done and Not mine tell each agent
//! behind a to-do, as a fact in the owner's words, and hide it for that agent until its report
//! drops or ticks the step. Snooze tells nobody and hides the to-do for the rest of the day; the
//! snoozes are saved per repo with the session (`SavedWindow::todo_snoozed`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tidewatch_core::civil_date::Date;
use tidewatch_core::sent::because;
use tidewatch_core::session::SavedSnooze;
use tidewatch_core::text::squash;

use crate::overview_inbox::{Answer, Entry, Go, Inbox, normal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TodoAnswer {
    Done,
    NotMine,
    Snooze,
}

impl TodoAnswer {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Done => "Done",
            Self::NotMine => "Not mine",
            Self::Snooze => "Snooze",
        }
    }

    /// The `because` of the record a told answer leaves; `None` for Snooze, which tells nobody.
    pub(crate) const fn because(self) -> Option<&'static str> {
        match self {
            Self::Done => Some(because::TODO_DONE),
            Self::NotMine => Some(because::TODO_NOT_MINE),
            Self::Snooze => None,
        }
    }
}

/// A click on one of a to-do's answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TodoClick {
    pub(crate) answer: TodoAnswer,
    pub(crate) text: String,
    /// The open tabs of the agents behind it.
    pub(crate) tabs: Vec<u64>,
    /// The Coming up row it was made from, the only way to its repo when its tab is closed.
    pub(crate) scheduled: Option<usize>,
}

impl TodoClick {
    pub(crate) fn of(answer: TodoAnswer, entry: &Entry) -> Self {
        let scheduled = match entry.answer {
            Answer::Open { go: Go::Scheduled(row), .. } => Some(row),
            _ => None,
        };
        Self { answer, text: entry.text.clone(), tabs: tabs_of(entry), scheduled }
    }
}

fn tabs_of(entry: &Entry) -> Vec<u64> {
    entry.who.iter().filter_map(|who| who.tab_id).collect()
}

/// The answers a to-do row offers: Done and Not mine only when an open agent can be told.
pub(crate) fn offered(entry: &Entry) -> Vec<TodoAnswer> {
    if tabs_of(entry).is_empty() {
        vec![TodoAnswer::Snooze]
    } else {
        vec![TodoAnswer::Done, TodoAnswer::NotMine, TodoAnswer::Snooze]
    }
}

/// What the agent is told, in the owner's words; `None` for Snooze.
pub(crate) fn message(answer: TodoAnswer, step: &str) -> Option<String> {
    let step: String = step.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let step = squash(&step);
    match answer {
        TodoAnswer::Done => Some(format!("I did this step: \"{step}\"")),
        TodoAnswer::NotMine => Some(format!("This step is not mine to do: \"{step}\"")),
        TodoAnswer::Snooze => None,
    }
}

#[derive(Debug, Default)]
pub(crate) struct Answers {
    /// The tab and the step text (`normal`) the owner answered.
    answered: HashSet<(u64, String)>,
    snoozed: HashMap<PathBuf, Vec<SavedSnooze>>,
}

impl Answers {
    pub(crate) fn answered(&mut self, tab: u64, step: &str) {
        self.answered.insert((tab, normal(step)));
    }

    /// Snoozes `step` in `repo` for `today`; snoozes of earlier days are dropped.
    pub(crate) fn snooze(&mut self, repo: &Path, step: &str, today: Date) {
        let list = self.snoozed.entry(repo.to_path_buf()).or_default();
        list.retain(|kept| kept.on == today && normal(&kept.text) != normal(step));
        list.push(SavedSnooze { text: step.to_owned(), on: today });
    }

    pub(crate) fn snoozed_of(&self, repo: &Path) -> &[SavedSnooze] {
        self.snoozed.get(repo).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn restore(&mut self, repo: &Path, saved: &[SavedSnooze], today: Date) {
        for kept in saved.iter().filter(|kept| kept.on == today) {
            self.snooze(repo, &kept.text, today);
        }
    }

    fn is_snoozed(&self, step: &str, today: Date) -> bool {
        let step = normal(step);
        self.snoozed.values().flatten().any(|kept| kept.on == today && normal(&kept.text) == step)
    }

    /// Forgets an answer once its tab no longer lists the step among the owner's to-dos: the
    /// agent's report dropped or ticked it.
    pub(crate) fn keep_open(&mut self, inbox: &Inbox) {
        let open: HashSet<(u64, String)> = inbox
            .todos
            .iter()
            .chain(&inbox.finished)
            .flat_map(|entry| {
                let step = normal(&entry.text);
                entry.who.iter().filter_map(move |who| who.tab_id.map(|tab| (tab, step.clone())))
            })
            .collect();
        self.answered.retain(|key| open.contains(key));
    }

    /// `inbox` without the to-dos snoozed today and without the agents whose step was answered;
    /// a to-do whose every agent was answered leaves the list.
    pub(crate) fn hide(&self, inbox: &mut Inbox, today: Date) {
        for list in [&mut inbox.todos, &mut inbox.finished] {
            let entries = std::mem::take(list);
            list.extend(entries.into_iter().filter_map(|entry| self.shown(entry, today)));
        }
    }

    fn shown(&self, mut entry: Entry, today: Date) -> Option<Entry> {
        if self.is_snoozed(&entry.text, today) {
            return None;
        }
        let step = normal(&entry.text);
        let had = entry.who.len();
        entry.who.retain(|who| {
            who.tab_id.is_none_or(|tab| !self.answered.contains(&(tab, step.clone())))
        });
        if entry.who.is_empty() && had > 0 {
            return None;
        }
        if let Answer::Open { go: Go::Tab(id), label } = entry.answer
            && !entry.who.iter().any(|who| who.tab_id == Some(id))
            && let Some(first) = entry.who.iter().find_map(|who| who.tab_id)
        {
            entry.answer = Answer::Open { label, go: Go::Tab(first) };
        }
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview_inbox::{Kind, Who};

    const MAC: &str = "Plug the laptop in: on battery";

    fn day(n: u8) -> Date {
        Date::new(2026, 12, n).expect("a real day")
    }

    fn who(tab: Option<u64>, name: &str) -> Who {
        Who { tab_id: tab, name: name.into(), holds_up: false }
    }

    fn todo(text: &str, tabs: &[u64]) -> Entry {
        Entry {
            kind: Kind::DoThis,
            text: text.into(),
            who: tabs.iter().map(|tab| who(Some(*tab), &format!("agent-{tab}"))).collect(),
            waited: None,
            answer: Answer::Open { label: "Open", go: Go::Tab(tabs[0]) },
        }
    }

    fn closed(text: &str, row: usize) -> Entry {
        Entry {
            kind: Kind::DoThis,
            text: text.into(),
            who: vec![who(None, "old-tab")],
            waited: None,
            answer: Answer::Open { label: "Open", go: Go::Scheduled(row) },
        }
    }

    fn inbox(todos: Vec<Entry>, finished: Vec<Entry>) -> Inbox {
        Inbox { now: Vec::new(), todos, finished }
    }

    fn texts(entries: &[Entry]) -> Vec<(&str, Vec<Option<u64>>)> {
        entries
            .iter()
            .map(|entry| (entry.text.as_str(), entry.who.iter().map(|who| who.tab_id).collect()))
            .collect()
    }

    #[test]
    fn the_messages_state_the_owners_answer_and_quote_the_step_on_one_line() {
        let cases = [
            (TodoAnswer::Done, MAC, Some(format!("I did this step: \"{MAC}\""))),
            (TodoAnswer::NotMine, MAC, Some(format!("This step is not mine to do: \"{MAC}\""))),
            (
                TodoAnswer::Done,
                "  Approve\nthe\tinvoice ",
                Some("I did this step: \"Approve the invoice\"".to_owned()),
            ),
            (TodoAnswer::Snooze, MAC, None),
        ];
        for (answer, step, want) in cases {
            assert_eq!(message(answer, step), want, "{answer:?} {step:?}");
        }
    }

    #[test]
    fn only_a_told_answer_has_a_because() {
        assert_eq!(TodoAnswer::Done.because(), Some(because::TODO_DONE));
        assert_eq!(TodoAnswer::NotMine.because(), Some(because::TODO_NOT_MINE));
        assert_eq!(TodoAnswer::Snooze.because(), None);
    }

    #[test]
    fn a_to_do_with_no_open_agent_offers_only_snooze() {
        let all = vec![TodoAnswer::Done, TodoAnswer::NotMine, TodoAnswer::Snooze];
        assert_eq!(offered(&todo(MAC, &[1])), all);
        assert_eq!(offered(&closed(MAC, 4)), [TodoAnswer::Snooze]);
    }

    #[test]
    fn a_click_carries_every_open_agent_and_the_coming_up_row() {
        let both = TodoClick::of(TodoAnswer::Done, &todo(MAC, &[1, 2]));
        assert_eq!((both.tabs, both.scheduled), (vec![1, 2], None));
        let gone = TodoClick::of(TodoAnswer::Snooze, &closed(MAC, 4));
        assert_eq!((gone.tabs, gone.scheduled, gone.text.as_str()), (vec![], Some(4), MAC));
    }

    #[test]
    fn answered_and_snoozed_to_dos_leave_the_lists_and_the_rest_stay() {
        type Setup = fn(&mut Answers);
        type Shown = Vec<(&'static str, Vec<Option<u64>>)>;
        let cases: [(&str, Setup, Shown); 7] = [
            ("nothing answered", |_| {}, vec![(MAC, vec![Some(1)]), ("Tag it", vec![Some(2)])]),
            ("done", |a| a.answered(1, MAC), vec![("Tag it", vec![Some(2)])]),
            (
                "answered in other words",
                |a| a.answered(1, "plug the LAPTOP in, on battery."),
                vec![("Tag it", vec![Some(2)])],
            ),
            (
                "another tab's answer",
                |a| a.answered(9, MAC),
                vec![(MAC, vec![Some(1)]), ("Tag it", vec![Some(2)])],
            ),
            (
                "snoozed today",
                |a| a.snooze(Path::new("/r"), MAC, day(5)),
                vec![("Tag it", vec![Some(2)])],
            ),
            (
                "snoozed yesterday",
                |a| a.snooze(Path::new("/r"), MAC, day(4)),
                vec![(MAC, vec![Some(1)]), ("Tag it", vec![Some(2)])],
            ),
            (
                "snoozed in another repo",
                |a| a.snooze(Path::new("/other"), "Tag it", day(5)),
                vec![(MAC, vec![Some(1)])],
            ),
        ];
        for (name, setup, want) in cases {
            let mut answers = Answers::default();
            setup(&mut answers);
            let mut shown = inbox(vec![todo(MAC, &[1])], vec![todo("Tag it", &[2])]);
            answers.hide(&mut shown, day(5));
            let mut all = shown.todos.clone();
            all.extend(shown.finished.clone());
            assert_eq!(texts(&all), want, "{name}");
        }
    }

    #[test]
    fn a_shared_to_do_stays_for_the_agent_not_yet_answered_and_opens_its_tab() {
        let mut answers = Answers::default();
        answers.answered(1, MAC);
        let mut shown = inbox(vec![todo(MAC, &[1, 2])], Vec::new());
        answers.hide(&mut shown, day(5));
        assert_eq!(texts(&shown.todos), [(MAC, vec![Some(2)])]);
        assert_eq!(shown.todos[0].answer, Answer::Open { label: "Open", go: Go::Tab(2) });
    }

    #[test]
    fn a_closed_tabs_to_do_is_never_hidden_by_an_answer_only_by_a_snooze() {
        let mut answers = Answers::default();
        answers.answered(1, MAC);
        let mut shown = inbox(vec![closed(MAC, 4)], Vec::new());
        answers.hide(&mut shown, day(5));
        assert_eq!(shown.todos.len(), 1);
        answers.snooze(Path::new("/r"), MAC, day(5));
        answers.hide(&mut shown, day(5));
        assert_eq!(shown.todos.len(), 0);
    }

    #[test]
    fn an_answer_is_kept_while_the_step_is_open_and_forgotten_once_the_report_drops_it() {
        let mut answers = Answers::default();
        answers.answered(1, MAC);
        answers.keep_open(&inbox(vec![todo(MAC, &[1])], Vec::new()));
        let mut shown = inbox(vec![todo(MAC, &[1])], Vec::new());
        answers.hide(&mut shown, day(5));
        assert!(shown.todos.is_empty(), "still answered while the step is open");
        answers.keep_open(&inbox(Vec::new(), Vec::new()));
        let mut back = inbox(vec![todo(MAC, &[1])], Vec::new());
        answers.hide(&mut back, day(5));
        assert_eq!(back.todos.len(), 1, "a step the agent opens again shows again");
    }

    #[test]
    fn snoozes_are_kept_per_repo_and_a_restore_keeps_only_todays() {
        let (web, api) = (Path::new("/work/web"), Path::new("/work/api"));
        let mut answers = Answers::default();
        answers.snooze(web, MAC, day(4));
        answers.snooze(web, "Tag it", day(5));
        answers.snooze(web, "tag it.", day(5));
        assert_eq!(answers.snoozed_of(web), [SavedSnooze { text: "tag it.".into(), on: day(5) }]);
        assert_eq!(answers.snoozed_of(api), []);
        let saved = [
            SavedSnooze { text: MAC.into(), on: day(4) },
            SavedSnooze { text: "Rotate the key".into(), on: day(5) },
        ];
        let mut restored = Answers::default();
        restored.restore(api, &saved, day(5));
        assert_eq!(restored.snoozed_of(api), [saved[1].clone()]);
    }
}
