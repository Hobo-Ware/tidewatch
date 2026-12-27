//! What the New agent sheet starts from: a blank message, or a pull request, an issue or a branch
//! that fills the message. Only lines the sheet filled in are ever replaced, never typed words.

use std::sync::Arc;

use tidewatch_core::start_base;
use tidewatch_core::start_from::Listed;

use super::{Base, Cursor, NewTab};
use crate::repo_base::RepoFacts;
use crate::tokens;

/// The start of every filled line, left out of the worktree name.
pub(super) const LEAD: &str = "Work on ";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Side {
    #[default]
    Blank,
    Pull,
    Issue,
    Branch,
}

impl Side {
    pub(crate) const ALL: [Self; 4] = [Self::Blank, Self::Pull, Self::Issue, Self::Branch];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Blank => "Blank",
            Self::Pull => "PR",
            Self::Issue => "Issue",
            Self::Branch => "Branch",
        }
    }

    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Blank | Self::Pull => "pull request",
            Self::Issue => "issue",
            Self::Branch => "branch",
        }
    }
}

/// The pull requests or issues of the repo, as far as `gh` has answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Listing {
    #[default]
    Loading,
    Ready(Vec<Listed>),
    Failed(String),
}

/// One row of the list: its number, what it is called and, at the right, its branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) tag: String,
    pub(crate) title: String,
    pub(crate) detail: String,
    lead: String,
    base: Option<String>,
}

/// What the list shows in place of rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Rows {
    Some(Vec<Row>),
    None(String),
}

/// The line the sheet put in the message, and the start branch that came with it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Filled {
    lead: String,
    base: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Source {
    side: Side,
    open: bool,
    find: String,
    at: usize,
    filled: Option<Filled>,
    /// A side that just opened, for the window to ask `gh` about.
    asked: Option<Side>,
    pub(crate) listing: Arc<Listing>,
    pub(crate) focus_find: bool,
    pub(crate) scroll: bool,
}

impl Source {
    pub(crate) fn side(&self) -> Side {
        self.side
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// The side whose list is open with nothing picked from it.
    pub(crate) fn unpicked(&self) -> Option<Side> {
        (self.open && self.filled.is_none()).then_some(self.side)
    }

    pub(crate) fn find(&self) -> &str {
        &self.find
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }

    pub(crate) fn take_asked(&mut self) -> Option<Side> {
        self.asked.take()
    }

    pub(crate) fn set_find(&mut self, text: &str) {
        if self.find != text {
            text.clone_into(&mut self.find);
            self.at = 0;
            self.scroll = true;
        }
    }

    pub(crate) fn step(&mut self, down: bool, count: usize) {
        self.at = if down { self.at + 1 } else { self.at.saturating_sub(1) };
        self.at = self.at.min(count.saturating_sub(1));
        self.scroll = true;
    }
}

fn row_of(side: Side, listed: &Listed) -> Row {
    let Listed { number, title, url, branch } = listed;
    let what = if side == Side::Issue { "issue" } else { "PR" };
    Row {
        tag: format!("#{number}"),
        title: title.clone(),
        detail: branch.clone().unwrap_or_default(),
        lead: format!("{LEAD}{what} #{number}: {title}\n{url}"),
        base: branch.as_deref().map(start_base::remote_ref),
    }
}

fn branch_row(branch: &str) -> Row {
    Row {
        tag: String::new(),
        title: branch.to_owned(),
        detail: String::new(),
        lead: format!("{LEAD}branch {branch}."),
        base: Some(branch.to_owned()),
    }
}

impl NewTab {
    /// Whether the sheet offers pull requests, issues and branches: only a repo has them.
    pub(crate) fn has_sources(&self) -> bool {
        self.makes_a_worktree() && self.kind != super::Kind::Resume
    }

    /// Opens the list of `side`, or goes back to a blank message.
    pub(crate) fn show_side(&mut self, side: Side) {
        if !self.makes_a_worktree() {
            return;
        }
        if side == Side::Blank {
            self.take_back_the_fill();
            self.source.open = false;
            self.focus_message = true;
        } else {
            self.source.open = true;
            self.source.find.clear();
            self.source.at = 0;
            self.source.focus_find = true;
            self.source.scroll = true;
            self.source.listing = Arc::default();
            self.source.asked = (side != Side::Branch).then_some(side);
        }
        self.source.side = side;
    }

    /// Folds the list away with nothing new picked.
    pub(crate) fn fold_list(&mut self) {
        self.source.open = false;
        self.focus_message = true;
        if self.source.filled.is_none() {
            self.source.side = Side::Blank;
        }
    }

