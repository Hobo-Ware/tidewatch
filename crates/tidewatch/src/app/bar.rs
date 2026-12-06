//! What the title bar and the chat strip say, gathered from the window: the window's facts for
//! the title bar, the active agent tab's for its strip.

use super::{Tidewatch, slow};
use crate::agent_status_line::Fact;
use crate::top_facts::{self, Facts, Switching};

const NOTE_HINT: &str = "Hover a line and press + to leave a note";

impl Tidewatch {
    pub(super) fn title_facts(&self, ctx: &egui::Context) -> Facts {
        let workspace_on_show = self.welcome.is_none() && self.settings.is_none() && !self.overview;
        Facts {
            awake: self.keep_awake.tip(),
            fetch_failed: self.fetch_failure().filter(|_| workspace_on_show),
            switching: self
                .switching_line()
                .map(|(tab, text)| Switching { text, face: self.tab_face(tab) }),
            slow: slow::line(ctx),
            meters: self.budget_meters(),
        }
    }

    pub(super) fn apply_title_clicks(&mut self, clicks: top_facts::Clicks) {
        if clicks.cancel_switch
            && let Some((tab, _)) = self.switching_line()
        {
            self.cancel_switch(tab);
        }
        if let Some(id) = clicks.cancel_slow {
            slow::cancel(id);
        }
    }

    /// The active agent tab's stage, lead job, pull request, review, tokens, branch and the note hint while
    /// a file is open, most wanted first: a fact the strip has no room for is left out.
    pub(super) fn strip_facts(&self, active_id: u64) -> Vec<Fact> {
        let pane = &self.tabs.items()[self.tabs.active()].pane;
        let branch = pane.agent.as_ref().and(pane.worktree.as_ref()).map(|worktree| Fact::Branch {
            name: worktree.branch.clone(),
            base: self.bases.get(self.workspace().dir()).map(str::to_owned),
        });
        let note = (!self.focus && self.file_view_showing(active_id)).then_some(NOTE_HINT);
        let now_ms = tidewatch_core::clock::now_ms();
        let job = self.job_live.board(active_id).and_then(|board| {
            crate::job_model::lane_line(board, now_ms, self.job_agent(active_id))
        });
        let stage = self.progress.ledger(active_id).and_then(|known| {
            let kind =
                pane.agent.as_ref().and_then(|agent| agent.meeseeks.as_ref()).map(|m| m.kind);
            crate::progress_model::step(&known.ledger, kind.unwrap_or_default())
        });
        [
            stage.map(|step| Fact::Stage(stage_text(&step))),
            job.map(Fact::Job),
            self.pr_bar_item(active_id).map(|(tone, text)| Fact::Pr(tone, text)),
            self.review_chip(active_id).map(Fact::Review),
            self.budget_mark(active_id).map(Fact::Tokens),
            branch,
            note.map(Fact::Hint),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// `Build 2/3`: the stage's name and its place among the stages.
fn stage_text(step: &crate::progress_model::Step) -> String {
    format!("{} {}/{}", step.name, step.number, step.of)
}

#[cfg(test)]
mod tests {
    use super::stage_text;
    use crate::progress_model::Step;

    #[test]
    fn the_stage_says_its_name_and_its_place_among_the_stages() {
        let step = Step { number: 2, of: 3, name: "Build".into() };
        assert_eq!(stage_text(&step), "Build 2/3");
    }
}
