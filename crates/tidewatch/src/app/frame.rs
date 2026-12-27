//! One frame in steps: finished jobs, background work, shortcuts, and what the drawn frame asked for.

use egui::{Key, Modifiers};
use stdusk_core::pane::SplitDir;

use tidewatch_core::ui_zoom::Direction;

use super::Tidewatch;
use super::repos::RepoCommand;
use crate::commands::{self, Card, Command, Dialog, Focus, Gate};
use crate::progress_view;
use crate::settings_view;
use crate::tab_view::TabView;
use crate::tabs::{Action, Step};
use crate::updates::Wish;
use crate::{reader_glue, reader_view};

pub(super) struct KeyRoute {
    pub(super) modal_open: bool,
    pub(super) typing_in_a_panel: bool,
}

pub(super) struct FrameIntent {
    pub(super) active_id: u64,
    pub(super) keys: KeyRoute,
    pub(super) actions: Vec<Action>,
    pub(super) repo_command: Option<RepoCommand>,
    pub(super) open_dir: Option<std::path::PathBuf>,
    pub(super) terminal: Option<usize>,
    pub(super) new_shell: bool,
    pub(super) toggle_overview: bool,
    pub(super) toggle_settings: bool,
    pub(super) settings_action: Option<settings_view::Action>,
}

/// Gives the keyboard back to the field a palette, a dialog or Settings took it from. A field that
/// had none, so the terminal had the keys, gets none.
#[derive(Clone, Copy, Debug)]
pub(super) enum KeyboardReturn {
    Uncovered(Option<egui::Id>),
    Covered { held: Option<egui::Id>, theirs: Option<egui::Id> },
    Uncovering { held: Option<egui::Id>, theirs: Option<egui::Id> },
}

impl Default for KeyboardReturn {
    fn default() -> Self {
        Self::Uncovered(None)
    }
}

impl KeyboardReturn {
    /// egui lets nothing under a closed modal take focus until a frame later, hence two steps.
    pub(super) fn end_frame(&mut self, ctx: &egui::Context, covered: bool) {
        let focused = ctx.memory(egui::Memory::focused);
        *self = match (*self, covered) {
            (Self::Uncovered(_), false) => Self::Uncovered(focused),
            (
                Self::Uncovered(held) | Self::Covered { held, .. } | Self::Uncovering { held, .. },
                true,
            ) => Self::Covered { held, theirs: focused },
            (Self::Covered { held, theirs }, false) => {
                ctx.request_repaint();
                Self::Uncovering { held, theirs }
            }
            (Self::Uncovering { held, theirs }, false) => {
                match held.filter(|_| focused.is_none() || focused == theirs) {
                    Some(held) => {
                        let held = reader_view::heir_of(ctx, held);
                        ctx.memory_mut(|memory| memory.request_focus(held));
                        ctx.request_repaint();
                        Self::Uncovered(Some(held))
                    }
                    None => Self::Uncovered(focused),
                }
            }
        };
    }
}

/// The dialogs that can be over the tabs.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default)]
struct Over {
    close_choice: bool,
    trust: bool,
    leftovers: bool,
    open_link: bool,
    new_task: bool,
    paste_check: bool,
    flow: bool,
    service: bool,
    new_agent: bool,
    update_fix: bool,
}

impl Over {
    fn dialog(self) -> Dialog {
        let other = [
            self.trust,
            self.leftovers,
            self.open_link,
            self.new_task,
            self.paste_check,
            self.flow,
            self.service,
            self.new_agent,
            self.update_fix,
        ];
        if self.close_choice {
            Dialog::TabChoice
        } else if other.contains(&true) {
            Dialog::Other
        } else {
            Dialog::None
        }
    }
}

impl Tidewatch {
    pub(super) fn drain_events_and_jobs(&mut self, ctx: &egui::Context) {
        for done in self.jobs.drain() {
            self.apply_done(done, ctx);
        }
        for done in self.pane_jobs.drain() {
            self.apply_pane_done(done, ctx);
        }
        self.folders.drain();
        for done in self.agent_jobs.drain() {
            self.apply_agent_done(done, ctx);
        }
        for workspace in self.workspace_jobs.drain() {
            self.adopt_workspace(workspace, ctx);
        }
        self.terminal_font.drain(ctx);
        self.me.tick(ctx);
        self.drain_picked(ctx);
        self.drain_link_jobs(ctx);
        self.drain_task_jobs(ctx);
        for tab in self.task_undo.drain() {
            self.folders.refresh(tab);
        }
        self.bases.drain();
        for event in self.shell.tick(ctx, self.amphetamine.prompt_open()) {
            self.shell_event(&event, ctx);
        }
        self.updates.tick();
        if self.updates.take_restart() {
            self.restart_to_update(ctx);
        }
        match self.updates.take_wish() {
            Some(Wish::OpenSettings) => self.open_updates_settings(),
            Some(Wish::Quit) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Some(Wish::Toast(text)) => self.show_toast(text, ctx),
            None => {}
        }
        let worktrees = self.tabs.items().iter().filter_map(|tab| tab.pane.worktree.as_ref());
        self.leftovers.spare(worktrees.map(|worktree| worktree.path.as_path()));
        let toasts = [self.trust.drain(ctx), self.leftovers.tick()];
        for text in toasts.into_iter().flatten() {
            self.show_toast(text, ctx);
        }
    }