    pub(crate) fn source_rows(&self, facts: Option<&RepoFacts>) -> Rows {
        let side = self.source.side;
        let all: Vec<Row> = if side == Side::Branch {
            Self::base_options(facts).iter().map(|branch| branch_row(branch)).collect()
        } else {
            match &*self.source.listing {
                Listing::Loading => return Rows::None("Asking GitHub...".to_owned()),
                Listing::Failed(why) => return Rows::None(format!("No list: {why}.")),
                Listing::Ready(listed) => listed.iter().map(|one| row_of(side, one)).collect(),
            }
        };
        if all.is_empty() {
            let open = if side == Side::Branch { "" } else { "open " };
            return Rows::None(format!("This repo has no {open}{}.", side.noun()));
        }
        let find = self.source.find.trim();
        let found: Vec<Row> = all
            .into_iter()
            .filter(|row| super::matches_filter(find, &[&row.tag, &row.title, &row.detail]))
            .collect();
        if found.is_empty() {
            return Rows::None(format!("No {} matches \"{find}\".", side.noun()));
        }
        Rows::Some(found)
    }

    /// Fills the message from `row`: in place of the line an earlier pick filled in, above
    /// anything typed. A pull request and a branch also become the branch the worktree starts from.
    pub(crate) fn pick_row(&mut self, row: &Row) {
        self.take_back_the_fill();
        let lead = with_link_chips(&row.lead);
        let typed = self.message.trim_start();
        self.message = if typed.trim().is_empty() {
            format!("{lead}\n")
        } else {
            format!("{lead}\n\n{typed}")
        };
        if let Some(base) = &row.base {
            self.pick_base(base);
        }
        self.source.filled = Some(Filled { lead, base: row.base.clone() });
        self.source.open = false;
        self.error = None;
        self.focus_message = true;
        self.cursor = Cursor::End;
    }

