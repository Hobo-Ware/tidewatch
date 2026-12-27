//! The window going away and coming back (`while_away.rs`): what every agent looked like at each
//! of the two, and the clicks on the Overview's line about it.

use tidewatch_core::panel_view::Tone;

use super::Tidewatch;
use crate::tab_title;
use crate::while_away::{self, Snap};

impl Tidewatch {
    fn agent_snaps(&self) -> Vec<Snap> {
        self.tabs
            .items()
            .iter()
            .filter_map(|tab| {
                let agent = tab.pane.agent.as_ref()?;
                Some(Snap {
                    tab: tab.id,
                    name: tab_title::label(Some(agent), &tab.title),
                    tone: agent.run.shown_tone(),
                    pr: self.pr.watch(tab.id).and_then(crate::pr_watch::Watch::summary).cloned(),
                })
            })
            .collect()
    }

    pub(super) fn watch_for_leaving(&mut self, focused: bool) {
        let now_ms = tidewatch_core::clock::now_ms();
        let mut away = std::mem::take(&mut self.while_away);
        away.frame(focused, now_ms, || self.agent_snaps());
        if focused && !away.news().is_empty() {
            let active = self.tabs.items()[self.tabs.active()].id;
            let in_front = (!self.overview && self.settings.is_none()).then_some(active);
            let mut on_show = self.chats_on_show().to_vec();
            on_show.extend(in_front.into_iter().chain(self.peeked()));
            away.drop_old(&on_show, |tab| self.tabs.index_of(tab).is_some());
        }
        self.while_away = away;
    }

    /// `TIDEWATCH_DEV_LEFT=<minutes>`: every chat was last looked at that many minutes ago, when
    /// every agent was still working.
    pub(super) fn drive_dev_left(&mut self) {
        let Some(minutes) = self.dev_left else { return };
        let left = tidewatch_core::clock::now_ms() - minutes * 60_000;
        for tab in self.tabs.items_mut() {
            if let Some(agent) = &mut tab.pane.agent {
                agent.reader.view.last_look.dev_left(left);
            }
        }
        let after = self.agent_snaps();
        let before: Vec<Snap> = after
            .iter()
            .map(|snap| Snap { tone: Tone::Working, pr: None, ..snap.clone() })
            .collect();
        self.while_away.dev_news(while_away::news(&before, &after));
    }
}
