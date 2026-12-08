//! The app's side of the report check for a CLI with no stop hook: each agent tab's facts to the
//! host, and the note it pastes to an idle agent through the existing Enter queue.

use super::Tidewatch;
use crate::flow_glue;
use crate::outbox::Send;
use crate::pane::Body;
use crate::report_reminder::Facts;

impl Tidewatch {
    pub(super) fn drive_report_reminder(&mut self, ctx: &egui::Context, now: f64) {
        let Some(paths) = &self.paths else { return };
        let facts: Vec<Facts<'_>> = self
            .tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                let worktree = tab.pane.worktree.as_ref()?;
                if !matches!(tab.pane.body, Body::Shell(_)) {
                    return None;
                }
                Some(Facts {
                    id: tab.id,
                    agent_id: &agent.run.agent_id,
                    status: agent.run.status(),
                    repo: &worktree.repo,
                    name: worktree.name(),
                    turn_started_at: agent.run.turn_started_at(),
                    used_tools: agent.run.used_tools_this_turn(),
                })
            })
            .collect();
        for paste in self.report_reminder.tick(&facts, paths, now) {
            let send = Send::auto(&paste.text, paste.reason, paste.because);
            flow_glue::send_or_queue(&mut self.tabs, &mut self.flow, paste.tab, send, ctx, now);
        }
    }
}
