//! The window's side of the To-dos' answers on Today: Done and Not mine go to each agent behind the
//! to-do through the one send gate as the owner's click, and Snooze is kept with the repo the to-do
//! came from, which the session saves.

use std::path::PathBuf;

use tidewatch_core::sent::Reason;

use super::Tidewatch;
use crate::coming_up::Row as Scheduled;
use crate::flow_glue;
use crate::outbox::{Offer, Send};
use crate::progress_glue::today;
use crate::todo_answers::{TodoClick, message};

const SNOOZED: &str = "Snoozed until tomorrow";

impl Tidewatch {
    pub(super) fn answer_todo(
        &mut self,
        click: &TodoClick,
        rows: &[Scheduled],
        ctx: &egui::Context,
        now: f64,
    ) {
        let Some((text, because)) = message(click.answer, &click.text).zip(click.answer.because())
        else {
            self.snooze_todo(click, rows, ctx);
            return;
        };
        let mut refused = None;
        for &tab in &click.tabs {
            let send = Send::by_hand(&text, Reason::TodoAnswer, because);
            match flow_glue::send_or_queue(&mut self.tabs, &mut self.flow, tab, send, ctx, now) {
                Offer::Go | Offer::Wait => self.todo_answers.answered(tab, &click.text),
                Offer::Refuse(reason) => refused = Some(reason),
                Offer::Paused | Offer::Saving => {}
            }
        }
        if let Some(reason) = refused {
            self.show_toast(reason, ctx);
        }
    }

    fn snooze_todo(&mut self, click: &TodoClick, rows: &[Scheduled], ctx: &egui::Context) {
        let mut repos: Vec<PathBuf> =
            click.tabs.iter().map(|tab| self.workspace_of_tab(*tab).dir().to_path_buf()).collect();
        let scheduled = click.scheduled.and_then(|row| rows.get(row));
        repos.extend(
            scheduled
                .and_then(|row| self.group_of_dir(&row.repo))
                .map(|group| self.workspaces[group].dir().to_path_buf()),
        );
        if repos.is_empty() {
            repos.push(self.workspace().dir().to_path_buf());
        }
        repos.sort();
        repos.dedup();
        for repo in repos {
            self.todo_answers.snooze(&repo, &click.text, today());
        }
        self.show_toast(SNOOZED, ctx);
    }
}