    pub(super) fn drive_background_work(&mut self, ctx: &egui::Context, now: f64) {
        let reduce = self.reduce_motion.asked(now, crate::macos::reduce_motion);
        crate::light::set_motion(ctx, !reduce);
        crate::emoji_motion::set_allowed(ctx, self.chat_prefs.animate_emoji && !reduce);
        self.dev_reader.press_toggle(ctx, now);
        self.dev_reader.press_digit(ctx, now);
        if let Some(command) = self.dev_panes.press(ctx, now) {
            self.run_command(command, ctx);
        }
        reader_glue::start(&mut self.tabs, ctx, &self.dev_reader);
        reader_glue::drain(&mut self.tabs, &mut self.flow, ctx, now);
        if self.away.is_away() && reader_glue::answer_all_while_away(&mut self.tabs, now) {
            ctx.request_repaint();
        }
        self.drive_services(ctx);
        self.drive_workflow(ctx);
        self.drive_house_style(ctx, now);
        self.drive_agents(ctx, now);
        self.drive_flow(ctx, now);
        self.drive_github_events(ctx, now);
        self.drive_pr(ctx, now);
        self.drive_away(ctx, now);
        self.drive_progress(ctx);
        self.announce_changes(ctx, now);
        self.drive_group_merge(ctx);
        self.drive_terminals();
        self.drive_avatar_choice(ctx);
        self.drive_jobs(ctx);
        self.drive_links(ctx);
        self.drive_subagents(ctx);
        self.drive_preview(ctx, now);
        self.drive_panel();
        self.drive_keep_awake(ctx, now);
        self.drive_budget(ctx);
        self.drive_autofetch(ctx);
        self.drive_amphetamine(ctx, now);
        self.drive_checklist(ctx, now);
        self.drive_settings_sync(ctx, now);
        self.drive_dev_draft(ctx, now);
        self.drive_dev_see();
        self.drive_dev_fold();
        self.drive_dev_left();
        self.drive_dev_peek(ctx);
        self.drive_dev_beside(ctx);
        self.drop_gone_chats();
        self.drive_dev_form_start(ctx);
        self.drive_restore(ctx, now, None);
        self.drive_restarts(ctx, now);
        self.drive_asides();
        self.drive_closed(ctx);
        self.drive_repo_close(ctx);
        self.drive_dev_leftovers(ctx);
        self.drive_dev_link(ctx);
        self.drive_views(ctx);
    }

