//! The `TIDEWATCH_DEV_*` hooks: start an agent, resume a run, press keys, drive the leftovers dialog and the panes.

use kelp_core::review::{Anchor, Comment, Side};
use kelp_ui::graph::Selection;

use super::Tidewatch;
use crate::commit_search::Focus;
use crate::dev_agent::{DevDraft, Mode as DevMode};
use crate::dev_panes::{self, DevOpen};
use crate::dev_session::LeftoverStep;
use crate::new_tab::Kind;
use crate::note_actions;
use crate::pane::{Body, FirstPrompt};
use crate::settings::Section;
use crate::{reader_glue, reader_view};

impl Tidewatch {
    /// Runs the `TIDEWATCH_DEV_AGENT` / `TIDEWATCH_DEV_DIALOG` switch once the providers are loaded.
    pub(super) fn run_dev_agent(&mut self, ctx: &egui::Context) {
        let Some(dev) = self.dev_agent.take() else { return };
        if dev.mode == DevMode::Settings {
            self.toggle_settings();
            if let Some(settings) = &mut self.settings {
                match dev.profile.as_deref() {
                    Some("trust") => settings.section = Section::Trust,
                    Some("accounts") => settings.section = Section::Accounts,
                    Some("general") => settings.section = Section::General,
                    Some("shortcuts") => settings.section = Section::Shortcuts,
                    Some("house") => settings.section = Section::HouseStyle,
                    Some("worktree") => settings.section = Section::WorktreeSetup,
                    Some("dirty") => settings.providers.touched(),
                    _ => {}
                }
            }
            return;
        }
        if dev.mode == DevMode::Palette {
            self.open_palette(dev.profile.as_deref().unwrap_or_default());
            return;
        }
        let mut state = self.draft_state(None);
        match dev.profile.as_deref() {
            None => {}
            Some("agent") => {
                state.choose(Kind::Agent);
            }
            Some(preselect) => state.jump(preselect, &self.catalog),
        }
        if let Some(level) = dev.level
            && !state.set_level(level, &self.catalog)
        {
            eprintln!("tidewatch: dev agent not started: {} is not open here", level.label());
            return;
        }
        if !dev.message.is_empty() {
            state.set_text(&dev.message);
        }
        state.open_picker = dev.open;
        if dev.change {
            state.open_details();
        }
        match dev.mode {
            DevMode::Settings | DevMode::Palette => {}
            DevMode::Dialog => {
                let request = state.start_request(&self.catalog, self.bases.facts(state.repo()));
                let tab = self.open_draft(ctx, state);
                if dev.start {
                    match request {
                        Ok(request) => self.dev_form_start = Some((tab, request)),
                        Err(reason) => eprintln!("tidewatch: dev form not started: {reason}"),
                    }
                }
            }
            DevMode::Start => match state.request(&self.catalog, self.bases.facts(state.repo())) {
                Ok(request) => {
                    self.open_tab(ctx, request);
                    if !dev.task.is_empty() {
                        self.dev_draft = Some(DevDraft { text: dev.task, start: dev.start });
                    }
                }
                Err(reason) => eprintln!("tidewatch: dev agent not started: {reason}"),
            },
        }
    }

    pub(super) fn drive_dev_form_start(&mut self, ctx: &egui::Context) {
        if self.dev_form_start.as_ref().is_some_and(|(tab, _)| self.views.contains_key(tab))
            && let Some((tab, request)) = self.dev_form_start.take()
        {
            self.start_draft(ctx, tab, request);
        }
    }

