//! The window's side of accounts: the Accounts page's facts, its changes saved into
//! `profiles.toml`, and the Sign in tab that runs the CLI's login with the account's folder.

use std::collections::HashMap;

use tidewatch_core::accounts;
use tidewatch_core::save_mode::Which;

use super::{Tidewatch, wall_ms};
use crate::accounts_view::{Change, Fact};
use crate::agent_jobs;
use crate::pane::Pane;
use crate::settings::Section;
use crate::tabs::Tabs;

fn show_in_front<T>(tabs: &mut Tabs<T>, overview: &mut bool, account: &str, pane: T) {
    tabs.push(format!("Sign in: {account}"), pane);
    *overview = false;
}

impl Tidewatch {
    /// What the Accounts page shows, looked up again every 5 s while it is open.
    pub(super) fn account_facts(&mut self, ctx: &egui::Context) -> HashMap<String, Fact> {
        let (Some(settings), Some(paths)) = (&self.settings, &self.paths) else {
            return HashMap::new();
        };
        let accounts = settings.providers.accounts().clone();
        let now_ms = wall_ms() as i64;
        if settings.section == Section::Accounts {
            self.accounts.look(&accounts, paths, now_ms, ctx);
        }
        let five_hour: HashMap<String, u8> = self
            .budget
            .by_account()
            .into_iter()
            .filter_map(|(id, limits)| {
                let (_, window) = limits
                    .current(now_ms)
                    .into_iter()
                    .find(|(which, _)| *which == Which::FiveHour)?;
                Some((id, window.used_pct.floor().clamp(0.0, 100.0) as u8))
            })
            .collect();
        self.accounts.facts(&accounts, paths, &five_hour)
    }

    pub(super) fn apply_account_change(&mut self, change: Change, ctx: &egui::Context) {
        let (Some(settings), Some(paths)) = (&mut self.settings, &self.paths) else { return };
        let providers = match change {
            Change::Add { name, agent } => settings.providers.with_account(&name, &agent).0,
            Change::Remove(id) => settings.providers.without_account(&id),
            Change::SignIn(id) => {
                self.open_sign_in(&id, ctx);
                return;
            }
        };
        agent_jobs::save_accounts(&self.agent_jobs, ctx, paths.clone(), providers);
        self.accounts.look_soon();
    }

    /// A tab in the account's folder running the CLI's login with the folder set, then a shell.
    fn open_sign_in(&mut self, id: &str, ctx: &egui::Context) {
        let (Some(settings), Some(paths)) = (&self.settings, &self.paths) else { return };
        let Some(account) = settings.providers.accounts().get(id).cloned() else { return };
        let Some(var) = accounts::config_var(&account.agent) else { return };
        let dir = paths.account_dir(id);
        let shared = match account.agent.as_str() {
            "codex" => paths.codex_dir(),
            _ => paths.claude_dir().to_path_buf(),
        };
        if let Err(e) = accounts::prepare_dir(&dir, &account.agent, &shared) {
            self.show_toast(format!("Could not make the folder of {}: {e}", account.name), ctx);
            return;
        }
        let env = (var.to_owned(), dir.display().to_string());
        let Some(term) = crate::pty::spawn_sign_in(ctx, &dir, &account.agent, env) else { return };
        show_in_front(&mut self.tabs, &mut self.overview, &account.name, Pane::shell(term));
        self.close_settings();
        self.accounts.look_soon();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_in_from_settings_over_the_overview_shows_the_sign_in_tab() {
        let mut tabs = Tabs::new(0);
        let mut overview = true;
        show_in_front(&mut tabs, &mut overview, "Work", 1);
        assert!(!overview);
        let front = &tabs.items()[tabs.active()];
        assert_eq!((front.title.as_str(), front.pane), ("Sign in: Work", 1));
    }
}
