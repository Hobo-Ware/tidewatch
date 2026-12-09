//! The window's side of the token budget: the plan limits the agent tabs saved, save mode once per
//! frame, its one notice, the hold on the outbox, and the token, context and cost facts of each
//! agent tab for the tooltip, the Overview and the chat strip.

use std::time::Duration;

use super::{Tidewatch, wall_ms};
use crate::budget_glue;
use crate::token_budget::{self, Mark, Meter, TabTokens};
use crate::wake;

impl Tidewatch {
    pub(super) fn drive_budget(&mut self, ctx: &egui::Context) {
        let now_ms = wall_ms() as i64;
        let tabs: Vec<_> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                let account = agent.launched.as_ref().and_then(|l| l.account.clone());
                Some((tab.id, agent.run.notes_file.clone()?, account))
            })
            .collect();
        self.budget.look(&tabs, now_ms, ctx);
        if let Some(notice) = self.budget.tick(now_ms) {
            self.show_toast(notice.text(), ctx);
        }
        self.flow.outbox.set_saving(self.budget.saving());
        if let Some(reset_ms) = self.budget.next_reset_ms(now_ms) {
            ctx.request_repaint_after(Duration::from_millis((reset_ms - now_ms).max(1) as u64));
        }
        let minimized = ctx.input(|i| i.viewport().minimized) == Some(true);
        if self.shell.window_hidden() || minimized {
            return;
        }
        if let Some(change_ms) = token_budget::next_label_change_ms(self.budget.limits(), now_ms) {
            wake::request_wake(ctx, change_ms as f64 / 1000.0);
        }
    }

    pub(super) fn tokens_of(&self, tab: u64) -> Option<TabTokens> {
        let agent = self.tabs.agent(tab)?;
        token_budget::tab_tokens(agent.reader.tokens(), agent.reader.token_share())
            .or_else(budget_glue::fake_tokens)
    }

    pub(super) fn tab_spend_tip(&self, tab: u64) -> Option<String> {
        token_budget::tab_tip(
            self.tokens_of(tab).as_ref(),
            self.budget.cost_of(tab),
            self.budget.context_of(tab),
        )
    }

    pub(super) fn budget_mark(&self, active_id: u64) -> Option<Mark> {
        token_budget::strip_mark(
            self.tokens_of(active_id).as_ref(),
            self.budget.cost_of(active_id),
            self.budget.context_of(active_id),
        )
    }

    pub(super) fn budget_meters(&self) -> Vec<Meter> {
        let (now_ms, zone) = (wall_ms() as i64, jiff::tz::TimeZone::system());
        let named: Vec<_> = self
            .budget
            .by_account()
            .into_iter()
            .map(|(id, limits)| (self.account_name(&id), limits))
            .collect();
        let mut meters =
            token_budget::meters(self.budget.limits(), self.budget.enabled(), now_ms, &zone);
        meters.extend(token_budget::account_meters(&named, self.budget.enabled(), now_ms, &zone));
        meters
    }

    /// The name the owner gave account `id`, or the id when it is gone from `profiles.toml`.
    pub(super) fn account_name(&self, id: &str) -> String {
        self.catalog
            .defaults()
            .and_then(|providers| providers.account.get(id))
            .map_or_else(|| id.to_owned(), |account| account.name.clone())
    }

    /// `continues 23:00 · Work has 70% left`: when the paused tab's own account resets, and which
    /// other account has room now.
    pub(super) fn paused_note(
        &self,
        tab: u64,
        now_ms: i64,
        zone: &jiff::tz::TimeZone,
    ) -> Option<String> {
        let account = self.account_of_tab(tab);
        let resumes =
            token_budget::continues_at(self.budget.limits_of(account.as_deref()), now_ms, zone);
        let mut others: Vec<_> = self
            .budget
            .by_account()
            .into_iter()
            .map(|(id, limits)| (Some(id.clone()), self.account_name(&id), limits))
            .collect();
        if account.is_some()
            && let Some(own) = self.budget.limits_of(None)
        {
            others.push((None, "Own sign-in".to_owned(), own));
        }
        let room = token_budget::most_room(account.as_deref(), &others, now_ms);
        match (resumes, room) {
            (Some(resumes), Some(room)) => Some(format!("{resumes} \u{b7} {room}")),
            (resumes, room) => resumes.or(room),
        }
    }

    /// The account the tab's agent signed in with.
    pub(super) fn account_of_tab(&self, tab: u64) -> Option<String> {
        self.tabs.agent(tab)?.launched.as_ref()?.account.clone()
    }

    /// `Claude Code \u{b7} Work` for the reply box of a tab that runs on a named account; a tab on
    /// the CLI's own sign-in has no chip.
    pub(super) fn account_chip(&self, tab: u64) -> Option<String> {
        let account = self.account_name(&self.account_of_tab(tab)?);
        let cli = self.catalog.agent(&self.tabs.agent(tab)?.run.agent_id)?.name.clone();
        Some(format!("{cli} \u{b7} {account}"))
    }
}
