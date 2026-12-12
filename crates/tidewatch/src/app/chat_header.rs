//! The header over an agent's chat (`agent_status_line.rs`): fills it for one tab and runs what was
//! clicked, so every chat on screen has the same one.

use tidewatch_core::pr_status::{State, Summary};

use super::Tidewatch;
use crate::agent_status_line::{self, Choice, Delivery};
use crate::next_step::{Next, Step};
use crate::{layout, pr_strip, reader_glue};

fn page(summary: &Summary) -> Option<Next> {
    (summary.state == State::Open).then(|| {
        Next::button(
            &format!("Open PR #{}", summary.number),
            summary.title.clone(),
            Step::Page(summary.url.clone()),
        )
    })
}

impl Tidewatch {
    pub(super) fn show_chat_header(
        &mut self,
        ui: &mut egui::Ui,
        area: &mut egui::Rect,
        tab: u64,
        ctx: &egui::Context,
    ) {
        let Some(shown) = self.tabs.get_mut(tab).and_then(|t| reader_glue::shown(&t.pane)) else {
            return;
        };
        let Some(found) = self.tabs.get(tab) else { return };
        let (cli_name, available) = found.pane.agent.as_ref().map_or_default(|agent| {
            let cli = self.catalog.agent(&agent.run.agent_id);
            (cli.map_or_default(|a| a.name.clone()), agent.reader.available())
        });
        let line = agent_status_line::line_of(&found.pane, shown, available, &cli_name);
        let Some(mut line) = line else { return };
        if let Some(agent) = &found.pane.agent {
            line.name = crate::tab_title::label(Some(agent), &found.title);
        }
        if line.label == agent_status_line::PAUSED {
            let zone = jiff::tz::TimeZone::system();
            line.note = self.paused_note(tab, tidewatch_core::clock::now_ms(), &zone);
        }
        line.facts = self.strip_facts(tab);

        let now_ms = tidewatch_core::clock::now_ms();
        let profile = line.profile.clone();
        let watch = self.pr.watch(tab);
        let summary = watch.and_then(crate::pr_watch::Watch::summary).cloned();
        let chip = summary.as_ref().filter(|summary| {
            let ended = watch.and_then(|watch| watch.cards.ended_at_ms());
            pr_strip::shows(summary.state, ended, now_ms)
        });
        let open = chip.is_some_and(|summary| summary.state == State::Open);
        let next = self
            .flow
            .tab(tab)
            .filter(|_| !open)
            .and_then(|state| state.delivery.next(state.after_merge(), &profile))
            .or_else(|| self.pr.data(tab, &profile, now_ms)?.next())
            .or_else(|| page(chip?));
        let delivery = Delivery {
            next: next.as_ref(),
            pr: chip.map(|summary| pr_strip::Strip {
                summary,
                policy: self.pr.policy(tab),
                dev_open_popover: self.pr.open_popover(),
                updates: self.updates_line_for(tab),
            }),
        };
        let rect = layout::band_above(area, agent_status_line::HEIGHT);
        let out = ui
            .push_id(("chat-header", tab), |ui| agent_status_line::show(ui, rect, &line, &delivery))
            .inner;
        if let Some(choice) = out.choice
            && let Some(agent) = self.tabs.agent_mut(tab)
        {
            agent.reader.set_wants_reader(choice == Choice::Reader);
        }
        if out.open_review {
            self.select_tab(tab, ctx);
            self.open_review();
        }
        self.take_header_step(tab, out.step, out.pr, ctx);
    }

    fn take_header_step(
        &mut self,
        tab: u64,
        step: Option<Step>,
        pr: Option<pr_strip::Action>,
        ctx: &egui::Context,
    ) {
        let now = ctx.input(|i| i.time);
        match step {
            Some(Step::AskForPr) => self.flow.ask_to_open(tab),
            Some(Step::Card(action)) => self.apply_pr_actions(tab, vec![action], ctx, now),
            Some(Step::Page(url)) => self.open_pr_page(&url, ctx),
            None => {}
        }
        match pr {
            Some(pr_strip::Action::Open(url)) => self.open_pr_page(&url, ctx),
            Some(pr_strip::Action::Policy(policy)) => self.pr.set_policy(tab, policy, now),
            None => {}
        }
    }
}
