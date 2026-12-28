//! The window's side of the review: what the Reader gets to draw of it, and carrying out what the
//! review card, the chips and the sent review's card ask for.

use tidewatch_core::status::AgentStatus;

use super::Tidewatch;
use crate::flow_glue::unix_now;
use crate::flow_jobs::Which;
use crate::note_send::review_gate;
use crate::review::{Draft, ReviewFacts, SendState};
use crate::review_view::ReviewAction;

/// The owned half of [`ReviewFacts`]: what a frame works out about the active agent tab before it
/// borrows the tab and its notes for drawing.
pub(super) struct Parts {
    draft: Draft,
    send: SendState,
    agent_id: String,
    profile: String,
    working: bool,
}

impl Parts {
    pub(super) fn facts<'a>(
        &'a self,
        notes: &'a tidewatch_core::notes::Notes,
        keys_free: bool,
    ) -> ReviewFacts<'a> {
        ReviewFacts {
            draft: &self.draft,
            send: self.send,
            notes,
            agent_id: &self.agent_id,
            profile: &self.profile,
            working: self.working,
            keys_free,
        }
    }
}

impl Tidewatch {
    /// The review of the active tab, when it is an agent tab whose notes are loaded.
    pub(super) fn review_parts(&self, active_id: u64) -> Option<Parts> {
        let agent = self.tabs.agent(active_id)?;
        self.flow.tab(active_id)?;
        let view = self.views.get(&active_id).filter(|view| view.notes_ready)?;
        let me = view.loaded.as_ref().map_or("", |loaded| loaded.author.as_str());
        let status = agent.run.status();
        Some(Parts {
            draft: Draft::of(&view.notes, &agent.run.agent_id, me),
            send: SendState::of(review_gate(Some(status)), self.flow.review_held(active_id)),
            agent_id: agent.run.agent_id.clone(),
            profile: agent.agent_name.clone(),
            working: *status == AgentStatus::Working,
        })
    }

    /// `Review: 3 notes` for the chat strip, while the active tab has a draft review.
    pub(super) fn review_chip(&self, active_id: u64) -> Option<String> {
        let count = self.review_parts(active_id)?.draft.count();
        (count > 0).then(|| crate::review::chip_text(count))
    }

    /// Brings the draft review into view: shows the agent tab's Reader, and closes the changed files
    /// when the window has no room for both.
    pub(super) fn open_review(&mut self) {
        if self.chat_on_screen.is_none() {
            self.with_active_view(crate::tab_view::TabView::back_to_terminal);
        }
        if let Some(agent) = self.tabs.active_pane_mut().agent.as_mut() {
            agent.reader.set_wants_reader(true);
        }
    }

    pub(super) fn apply_review(
        &mut self,
        actions: Vec<ReviewAction>,
        active_id: u64,
        ctx: &egui::Context,
    ) {
        redraw_after(&actions, ctx);
        let side = self.side_layout();
        for action in actions {
            match action {
                ReviewAction::Send(message) => {
                    let toast = self.flow.send(active_id, Which::Review(message), ctx, unix_now());
                    if let Some(text) = toast {
                        self.show_toast(text, ctx);
                    }
                }
                ReviewAction::CancelHeld => self.flow.release_review(active_id),
                ReviewAction::Discard(ids) => {
                    self.edit_notes(active_id, |notes| {
                        for id in &ids {
                            notes.delete(*id);
                        }
                    });
                }
                ReviewAction::ResolveAnswered(ids) => {
                    self.edit_notes(active_id, |notes| {
                        for id in &ids {
                            notes.set_resolved(*id, true);
                        }
                    });
                }
                ReviewAction::OpenFile(path) => {
                    self.with_active_view(|view| {
                        if side { view.open_file(&path) } else { view.select_file(&path) }
                    });
                }
            }
        }
    }

    fn edit_notes(&mut self, tab: u64, change: impl FnOnce(&mut tidewatch_core::notes::Notes)) {
        if let Some(view) = self.views.get_mut(&tab) {
            change(&mut view.notes);
        }
        self.save_notes(tab);
    }
}

fn redraw_after(actions: &[ReviewAction], ctx: &egui::Context) {
    if !actions.is_empty() {
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn only_a_review_action_asks_for_another_frame() {
        let ctx = egui::Context::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        redraw_after(&[], &ctx);
        assert_eq!(asked.load(Ordering::Relaxed), 0, "an open chat with nothing clicked");
        redraw_after(&[ReviewAction::CancelHeld], &ctx);
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }
}
