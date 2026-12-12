//! A long job of one tab: what a script or the agent reported about it, and what
//! follows (rate, ETA, stalled). Reports from every source merge by job name. Pure.

use crate::text::squash;
use serde::{Deserialize, Serialize};

pub const STALL_AFTER_MS: i64 = 2 * 60 * 1000;
pub const NO_TOTAL_AFTER_MS: i64 = 2 * 60 * 1000;
/// A finished agent's quiet job closes after this long: agents forget the final line.
pub const DONE_CLOSE_AFTER_MS: i64 = 5 * 60 * 1000;
pub const QUIET_GONE_AFTER_MS: i64 = 5 * 60 * 1000;
pub const SILENT_AFTER_MS: i64 = 30 * 60 * 1000;
pub const FINISHED_KEEP_MS: i64 = 10 * 60 * 1000;
pub const MIN_SAMPLES_FOR_ETA: usize = 3;
pub const MAX_JOBS: usize = 24;
pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_WORD_CHARS: usize = 40;
const MAX_SAMPLES: usize = 128;
/// indicatif's estimator: a reading this many seconds old weighs a tenth of a fresh one.
const RATE_TENTH_AFTER_S: f64 = 15.0;
const MAX_ETA_SECS: f64 = 100.0 * 86_400.0;
const MIN_RATE_SPAN_MS: i64 = 10_000;
const SEGMENT_MAX_TOTAL: f64 = 12.0;

/// What the tab's agent is doing right now, as far as the board cares. Only a working agent can be
/// waiting on a job that went quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Working,
    Idle,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    NoFinalReport,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Done,
    Failed,
    Stalled,
}

impl JobState {
    /// The state a script or an agent named, in any of the usual words.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "running" | "active" | "started" | "pending" | "in_progress" => Some(Self::Running),
            "done" | "complete" | "completed" | "finished" | "ok" | "success" | "passed" => {
                Some(Self::Done)
            }
            "failed" | "fail" | "error" | "errored" => Some(Self::Failed),
            "stalled" | "stuck" => Some(Self::Stalled),
            _ => None,
        }
    }

    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stalled => "stalled",
        }
    }

    #[must_use]
    pub const fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub at_ms: i64,
    pub done: f64,
}

/// One reading of a job, from any source. A field left `None` keeps what the job has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub name: String,
    pub done: Option<f64>,
    pub total: Option<f64>,
    pub unit: Option<String>,
    pub phase: Option<String>,
    pub state: Option<JobState>,
    pub eta_s: Option<u64>,
}

impl Report {
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self { name: name.to_owned(), ..Self::default() }
    }

    /// The report as the board takes it: the name on one line and cut to length, numbers finite and
    /// not negative, a total of zero or less dropped (a total of 0 says nothing), words cut to
    /// length. `None` when there is no name left.
    #[must_use]
    pub fn cleaned(&self) -> Option<Self> {
        let name = one_line(&self.name, MAX_NAME_CHARS);
        if name.is_empty() {
            return None;
        }
        let finite = |value: f64| value.is_finite().then_some(value.max(0.0));
        Some(Self {
            name,
            done: self.done.and_then(finite),
            total: self.total.and_then(finite).filter(|total| *total > 0.0),
            unit: self.unit.as_deref().map(|text| one_line(text, MAX_WORD_CHARS)),
            phase: self.phase.as_deref().map(|text| one_line(text, MAX_NAME_CHARS)),
            state: self.state,
            eta_s: self.eta_s,
        })
    }
}

fn one_line(text: &str, max: usize) -> String {
    let joined = squash(text);
    joined.chars().take(max).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    pub name: String,
    pub done: f64,
    pub total: Option<f64>,
    pub unit: String,
    pub phase: String,
    pub state: JobState,
    pub started_ms: i64,
    pub updated_ms: i64,
    /// When `done` last moved: the clock the stall rule reads.
    pub changed_ms: i64,
    pub finished_ms: Option<i64>,
    #[serde(default)]
    pub ended: Option<Ended>,
    pub rate_per_min: Option<f64>,
    /// Seconds left as of the last sample, from the rate. Read it through [`Job::eta_left`].
    pub eta_s: Option<u64>,
    /// What the reporter said is left, and when it said so.
    pub eta_hint: Option<(i64, u64)>,
    pub samples: Vec<Sample>,
}