    fn take_back_the_fill(&mut self) {
        let Some(Filled { lead, base }) = self.source.filled.take() else { return };
        if let Some(at) = self.message.find(&lead) {
            let after = self.message[at + lead.len()..].trim_start().to_owned();
            self.message.truncate(at);
            self.message.push_str(&after);
        }
        if base.is_some_and(|base| self.base == Base::Picked(base)) {
            self.base = Base::Default;
        }
    }
}

/// `lead` with its link as the chip the message box would make of it, so the line is found again when
/// another row is picked.
fn with_link_chips(lead: &str) -> String {
    let mut line = format!("{lead}\n");
    tokens::linkify(&mut line, 0, false);
    line.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::new_tab::Group;

    fn form(group: Group) -> NewTab {
        NewTab::open(group, "web".into(), PathBuf::from("/work/web"), Vec::new(), None, 3)
    }

    fn listed(number: u64, title: &str, branch: Option<&str>) -> Listed {
        Listed {
            number,
            title: title.into(),
            url: format!("https://github.com/acme/web/pull/{number}"),
            branch: branch.map(str::to_owned),
        }
    }

    fn with_pulls(listing: Listing) -> NewTab {
        let mut form = form(Group::Repo);
        form.show_side(Side::Pull);
        form.source.listing = Arc::new(listing);
        form
    }

    fn pulls() -> NewTab {
        with_pulls(Listing::Ready(vec![
            listed(409, "Move the totals", Some("totals")),
            listed(7, "Typo", None),
        ]))
    }

    fn rows(form: &NewTab) -> Vec<Row> {
        match form.source_rows(None) {
            Rows::Some(rows) => rows,
            Rows::None(why) => panic!("no rows: {why}"),
        }
    }

    #[test]
    fn a_pull_request_fills_the_message_the_start_branch_and_the_name() {
        let mut form = pulls();
        form.pick_row(&rows(&form)[0]);
        assert_eq!(
            crate::tokens::sendable(form.text()),
            "Work on PR #409: Move the totals\nhttps://github.com/acme/web/pull/409\n"
        );
        assert_eq!(form.base(None).as_deref(), Some("origin/totals"));
        assert_eq!(form.name(None), "pr-409-move-totals");
        assert!(!form.source.is_open() && form.focus_message);
    }

    #[test]
    fn a_pull_request_from_a_fork_leaves_the_start_branch_alone() {
        let mut form = pulls();
        form.pick_row(&rows(&form)[1]);
        assert_eq!(form.base(None), None);
    }

    #[test]
    fn a_second_pick_takes_the_place_of_the_first_and_typed_words_stay() {
        let mut form = pulls();
        form.set_text("Keep the API as it is");
        form.pick_row(&rows(&form)[0]);
        let sent = crate::tokens::sendable(form.text());
        assert!(sent.ends_with("pull/409\n\nKeep the API as it is"), "{sent}");
        form.pick_row(&rows(&form)[1]);
        let sent = crate::tokens::sendable(form.text());
        assert!(!sent.contains("409"), "{sent}");
        assert!(sent.ends_with("pull/7\n\nKeep the API as it is"), "{sent}");
        assert_eq!(form.base(None), None, "the first pick's branch went with it");
        form.show_side(Side::Blank);
        assert_eq!(form.text(), "Keep the API as it is");
    }

    #[test]
    fn a_filled_line_the_person_changed_is_theirs() {
        let mut form = pulls();
        form.pick_row(&rows(&form)[0]);
        form.set_text("Work on PR #409, but only the tests");
        form.show_side(Side::Blank);
        assert_eq!(form.text(), "Work on PR #409, but only the tests");
        assert_eq!(form.base(None), None);
    }

    #[test]
    fn a_branch_is_found_by_name_and_becomes_the_start() {
        let mut form = form(Group::Repo);
        let facts = RepoFacts {
            checked_out: Some("main".into()),
            branches: vec!["main".into(), "totals".into()],
            ..RepoFacts::default()
        };
        form.show_side(Side::Branch);
        assert_eq!(form.source.take_asked(), None, "no need to ask GitHub");
        form.source.set_find("tot");
        let Rows::Some(found) = form.source_rows(Some(&facts)) else { panic!("rows") };
        assert_eq!(found.len(), 1);
        form.pick_row(&found[0]);
        assert_eq!(form.base(Some(&facts)).as_deref(), Some("totals"));
        assert_eq!(form.text(), "Work on branch totals.\n");
    }

    #[test]
    fn an_open_list_with_nothing_picked_does_not_start_an_agent_from_main() {
        let mut form = pulls();
        assert_eq!(form.source.unpicked(), Some(Side::Pull));
        let refused =
            form.start_request(&crate::catalog::Catalog::new(std::ffi::OsString::new()), None);
        assert_eq!(refused.unwrap_err(), "No pull request picked yet. Pick one, or choose Blank.");
        form.source.listing = Arc::new(Listing::Ready(vec![listed(7, "Typo", None)]));
        form.pick_row(&rows(&form)[0]);
        form.show_side(Side::Pull);
        assert_eq!(form.source.unpicked(), None);
        form.show_side(Side::Blank);
        assert_eq!(form.source.unpicked(), None);
    }

    #[test]
    fn folding_the_list_with_nothing_picked_is_blank_again() {
        let mut form = pulls();
        assert_eq!(form.source.take_asked(), Some(Side::Pull));
        form.fold_list();
        assert_eq!((form.source.side(), form.source.is_open()), (Side::Blank, false));
        form.show_side(Side::Pull);
        form.source.listing = Arc::new(Listing::Ready(vec![listed(7, "Typo", None)]));
        form.pick_row(&rows(&form)[0]);
        form.show_side(Side::Pull);
        form.fold_list();
        assert_eq!(form.source.side(), Side::Pull, "the pick stands");
    }

    #[test]
    fn a_list_with_no_rows_says_why() {
        let cases = [
            (Listing::Loading, "", "Asking GitHub..."),
            (Listing::Ready(Vec::new()), "", "This repo has no open pull request."),
            (Listing::Failed("gh is not logged in".into()), "", "No list: gh is not logged in."),
            (Listing::Ready(vec![listed(1, "a", None)]), "zz", "No pull request matches \"zz\"."),
        ];
        for (listing, find, want) in cases {
            let mut form = with_pulls(listing);
            form.source.set_find(find);
            assert_eq!(form.source_rows(None), Rows::None(want.into()));
        }
    }

    #[test]
    fn a_folder_outside_git_has_no_sources() {
        let mut form = form(Group::Other);
        form.show_side(Side::Pull);
        assert!(!form.has_sources() && !form.source.is_open());
    }

    #[test]
    fn the_pick_stays_in_the_list() {
        let mut source = Source::default();
        source.step(true, 2);
        source.step(true, 2);
        assert_eq!(source.at(), 1);
        source.step(false, 2);
        source.step(false, 2);
        assert_eq!(source.at(), 0);
    }
}