    pub(super) fn read_shortcuts(&mut self, ctx: &egui::Context) -> FrameIntent {
        let typing_in_a_panel = ctx.text_edit_focused();
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let gate = self.key_gate(active_id, typing_in_a_panel);
        self.peek_keys(ctx, gate.modal_open());
        self.clear_search_on_escape(ctx, active_id);
        if gate.focus == Focus::Terminal && !gate.modal_open() && !self.overview {
            crate::screen_kit::esc_left_a_widget(ctx, false);
        }
        let mut actions = Vec::new();
        let mut toggle_overview = false;
        let (mut terminal, mut new_shell) = (None, false);
        for command in commands::pressed(ctx, gate) {
            if !gate.allows(command) {
                continue;
            }
            if self.status_log {
                eprintln!("tidewatch: command {} at {}", command.id(), super::wall_ms());
            }
            match command {
                Command::Overview => toggle_overview = true,
                Command::NewShell => new_shell = true,
                Command::Terminal => terminal = Some(self.tabs.active_group()),
                Command::NewTab
                | Command::CloseTab
                | Command::SelectTab(_)
                | Command::MoveTabLeft
                | Command::MoveTabRight
                | Command::NextRepo
                | Command::PrevRepo => actions.extend(command.action()),
                _ => self.run_command(command, ctx),
            }
        }
        if gate.escape_leaves_overview()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            toggle_overview = true;
        }
        FrameIntent {
            active_id,
            keys: KeyRoute { modal_open: gate.modal_open(), typing_in_a_panel },
            actions,
            repo_command: None,
            open_dir: None,
            terminal,
            new_shell,
            toggle_overview,
            toggle_settings: false,
            settings_action: None,
        }
    }

    /// Esc in the commit search field empties it. egui has already taken the keyboard from the
    /// field by now, so the field's own state from the last frame says it was the one typed in.
    fn clear_search_on_escape(&mut self, ctx: &egui::Context, active_id: u64) {
        let Some(view) = self.views.get_mut(&active_id) else { return };
        if view.search.was_focused(ctx.cumulative_frame_nr())
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            view.search.clear();
            ctx.memory_mut(|memory| memory.surrender_focus(crate::search_bar::field_id(active_id)));
        }
    }

    fn find_commit(&mut self, ctx: &egui::Context) {
        if !self.panes_showing() {
            return;
        }
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let Some(view) = self.views.get_mut(&active_id) else { return };
        view.back_to_terminal();
        view.search.want_focus = Some(crate::commit_search::Focus::SelectAll);
        self.progress_ui.tab(active_id).chosen = Some(progress_view::Side::History);
        ctx.request_repaint();
    }

    pub(super) fn key_gate(&self, active_id: u64, typing: bool) -> Gate {
        let over = Over {
            close_choice: self.closing.is_some(),
            trust: self.trust.dialog_open(),
            leftovers: self.leftovers.is_open(),
            open_link: self.open_link.is_some(),
            new_task: self.new_task.is_some(),
            paste_check: !self.pending_pastes.is_empty(),
            flow: self.flow.modal_open(),
            service: self.services_ui.dialog_open(),
            new_agent: self.starting.is_open(),
            update_fix: self.updates.dialog_open(),
        };
        Gate {
            dialog: over.dialog(),
            settings: self.settings.is_some(),
            overview: self.overview,
            palette: self.palette.is_some() || self.broadcast.is_some(),
            focus: if typing {
                Focus::TextField
            } else if self.file_view_showing(active_id) {
                Focus::FileView
            } else {
                Focus::Terminal
            },
            shells: self.terminal_showing(),
            card: if self.panes_showing()
                && self.progress_ui.shown(active_id) == Some(progress_view::Side::History)
            {
                Card::History
            } else {
                Card::Other
            },
        }
    }

    pub(super) fn run_command(&mut self, command: Command, ctx: &egui::Context) {
        match command {
            Command::NewTab
            | Command::CloseTab
            | Command::SelectTab(_)
            | Command::MoveTabLeft
            | Command::MoveTabRight
            | Command::NextRepo
            | Command::PrevRepo => {
                if let Some(action) = command.action() {
                    self.dispatch(action, ctx);
                }
            }
            Command::Terminal => self.toggle_terminal(self.tabs.active_group(), ctx),
            Command::NewShell => self.new_shell_tab(ctx),
            Command::NextNeeds => self.next_needs(ctx),
            Command::NextShell => self.step_shell(Step::Right),
            Command::PrevShell => self.step_shell(Step::Left),
            Command::SplitRight => self.split_main(SplitDir::Row, ctx),
            Command::SplitDown => self.split_main(SplitDir::Column, ctx),
            Command::FocusPane(dir) => self.focus_main_pane(dir),
            Command::Overview => {
                self.close_settings();
                self.toggle_overview();
            }
            Command::Focus => self.toggle_focus(ctx),
            Command::FoldPanel => self.toggle_panel_fold(ctx),
            Command::ZoomIn => self.step_zoom(Direction::Bigger, ctx),
            Command::ZoomOut => self.step_zoom(Direction::Smaller, ctx),
            Command::ZoomReset => self.step_zoom(Direction::Reset, ctx),
            Command::Reader => self.toggle_reader(ctx),
            Command::FileView => self.toggle_file_view(ctx),
            Command::BackToTerminal => self.with_active_view(TabView::back_to_terminal),
            Command::PrevFile => self.with_active_view(|view| view.step_file(-1)),
            Command::NextFile => self.with_active_view(|view| view.step_file(1)),
            Command::PrevCommit => self.with_active_view(|view| view.step_commit(-1)),
            Command::NextCommit => self.with_active_view(|view| view.step_commit(1)),
            Command::FindCommit => self.find_commit(ctx),
            Command::Settings => self.toggle_settings(),
            Command::Shortcuts => self.toggle_shortcuts_settings(),
            Command::OpenRepo => self.run_repo_command(RepoCommand::Open, ctx),
            Command::Palette => self.toggle_palette(),
            Command::Amphetamine => self.run_amphetamine(ctx),
            Command::Away => self.flip_away(ctx),
            Command::RestartAgent => self.restart_active_agent(ctx),
            Command::Confirm => {}
        }
    }

    pub(super) fn apply_frame_intent(&mut self, ctx: &egui::Context, intent: FrameIntent) {
        for action in intent.actions {
            self.dispatch(action, ctx);
        }
        if let Some(group) = intent.terminal {
            self.toggle_terminal(group, ctx);
        }
        if intent.new_shell {
            self.new_shell_tab(ctx);
        }
        if let Some(command) = intent.repo_command {
            self.run_repo_command(command, ctx);
        }
        if let Some(dir) = intent.open_dir {
            self.open_workspace(dir, ctx);
        }
        if intent.toggle_overview {
            self.close_settings();
            self.toggle_overview();
        }
        self.apply_settings_action(intent.settings_action, ctx);
        if intent.toggle_settings {
            self.toggle_settings();
        }
    }

    pub(super) fn finish_frame(&mut self, ctx: &egui::Context, now: f64) {
        crate::screen_kit::remember_focus(ctx);
        let active_id = self.tabs.items()[self.tabs.active()].id;
        let covered = self.key_gate(active_id, false).modal_open();
        self.keyboard_return.end_frame(ctx, covered);
        self.subagent_chat.end_frame();
        self.dev_session.tick(ctx, &mut self.tabs, now);
        if self.dev_session.restart_due(now) {
            self.restart_to_update(ctx);
        }
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        self.watch_for_leaving(focused);
        if self.last_used.gained_focus(focused) && self.welcome.is_none() {
            self.last_used.record(&super::workspaces::remembered(&self.workspaces, &self.tabs));
        }
        self.saver.tick(
            self.restore.settled() && !self.restarts.any_swapping(),
            super::workspaces::window_views(
                &self.workspaces,
                (self.focus, &self.today_folds),
                &self.tabs,
                &self.main_splits,
            ),
            &self.tabs,
        );
        if let Some(shot) = &mut self.screenshot {
            shot.tick(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composer::{self, Draft, Spec};
    use crate::palette::Palette;
    use crate::palette_view;

    struct Screen {
        ctx: egui::Context,
        back: KeyboardReturn,
        reply: String,
        palette: Option<Palette>,
    }

    impl Screen {
        fn frame(&mut self, events: Vec<egui::Event>, focus_reply: bool) {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(900.0, 600.0),
                )),
                focused: true,
                events,
                ..egui::RawInput::default()
            };
            let ctx = self.ctx.clone();
            let _ = ctx.run_ui(raw, |ui| {
                let mut wants = focus_reply;
                let draft = Draft { text: &mut self.reply, focus: &mut wants, recall: None };
                let spec = Spec {
                    id: egui::Id::new("reply-box"),
                    hint: "Reply",
                    enabled: true,
                    commands: &[],
                    ghost: None,
                    mode: composer::Mode::Reply,
                    stop: false,
                    up: None,
                    account: None,
                    files: None,
                };
                composer::show(ui, draft, &spec);
                let Some(mut open) = self.palette.take() else { return };
                if palette_view::show(ui.ctx(), &mut open, &[], &[]).is_none() {
                    self.palette = Some(open);
                }
            });
            self.back.end_frame(&ctx, self.palette.is_some());
        }

        fn key(&mut self, key: Key) {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event], false);
        }

        fn palette_then_escape_then_type(&mut self) {
            self.palette = Some(Palette::open(""));
            self.frame(Vec::new(), false);
            self.frame(Vec::new(), false);
            self.key(Key::Escape);
            assert!(self.palette.is_none(), "Esc closes the palette");
            for _ in 0..3 {
                self.frame(Vec::new(), false);
            }
            self.frame(vec![egui::Event::Text("x".to_owned())], false);
        }
    }

    fn screen() -> Screen {
        let ctx = crate::fonts::test_context();
        let mut screen =
            Screen { ctx, back: KeyboardReturn::default(), reply: String::new(), palette: None };
        screen.frame(Vec::new(), false);
        screen
    }

    #[test]
    fn the_reply_box_has_the_keyboard_again_after_the_palette_closes() {
        let mut screen = screen();
        screen.frame(Vec::new(), true);
        screen.frame(Vec::new(), false);
        screen.palette_then_escape_then_type();
        assert_eq!(screen.reply, "x");
    }

    #[test]
    fn closing_the_palette_takes_no_keys_from_a_terminal_in_use() {
        let mut screen = screen();
        screen.palette_then_escape_then_type();
        assert_eq!(screen.reply, "");
        assert_eq!(screen.ctx.memory(egui::Memory::focused), None);
    }

    #[test]
    fn the_update_fix_confirm_keeps_the_keys_from_the_tabs_behind_it() {
        let gate = |over: Over| Gate { dialog: over.dialog(), ..Gate::default() };
        let confirm = gate(Over { update_fix: true, ..Over::default() });
        assert!(confirm.modal_open());
        assert!(!confirm.allows(Command::CloseTab));
        assert!(gate(Over::default()).allows(Command::CloseTab));
    }
}
