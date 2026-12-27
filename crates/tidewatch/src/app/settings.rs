//! Settings: the page, saving profiles, window preferences and shell events.

use std::time::Instant;

use stdusk_core::config::TerminalConfig;
use tidewatch_core::house_style;
use tidewatch_core::prefs::{KeepAwakePrefs, NewTabPrefs, Prefs, TabsPrefs, WindowPrefs};
use tidewatch_core::setup_recipe::{Recipe, Store};
use tidewatch_core::ui_zoom::{self, Direction};

use super::{Tidewatch, wall_ms};
use crate::agent_jobs;
use crate::autofetch_glue;
use crate::font_view;
use crate::general_view::{BudgetState, General};
use crate::login_item;
use crate::macos;
use crate::new_tab_prefs_view::AgentOption;
use crate::prefs_save::update_in_background;
use crate::providers_view::Probes;
use crate::repo::Workspace;
use crate::settings::{Section, Settings};
use crate::settings_view::{self, Files, Host};
use crate::setup_editor::{Editor, RepoEntry};
use crate::shell::{self, Event};
use crate::sync_glue::wall_secs;
use crate::sync_view;
use crate::updates;
use crate::window_settings;
use crate::window_view;

/// The pulled preferences that live outside the app's own fields.
fn apply_pulled_live(
    ctx: &egui::Context,
    prefs: &Prefs,
    terminal: &mut TerminalConfig,
    autofetch: &mut autofetch_glue::Host,
) {
    ctx.set_zoom_factor(ui_zoom::render_factor(prefs.window.ui_zoom));
    terminal.copy_on_select = prefs.terminal.copy_on_select;
    autofetch.set_prefs(prefs.git, Instant::now());
}

impl Tidewatch {
    /// Leaves the Settings screen. Every way out goes through here, so unsaved edits are kept.
    pub(super) fn close_settings(&mut self) {
        self.parked_providers.close(&mut self.settings);
    }

    pub(super) fn toggle_settings(&mut self) {
        if self.settings.is_some() {
            self.close_settings();
            return;
        }
        if let Some(providers) = self.catalog.defaults() {
            let mut settings =
                Settings::new(providers, &self.catalog.agent_names(), self.shell.prefs());
            let repos = self
                .workspaces
                .iter()
                .filter_map(|workspace| match workspace {
                    Workspace::Repo(repo) => {
                        Some(RepoEntry { name: repo.label.clone(), dir: repo.root.clone() })
                    }
                    Workspace::Other { .. } => None,
                })
                .collect();
            settings.setup = Editor::new(repos, self.paths.clone(), self.workspace().dir());
            settings.sync = sync_view::Editor::new(self.settings_sync.repo());
            self.parked_providers.reopen(&mut settings, providers);
            self.settings = Some(settings);
        }
    }

    pub(super) fn open_updates_settings(&mut self) {
        if self.settings.is_none() {
            self.toggle_settings();
        }
        if let Some(settings) = &mut self.settings {
            settings.section = Section::General;
        }
    }

    pub(super) fn toggle_shortcuts_settings(&mut self) {
        if self.settings.as_ref().is_some_and(|settings| settings.section == Section::Shortcuts) {
            self.close_settings();
            return;
        }
        if self.settings.is_none() {
            self.toggle_settings();
        }
        if let Some(settings) = &mut self.settings {
            settings.section = Section::Shortcuts;
        }
    }

    /// What another launch, the hotkey or the menu-bar item asked of the app itself.
    pub(super) fn shell_event(&mut self, event: &Event, ctx: &egui::Context) {
        if self.status_log {
            eprintln!("tidewatch: shell {} at {}", shell::describe(event), wall_ms());
        }
        match event {
            Event::Overview => {
                self.overview = true;
                self.close_settings();
            }
            Event::Settings if self.settings.is_none() => self.toggle_settings(),
            Event::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Event::Opened(path) => self.open_workspace(path.clone(), ctx),
            Event::Settings | Event::Toggled => {}
        }
    }

    pub(super) fn step_zoom(&mut self, direction: Direction, ctx: &egui::Context) {
        let zoom = ui_zoom::step(self.shell.prefs().ui_zoom, direction);
        let prefs = WindowPrefs { ui_zoom: zoom, ..self.shell.prefs().clone() };
        if let Some(settings) = &mut self.settings {
            settings.window.set_ui_zoom(zoom);
        }
        self.set_window_prefs(prefs, ctx);
        self.show_toast(format!("Interface size {}", ui_zoom::label(zoom)), ctx);
    }

