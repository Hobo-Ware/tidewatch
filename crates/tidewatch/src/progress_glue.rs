//! The app's side of the progress ledgers: each agent tab's file is read when the tab appears and
//! what an agent sends replaces it. Reads happen on `Jobs` threads.
//!
//! `TIDEWATCH_DEV_PROGRESS=<file>` gives the first agent tab the ledger in that file (markdown, or a
//! typed report when it ends in `.json`) instead of reading its own, so a screen can be captured without a real agent.

use std::path::{Path, PathBuf};

use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::Ledger;
use tidewatch_core::progress_store;

use crate::jobs::Jobs;
use crate::progress_state::{Facts, State, TabLedger};

struct Done {
    tab: u64,
    found: Option<Box<TabLedger>>,
}

#[derive(Default)]
pub(crate) struct Dev {
    ledger: Option<Ledger>,
}

impl Dev {
    pub(crate) fn from_env() -> Self {
        let ledger = std::env::var_os("TIDEWATCH_DEV_PROGRESS")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .and_then(|path| match std::fs::read_to_string(&path) {
                Ok(text) if path.extension().is_some_and(|ext| ext == "json") => {
                    tidewatch_core::progress_report::ProgressReport::from_stored_json(&text)
                        .map(|report| report.to_ledger())
                }
                Ok(text) => Some(Ledger::parse(&text)),
                Err(e) => {
                    eprintln!("tidewatch: cannot read {} ({e})", path.display());
                    None
                }
            });
        Self { ledger }
    }
}

/// Today's date by the UTC clock.
pub(crate) fn today() -> Date {
    Date::from_unix_secs(i64::try_from(tidewatch_core::clock::now_secs()).unwrap_or(0))
}

pub(crate) struct Host {
    state: State,
    jobs: Jobs<Done>,
    dev: Dev,
}

impl Host {
    pub(crate) fn new(dev: Dev) -> Self {
        Self { state: State::default(), jobs: Jobs::new(), dev }
    }

    /// A tab's ledger, once it was read or the agent sent one.
    pub(crate) fn ledger(&self, tab: u64) -> Option<&TabLedger> {
        self.state.ledger(tab)
    }

    /// The agent sent a ledger (it is saved already).
    pub(crate) fn arrived(&mut self, tab: u64, ledger: Ledger, now_ms: i64) {
        self.state.arrived(tab, ledger, now_ms);
    }

    /// Looks at the agent tabs: reads the files of new ones and takes what the jobs found.
    pub(crate) fn tick(&mut self, tabs: &[Facts<'_>], ctx: &egui::Context) {
        for (tab, file) in self.state.look(tabs) {
            self.jobs.spawn(ctx, move || Done { tab, found: read(&file).map(Box::new) });
        }
        if let Some(first) = tabs.first()
            && let Some(ledger) = self.dev.ledger.take()
        {
            self.state.given(first.id, ledger);
        }
        for Done { tab, found } in self.jobs.drain() {
            self.state.loaded(tab, found.map(|found| *found));
        }
    }
}

fn read(file: &Path) -> Option<TabLedger> {
    let ledger = progress_store::load(file)?;
    let updated_ms = std::fs::metadata(file)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    Some(TabLedger { ledger, updated_ms })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use tidewatch_core::paths::TidewatchPaths;

    struct Fixture {
        _home: tempfile::TempDir,
        paths: TidewatchPaths,
        notes: PathBuf,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let notes = paths.notes_file(Path::new("/work/web"), "otter");
        Fixture { _home: home, paths, notes }
    }

    fn facts(fixture: &Fixture) -> Facts<'_> {
        Facts { id: 1, notes_file: &fixture.notes }
    }

    fn wait_for_ledger(host: &mut Host, tabs: &[Facts<'_>], ctx: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while host.ledger(1).is_none() && Instant::now() < deadline {
            host.tick(tabs, ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const LEDGER: &str =
        "# Goal\nShip it\n\n## Scheduled\n- [ ] 2026-11-01 -- Switch off -- the milestone\n";

    #[test]
    fn a_saved_ledger_is_read_when_the_tab_appears() {
        let fx = fixture();
        std::fs::create_dir_all(fx.notes.parent().unwrap()).unwrap();
        let file = fx.paths.progress_file(Path::new("/work/web"), "otter");
        progress_store::save(&file, &Ledger::parse(LEDGER)).unwrap();
        let ctx = egui::Context::default();
        let mut host = Host::new(Dev::default());
        let tabs = [facts(&fx)];
        wait_for_ledger(&mut host, &tabs, &ctx);
        let known = host.ledger(1).unwrap();
        assert_eq!(known.ledger.goal, "Ship it");
        assert!(known.updated_ms.is_some_and(|ms| ms > 0));
    }

    #[test]
    fn a_ledger_the_agent_sends_is_kept() {
        let fx = fixture();
        let ctx = egui::Context::default();
        let mut host = Host::new(Dev::default());
        host.tick(&[facts(&fx)], &ctx);
        host.arrived(1, Ledger::parse(LEDGER), 123);
        assert_eq!(host.ledger(1).unwrap().updated_ms, Some(123));
    }

    #[test]
    fn the_dev_ledger_goes_to_the_first_agent_tab_only() {
        let fx = fixture();
        let ctx = egui::Context::default();
        let mut host = Host::new(Dev { ledger: Some(Ledger::parse(LEDGER)) });
        let second = Facts { id: 2, ..facts(&fx) };
        host.tick(&[second, facts(&fx)], &ctx);
        assert!(host.ledger(2).is_some());
        assert!(host.ledger(1).is_none());
    }
}
