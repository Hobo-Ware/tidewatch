//! The New agent sheet over the window: opening it on the repo in front, keeping what was typed when
//! it closes, asking GitHub for the pull requests and issues it lists, and what Start and Esc do.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Area, Id, Modal, Order};
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::start_from::{self, Listed};
use tidewatch_core::tools::GhError;

use super::Tidewatch;
use crate::catalog::Catalog;
use crate::jobs::Jobs;
use crate::new_tab::source::{Listing, Side};
use crate::new_tab::{Kind, NewTab, Request};
use crate::new_tab_form::{self, Out};
use crate::pane::agent_tabs_in_folder;
use crate::slash_glue;

/// How long a list from GitHub is shown again without asking anew.
const LIST_FRESH_S: f64 = 60.0;

struct Asked {
    repo: PathBuf,
    side: Side,
    result: Result<Vec<Listed>, GhError>,
}

/// The open sheet, and per repo the one that was closed with words in its box.
#[derive(Default)]
pub(super) struct Starting {
    open: Option<Box<NewTab>>,
    kept: HashMap<PathBuf, Box<NewTab>>,
    jobs: Jobs<Asked>,
    lists: HashMap<(PathBuf, Side), (f64, Arc<Listing>)>,
}

impl Starting {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The open sheet while it shows a message box.
    pub(super) fn with_box(&mut self) -> Option<&mut NewTab> {
        self.open.as_deref_mut().filter(|form| form.kind() != Kind::Resume)
    }

    /// Closes the sheet. One with words in it waits for the next New agent in its repo; a blank one
    /// comes back for its staged files to go.
    fn close(&mut self) -> Option<Box<NewTab>> {
        let form = self.open.take()?;
        if form.text().trim().is_empty() {
            return Some(form);
        }
        self.kept.insert(form.repo().to_path_buf(), form);
        None
    }

    fn land(&mut self, asked: Asked, now: f64) {
        let Asked { repo, side, result } = asked;
        let listing = Arc::new(match result {
            Ok(listed) => Listing::Ready(listed),
            Err(error) => Listing::Failed(error.to_string()),
        });
        for form in self.open.iter_mut().chain(self.kept.values_mut()) {
            if form.repo() == repo && form.source.side() == side {
                form.source.listing = listing.clone();
            }
        }
        if matches!(*listing, Listing::Ready(_)) {
            self.lists.insert((repo, side), (now, listing));
        }
    }

    fn fresh_list(&self, repo: &std::path::Path, side: Side, now: f64) -> Option<Arc<Listing>> {
        let (at, listing) = self.lists.get(&(repo.to_path_buf(), side))?;
        (now - at < LIST_FRESH_S).then(|| listing.clone())
    }
}

fn offer_slash_commands(
    ctx: &egui::Context,
    form: &mut NewTab,
    catalog: &Catalog,
    (slash, files): (&mut slash_glue::Host, &mut crate::files_glue::Host),
    paths: Option<&TidewatchPaths>,
) {
    if form.text().contains('@') {
        let folder = form.repo().to_path_buf();
        form.files = files.files(ctx, &folder);
    }
    let claude = form.selected_agent(catalog).is_some_and(|agent| agent.id == "claude");
    if claude && form.text().starts_with('/') {
        let claude_dir = paths.map(|paths| paths.claude_dir().to_path_buf());
        let folder = form.repo().to_path_buf();
        form.commands = slash.entries(ctx, claude_dir.as_deref(), &folder);
    } else if !form.commands.is_empty() {
        form.commands = std::sync::Arc::default();
    }
}

impl Tidewatch {
    /// Opens `state` as the sheet. What was typed in this repo and not started is there again.
    pub(super) fn open_start_sheet(&mut self, ctx: &egui::Context, state: NewTab) {
        if state.makes_a_worktree() {
            self.bases.refresh(ctx, state.repo(), self.paths.as_ref());
        }
        self.starting.open = Some(Box::new(state));
        ctx.request_repaint();
    }

    /// The sheet kept for the repo in front, else a new one.
    pub(super) fn start_state(&mut self, preselect: Option<&str>) -> NewTab {
        let dir = self.workspace().dir().to_path_buf();
        let Some(mut kept) = self.starting.kept.remove(&dir) else {
            return self.draft_state(preselect);
        };
        kept.opened_again(agent_tabs_in_folder(&self.tabs));
        if let Some(preselect) = preselect {
            kept.jump(preselect, &self.catalog);
        }
        *kept
    }

    /// Starts what the sheet asked for, in the sheet's own repo.
    pub(super) fn start_from_sheet(&mut self, ctx: &egui::Context, request: Request) {
        let Some(form) = self.starting.open.take() else { return };
        let Some(group) = self.group_of_dir(form.repo()) else {
            self.show_toast(format!("{} is no longer open here", form.label()), ctx);
            return;
        };
        match &request {
            Request::Agent(agent) => self.last_agent = Some(agent.agent.id.clone()),
            Request::Shell => self.discard_staged(&form),
        }
        self.close_settings();
        self.overview = false;
        if group != self.tabs.active_group() {
            self.dispatch(crate::tabs::Action::ShowGroup(group), ctx);
        }
        self.open_tab(ctx, request);
    }

    /// Removes the files a message box staged. A started agent keeps them: its first message names
    /// their paths.
    fn discard_staged(&self, form: &NewTab) {
        if let Some(paths) = self.paths.as_ref() {
            super::tabs::remove_staged(&paths.draft_dir(form.draft_key()));
        }
    }