impl Job {
    fn new(id: u64, name: String, now_ms: i64) -> Self {
        Self {
            id,
            name,
            done: 0.0,
            total: None,
            unit: String::new(),
            phase: String::new(),
            state: JobState::Running,
            started_ms: now_ms,
            updated_ms: now_ms,
            changed_ms: now_ms,
            finished_ms: None,
            ended: None,
            rate_per_min: None,
            eta_s: None,
            eta_hint: None,
            samples: Vec::new(),
        }
    }

    /// How far along, 0 to 100. `None` without a usable total.
    #[must_use]
    pub fn percent(&self) -> Option<f64> {
        let total = self.total.filter(|total| *total > 0.0)?;
        Some((self.done / total * 100.0).clamp(0.0, 100.0))
    }

    #[must_use]
    pub fn fraction(&self) -> Option<f32> {
        self.percent().map(|percent| (percent / 100.0) as f32)
    }

    /// A small whole total (3 of 5 checks) reads better as segments than as a bar.
    #[must_use]
    pub fn is_segmented(&self) -> bool {
        self.total
            .is_some_and(|total| total.fract() == 0.0 && (2.0..=SEGMENT_MAX_TOTAL).contains(&total))
    }

    /// Seconds left at `now_ms`: the mean of the rate's time and the reporter's when both exist,
    /// else whichever exists. `None` when neither exists or the job is not running.
    #[must_use]
    pub fn eta_left(&self, now_ms: i64) -> Option<u64> {
        if self.state != JobState::Running {
            return None;
        }
        let from_rate = self
            .eta_s
            .zip(self.samples.last())
            .map(|(secs, last)| secs.saturating_sub(whole_secs_between(last.at_ms, now_ms)));
        let from_reporter = self
            .eta_hint
            .map(|(at_ms, secs)| secs.saturating_sub(whole_secs_between(at_ms, now_ms)));
        let left = match (from_rate, from_reporter) {
            (Some(rate), Some(reporter)) => (rate + reporter).div_ceil(2),
            (rate, reporter) => rate.or(reporter)?,
        };
        Some(left).filter(|left| *left > 0)
    }

    /// A running job with a count but no total after two minutes: it can show no percent or ETA.
    #[must_use]
    pub fn lacks_total(&self, now_ms: i64) -> bool {
        self.state == JobState::Running
            && self.total.is_none()
            && self.eta_hint.is_none()
            && !self.samples.is_empty()
            && self.elapsed_ms(now_ms) >= NO_TOTAL_AFTER_MS
    }

    /// Whole seconds the job has run, counted on the wall clock's second marks so the elapsed time
    /// and the time left tick over on the same frame.
    #[must_use]
    pub fn elapsed_secs(&self, now_ms: i64) -> u64 {
        whole_secs_between(self.started_ms, self.finished_ms.unwrap_or(now_ms))
    }

    /// A job with no total whose reporter gave a time left: its bar is the clock.
    #[must_use]
    pub fn is_timed(&self) -> bool {
        self.total.is_none() && self.eta_hint.is_some()
    }

    /// How much of a timed job's expected run has passed, 0 to 1. `None` for any other job.
    #[must_use]
    pub fn time_fraction(&self, now_ms: i64) -> Option<f32> {
        if !self.is_timed() {
            return None;
        }
        let (hint_ms, secs) = self.eta_hint?;
        let expected_ms = (hint_ms - self.started_ms).max(0) + i64::try_from(secs).ok()? * 1000;
        (expected_ms > 0)
            .then(|| (self.elapsed_ms(now_ms) as f64 / expected_ms as f64).clamp(0.0, 1.0) as f32)
    }

    /// When the board drops this job if nothing more is reported: a finished job after ten minutes,
    /// a job with no total once it has been quiet for five (a timed one counts from the end of its
    /// expected run). A job with a total stays until it finishes.
    #[must_use]
    pub fn gone_at(&self) -> Option<i64> {
        if let Some(finished) = self.finished_ms {
            return Some(finished + FINISHED_KEEP_MS);
        }
        if self.total.is_some() {
            return None;
        }
        Some(self.updated_ms.max(self.expected_end_ms().unwrap_or(0)) + QUIET_GONE_AFTER_MS)
    }

    /// When a timed job's reporter expects it to end (unix ms).
    #[must_use]
    pub fn expected_end_ms(&self) -> Option<i64> {
        let (at_ms, secs) = self.eta_hint?;
        Some(at_ms + i64::try_from(secs).ok()? * 1000)
    }

    #[must_use]
    pub fn overdue_ms(&self, now_ms: i64) -> Option<i64> {
        if self.state != JobState::Running || !self.is_timed() {
            return None;
        }
        Some(now_ms - self.expected_end_ms()?).filter(|late| *late > 0)
    }

