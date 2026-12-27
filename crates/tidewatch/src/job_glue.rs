//! The app's side of long jobs: per-tab boards fed by the progress file and `report_job`.
//! `TIDEWATCH_FAKE_JOBS=1` gives every agent tab six fake jobs and writes nothing; `working`, `idle` or
//! `done` also treats every agent as working, not working or done.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use stdusk_core::terminal::GridSnap;
use tidewatch_core::background::{Launch, Signal, Watch};
use tidewatch_core::clock::SleepClock;
use tidewatch_core::job::{Agent, JobBoard, JobState, Report, next_second_at};
use tidewatch_core::job_feed::Feed;
use tidewatch_core::job_store;
use tidewatch_core::paths::{jobs_file_beside, progress_feed_file_beside};

use crate::jobs::Jobs;

const SAVE_EVERY_MS: i64 = 3_000;
/// How often the progress file is read while a background command has written nothing to it yet.
const FIRST_LINE_EVERY_MS: i64 = 5_000;
const MIN_MS: i64 = 60_000;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts<'a> {
    pub(crate) id: u64,
    pub(crate) notes_file: &'a Path,
}

pub(crate) enum Done {
    Loaded { tab: u64, board: Option<Box<JobBoard>>, feed: Feed },
    Saved,
}

struct Files {
    jobs: PathBuf,
    feed: PathBuf,
}

#[derive(Default)]
struct Tab {
    board: JobBoard,
    feed: Feed,
    files: Option<Files>,
    loaded: bool,
    pending: Vec<Report>,
    polled_ms: i64,
    dirty: bool,
    saved_ms: i64,
    watch: Watch,
    last_report_ms: Option<i64>,
}

pub(crate) struct Host {
    tabs: HashMap<u64, Tab>,
    jobs: Jobs<Done>,
    writable: bool,
    fake: bool,
    fake_agent: Option<Agent>,
    told: Vec<(u64, Report)>,
    clock: SleepClock,
}

impl Host {
    pub(crate) fn new(writable: bool, fake: bool) -> Self {
        Self {
            tabs: HashMap::new(),
            jobs: Jobs::new(),
            writable: writable && !fake,
            fake,
            fake_agent: None,
            told: Vec::new(),
            clock: SleepClock::default(),
        }
    }

    pub(crate) fn take_told(&mut self) -> Vec<(u64, Report)> {
        std::mem::take(&mut self.told)
    }

    pub(crate) fn from_env(writable: bool) -> Self {
        let fake =
            std::env::var_os("TIDEWATCH_FAKE_JOBS").is_some_and(|v| !v.is_empty() && v != "0");
        let mut host = Self::new(writable, fake);
        host.fake_agent = match std::env::var("TIDEWATCH_FAKE_JOBS").as_deref() {
            Ok("working") => Some(Agent::Working),
            Ok("done") => Some(Agent::Done),
            Ok("idle") => Some(Agent::Idle),
            _ => None,
        };
        host
    }

    pub(crate) fn fake_agent(&self) -> Option<Agent> {
        self.fake_agent
    }

    pub(crate) fn board(&self, tab: u64) -> Option<&JobBoard> {
        self.tabs.get(&tab).map(|tab| &tab.board).filter(|board| !board.is_empty())
    }

    pub(crate) fn report(&mut self, id: u64, report: Report, now_ms: i64) {
        let Some(tab) = self.tabs.get_mut(&id) else { return };
        self.told.push((id, report.clone()));
        tab.last_report_ms = Some(now_ms);
        if tab.loaded {
            tab.dirty |= tab.board.report(&report, now_ms);
        } else {
            tab.pending.push(report);
        }
    }

    pub(crate) fn background(&mut self, tab: u64, signal: Signal, now_ms: i64) {
        if let Some(tab) = self.tabs.get_mut(&tab) {
            tab.watch.on_signal(signal, now_ms);
        }
    }

    /// The agent's background commands ended with it.
    pub(crate) fn agent_restarted(&mut self, tab: u64) {
        if let Some(tab) = self.tabs.get_mut(&tab) {
            tab.watch = Watch::default();
        }
    }