    fn set_window_prefs(&mut self, prefs: WindowPrefs, ctx: &egui::Context) {
        ctx.set_zoom_factor(ui_zoom::render_factor(prefs.ui_zoom));
        if let Some(paths) = &self.paths {
            shell::save(paths.clone(), prefs.clone());
        }
        self.shell.apply_prefs(ctx, prefs);
    }

    pub(super) fn drive_settings_sync(&mut self, ctx: &egui::Context, now: f64) {
        if self.settings_sync.drive(ctx, now) {
            self.reload_synced_settings(ctx);
        }
    }

    fn reload_synced_settings(&mut self, ctx: &egui::Context) {
        let Some(paths) = self.paths.clone() else { return };
        self.apply_pulled_prefs(Prefs::load(&paths), ctx);
        agent_jobs::reload(&self.agent_jobs, ctx, paths, self.catalog.path.clone());
    }

    fn apply_pulled_prefs(&mut self, prefs: Prefs, ctx: &egui::Context) {
        apply_pulled_live(ctx, &prefs, &mut self.terminal_config, &mut self.autofetch);
        if let Some(settings) = &mut self.settings {
            settings.window = window_settings::Editor::new(&prefs.window);
        }
        self.shell.apply_prefs(ctx, prefs.window);
        self.restore.reload(prefs.restore_session, prefs.resume_agents);
        self.updates.reload(prefs.updates);
        self.new_tab_prefs = prefs.new_tab;
        self.close_enter = prefs.tabs.close_enter;
        self.chat_prefs = prefs.chat;
        self.keep_awake.set_enabled(prefs.keep_awake.enabled);
        self.budget.set_enabled(prefs.budget.save_mode);
        self.pr.set_default(prefs.github);
        self.terminal_prefs = prefs.terminal.clone();
        self.terminal_font.choose(ctx, None, prefs.terminal.font);
        ctx.request_repaint();
    }

    fn save_settings(&mut self, ctx: &egui::Context) {
        let (Some(settings), Some(paths)) = (&mut self.settings, &self.paths) else { return };
        match settings.section {
            Section::Providers => match settings.providers.build() {
                Ok(providers) => {
                    settings.providers.saving = true;
                    agent_jobs::save(&self.agent_jobs, ctx, paths.clone(), providers);
                }
                Err(message) => settings.providers.error = Some(message),
            },
            Section::Trust
            | Section::Accounts
            | Section::General
            | Section::Shortcuts
            | Section::HouseStyle
            | Section::WorktreeSetup => {}
        }
    }

    fn settings_owns_escape(&self) -> bool {
        !self.trust.dialog_open()
            && !self.leftovers.is_open()
            && !self.updates.dialog_open()
            && !self.flow.modal_open()
            && self.palette.is_none()
            && self.broadcast.is_none()
            && self.closing.is_none()
    }

