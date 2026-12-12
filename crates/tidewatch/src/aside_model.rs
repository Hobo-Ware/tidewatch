//! The side questions of a tab (Just ask): what was asked, where each answer stands and which cards
//! are folded. Pure; `app/aside.rs` runs the copy that answers.

use tidewatch_core::aside::Aside;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Asking,
    Answered(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    /// When it was asked, in Unix milliseconds, which is also its name: no two are the same.
    pub(crate) at_ms: i64,
    pub(crate) question: String,
    pub(crate) state: State,
    pub(crate) folded: bool,
}

/// What the owner did on a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    Fold(i64),
    Cancel(i64),
    Again(i64),
}

#[derive(Debug, Default)]
pub(crate) struct Asides {
    items: Vec<Item>,
    loaded: bool,
}

impl Asides {
    pub(crate) fn items(&self) -> &[Item] {
        &self.items
    }

    pub(crate) fn times(&self) -> Vec<i64> {
        self.items.iter().map(|item| item.at_ms).collect()
    }

    pub(crate) fn needs_load(&self) -> bool {
        !self.loaded
    }

    /// The answers of earlier runs, folded: the owner has read them.
    pub(crate) fn load(&mut self, saved: Vec<Aside>) {
        self.loaded = true;
        for aside in saved {
            if self.items.iter().all(|item| item.at_ms != aside.at_ms) {
                self.items.push(Item {
                    at_ms: aside.at_ms,
                    question: aside.question,
                    state: State::Answered(aside.answer),
                    folded: true,
                });
            }
        }
        self.items.sort_by_key(|item| item.at_ms);
    }

    pub(crate) fn ask(&mut self, question: &str, now_ms: i64) -> i64 {
        let at_ms = self.items.last().map_or(now_ms, |last| now_ms.max(last.at_ms + 1));
        let question = question.trim().to_owned();
        self.items.push(Item { at_ms, question, state: State::Asking, folded: false });
        at_ms
    }

    /// The answer or the failure of `at_ms`. A restart of the agent in between dropped the question,
    /// so it is added again.
    pub(crate) fn settle(&mut self, at_ms: i64, question: &str, result: Result<String, String>) {
        let state = match result {
            Ok(answer) => State::Answered(answer),
            Err(why) => State::Failed(why),
        };
        if let Some(item) = self.items.iter_mut().find(|item| item.at_ms == at_ms) {
            item.state = state;
            return;
        }
        self.items.push(Item { at_ms, question: question.to_owned(), state, folded: false });
        self.items.sort_by_key(|item| item.at_ms);
    }

    pub(crate) fn toggle(&mut self, at_ms: i64) {
        if let Some(item) = self.items.iter_mut().find(|item| item.at_ms == at_ms) {
            item.folded = !item.folded;
        }
    }

    /// Takes the question out, to ask it again or because it was cancelled.
    pub(crate) fn remove(&mut self, at_ms: i64) -> Option<String> {
        let at = self.items.iter().position(|item| item.at_ms == at_ms)?;
        Some(self.items.remove(at).question)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_questions_in_one_moment_keep_their_own_answers() {
        let mut asides = Asides::default();
        let first = asides.ask(" why zod? ", 100);
        let second = asides.ask("which port?", 100);
        assert_ne!(first, second);
        asides.settle(second, "which port?", Ok("5433".into()));
        assert_eq!(asides.items()[0].state, State::Asking);
        assert_eq!(asides.items()[0].question, "why zod?");
        assert_eq!(asides.items()[1].state, State::Answered("5433".into()));
    }

    #[test]
    fn saved_answers_come_back_folded_and_never_twice() {
        let mut asides = Asides::default();
        let at = asides.ask("now", 500);
        let saved = |at_ms| Aside { at_ms, question: "old".into(), answer: "yes".into() };
        asides.load(vec![saved(100), saved(at)]);
        assert!(!asides.needs_load());
        let seen: Vec<_> = asides.items().iter().map(|item| (item.at_ms, item.folded)).collect();
        assert_eq!(seen, [(100, true), (500, false)]);
    }

    #[test]
    fn an_answer_that_outlives_a_restart_still_shows() {
        let mut asides = Asides::default();
        asides.settle(100, "why?", Err("no conversation".into()));
        assert_eq!(asides.items()[0].state, State::Failed("no conversation".into()));
        asides.toggle(100);
        assert!(asides.items()[0].folded);
        assert_eq!(asides.remove(100).as_deref(), Some("why?"));
        assert_eq!(asides.remove(100), None);
    }
}