    pub(crate) fn background_silent(&self, tab: u64, now_ms: i64) -> Vec<Launch> {
        let Some(tab) = self.tabs.get(&tab) else { return Vec::new() };
        tab.watch.silent(tab.last_report_ms, now_ms).into_iter().cloned().collect()
    }

    /// Moves every board past a stretch the Mac slept through, so elapsed times, rates and the
    /// stall clock count only time awake. The app calls it before `tick` with the wall clock.
    pub(crate) fn skip_sleep(&mut self, now_ms: i64) {
        let slept = self.clock.slept_ms(now_ms);
        if slept == 0 {
            return;
        }
        for tab in self.tabs.values_mut() {
            tab.board.shift(slept);
            tab.dirty = true;
        }
    }

    pub(crate) fn tick(
        &mut self,
        tabs: &[Facts<'_>],
        agents: &[(u64, Agent)],
        ctx: &egui::Context,
        now_ms: i64,
    ) -> Option<i64> {
        let closed: Vec<u64> = self
            .tabs
            .keys()
            .filter(|id| !tabs.iter().any(|facts| facts.id == **id))
            .copied()
            .collect();
        for id in closed {
            let Some(tab) = self.tabs.remove(&id) else { continue };
            if let (true, true, Some(files)) = (tab.dirty, self.writable, tab.files) {
                let board = tab.board;
                self.jobs.spawn(ctx, move || {
                    let _ = job_store::save(&files.jobs, &board);
                    Done::Saved
                });
            }
        }

        for done in self.jobs.drain() {
            if let Done::Loaded { tab, board, feed } = done {
                self.loaded(tab, board.map(|board| *board), feed, now_ms);
            }
        }
        for facts in tabs {
            if !self.tabs.contains_key(&facts.id) {
                self.open(facts, ctx, now_ms);
            }
        }
        let mut wake: Option<i64> = None;
        let mut soonest = |at: i64| wake = Some(wake.map_or(at, |first| first.min(at)));
        let fake_agent = self.fake_agent;
        for (id, tab) in &mut self.tabs {
            if !tab.loaded {
                continue;
            }
            if now_ms.div_euclid(1000) != tab.polled_ms.div_euclid(1000)
                && let Some(files) = &tab.files
            {
                tab.polled_ms = now_ms;
                for report in tab.feed.poll(&files.feed) {
                    self.told.push((*id, report.clone()));
                    tab.last_report_ms = Some(now_ms);
                    tab.dirty |= tab.board.report(&report, now_ms);
                }
                tab.board.feed_offset = Some(tab.feed.offset());
            }
            let agent = fake_agent.unwrap_or_else(|| {
                agents.iter().find(|(tab, _)| tab == id).map_or(Agent::Working, |(_, agent)| *agent)
            });
            tab.dirty |= tab.board.tick(now_ms, agent);
            if tab.board.has_running() {
                soonest(next_second_at(now_ms));
            }
            if let Some(at) = tab.board.next_change_at(agent) {
                soonest(at);
            }
            if let Some(at) = tab.watch.next_change_ms(tab.last_report_ms, now_ms) {
                let still_young = tab.watch.silent(tab.last_report_ms, now_ms).is_empty();
                soonest(if still_young { at.min(now_ms + FIRST_LINE_EVERY_MS) } else { at });
            }
            if tab.dirty && self.writable {
                let due = tab.saved_ms + SAVE_EVERY_MS;
                if now_ms >= due {
                    tab.dirty = false;
                    tab.saved_ms = now_ms;
                    if let Some(files) = &tab.files {
                        let (file, board) = (files.jobs.clone(), tab.board.clone());
                        self.jobs.spawn(ctx, move || {
                            let _ = job_store::save(&file, &board);
                            Done::Saved
                        });
                    }
                } else {
                    soonest(due);
                }
            }
        }
        wake
    }

    fn open(&mut self, facts: &Facts<'_>, ctx: &egui::Context, now_ms: i64) {
        let files = Files {
            jobs: jobs_file_beside(facts.notes_file),
            feed: progress_feed_file_beside(facts.notes_file),
        };
        let mut tab = Tab { polled_ms: now_ms, saved_ms: now_ms, ..Tab::default() };
        if self.fake {
            tab.board = fake_board(now_ms);
            tab.loaded = true;
        } else {
            let (id, jobs_file, feed_file) = (facts.id, files.jobs.clone(), files.feed.clone());
            self.jobs.spawn(ctx, move || {
                let board = job_store::load(&jobs_file);
                let feed = match board.as_ref().map(|board| board.feed_offset) {
                    Some(Some(offset)) => Feed::at(offset),
                    Some(None) => Feed::from_end(&feed_file),
                    None => Feed::default(),
                };
                Done::Loaded { tab: id, board: board.map(Box::new), feed }
            });
        }
        tab.files = Some(files);
        self.tabs.insert(facts.id, tab);
    }

    fn loaded(&mut self, id: u64, board: Option<JobBoard>, feed: Feed, now_ms: i64) {
        let Some(tab) = self.tabs.get_mut(&id) else { return };
        if let Some(board) = board {
            tab.board = board;
        }
        tab.feed = feed;
        tab.loaded = true;
        for report in std::mem::take(&mut tab.pending) {
            tab.dirty |= tab.board.report(&report, now_ms);
        }
        tab.polled_ms = i64::MIN;
    }
}

pub(crate) fn screen_rows(snap: &GridSnap) -> Vec<String> {
    snap.cells
        .chunks(snap.cols.max(1))
        .map(|row| row.iter().map(|cell| cell.c).filter(|c| *c != '\0').collect::<String>())
        .map(|text| text.trim_end().to_owned())
        .collect()
}

pub(crate) fn fake_board(now_ms: i64) -> JobBoard {
    let mut board = JobBoard::default();
    let rates = [350.0, 380.0, 390.0, 400.0, 410.0, 420.0, 430.0, 440.0, 458.0, 465.6, 465.6];
    let mut done = 0.0;
    let start = now_ms - 30 * MIN_MS;
    for (index, rate) in rates.iter().enumerate() {
        let at = start + (index as i64) * 3 * MIN_MS;
        board.report(
            &Report { done: Some(done), total: Some(58_650.0), ..Report::named("Backfill orders") },
            at,
        );
        done += rate * 3.0;
    }
    board.report(
        &Report {
            done: Some(12_431.0),
            total: Some(58_650.0),
            unit: Some("rows".into()),
            ..Report::named("Backfill orders")
        },
        now_ms,
    );
    board.report(
        &Report {
            done: Some(3.0),
            total: Some(5.0),
            unit: Some("checks".into()),
            phase: Some("macOS running".into()),
            eta_s: Some(180),
            ..Report::named("PR checks")
        },
        now_ms - MIN_MS,
    );
    for (minutes_ago, count) in [(20, 1_000.0), (6, 21_370.0)] {
        board.report(
            &Report {
                done: Some(count),
                total: Some(21_940.0),
                unit: Some("users".into()),
                ..Report::named("Import users")
            },
            now_ms - minutes_ago * MIN_MS,
        );
    }
    board.report(
        &Report { done: Some(0.0), unit: Some("passed".into()), ..Report::named("cargo test") },
        now_ms - 4 * MIN_MS,
    );
    board.report(&Report::named("Worktree setup"), now_ms - 2 * MIN_MS);
    board.report(&Report::named("Worktree setup"), now_ms - MIN_MS / 2);
    board.report(
        &Report { eta_s: Some(1_200), ..Report::named("Deploy staging") },
        now_ms - 6 * MIN_MS,
    );
    board.report(
        &Report { done: Some(2_246.0), state: Some(JobState::Done), ..Report::named("cargo test") },
        now_ms,
    );
    board.tick(now_ms, Agent::Working);
    board
}

#[cfg(test)]
mod tests;
