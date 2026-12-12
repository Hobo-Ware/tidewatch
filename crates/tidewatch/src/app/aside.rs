//! The host of Just ask: the copy that answers a side question, and its answer in the tab that
//! asked. The agent is never typed to from here.

use std::collections::HashMap;

use tidewatch_core::accounts::config_var;
use tidewatch_core::aside::{self, Aside, Ask};
use tidewatch_core::clock::now_ms;
use tidewatch_core::limited::Cancel;
use tidewatch_core::paths::asides_file_beside;
use tidewatch_core::support;

use super::Tidewatch;
use crate::aside_model::{Asides, Click};

#[derive(Default)]
pub(super) struct Copies {
    jobs: crate::jobs::Jobs<Done>,
    running: HashMap<(u64, i64), Cancel>,
}

struct Done {
    tab: u64,
    at_ms: i64,
    question: String,
    result: Result<String, String>,
}

impl Copies {
    /// The tab closed: its copies stop.
    pub(super) fn forget(&mut self, tab: u64) {
        self.running.retain(|(of, _), cancel| {
            if *of == tab {
                cancel.cancel();
            }
            *of != tab
        });
    }
}

impl Tidewatch {
    fn asides_mut(&mut self, tab: u64) -> Option<&mut Asides> {
        self.tabs.agent_mut(tab).map(|agent| &mut agent.reader.view.asides)
    }

    /// Asks a copy of the tab's conversation. The question shows in the chat at once.
    pub(super) fn ask_aside(&mut self, tab: u64, question: &str, ctx: &egui::Context) {
        let Some(asides) = self.asides_mut(tab) else { return };
        let at_ms = asides.ask(question, now_ms());
        let ask = match self.aside_command(tab, question) {
            Ok(ask) => ask,
            Err(why) => {
                if let Some(asides) = self.asides_mut(tab) {
                    asides.settle(at_ms, question, Err(why.to_owned()));
                }
                return;
            }
        };
        let file = self
            .tabs
            .agent(tab)
            .and_then(|agent| agent.run.notes_file.as_deref().map(asides_file_beside));
        let cancel = Cancel::new();
        self.copies.running.insert((tab, at_ms), cancel.clone());
        self.copies.jobs.spawn(ctx, move || {
            let result = aside::run(&ask, cancel);
            let question = ask.question;
            if let (Ok(answer), Some(file)) = (&result, &file) {
                let kept = Aside { at_ms, question: question.clone(), answer: answer.clone() };
                if let Err(e) = aside::append(file, &kept) {
                    eprintln!("tidewatch: cannot save the answer: {e}");
                }
            }
            Done { tab, at_ms, question, result }
        });
        ctx.request_repaint();
    }

    fn aside_command(&self, tab: u64, question: &str) -> Result<Ask, &'static str> {
        let saved = self.saved_agent(tab).ok_or("This tab has no conversation to ask")?;
        let agent = self.catalog.agent(&saved.agent).ok_or("Agents are still loading")?;
        if !support::of_agent(agent).just_ask.yes() {
            return Err("Just ask works with Claude Code only");
        }
        let session_id = saved.session_id.ok_or("This tab has no conversation to ask")?;
        let account = match saved.account.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => {
                let paths = self.paths.as_ref().ok_or("Agents are still loading")?;
                config_var("claude").map(|var| (var, paths.account_dir(id)))
            }
            None => None,
        };
        Ok(Ask {
            bin: agent.bin.clone(),
            dir: saved.dir,
            session_id,
            model: saved.model,
            account,
            question: question.trim().to_owned(),
            path_var: self.catalog.path.clone(),
        })
    }

    pub(super) fn click_aside(&mut self, tab: u64, click: &Click, ctx: &egui::Context) {
        match *click {
            Click::Fold(at_ms) => {
                if let Some(asides) = self.asides_mut(tab) {
                    asides.toggle(at_ms);
                }
            }
            Click::Cancel(at_ms) => {
                if let Some(cancel) = self.copies.running.remove(&(tab, at_ms)) {
                    cancel.cancel();
                }
                if let Some(asides) = self.asides_mut(tab) {
                    asides.remove(at_ms);
                }
            }
            Click::Again(at_ms) => {
                let question = self.asides_mut(tab).and_then(|asides| asides.remove(at_ms));
                if let Some(question) = question {
                    self.ask_aside(tab, &question, ctx);
                }
            }
        }
        ctx.request_repaint();
    }

    /// Puts finished answers in their tabs, and reads a tab's saved answers the first time it is in
    /// front.
    pub(super) fn drive_asides(&mut self) {
        for done in self.copies.jobs.drain() {
            if self.copies.running.remove(&(done.tab, done.at_ms)).is_none() {
                continue;
            }
            if let Some(asides) = self.asides_mut(done.tab) {
                asides.settle(done.at_ms, &done.question, done.result);
            }
        }
        let Some(agent) = self.tabs.active_pane_mut().agent.as_mut() else { return };
        if agent.reader.view.asides.needs_load()
            && let Some(notes) = agent.run.notes_file.as_deref()
        {
            let saved = aside::load(&asides_file_beside(notes));
            agent.reader.view.asides.load(saved);
        }
    }
}