    /// How long the job has stood still: `done` for a job with a total, any report for one without,
    /// counted from the end of its expected run for a timed one.
    #[must_use]
    pub fn quiet_ms(&self, now_ms: i64) -> i64 {
        (now_ms - self.quiet_since()).max(0)
    }

    fn quiet_since(&self) -> i64 {
        if self.total.is_some() {
            self.changed_ms
        } else {
            self.updated_ms.max(self.expected_end_ms().unwrap_or(0))
        }
    }

    /// Moves every time the job holds by `ms`, for a stretch the Mac slept through.
    pub fn shift(&mut self, ms: i64) {
        self.started_ms += ms;
        self.updated_ms += ms;
        self.changed_ms += ms;
        if let Some(finished) = &mut self.finished_ms {
            *finished += ms;
        }
        if let Some((at_ms, _)) = &mut self.eta_hint {
            *at_ms += ms;
        }
        for sample in &mut self.samples {
            sample.at_ms += ms;
        }
    }

    /// When the job last gave a sign of life: `done` moving for a job with a total, any report
    /// for one without.
    #[must_use]
    pub fn alive_ms(&self) -> i64 {
        if self.total.is_some() { self.changed_ms } else { self.updated_ms }
    }

    fn reached_total(&self) -> bool {
        self.total.is_some_and(|total| self.done >= total)
    }

    /// How long the job ran or has run so far.
    #[must_use]
    pub fn elapsed_ms(&self, now_ms: i64) -> i64 {
        (self.finished_ms.unwrap_or(now_ms) - self.started_ms).max(0)
    }

    fn clear_estimates(&mut self) {
        self.eta_s = None;
        self.eta_hint = None;
    }

    fn refresh_rate(&mut self, before: Option<(i64, u64)>) {
        self.rate_per_min = rate_per_min(&self.samples);
        let estimate = eta_secs(self.done, self.total, self.rate_per_min, self.samples.len());
        let at_ms = self.samples.last().map_or(self.updated_ms, |last| last.at_ms);
        self.eta_s = eased_eta(before, at_ms, estimate);
    }
}

fn whole_secs_between(from_ms: i64, to_ms: i64) -> u64 {
    u64::try_from(to_ms.div_euclid(1000) - from_ms.div_euclid(1000)).unwrap_or(0)
}

/// The next wall-clock second mark after `now_ms`, when a running job's clocks next tick over.
#[must_use]
pub fn next_second_at(now_ms: i64) -> i64 {
    (now_ms.div_euclid(1000) + 1) * 1000
}

/// Items per minute, weighted by time the way indicatif does: each stretch between two readings
/// counts by its length, and a stretch 15 s old counts a tenth of a fresh one, so the rate follows
/// the last quarter minute without jumping on one late reading. `None` before three readings
/// spanning ten seconds, or when nothing moved forward.
#[must_use]
pub fn rate_per_min(samples: &[Sample]) -> Option<f64> {
    let (first, last) = (samples.first()?, samples.last()?);
    if samples.len() < MIN_SAMPLES_FOR_ETA || last.at_ms - first.at_ms < MIN_RATE_SPAN_MS {
        return None;
    }
    let (weights, weighted) = samples.windows(2).fold((0.0, 0.0), |(weights, weighted), pair| {
        let span_ms = pair[1].at_ms - pair[0].at_ms;
        if span_ms <= 0 {
            return (weights, weighted);
        }
        let rate = (pair[1].done - pair[0].done) / (span_ms as f64 / 60_000.0);
        let age_s = (last.at_ms - pair[1].at_ms) as f64 / 1000.0;
        let weight = span_ms as f64 * 0.1_f64.powf(age_s / RATE_TENTH_AFTER_S);
        (weights + weight, weighted + weight * rate)
    });
    let rate = weighted / weights;
    (rate.is_finite() && rate > 0.0).then_some(rate)
}

/// Seconds to finish at `rate` (per minute). `None` before three samples, without a total, when
/// done has reached the total, without a positive rate, or for a time past a hundred days.
#[must_use]
pub fn eta_secs(done: f64, total: Option<f64>, rate: Option<f64>, samples: usize) -> Option<u64> {
    let total = total.filter(|total| *total > 0.0)?;
    let rate = rate.filter(|rate| *rate > 0.0)?;
    if samples < MIN_SAMPLES_FOR_ETA || done >= total {
        return None;
    }
    let secs = ((total - done) / rate * 60.0).round();
    (secs.is_finite() && secs <= MAX_ETA_SECS).then_some(secs as u64)
}