    fn close_start_sheet(&mut self, ctx: &egui::Context) {
        if let Some(blank) = self.starting.close() {
            self.discard_staged(&blank);
        }
        if !self.overview
            && self.settings.is_none()
            && let Some(agent) = self.tabs.active_pane_mut().agent.as_mut()
        {
            agent.reader.view.request_reply_focus();
        }
        ctx.request_repaint();
    }

    fn ask_for_list(&mut self, ctx: &egui::Context, form: &mut NewTab, side: Side, now: f64) {
        if let Some(listing) = self.starting.fresh_list(form.repo(), side, now) {
            form.source.listing = listing;
            return;
        }
        let (tools, repo) = (self.flow.tools(), form.repo().to_path_buf());
        self.starting.jobs.spawn(ctx, move || {
            let result = match side {
                Side::Issue => start_from::issues(&tools, &repo),
                _ => start_from::pulls(&tools, &repo),
            };
            Asked { repo, side, result }
        });
    }

    pub(super) fn show_start_sheet(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        for asked in self.starting.jobs.drain() {
            self.starting.land(asked, now);
        }
        let Some(mut form) = self.starting.open.take() else { return };
        let resumable = self.resumable(form.repo());
        form.insert_files(ctx, self.dev_reader.take_pictures());
        offer_slash_commands(
            ctx,
            &mut form,
            &self.catalog,
            (&mut self.slash, &mut self.files),
            self.paths.as_ref(),
        );
        let facts = self.bases.facts(form.repo());
        let keys_free = self.closing.is_none() && !self.trust.dialog_open();
        let popup_open = egui::Popup::is_any_open(ctx);
        let window = ctx.content_rect();
        let id = Id::new("new-agent-sheet");
        let modal = Modal::new(id)
            .area(Area::new(id).fixed_pos(new_tab_form::corner(window)).order(Order::Foreground))
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                new_tab_form::show(
                    ui,
                    window,
                    &mut form,
                    &self.catalog,
                    facts,
                    &resumable,
                    keys_free,
                )
            });
        if let Some(side) = form.source.take_asked() {
            self.ask_for_list(ctx, &mut form, side, now);
        }
        self.starting.open = Some(form);
        let beside = modal.backdrop_response.clicked() && !popup_open;
        match modal.inner.or(beside.then_some(Out::Close)) {
            Some(Out::Start(request)) => self.start_from_sheet(ctx, request),
            Some(Out::Resume(session_id)) => {
                if self.reopen_closed(&session_id, ctx) {
                    self.close_start_sheet(ctx);
                }
            }
            Some(Out::Close) => self.close_start_sheet(ctx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tab::Group;

    fn form(repo: &str, text: &str) -> Box<NewTab> {
        let mut form = NewTab::open(Group::Repo, "web".into(), repo.into(), Vec::new(), None, 1);
        form.set_text(text);
        Box::new(form)
    }

    fn listed(number: u64) -> Listed {
        Listed { number, title: "Totals".into(), url: "u".into(), branch: None }
    }

    #[test]
    fn a_list_that_arrives_after_the_sheet_closed_is_there_when_it_opens_again() {
        let mut sheet = form("/work/web", "fix the totals");
        sheet.show_side(Side::Pull);
        let mut starting = Starting { open: Some(sheet), ..Starting::default() };
        assert!(starting.close().is_none());
        starting.land(
            Asked { repo: "/work/web".into(), side: Side::Pull, result: Ok(vec![listed(7)]) },
            1.0,
        );
        let kept = &starting.kept[std::path::Path::new("/work/web")];
        assert_eq!(*kept.source.listing, Listing::Ready(vec![listed(7)]));
    }

    #[test]
    fn a_sheet_closed_with_words_waits_for_its_repo_and_a_blank_one_does_not() {
        let mut starting =
            Starting { open: Some(form("/work/web", "fix the totals")), ..Starting::default() };
        assert!(starting.close().is_none() && !starting.is_open());
        assert_eq!(starting.kept[std::path::Path::new("/work/web")].text(), "fix the totals");
        starting.open = Some(form("/work/api", "  "));
        assert!(starting.close().is_some(), "its staged files go");
        assert_eq!(starting.kept.len(), 1);
    }

    #[test]
    fn a_list_lands_in_the_sheet_that_asked_and_is_shown_again_for_a_minute() {
        let mut starting = Starting::default();
        let mut open = form("/work/web", "");
        open.show_side(Side::Pull);
        starting.open = Some(open);
        let asked = |side, result| Asked { repo: "/work/web".into(), side, result };
        starting.land(asked(Side::Issue, Ok(vec![listed(3)])), 10.0);
        let shown = |starting: &Starting| (*starting.open.as_ref().unwrap().source.listing).clone();
        assert_eq!(shown(&starting), Listing::Loading, "issues do not fill the pull requests");
        starting.land(asked(Side::Pull, Ok(vec![listed(9)])), 10.0);
        assert_eq!(shown(&starting), Listing::Ready(vec![listed(9)]));
        let repo = std::path::Path::new("/work/web");
        assert!(starting.fresh_list(repo, Side::Pull, 60.0).is_some());
        assert!(starting.fresh_list(repo, Side::Pull, 71.0).is_none());
    }

    #[test]
    fn a_list_that_failed_says_why_and_is_asked_for_again() {
        let mut starting = Starting::default();
        let mut open = form("/work/web", "");
        open.show_side(Side::Pull);
        starting.open = Some(open);
        let result = Err(GhError::NotAuthenticated);
        starting.land(Asked { repo: "/work/web".into(), side: Side::Pull, result }, 10.0);
        let listing = &starting.open.as_ref().unwrap().source.listing;
        assert!(matches!(**listing, Listing::Failed(_)));
        assert!(starting.fresh_list(std::path::Path::new("/work/web"), Side::Pull, 11.0).is_none());
    }
}