    fn set_tabs_prefs(&mut self, prefs: TabsPrefs) {
        self.close_enter = prefs.close_enter;
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.tabs = prefs);
        }
    }

    fn set_animate_emoji(&mut self, enabled: bool) {
        self.chat_prefs.animate_emoji = enabled;
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.chat.animate_emoji = enabled);
        }
    }

    fn set_copy_on_select(&mut self, enabled: bool) {
        self.terminal_prefs.copy_on_select = enabled;
        self.terminal_config.copy_on_select = enabled;
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.terminal.copy_on_select = enabled);
        }
    }

    fn set_keep_awake(&mut self, enabled: bool) {
        self.keep_awake.set_enabled(enabled);
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.keep_awake.enabled = enabled);
        }
    }

    fn set_save_mode(&mut self, enabled: bool) {
        self.budget.set_enabled(enabled);
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.budget.save_mode = enabled);
        }
    }

    fn set_new_tab_prefs(&mut self, prefs: NewTabPrefs) {
        self.new_tab_prefs = prefs.clone();
        if let Some(paths) = self.paths.clone() {
            update_in_background(paths, move |p| p.new_tab = prefs);
        }
    }

    pub(super) fn show_settings_page(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
    ) -> Option<settings_view::Action> {
        let esc_closes = self.settings_owns_escape();
        let default_branch =
            self.bases.facts(self.workspace().dir()).and_then(|facts| facts.remote_default.clone());
        let checklist = self.checklist.of(self.workspace().dir()).cloned();
        let workflow = self.workflow_view();
        let account_facts = self.account_facts(ui.ctx());
        let settings = self.settings.as_mut()?;
        let files = self.paths.as_ref().map_or_default(|p| Files {
            providers: p.profiles_file().display().to_string(),
            trust: p.trust_file().display().to_string(),
            general: p.prefs_file().display().to_string(),
            house_style: p.house_style_file().display().to_string(),
            worktree_setup: p.worktree_setup_file().display().to_string(),
        });
        let general = General {
            restore: self.restore.restore_enabled(),
            resume: self.restore.resume_agents(),
            skipped_by_flag: self.restore.skipped_by_flag(),
            login_offered: crate::macos::LOGIN_ITEM_OFFERED,
            window: window_view::View {
                status: self.shell.hotkey_status(),
                menu_bar_available: self.shell.tray_supported(),
            },
            github: self.pr.default_prefs(),
            new_tab: self.new_tab_prefs.clone(),
            tabs: TabsPrefs { close_enter: self.close_enter },
            git: self.autofetch.prefs(),
            chat: self.chat_prefs,
            keep_awake: KeepAwakePrefs {
                enabled: self.keep_awake.enabled(),
                away: self.away.is_away(),
            },
            budget: BudgetState {
                save_mode: self.budget.enabled(),
                limits_known: self.budget.limits().is_some(),
            },
            touch_id: self.amphetamine.touch_id(),
            default_branch,
            agents: self
                .catalog
                .launchable()
                .into_iter()
                .map(|agent| AgentOption { id: agent.id.clone(), name: agent.name.clone() })
                .collect(),
            terminal: font_view::View {
                choice: self.terminal_font.choice().clone(),
                status: self.terminal_font.status(),
                families: crate::terminal_font::families(),
                copy_on_select: self.terminal_prefs.copy_on_select,
            },
            sync: self.settings_sync.view(wall_secs()),
            checklist,
            workflow,
            on_time: self.panel.on_time(wall_ms() as i64),
        };
        let probes: Probes = self
            .catalog
            .agent_names()
            .into_iter()
            .map(|(id, _)| {
                let availability = self.catalog.availability(&id);
                (id, availability)
            })
            .collect();
        let trust = self.trust.page();
        let host = Host {
            files: &files,
            trust: &trust,
            general: &general,
            probes: &probes,
            dead_lines: self.house_style_scan.lines(),
            accounts: &account_facts,
            read_login: crate::macos::login_item_status,
            esc_closes,
        };
        settings_view::show(ui, area, settings, &host, &mut self.updates)
    }

    fn apply_login_click(&mut self, click: login_item::Click, ctx: &egui::Context) {
        match click {
            login_item::Click::Set(on) => {
                if let Err(why) = macos::set_login_item(on) {
                    self.show_toast(format!("Open at login failed: {why}"), ctx);
                }
            }
            login_item::Click::Approve => macos::open_login_items_settings(),
        }
        if let Some(settings) = &mut self.settings {
            settings.login.read_again();
        }
    }

    fn save_worktree_setup(&mut self, repo: std::path::PathBuf, recipe: Recipe) {
        let Some(paths) = self.paths.clone() else { return };
        std::thread::spawn(move || {
            if let Err(e) = Store::update(&paths, |store| store.set(&repo, &recipe)) {
                eprintln!("tidewatch: cannot save worktree-setup.toml: {e}");
            }
        });
    }

    fn open_house_style(&mut self, ctx: &egui::Context) {
        let Some(paths) = &self.paths else { return };
        match house_style::ensure(paths) {
            Ok(file) => open_in_editor(file),
            Err(e) => self.show_toast(format!("Could not create the house style: {e}"), ctx),
        }
    }

    pub(super) fn drive_house_style(&mut self, ctx: &egui::Context, now: f64) {
        let shown =
            self.settings.as_ref().is_some_and(|settings| settings.section == Section::HouseStyle);
        if let Some(outcome) = self.house_style_scan.tick(self.paths.as_ref(), shown, now, ctx) {
            self.show_toast(outcome.toast(), ctx);
        }
    }

    fn remove_house_style_line(&mut self, number: usize, text: String, ctx: &egui::Context) {
        let Some(paths) = &self.paths else { return };
        self.house_style_scan.remove(paths, number, text, ctx);
    }

    fn reset_house_style(&mut self, ctx: &egui::Context) {
        let Some(paths) = &self.paths else { return };
        let text = match house_style::reset(paths) {
            Ok(_) => "House style reset to the default".to_owned(),
            Err(e) => format!("Could not reset the house style: {e}"),
        };
        self.show_toast(text, ctx);
    }

    pub(super) fn apply_settings_action(
        &mut self,
        action: Option<settings_view::Action>,
        ctx: &egui::Context,
    ) {
        match action {
            Some(settings_view::Action::Close) => self.close_settings(),
            Some(settings_view::Action::Save) => self.save_settings(ctx),
            Some(settings_view::Action::Trust(event)) => self.trust.send(event, ctx),
            Some(settings_view::Action::Restore(on)) => {
                if let Some(paths) = &self.paths {
                    self.restore.set_restore_enabled(paths, on);
                }
            }
            Some(settings_view::Action::ResumeAgents(mode)) => {
                if let Some(paths) = &self.paths {
                    self.restore.set_resume_agents(paths, mode);
                }
            }
            Some(settings_view::Action::Window(prefs)) => self.set_window_prefs(prefs, ctx),
            Some(settings_view::Action::Updates(prefs)) => {
                if let Some(paths) = &self.paths {
                    updates::save(paths.clone(), prefs);
                }
            }
            Some(settings_view::Action::NewTab(prefs)) => self.set_new_tab_prefs(prefs),
            Some(settings_view::Action::Tabs(prefs)) => self.set_tabs_prefs(prefs),
            Some(settings_view::Action::Git(prefs)) => self.set_git_prefs(prefs),
            Some(settings_view::Action::AnimateEmoji(on)) => self.set_animate_emoji(on),
            Some(settings_view::Action::KeepAwake(on)) => self.set_keep_awake(on),
            Some(settings_view::Action::SaveMode(on)) => self.set_save_mode(on),
            Some(settings_view::Action::TouchId(click)) => {
                self.amphetamine.change_touch_id(click, ctx);
            }
            Some(settings_view::Action::Github(prefs)) => self.set_github_default(prefs),
            Some(settings_view::Action::TerminalFont(choice)) => {
                self.terminal_font.choose(ctx, self.paths.as_ref(), choice);
            }
            Some(settings_view::Action::TerminalCopyOnSelect(on)) => self.set_copy_on_select(on),
            Some(settings_view::Action::LoginItem(click)) => self.apply_login_click(click, ctx),
            Some(settings_view::Action::Sync(changes)) => {
                for change in changes {
                    self.settings_sync.apply(change, ctx);
                }
            }
            Some(settings_view::Action::Both(first, then)) => {
                self.apply_settings_action(Some(*first), ctx);
                self.apply_settings_action(Some(*then), ctx);
            }
            Some(settings_view::Action::Workflow { repo, workflow }) => {
                self.set_workflow(&repo, workflow);
            }
            Some(settings_view::Action::OpenHouseStyle) => self.open_house_style(ctx),
            Some(settings_view::Action::Account(change)) => self.apply_account_change(change, ctx),
            Some(settings_view::Action::ResetHouseStyle) => self.reset_house_style(ctx),
            Some(settings_view::Action::RemoveHouseStyleLine { number, text }) => {
                self.remove_house_style_line(number, text, ctx);
            }
            Some(settings_view::Action::EditChecklist) => self.edit_checklist(ctx),
            Some(settings_view::Action::WorktreeSetup { repo, recipe }) => {
                self.save_worktree_setup(repo, recipe);
            }
            None => {}
        }
    }
}

pub(super) fn open_in_editor(file: std::path::PathBuf) {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::thread::spawn(move || {
        if let Err(e) = std::process::Command::new(opener).arg(&file).status() {
            eprintln!("tidewatch: cannot open {}: {e}", file.display());
        }
    });
}

#[cfg(test)]
mod tests {
    use tidewatch_core::prefs::GitPrefs;

    use super::*;

    #[test]
    fn pulled_settings_keep_the_interface_size_and_take_effect_at_once() {
        let ctx = egui::Context::default();
        let mut prefs = Prefs::default();
        prefs.window.ui_zoom = 1.1;
        prefs.terminal.copy_on_select = true;
        prefs.git = GitPrefs { background_fetch: false, fetch_minutes: 15 };
        let mut terminal = TerminalConfig { copy_on_select: false, ..TerminalConfig::default() };
        let mut autofetch = autofetch_glue::Host::new(GitPrefs::default(), false);
        apply_pulled_live(&ctx, &prefs, &mut terminal, &mut autofetch);
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        assert!((ctx.zoom_factor() - ui_zoom::render_factor(1.1)).abs() < 1e-6);
        assert!(terminal.copy_on_select);
        assert_eq!(autofetch.prefs(), prefs.git);
    }
}