/// The time left shown at `at_ms`: the earlier time left counted down to now and moved toward the
/// new estimate, all the way after about 15 s, so a noisy rate does not make it jump.
#[must_use]
pub fn eased_eta(before: Option<(i64, u64)>, at_ms: i64, estimate: Option<u64>) -> Option<u64> {
    let estimate = estimate? as f64;
    let Some((before_ms, before_secs)) = before.filter(|(before_ms, _)| *before_ms <= at_ms) else {
        return Some(estimate as u64);
    };
    let passed_s = (at_ms - before_ms) as f64 / 1000.0;
    let carried = before_secs as f64 - passed_s;
    let pull = 1.0 - 0.1_f64.powf(passed_s / RATE_TENTH_AFTER_S);
    Some((carried + (estimate - carried) * pull).round().max(0.0) as u64)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JobBoard {
    pub jobs: Vec<Job>,
    next_id: u64,
    /// The job every surface leads with, kept while it runs.
    #[serde(default)]
    lead_id: Option<u64>,
    /// How far the progress feed has been read, so a restart reads on from there.
    #[serde(default)]
    pub feed_offset: Option<u64>,
}

impl JobBoard {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Takes one reading. Jobs merge by name, ignoring case. Returns whether anything changed.
    pub fn report(&mut self, report: &Report, now_ms: i64) -> bool {
        let Some(report) = report.cleaned() else { return false };
        let key = report.name.to_lowercase();
        let index = match self.jobs.iter().position(|job| job.name.to_lowercase() == key) {
            Some(index) => index,
            None => self.add(report.name.clone(), now_ms),
        };
        let before = self.jobs[index].clone();
        apply(&mut self.jobs[index], &report, now_ms);
        let after = &self.jobs[index];
        let moved = after.samples != before.samples
            || after.done != before.done
            || after.total != before.total
            || after.unit != before.unit
            || after.phase != before.phase
            || after.state != before.state
            || after.eta_hint != before.eta_hint;
        let first = before.updated_ms == after.started_ms && before.samples.is_empty();
        self.keep_lead();
        moved || first
    }

    /// Keeps the lead while that job runs; else leads with the one whose percent moved last.
    fn keep_lead(&mut self) {
        let running = |job: &&Job| !job.state.is_finished();
        let lead = self.jobs.iter().filter(running).find(|job| Some(job.id) == self.lead_id);
        let measured = self.jobs.iter().filter(running).any(|job| job.percent().is_some());
        if lead.is_some_and(|lead| lead.percent().is_some() || !measured) {
            return;
        }
        self.lead_id = self
            .jobs
            .iter()
            .filter(running)
            .max_by_key(|job| (job.percent().is_some(), job.changed_ms))
            .map(|job| job.id);
    }

    /// Moves every job's times by `ms`, for a stretch the Mac slept through.
    pub fn shift(&mut self, ms: i64) {
        for job in &mut self.jobs {
            job.shift(ms);
        }
    }

    fn add(&mut self, name: String, now_ms: i64) -> usize {
        if self.jobs.len() >= MAX_JOBS {
            let drop = self.jobs.iter().position(|job| job.state.is_finished()).unwrap_or(0);
            self.jobs.remove(drop);
        }
        self.next_id += 1;
        self.jobs.push(Job::new(self.next_id, name, now_ms));
        self.jobs.len() - 1
    }

    /// Agents forget the final line, so a quiet job closes once its agent stops working; only a
    /// working agent's quiet job is called stalled.
    pub fn tick(&mut self, now_ms: i64, agent: Agent) -> bool {
        let mut changed = false;
        for job in &mut self.jobs {
            if job.state.is_finished() {
                continue;
            }
            let quiet = now_ms - job.alive_ms();
            if job.reached_total() {
                finish(job, Some(JobState::Done), now_ms);
                job.clear_estimates();
            } else if let Some(ended) = ended_for(agent, quiet) {
                finish(job, Some(JobState::Done), now_ms);
                job.clear_estimates();
                job.ended = Some(ended);
            } else if job.state == JobState::Running
                && !job.is_timed()
                && job.quiet_ms(now_ms) >= STALL_AFTER_MS
            {
                job.state = JobState::Stalled;
            } else {
                continue;
            }
            changed = true;
        }
        let before = self.jobs.len();
        self.jobs.retain(|job| job.gone_at().is_none_or(|at| at > now_ms));
        self.keep_lead();
        changed || self.jobs.len() != before
    }

    /// The next moment `tick` changes something if nothing is reported: a running job turning
    /// stalled, a quiet job closing, or a job going away.
    #[must_use]
    pub fn next_change_at(&self, agent: Agent) -> Option<i64> {
        let stalls = self
            .jobs
            .iter()
            .filter(|job| job.state == JobState::Running && !job.is_timed())
            .map(|job| job.quiet_since() + STALL_AFTER_MS);
        let ends = self.jobs.iter().filter(|job| !job.state.is_finished()).filter_map(|job| {
            let after = match agent {
                Agent::Working => return None,
                Agent::Idle => SILENT_AFTER_MS,
                Agent::Done => DONE_CLOSE_AFTER_MS,
            };
            Some(job.alive_ms() + after)
        });
        stalls.chain(ends).chain(self.jobs.iter().filter_map(Job::gone_at)).min()
    }

    #[must_use]
    pub fn has_running(&self) -> bool {
        self.jobs.iter().any(|job| job.state == JobState::Running)
    }

    /// How many jobs run now.
    #[must_use]
    pub fn running(&self) -> usize {
        self.jobs.iter().filter(|job| job.state == JobState::Running).count()
    }

    /// The job every surface leads with: the one that led before while it runs, else the one with
    /// a percent that moved last. Finished jobs never lead.
    #[must_use]
    pub fn lead(&self) -> Option<&Job> {
        let running = || self.jobs.iter().filter(|job| !job.state.is_finished());
        running()
            .find(|job| Some(job.id) == self.lead_id)
            .or_else(|| running().max_by_key(|job| (job.percent().is_some(), job.changed_ms)))
    }

    pub fn remove_finished(&mut self) {
        self.jobs.retain(|job| !job.state.is_finished());
    }
}

fn apply(job: &mut Job, report: &Report, now_ms: i64) {
    let restarted = report.done.is_some_and(|done| done < job.done)
        || (job.state.is_finished() && report.state.is_none_or(|state| !state.is_finished()));
    if restarted {
        job.samples.clear();
        job.state = JobState::Running;
        job.started_ms = now_ms;
        job.changed_ms = now_ms;
        job.finished_ms = None;
        job.ended = None;
        job.eta_hint = None;
        if report.done.is_none() {
            job.done = 0.0;
        }
    }
    let before =
        job.eta_s.zip(job.samples.last().map(|last| last.at_ms)).map(|(secs, at)| (at, secs));
    job.updated_ms = now_ms;
    if let Some(total) = report.total {
        job.total = Some(total);
    }
    if let Some(unit) = &report.unit {
        job.unit.clone_from(unit);
    }
    if let Some(phase) = &report.phase {
        job.phase.clone_from(phase);
    }
    let moved = report.done.is_some_and(|done| done != job.done)
        || (report.done.is_some() && job.samples.is_empty());
    if let Some(done) = report.done {
        job.done = done;
    }
    if moved && !job.state.is_finished() {
        let sample = Sample { at_ms: now_ms, done: job.done };
        match job.samples.last_mut() {
            Some(last) if last.at_ms >= now_ms => *last = Sample { at_ms: last.at_ms, ..sample },
            _ => job.samples.push(sample),
        }
        if job.samples.len() > MAX_SAMPLES {
            job.samples.remove(0);
        }
        if report.done.is_some() {
            job.changed_ms = now_ms;
            if job.state == JobState::Stalled {
                job.state = JobState::Running;
            }
        }
    }
    if job.state == JobState::Stalled && job.total.is_none() {
        job.state = JobState::Running;
    }
    if let Some(secs) = report.eta_s {
        job.eta_hint = Some((now_ms, secs));
    }
    match report.state {
        Some(JobState::Done | JobState::Failed) => finish(job, report.state, now_ms),
        Some(JobState::Stalled) => job.state = JobState::Stalled,
        Some(JobState::Running) | None => {}
    }
    if !job.state.is_finished() && job.reached_total() {
        finish(job, Some(JobState::Done), now_ms);
    }
    job.refresh_rate(before);
    if job.state.is_finished() {
        job.clear_estimates();
    }
}

fn ended_for(agent: Agent, quiet_ms: i64) -> Option<Ended> {
    match agent {
        Agent::Done if quiet_ms >= DONE_CLOSE_AFTER_MS => Some(Ended::NoFinalReport),
        Agent::Idle if quiet_ms >= SILENT_AFTER_MS => Some(Ended::Silent),
        Agent::Working | Agent::Done | Agent::Idle => None,
    }
}

fn finish(job: &mut Job, state: Option<JobState>, now_ms: i64) {
    job.state = state.unwrap_or(JobState::Done);
    job.ended = None;
    job.finished_ms.get_or_insert(now_ms);
}

#[cfg(test)]
mod tests;