    /// `TIDEWATCH_DEV_SEE=rows,confirm`: a short chat with Tidewatch's own rows in the first agent
    /// tab, and a conflict message waiting for its first Send once that tab's watch exists. `turns`
    /// and `turns,live` seed agent turns instead, and `ready` one that edited a file just now.
    pub(super) fn drive_dev_see(&mut self) {
        let Some(what) = self.dev_reader.see().map(str::to_owned) else { return };
        let Some(id) = self.tabs.items().iter().find_map(|tab| {
            (tab.pane.agent.is_some() && matches!(tab.pane.body, Body::Shell(_))).then_some(tab.id)
        }) else {
            return;
        };
        let confirm = what.split(',').any(|part| part.trim() == "confirm");
        if confirm
            && !self
                .pr
                .dev_pending(id, &tidewatch_core::pr_status::Body::Conflict { base: "main".into() })
        {
            return;
        }
        if what.split(',').any(|part| part.trim() == "rows")
            && let Some(agent) = self.tabs.agent_mut(id)
        {
            crate::dev_see::seed(&mut agent.reader.rows, super::wall_ms() as i64);
            agent.reader.dev_found();
        }
        let has = |name: &str| what.split(',').any(|part| part.trim() == name);
        if has("turns")
            && let Some(agent) = self.tabs.agent_mut(id)
        {
            let entries = crate::dev_see::turns(super::wall_ms() as i64, has("live"));
            agent.reader.dev_add(entries);
        }
        if has("ready")
            && let Some(agent) = self.tabs.agent_mut(id)
        {
            agent.reader.dev_add(crate::dev_see::ready(super::wall_ms() as i64));
        }
        self.dev_reader.seen();
    }

    pub(super) fn drive_dev_draft(&mut self, ctx: &egui::Context, now: f64) {
        let Some(draft) = self.dev_draft.take() else { return };
        let waiting = self.tabs.items().iter().rev().find_map(|tab| {
            let agent = tab.pane.agent.as_ref()?;
            (agent.first_prompt == FirstPrompt::Awaiting && matches!(tab.pane.body, Body::Shell(_)))
                .then_some(tab.id)
        });
        let Some(id) = waiting else {
            self.dev_draft = Some(draft);
            return;
        };
        let Some(agent) = self.tabs.agent_mut(id) else {
            return;
        };
        draft.text.clone_into(&mut agent.reader.view.reply);
        if draft.start {
            agent.reader.view.reply.clear();
            let asked = vec![reader_view::Action::Reply(draft.text)];
            reader_glue::apply(asked, &mut self.tabs, id, &mut self.flow, ctx, now);
        }
    }

    pub(super) fn drive_dev_leftovers(&mut self, ctx: &egui::Context) {
        let Some(step) = self.dev_session.leftovers(self.leftovers.count() > 0) else { return };
        if !self.leftovers.is_open() {
            self.leftovers.open(ctx);
            self.dev_session.leftovers_opened();
        } else if step == LeftoverStep::Clean
            && self.leftovers.press_clean_up(ctx, self.paths.as_ref())
        {
            self.dev_session.leftovers_done();
        }
    }

