//! `Host`: what the Accounts page shows about each account, the folder and whether it is signed
//! in, looked up on a `Jobs` thread at most every 5 s while the page is open (the Keychain lookup
//! runs `security`, see `tidewatch_core::accounts::signed_in`).

use std::collections::{BTreeMap, HashMap};

use tidewatch_core::accounts::{self, Account};
use tidewatch_core::folder_repos::tilde;
use tidewatch_core::paths::TidewatchPaths;

use crate::accounts_view::Fact;
use crate::jobs::Jobs;

const LOOK_EVERY_MS: i64 = 5_000;

pub(crate) struct Host {
    signed_in: HashMap<String, bool>,
    jobs: Jobs<HashMap<String, bool>>,
    looking: bool,
    last_look_ms: Option<i64>,
}

impl Host {
    pub(crate) fn new() -> Self {
        Self { signed_in: HashMap::new(), jobs: Jobs::new(), looking: false, last_look_ms: None }
    }

    /// Takes a finished look, and starts another when the last one was 5 s ago.
    pub(crate) fn look(
        &mut self,
        accounts: &BTreeMap<String, Account>,
        paths: &TidewatchPaths,
        now_ms: i64,
        ctx: &egui::Context,
    ) {
        for found in self.jobs.drain() {
            self.looking = false;
            self.signed_in = found;
        }
        let due = self.last_look_ms.is_none_or(|at| now_ms - at >= LOOK_EVERY_MS);
        if self.looking || !due || accounts.is_empty() {
            return;
        }
        self.looking = true;
        self.last_look_ms = Some(now_ms);
        let wanted: Vec<(String, String, std::path::PathBuf)> = accounts
            .iter()
            .map(|(id, account)| (id.clone(), account.agent.clone(), paths.account_dir(id)))
            .collect();
        self.jobs.spawn(ctx, move || {
            wanted
                .into_iter()
                .map(|(id, agent, dir)| (id, accounts::signed_in(&agent, &dir)))
                .collect()
        });
    }

    /// Looks again on the next frame, after a sign-in tab opened or an account changed.
    pub(crate) fn look_soon(&mut self) {
        self.last_look_ms = None;
    }

    /// The page's facts: each account's folder, sign-in and its five-hour use in `five_hour`.
    pub(crate) fn facts(
        &self,
        accounts: &BTreeMap<String, Account>,
        paths: &TidewatchPaths,
        five_hour: &HashMap<String, u8>,
    ) -> HashMap<String, Fact> {
        accounts
            .keys()
            .map(|id| {
                let fact = Fact {
                    folder: tilde(&paths.account_dir(id), paths.root().parent()),
                    signed_in: self.signed_in.get(id).copied(),
                    five_hour: five_hour.get(id).copied(),
                };
                (id.clone(), fact)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_name_each_folder_and_wait_for_the_first_look() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let accounts: BTreeMap<String, Account> =
            [("work".to_owned(), Account { name: "Work".into(), agent: "codex".into() })].into();
        let mut host = Host::new();
        let facts = host.facts(&accounts, &paths, &[("work".to_owned(), 40)].into());
        assert_eq!(facts["work"].signed_in, None);
        assert_eq!(facts["work"].five_hour, Some(40));
        assert!(
            facts["work"].folder.ends_with(".tidewatch/accounts/work"),
            "{}",
            facts["work"].folder
        );
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        host.look(&accounts, &paths, 0, &ctx);
        while host.looking && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            host.look(&accounts, &paths, 0, &ctx);
        }
        let facts = host.facts(&accounts, &paths, &HashMap::new());
        assert_eq!(facts["work"].signed_in, Some(false), "no auth.json in the codex folder");
    }
}