    /// Applies the `TIDEWATCH_DEV_PICK` and `TIDEWATCH_DEV_NOTE` switches once the view can take
    /// them. Returns whether a note was added.
    pub(super) fn apply_dev_panes(&mut self, view_id: u64, now: i64) -> bool {
        let Some(view) = self.views.get_mut(&view_id) else { return false };
        if let Some(row) = self.dev_panes.pick_row
            && view.status_known()
            && let Some(loaded) = &view.loaded
        {
            self.dev_panes.pick_row = None;
            if row < loaded.history.len() {
                view.select(Selection::Commit(row));
            }
        }
        if let Some(text) = self.dev_panes.search.take_if(|_| view.loaded.is_some()) {
            view.search.query = text;
            view.search.edited(std::time::Instant::now());
            view.search.want_focus = Some(Focus::Caret);
            self.dev_panes.search_step = true;
        }
        if self.dev_panes.search_step && view.search.matches().is_some_and(|found| found > 0) {
            view.step_match(1);
            self.dev_panes.search_step = false;
        }
        let agents_wait = self.tabs.agent(view_id).is_none()
            && self.tabs.items().iter().any(|tab| tab.pane.agent.is_some());
        if !agents_wait && let Some(panel) = self.dev_panes.panel.take() {
            self.progress_ui.tab(view_id).chosen = Some(panel);
        }
        if !agents_wait && let Some(pane) = self.dev_panes.pane.take() {
            self.progress_ui.tab(view_id).pane = Some(pane);
        }
        if let Some(open) = self.dev_panes.open
            && view.status_known()
            && view.loaded.is_some()
            && !view.is_loading_source()
            && view.selection().is_some()
        {
            match open {
                DevOpen::Commit => view.expand(),
                DevOpen::File(n) => {
                    if let Some(path) = view.files.get(n).map(|file| file.path.clone()) {
                        view.expand();
                        view.open_file(&path);
                    }
                }
            }
            self.dev_panes.open = None;
        }
        if !self.dev_panes.notes.is_empty() && view.notes_ready {
            let author = view.loaded.as_ref().map_or("You", |loaded| loaded.author.as_str());
            let author = author.to_owned();
            for note in std::mem::take(&mut self.dev_panes.notes) {
                let commit = note.row.and_then(|row| {
                    let loaded = view.loaded.as_ref()?;
                    (row < loaded.history.len()).then(|| loaded.history.id(row).to_string())
                });
                let anchor = Anchor {
                    side: Side::New,
                    line_hint: note.line,
                    text: String::new(),
                    before: Vec::new(),
                    after: Vec::new(),
                    span: note.span,
                    block: vec![String::new(); note.span as usize],
                };
                let comment = Comment { author: author.clone(), time: now, body: note.text };
                view.notes.add(&note.path, commit, anchor, comment);
            }
            return true;
        }
        if let Some((first, last)) = self.dev_panes.composer
            && !view.is_loading_source()
            && let Some(open) = &mut view.open
        {
            open.body.open_composer(Side::New, first, last);
            self.dev_panes.composer = None;
        }
        let Some(text) = &self.dev_panes.note else { return false };
        if !view.notes_ready || view.is_loading_source() {
            return false;
        }
        let Some(open) = &view.open else { return false };
        let Some(action) =
            dev_panes::note_on_first_added_line(&open.diff, text, self.dev_panes.note_span, now)
        else {
            return false;
        };
        let (path, commit) =
            (open.diff.path.clone(), view.wanted_commit().map(|id| id.to_string()));
        self.dev_panes.note = None;
        note_actions::apply(&mut view.notes, &path, commit.as_deref(), vec![action])
    }

    pub(super) fn send_dev_keys(&mut self, now: f64) {
        let Some(keys) = self.dev_keys.as_ref().filter(|keys| now >= keys.after) else { return };
        let target =
            self.tabs.items_mut().iter_mut().rev().filter(|tab| tab.pane.agent.is_some()).find_map(
                |tab| match &mut tab.pane.body {
                    Body::Shell(term) => Some(term),
                    _ => None,
                },
            );
        if let Some(term) = target {
            term.send(&keys.bytes);
            self.dev_keys = None;
        }
    }

    pub(super) fn send_dev_paste(&mut self, ctx: &egui::Context, now: f64) {
        let Some(paste) = &self.dev_paste else { return };
        if now < paste.after {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(paste.after - now));
            return;
        }
        let text = paste.text.clone();
        self.dev_paste = None;
        ctx.input_mut(|input| input.events.push(egui::Event::Paste(text)));
        ctx.request_repaint();
    }

    pub(super) fn send_dev_copy(&mut self, ctx: &egui::Context, now: f64) {
        let Some(copy) = &self.dev_copy else { return };
        if now < copy.after {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(copy.after - now));
            return;
        }
        self.dev_copy = None;
        if let Body::Shell(term) = &self.tabs.active_pane_mut().body {
            term.select_all();
        }
        ctx.input_mut(|input| input.events.push(egui::Event::Copy));
        ctx.request_repaint();
    }

    pub(super) fn open_dev_terminal(&mut self, ctx: &egui::Context) {
        let Some(count) = self.dev_terminal else { return };
        if !self.restore.settled() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        self.dev_terminal = None;
        let group = self.tabs.active_group();
        self.toggle_terminal(group, ctx);
        for _ in 1..count {
            self.new_shell_tab(ctx);
        }
        ctx.request_repaint();
    }

    pub(super) fn take_dev_wheel(&mut self, ctx: &egui::Context, now: f64) -> Vec<egui::Event> {
        let Some(scroll) = &self.dev_scroll else { return Vec::new() };
        if now < scroll.after {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(scroll.after - now));
            return Vec::new();
        }
        let event = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, scroll.lines),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        };
        self.dev_scroll = None;
        ctx.request_repaint();
        vec![event]
    }
}
