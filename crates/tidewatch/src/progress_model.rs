//! What the progress screens say about a ledger, as plain data: ring, bars, rows, tags (pure).

use tidewatch_core::civil_date::Date;
use tidewatch_core::kind::Kind;
use tidewatch_core::panel_rules::{Waiting, fresh, waiting_of};
use tidewatch_core::progress::{
    Choice, Entry, Item, Ledger, Mark, Phase, PhaseState, State, When, real,
};
use tidewatch_core::progress_report::{StageKind, WaitingOn};
use tidewatch_core::stages::{self, Group, Stage};

use crate::job_model::{self, BarCard, Card};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Working,
    NeedsYou,
    Waiting,
    Blocked,
    Done,
}

impl Tone {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::NeedsYou => "Needs you",
            Self::Waiting => "Waiting",
            Self::Blocked => "Blocked",
            Self::Done => "Done",
        }
    }
}

pub(crate) fn tone(ledger: &Ledger) -> Tone {
    tone_of(ledger.shown_state())
}

pub(crate) fn tone_of(state: State) -> Tone {
    match state {
        State::Working => Tone::Working,
        State::NeedsYou => Tone::NeedsYou,
        State::Waiting => Tone::Waiting,
        State::Blocked => Tone::Blocked,
        State::Done => Tone::Done,
    }
}

/// The ring of a ledger: how far the checklist is, and its middle text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ring {
    pub(crate) tone: Tone,
    pub(crate) fraction: f32,
    pub(crate) done: usize,
    pub(crate) total: usize,
}

/// Where the work is: the current stage's place among the stages and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) number: usize,
    pub(crate) of: usize,
    pub(crate) name: String,
}

/// How a Meeseeks changes the stage bars: its kind picks the stages, and an edit that changed
/// nothing shows Build and PR as skipped. Every other tab is an edit with a diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StageShape {
    pub(crate) kind: Kind,
    pub(crate) no_diff: bool,
}

/// The bars of a ledger and which one the work is in: the stages of `kind`, with the phases of an
/// older ledger gathered under theirs, and any phase with another name as a bar of its own.
fn grouped(ledger: &Ledger, kind: Kind) -> (Vec<Group>, Option<usize>) {
    let groups = stages::groups(&ledger.checklist, kind);
    let current = ledger
        .current_phase_index()
        .and_then(|phase| groups.iter().position(|group| group.phases.contains(&phase)));
    (groups, current)
}

fn phases_of<'a>(ledger: &'a Ledger, group: &Group) -> Vec<&'a Phase> {
    group.phases.iter().filter_map(|index| ledger.checklist.get(*index)).collect()
}

fn group_label(ledger: &Ledger, group: &Group) -> String {
    group.stage.map_or_else(
        || phases_of(ledger, group).first().map_or_else(String::new, |phase| phase_label(phase)),
        |stage| stage.label().to_owned(),
    )
}

pub(crate) fn step(ledger: &Ledger, kind: Kind) -> Option<Step> {
    let (groups, current) = grouped(ledger, kind);
    let index = current?;
    Some(Step {
        number: index + 1,
        of: groups.len(),
        name: group_label(ledger, groups.get(index)?),
    })
}

pub(crate) fn ring(ledger: &Ledger) -> Ring {
    ring_as(ledger, tone(ledger))
}

pub(crate) fn ring_as(ledger: &Ledger, tone: Tone) -> Ring {
    let counts = ledger.counts();
    let fraction = if counts.total > 0 {
        (counts.done as f32 / counts.total as f32).clamp(0.0, 1.0)
    } else if tone == Tone::Done {
        1.0
    } else {
        0.0
    };
    Ring { tone, fraction, done: counts.done, total: counts.total }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarKind {
    Plain,
    /// Every item of the phase is skipped.
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub(crate) label: String,
    pub(crate) fill: f32,
    pub(crate) kind: BarKind,
    pub(crate) current: bool,
    pub(crate) done: usize,
    pub(crate) total: usize,
}

fn phase_label(phase: &Phase) -> String {
    match (phase.title.trim(), phase.number) {
        ("", Some(number)) => format!("Phase {number}"),
        ("", None) => "Phase".to_owned(),
        (title, _) => title.to_owned(),
    }
}

/// The steps under each of `bars`' stages, in the same order.
pub(crate) fn bar_steps(ledger: &Ledger, kind: Kind) -> Vec<Vec<&Item>> {
    let (groups, _) = grouped(ledger, kind);
    groups
        .iter()
        .map(|group| phases_of(ledger, group).into_iter().flat_map(|phase| &phase.items).collect())
        .collect()
}

pub(crate) fn bars(ledger: &Ledger, shape: StageShape) -> Vec<Bar> {
    let (groups, current) = grouped(ledger, shape.kind);
    groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let phases = phases_of(ledger, group);
            let (done, total) = phases
                .iter()
                .map(|phase| phase.counts())
                .fold((0, 0), |(done, total), counts| (done + counts.done, total + counts.total));
            let shipless = shape.no_diff && matches!(group.stage, Some(Stage::Build | Stage::Pr));
            let kind =
                if shipless || phases.iter().all(|phase| phase.state() == PhaseState::Skipped) {
                    BarKind::Skipped
                } else {
                    BarKind::Plain
                };
            let under_way = phases
                .iter()
                .flat_map(|phase| &phase.items)
                .filter(|item| item.mark == Mark::Doing)
                .count();
            let over = phases.iter().all(|phase| phase.state() == PhaseState::Done);
            let fill = if over {
                1.0
            } else if total == 0 {
                0.0
            } else {
                ((done as f32 + 0.5 * under_way as f32) / total as f32).clamp(0.0, 1.0)
            };
            Bar {
                label: group_label(ledger, group),
                fill,
                kind,
                current: current == Some(index),
                done,
                total,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ItemRow<'a> {
    pub(crate) mark: Mark,
    pub(crate) text: &'a str,
    pub(crate) why: Option<&'a str>,
    pub(crate) when: Option<&'a When>,
    pub(crate) done_at: Option<u64>,
}

/// The steps of one stage, under the stage's name. A finished stage is `over`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StageRows<'a> {
    pub(crate) title: String,
    pub(crate) over: bool,
    pub(crate) current: bool,
    pub(crate) rows: Vec<ItemRow<'a>>,
}

/// Every stage that has steps, in order, with its steps.
pub(crate) fn stage_rows(ledger: &Ledger, kind: Kind) -> Vec<StageRows<'_>> {
    let (groups, current) = grouped(ledger, kind);
    groups
        .iter()
        .enumerate()
        .filter_map(|(index, group)| {
            let phases = phases_of(ledger, group);
            let rows: Vec<ItemRow<'_>> = phases
                .iter()
                .flat_map(|phase| &phase.items)
                .map(|item| ItemRow {
                    mark: item.mark,
                    text: item.text.as_str(),
                    why: item.why.as_deref().map(str::trim).filter(|why| !why.is_empty()),
                    when: item.when.as_ref(),
                    done_at: item.done_at,
                })
                .collect();
            let over = phases
                .iter()
                .all(|phase| matches!(phase.state(), PhaseState::Done | PhaseState::Skipped));
            (!rows.is_empty()).then(|| StageRows {
                title: group_label(ledger, group),
                over,
                current: current == Some(index),
                rows,
            })
        })
        .collect()
}

/// The stages to draw: all of them when asked or when every one is over, else those still open.
pub(crate) fn stages_shown<'a, 'b>(
    stages: &'b [StageRows<'a>],
    all: bool,
) -> Vec<&'b StageRows<'a>> {
    let everything = all || stages.iter().all(|stage| stage.over);
    stages.iter().filter(|stage| everything || !stage.over).collect()
}

/// Whether the agent's own typed report is on show. An older markdown ledger has no stage
/// statuses and keeps the stage-grouped steps.
pub(crate) fn is_typed(ledger: &Ledger) -> bool {
    ledger.checklist.iter().any(|phase| phase.stated.is_some())
}

/// What a step needs, which is how the panel groups the steps of a typed report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LaneKind {
    Doing,
    NeedsYou,
    UpNext,
    Done,
    Parked,
}

impl LaneKind {
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Doing => "Doing now",
            Self::NeedsYou => "Needs you",
            Self::UpNext => "Up next",
            Self::Done => "Done",
            Self::Parked => "Parked",
        }
    }
}

/// A step with the name of the stage it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaneRow<'a> {
    pub(crate) stage: &'a str,
    pub(crate) row: ItemRow<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lane<'a> {
    pub(crate) kind: LaneKind,
    pub(crate) rows: Vec<LaneRow<'a>>,
}

/// The lane of one step. A finished step is Done and a skipped one Parked; of the rest, an active
/// step is Doing now, one only the owner can decide (`when` is `you`) Needs you, a parked one
/// Parked, and every other open or blocked step Up next.
pub(crate) fn lane_of(row: &ItemRow<'_>) -> LaneKind {
    match (row.mark, row.when) {
        (Mark::Done, _) => LaneKind::Done,
        (Mark::Doing, _) => LaneKind::Doing,
        (Mark::Skipped, _) | (_, Some(When::Parked(_))) => LaneKind::Parked,
        (_, Some(When::You)) => LaneKind::NeedsYou,
        _ => LaneKind::UpNext,
    }
}

/// The steps of every stage grouped by lane, in lane order, leaving out a lane with no steps. Up
/// next lists dated steps soonest first, then the rest in plan order; Done lists the newest first,
/// a step with no stamp counting as the oldest; the other lanes keep plan order.
pub(crate) fn lanes<'a>(stages: &'a [StageRows<'a>]) -> Vec<Lane<'a>> {
    let planned: Vec<(usize, LaneRow<'a>)> = stages
        .iter()
        .flat_map(|stage| {
            stage.rows.iter().map(|row| LaneRow { stage: stage.title.as_str(), row: row.clone() })
        })
        .enumerate()
        .collect();
    [LaneKind::Doing, LaneKind::NeedsYou, LaneKind::UpNext, LaneKind::Done, LaneKind::Parked]
        .into_iter()
        .filter_map(|kind| {
            let mut rows: Vec<(usize, LaneRow<'a>)> =
                planned.iter().filter(|(_, step)| lane_of(&step.row) == kind).cloned().collect();
            if kind == LaneKind::UpNext {
                rows.sort_by_key(|(index, step)| {
                    let date = step.row.when.and_then(When::date);
                    (date.is_none(), date, *index)
                });
            } else if kind == LaneKind::Done {
                rows.sort_by_key(|(index, step)| std::cmp::Reverse((step.row.done_at, *index)));
            }
            (!rows.is_empty())
                .then(|| Lane { kind, rows: rows.into_iter().map(|(_, step)| step).collect() })
        })
        .collect()
}

/// The lead job of the Now block: its bar and the percent and time left at the right.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JobNow {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) right: Option<String>,
    pub(crate) fraction: f32,
}

/// The Now block of the panel: the state word, what the agent is doing, how many steps are done
/// and the lead job. It is always there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Now {
    pub(crate) tone: Tone,
    pub(crate) text: String,
    pub(crate) steps: Option<(usize, usize)>,
    pub(crate) job: Option<JobNow>,
}

/// The bar the Now block shows: the one it showed before while that job still runs, else the job
/// the report waits on, else the first.
fn lead_bar<'a>(ledger: &Ledger, jobs: &'a [Card], kept: Option<u64>) -> Option<&'a BarCard> {
    let mut bars = jobs.iter().filter_map(|card| match card {
        Card::Bar(bar) => Some(bar),
        _ => None,
    });
    let named = match &ledger.waiting_on {
        Some(WaitingOn::Job(name)) => Some(name.as_str()),
        _ => None,
    };
    let first = bars.clone().next();
    let kept = kept.and_then(|id| bars.clone().find(|bar| bar.id == id));
    kept.or_else(|| named.and_then(|name| bars.find(|bar| bar.name.eq_ignore_ascii_case(name))))
        .or(first)
}

fn eta_of(bar: &BarCard) -> Option<&str> {
    bar.stats
        .split(" \u{b7} ")
        .find(|part| part.ends_with(" left") || *part == job_model::ESTIMATING)
}

/// What a job row of the Now card says at the right: how far it got (`9 of 283 posters`, else the
/// percent or the time a timed job has run) and the time left.
pub(crate) fn job_right(bar: &BarCard) -> Option<String> {
    let parts = |text: &str| text.split(" \u{b7} ").map(str::to_owned).collect::<Vec<_>>();
    let detail = parts(&bar.detail);
    let count = detail.iter().find(|part| part.contains(" of ")).cloned().or(bar.right.clone());
    let left = parts(&bar.stats)
        .into_iter()
        .chain(detail)
        .find(|part| part.ends_with(" left") || part == job_model::ESTIMATING);
    let right: Vec<String> = [count, left].into_iter().flatten().collect();
    (!right.is_empty()).then(|| right.join(" \u{b7} "))
}

/// What the agent waits on, for the line under the Now block.
fn wait_text(waiting: &WaitingOn) -> String {
    match waiting {
        WaitingOn::Date(date) => format!("until {date}"),
        other => other.label(),
    }
}

/// The Now block: the agent's note (else the step in progress), the steps done, and the running
/// job with its percent and time left, in every tone while that job runs. `kept` is the job it led
/// with last time, so the bar stays put when the turn, the wait or the tone changes. A report from
/// the last turn has no note here, since the note belongs to that turn.
pub(crate) fn now_line(
    ledger: &Ledger,
    tone: Tone,
    jobs: &[Card],
    last_turn: bool,
    kept: Option<u64>,
) -> Now {
    let note = ledger.status.note.trim();
    let step = || {
        ledger
            .current_phase()
            .and_then(|phase| phase.items.iter().find(|item| item.mark == Mark::Doing))
            .map(|item| item.text.trim())
    };
    let text = match (last_turn, note.is_empty()) {
        (true, _) => "",
        (false, true) => step().unwrap_or_default(),
        (false, false) => note,
    };
    let bar = lead_bar(ledger, jobs, kept);
    let job = bar.map(|bar| {
        let parts: Vec<&str> = [bar.right.as_deref(), eta_of(bar)].into_iter().flatten().collect();
        JobNow {
            id: bar.id,
            name: bar.name.clone(),
            right: (!parts.is_empty()).then(|| parts.join(" \u{b7} ")),
            fraction: bar.fraction.clamp(0.0, 1.0),
        }
    });
    let counts = ledger.counts();
    Now {
        tone,
        text: text.to_owned(),
        steps: (counts.total > 0).then_some((counts.done, counts.total)),
        job,
    }
}

/// What the agent waits for, on its own line: the job, pull request, date or event the report names.
/// Nothing once the work is done.
pub(crate) fn waiting_for(ledger: &Ledger, tone: Tone) -> Option<String> {
    ledger.waiting_on.as_ref().filter(|_| tone != Tone::Done).map(wait_text)
}

/// The Now card's wait line: what the report waits on, unless it is a job the card already draws.
pub(crate) fn wait_line(ledger: &Ledger, tone: Tone, jobs: &[Card]) -> Option<String> {
    let drawn = |name: &str| {
        jobs.iter().any(|card| match card {
            Card::Bar(bar) => bar.name.eq_ignore_ascii_case(name),
            Card::Segments(segments) => segments.name.eq_ignore_ascii_case(name),
            Card::Quiet(line) => line.name.eq_ignore_ascii_case(name),
            Card::Stalled(_) | Card::Finished(_) => false,
        })
    };
    match &ledger.waiting_on {
        Some(WaitingOn::Job(name)) if drawn(name.trim()) => None,
        _ => waiting_for(ledger, tone),
    }
}

/// The question the owner is asked: its text and how many more wait behind it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Asked {
    pub(crate) text: String,
    pub(crate) more: usize,
}

impl Asked {
    /// The line under the question: where to answer, and how many more wait.
    pub(crate) fn hint(&self) -> String {
        let place = "Answer in the question card";
        match self.more {
            0 => place.to_owned(),
            1 => format!("{place} \u{b7} 1 more question"),
            more => format!("{place} \u{b7} {more} more questions"),
        }
    }
}

/// The Waiting on you line: the first question the agent has open with its question tool, then the
/// report's.
pub(crate) fn asked(open: &[String], ledger: &Ledger) -> Option<Asked> {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let own = questions(ledger).into_iter().map(|entry| entry.text.trim());
    let reported: Vec<&str> = open
        .iter()
        .map(|text| text.trim())
        .chain(own.filter(|text| !open.iter().any(|ours| same(ours, text))))
        .collect();
    reported
        .split_first()
        .map(|(first, rest)| Asked { text: (*first).to_owned(), more: rest.len() })
}

/// How a step's tag reads: the day it was ticked, or when an open step happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagTone {
    Ticked,
    Due,
    Today,
    Late,
    You,
    Quiet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepTag {
    pub(crate) text: String,
    pub(crate) tone: TagTone,
}

/// `today`, a weekday and day within the next or last six days (`Mon 9`), else month and day (`Nov 14`).
pub(crate) fn day_text(date: Date, today: Date) -> String {
    match today.days_until(date) {
        0 => "today".to_owned(),
        -6..=6 => format!("{} {}", date.weekday().short(), date.day()),
        _ => format!(
            "{} {}",
            crate::park::MONTHS[usize::from(date.month().clamp(1, 12)) - 1],
            date.day()
        ),
    }
}

/// The tag at the end of a step row: when a finished step was ticked, when an open one is due. None
/// for a skipped step, an open step for this turn, and a finished one from before the stamp existed.
pub(crate) fn step_tag(row: &ItemRow<'_>, today: Date) -> Option<StepTag> {
    let tag = |text: String, tone| Some(StepTag { text, tone });
    match row.mark {
        Mark::Skipped => None,
        Mark::Done => {
            let secs = i64::try_from(row.done_at?).ok()?;
            tag(day_text(Date::from_unix_secs(secs), today), TagTone::Ticked)
        }
        _ => match row.when? {
            When::Date(date) if *date < today => {
                tag(format!("late \u{b7} {}", day_text(*date, today)), TagTone::Late)
            }
            When::Date(date) if *date == today => tag("today".to_owned(), TagTone::Today),
            When::Date(date) => tag(day_text(*date, today), TagTone::Due),
            When::About(date) => tag(format!("about {}", day_text(*date, today)), TagTone::Due),
            When::On(event) => tag(format!("when {event}"), TagTone::Quiet),
            When::Parked(until) => tag(format!("parked until {until}"), TagTone::Quiet),
            When::You => tag("you".to_owned(), TagTone::You),
            When::Unknown(text) => tag(text.clone(), TagTone::Quiet),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tag {
    Verified,
    NotVerified,
    Decisions,
}

pub(crate) const TAGS: [Tag; 3] = [Tag::Verified, Tag::NotVerified, Tag::Decisions];

impl Tag {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Verified => 0,
            Self::NotVerified => 1,
            Self::Decisions => 2,
        }
    }

    pub(crate) fn caption(self) -> &'static str {
        match self {
            Self::Verified => "Verified",
            Self::NotVerified => "Not verified",
            Self::Decisions => "Decisions",
        }
    }
}

pub(crate) fn entries(ledger: &Ledger, tag: Tag) -> Vec<&Entry> {
    let list = match tag {
        Tag::Verified => &ledger.verified,
        Tag::NotVerified => &ledger.not_verified,
        Tag::Decisions => &ledger.decisions,
    };
    real(list).collect()
}

/// The questions waiting for the user, placeholders left out.
pub(crate) fn questions(ledger: &Ledger) -> Vec<&Entry> {
    real(&ledger.needs_you).collect()
}

fn phase_name(ledger: &Ledger) -> String {
    step(ledger, ledger.status.kind.unwrap_or_default()).map_or_else(
        || {
            let said = ledger.status.phase.trim();
            said.strip_prefix("phase").map_or(said, str::trim).to_owned()
        },
        |step| step.name,
    )
}

/// The tab ring's tooltip: the stage and how many items are done.
pub(crate) fn tab_tip(ledger: &Ledger) -> String {
    let counts = ledger.counts();
    let phase = phase_name(ledger);
    let done = (counts.total > 0).then(|| format!("{}/{} done", counts.done, counts.total));
    match (phase.is_empty(), done) {
        (false, Some(done)) => format!("{phase} - {done}"),
        (false, None) => phase,
        (true, Some(done)) => done,
        (true, None) => ledger.status.state.map_or("Progress", |state| state.word()).to_owned(),
    }
}

/// What a tab in the strip shows of its ledger: the ring and the tooltip.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabRing {
    pub(crate) ring: Ring,
    pub(crate) tip: String,
}

pub(crate) fn tab_ring(ledger: &Ledger, stale: bool) -> TabRing {
    let ledger = fresh(ledger, stale);
    TabRing { ring: ring(&ledger), tip: tab_tip(&ledger) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardTag {
    Question,
    NeedsYou,
    Blocked,
    Done,
    Waiting,
    Working,
}

impl CardTag {
    /// The tag's words: `1 question`, `2 questions`, `Working`.
    pub(crate) fn label(self, questions: usize) -> String {
        match self {
            Self::Question => {
                format!("{questions} question{}", if questions == 1 { "" } else { "s" })
            }
            Self::NeedsYou => "Needs you".to_owned(),
            Self::Blocked => "Blocked".to_owned(),
            Self::Done => "Done".to_owned(),
            Self::Waiting => "Waiting".to_owned(),
            Self::Working => "Working".to_owned(),
        }
    }
}

pub(crate) fn card_tag(ledger: &Ledger, tone: Tone) -> CardTag {
    if matches!(tone, Tone::NeedsYou | Tone::Done) && ledger.has_question() {
        return CardTag::Question;
    }
    match tone {
        Tone::NeedsYou => CardTag::NeedsYou,
        Tone::Blocked => CardTag::Blocked,
        Tone::Done => CardTag::Done,
        Tone::Waiting => CardTag::Waiting,
        Tone::Working => CardTag::Working,
    }
}

/// The Overview card's one line: the status note, with the phase before it while work goes on.
pub(crate) fn card_line(ledger: &Ledger, tone: Tone) -> String {
    let note = ledger.status.note.trim();
    if tone == Tone::Done {
        return note.to_owned();
    }
    let phase = phase_name(ledger);
    match (phase.is_empty(), note.is_empty()) {
        (false, false) => format!("{phase} \u{b7} {note}"),
        (false, true) => phase,
        (true, _) => note.to_owned(),
    }
}

/// What an Overview card says about a ledger.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    pub(crate) tone: Tone,
    pub(crate) ring: Ring,
    pub(crate) line: String,
    /// What the current stage is for, when the agent said.
    pub(crate) kind: Option<StageKind>,
    pub(crate) waiting: Option<Waiting>,
    pub(crate) tag: CardTag,
    pub(crate) questions: usize,
    pub(crate) ask: Option<Ask>,
    /// The text of every open question, the lone one included.
    pub(crate) asked: Vec<String>,
    pub(crate) checklist: CardChecklist,
    /// Every step the agent ticked with the time it did.
    pub(crate) ticked: Vec<Ticked>,
    /// The open steps only the owner can do (`when: you`).
    pub(crate) you: Vec<String>,
}

/// A step the agent ticked and when (unix seconds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ticked {
    pub(crate) at: u64,
    pub(crate) text: String,
}

fn ticked_steps(ledger: &Ledger) -> Vec<Ticked> {
    ledger
        .checklist
        .iter()
        .flat_map(|phase| &phase.items)
        .filter(|item| item.mark == Mark::Done)
        .filter_map(|item| Some(Ticked { at: item.done_at?, text: item.text.clone() }))
        .collect()
}

fn you_steps(ledger: &Ledger) -> Vec<String> {
    ledger
        .checklist
        .iter()
        .flat_map(|phase| &phase.items)
        .filter(|item| !matches!(item.mark, Mark::Done | Mark::Skipped))
        .filter(|item| item.when == Some(When::You))
        .map(|item| item.text.trim().to_owned())
        .collect()
}

/// One step on an Overview card: the facts its row and day tag need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CardStep {
    pub(crate) mark: Mark,
    pub(crate) text: String,
    pub(crate) when: Option<When>,
    pub(crate) done_at: Option<u64>,
}

impl CardStep {
    pub(crate) fn row(&self) -> ItemRow<'_> {
        ItemRow {
            mark: self.mark,
            text: &self.text,
            why: None,
            when: self.when.as_ref(),
            done_at: self.done_at,
        }
    }
}

/// What a card shows of the checklist: the last ticked step, then the open ones in the plan's
/// order, and how many open steps did not fit. Empty when nothing is left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CardChecklist {
    pub(crate) steps: Vec<CardStep>,
    pub(crate) more: usize,
}

pub(crate) const CARD_STEPS: usize = 4;

pub(crate) fn card_checklist(ledger: &Ledger) -> CardChecklist {
    let items: Vec<&Item> = ledger.checklist.iter().flat_map(|phase| &phase.items).collect();
    let open: Vec<&Item> = items
        .iter()
        .copied()
        .filter(|item| !matches!(item.mark, Mark::Done | Mark::Skipped))
        .collect();
    if open.is_empty() {
        return CardChecklist::default();
    }
    let ticked = items
        .iter()
        .copied()
        .filter(|item| item.mark == Mark::Done)
        .enumerate()
        .max_by_key(|(at, item)| (item.done_at, *at))
        .map(|(_, item)| item);
    let room = CARD_STEPS - usize::from(ticked.is_some());
    let step = |item: &Item| CardStep {
        mark: item.mark,
        text: item.text.clone(),
        when: item.when.clone(),
        done_at: item.done_at,
    };
    CardChecklist {
        steps: ticked.into_iter().chain(open.iter().copied().take(room)).map(step).collect(),
        more: open.len().saturating_sub(room),
    }
}

/// The one question a card can answer with a click: its text, why it matters and the agent's options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) text: String,
    pub(crate) why: Option<String>,
    pub(crate) options: Vec<Choice>,
}

/// The question to put answer chips on: only when exactly one waits, since a chip's text carries no
/// question with it.
pub(crate) fn ask_of(ledger: &Ledger) -> Option<Ask> {
    match questions(ledger).as_slice() {
        [only] => Some(Ask {
            text: only.text.trim().to_owned(),
            why: only.why.clone().filter(|why| !why.trim().is_empty()),
            options: only.options.clone(),
        }),
        _ => None,
    }
}

pub(crate) fn look(ledger: &Ledger, stale: bool) -> Look {
    let state = fresh(ledger, stale).shown_state();
    look_as(ledger, stale, state)
}

/// The look of a ledger whose tab shows `state`, which may differ from what the ledger says while
/// the agent works on past an older report.
pub(crate) fn look_as(ledger: &Ledger, stale: bool, state: State) -> Look {
    let ledger = &*fresh(ledger, stale);
    let tone = tone_of(state);
    Look {
        tone,
        ring: ring_as(ledger, tone),
        line: card_line(ledger, tone),
        kind: ledger.current_phase().and_then(|phase| phase.kind),
        waiting: waiting_of(ledger).filter(|_| tone == Tone::Waiting),
        tag: card_tag(ledger, tone),
        questions: questions(ledger).len(),
        ask: ask_of(ledger),
        asked: questions(ledger).iter().map(|entry| entry.text.trim().to_owned()).collect(),
        checklist: card_checklist(ledger),
        ticked: ticked_steps(ledger),
        you: you_steps(ledger),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::civil_date::Date;

    fn ledger(text: &str) -> Ledger {
        Ledger::parse(text)
    }

    const MIDDLE: &str = "# Goal\nShip it\n\n## Status\nphase: 2\nstate: working\nnote: writing the validator\n\n## Checklist\n### 1. Understand\n- [x] Read\n- [x] Decide\n### 2. Build\n- [x] Skeleton\n- [~] Validator -- half done\n- [ ] Tests\n- [-] Docs -- not needed\n### 3. PR\n- [-] Open the PR -- local only\n### 4. Done\n- [ ] Commit\n";

    #[test]
    fn the_tone_follows_the_state_and_blockers() {
        let cases = [
            ("state: working", Tone::Working),
            ("state: needs_you", Tone::NeedsYou),
            ("state: waiting", Tone::Waiting),
            ("state: waiting\n\n## Needs you\n- Pick one", Tone::NeedsYou),
            ("state: done", Tone::Done),
            ("state: blocked", Tone::Blocked),
            ("note: nothing said", Tone::Working),
        ];
        for (status, want) in cases {
            let text = format!(
                "# Goal\nx\n\n## Status\n{status}\n\n## Checklist\n### 1. A\n- [x] a\n- [ ] b\n"
            );
            assert_eq!(tone(&ledger(&text)), want, "{status}");
        }
        let blocked_item =
            "# Goal\nx\n\n## Status\nstate: working\n\n## Checklist\n### 1. A\n- [!] a\n";
        assert_eq!(tone(&ledger(blocked_item)), Tone::Working, "what the agent said wins");
        let no_state = "# Goal\nx\n\n## Checklist\n### 1. A\n- [!] a\n";
        assert_eq!(
            tone(&ledger(no_state)),
            Tone::Blocked,
            "an old ledger with no state reads its steps"
        );
        let done_with_blocked =
            "# Goal\nx\n\n## Status\nstate: done\n\n## Checklist\n### 1. A\n- [!] a\n";
        assert_eq!(tone(&ledger(done_with_blocked)), Tone::Done);
        let all_done = "# Goal\nx\n\n## Checklist\n### 1. A\n- [x] a\n";
        assert_eq!(tone(&ledger(all_done)), Tone::Done, "no state, nothing left");
    }

    #[test]
    fn the_ring_counts_done_over_total_with_skipped_items_out() {
        let ring = ring(&ledger(MIDDLE));
        assert_eq!((ring.done, ring.total), (3, 6));
        assert_eq!(ring.fraction, 0.5);
        assert_eq!(ring.tone, Tone::Working);
    }

    #[test]
    fn a_ring_with_no_items_is_empty_unless_the_work_is_done() {
        let cases = [
            ("# Goal\nx\n", 0.0),
            ("# Goal\nx\n\n## Status\nstate: done\n", 1.0),
            ("# Goal\nx\n\n## Checklist\n### 1. A\n- [x] a\n- [x] b\n", 1.0),
            ("# Goal\nx\n\n## Checklist\n### 1. A\n- [-] a -- no\n", 0.0),
            ("# Goal\nx\n\n## Checklist\n### 1. A\n- [~] a\n- [ ] b\n", 0.0),
        ];
        for (text, fraction) in cases {
            assert_eq!(ring(&ledger(text)).fraction, fraction, "{text:?}");
        }
    }

    #[test]
    fn the_step_is_the_current_stage_among_the_four() {
        let first = "# Goal\nx\n\n## Status\nphase: 1 Understand\n\n## Checklist\n### 1. Understand\n- [~] a\n### 2. Build\n- [ ] b\n### 3. PR\n- [ ] c\n### 4. Done\n- [ ] d\n";
        let want = Step { number: 1, of: 4, name: "Understand".to_owned() };
        assert_eq!(step(&ledger(first), Kind::Edit), Some(want));
        assert_eq!(
            step(&ledger(MIDDLE), Kind::Edit).map(|step| (step.number, step.name)),
            Some((2, "Build".to_owned()))
        );
        assert_eq!(step(&ledger("# Goal\nx\n"), Kind::Edit), None);
    }

    const OLD_TEN: &str = "# Goal\nShip it\n\n## Status\nphase: 4\nstate: working\nnote: timing the query\n\n## Checklist\n### 1. Understand and decide\n- [x] Restate\n### 2. Build\n- [x] Change\n- [x] Test\n### 3. Gate\n- [x] Lint\n### 4. Validate against production\n- [~] Time it -- twice\n- [ ] Compare counts\n### 5. Preview\n- [-] Stub -- no UI\n### 6. PR\n- [ ] Open\n### 7. Review\n- [ ] Wait for CI\n### 8. Ship\n- [ ] Merge\n### 9. Verify live\n- [ ] Errors\n### 10. Close out\n- [ ] Report\n";

    #[test]
    fn an_old_ten_phase_ledger_draws_as_the_four_stages_with_its_items_carried_along() {
        let old = ledger(OLD_TEN);
        assert_eq!(
            step(&old, Kind::Edit),
            Some(Step { number: 2, of: 4, name: "Build".to_owned() }),
            "phase 4 is Validate against production"
        );
        let seen: Vec<_> = bars(&old, StageShape::default())
            .iter()
            .map(|bar| (bar.label.clone(), bar.done, bar.total, bar.fill, bar.current))
            .collect();
        assert_eq!(
            seen,
            [
                ("Understand".to_owned(), 1, 1, 1.0, false),
                ("Build".to_owned(), 3, 5, 0.7, true),
                ("PR".to_owned(), 0, 2, 0.0, false),
                ("Done".to_owned(), 0, 3, 0.0, false),
            ]
        );
        let stages = stage_rows(&old, Kind::Edit);
        let rows: Vec<_> = stages
            .iter()
            .find(|stage| stage.current)
            .map_or_default(|stage| stage.rows.iter().map(|row| row.text).collect());
        assert_eq!(rows, ["Change", "Test", "Lint", "Time it", "Compare counts", "Stub"]);
        assert_eq!(tab_tip(&old), "Build - 4/11 done");
        assert_eq!(card_line(&old, tone(&old)), "Build \u{b7} timing the query");
        assert_eq!(ring(&old).total, 11, "the ring still counts every item");
    }

    #[test]
    fn a_phase_with_another_name_is_a_bar_of_its_own_between_the_stages() {
        let mixed = ledger(
            "# Goal\nx\n\n## Status\nphase: 2 Deploy\n\n## Checklist\n### 1. Understand\n- [x] a\n### 2. Deploy\n- [~] b\n### 3. Build\n- [ ] c\n",
        );
        let labels: Vec<_> = bars(&mixed, StageShape::default())
            .iter()
            .map(|bar| (bar.label.clone(), bar.current))
            .collect();
        assert_eq!(
            labels,
            [
                ("Understand".to_owned(), false),
                ("Deploy".to_owned(), true),
                ("Build".to_owned(), false)
            ]
        );
        assert_eq!(
            step(&mixed, Kind::Edit).map(|step| (step.number, step.of, step.name)),
            Some((2, 3, "Deploy".to_owned()))
        );
    }

    #[test]
    fn a_bar_fills_by_its_done_share_and_the_current_phase_is_marked() {
        let bars = bars(&ledger(MIDDLE), StageShape::default());
        let seen: Vec<_> =
            bars.iter().map(|bar| (bar.label.as_str(), bar.fill, bar.kind, bar.current)).collect();
        assert_eq!(
            seen,
            [
                ("Understand", 1.0, BarKind::Plain, false),
                ("Build", 0.5, BarKind::Plain, true),
                ("PR", 0.0, BarKind::Skipped, false),
                ("Done", 0.0, BarKind::Plain, false),
            ]
        );
    }

    #[test]
    fn an_item_under_way_fills_its_own_phase_and_no_other() {
        let bars = bars(
            &ledger(
                "# Goal\nx\n\n## Status\nphase: 1 Understand\n\n## Checklist\n### 1. Understand\n- [~] Read\n- [ ] Decide\n### 2. Build\n- [ ] Change\n",
            ),
            StageShape::default(),
        );
        let fills: Vec<_> =
            bars.iter().map(|bar| (bar.label.as_str(), bar.fill, bar.current)).collect();
        assert_eq!(fills, [("Understand", 0.25, true), ("Build", 0.0, false)]);
    }

    #[test]
    fn a_phase_without_a_title_is_called_by_its_number() {
        let bars =
            bars(&ledger("# Goal\nx\n\n## Checklist\n### 3.\n- [ ] a\n"), StageShape::default());
        assert_eq!(bars[0].label, "Phase 3");
    }

    fn typed_recap() -> Ledger {
        let args = serde_json::json!({
            "goal": "Link recap lines and backfill",
            "state": "working",
            "now": "Backfill is running",
            "stages": [
                { "name": "Build", "kind": "build", "status": "done" },
                { "name": "Ship", "kind": "ship", "status": "done" },
                { "name": "Backfill", "kind": "ship", "status": "active" },
                { "name": "Verify", "kind": "verify", "status": "todo" }
            ],
            "steps": [
                { "stage": "Backfill", "text": "Check links", "status": "done" },
                { "stage": "Backfill", "text": "Write rows", "status": "active" }
            ]
        });
        tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
            .unwrap()
            .to_ledger()
    }

    #[test]
    fn a_stage_the_agent_named_keeps_its_own_name_and_bar() {
        let typed = typed_recap();
        let bars = bars(&typed, StageShape::default());
        let seen: Vec<_> =
            bars.iter().map(|bar| (bar.label.as_str(), bar.fill, bar.current)).collect();
        assert_eq!(
            seen,
            [
                ("Build", 1.0, false),
                ("Ship", 1.0, false),
                ("Backfill", 0.75, true),
                ("Verify", 0.0, false)
            ],
            "an agent's Ship is not the stage Done, and a finished stage with no steps is full"
        );
        assert_eq!(
            step(&typed, Kind::Edit).map(|step| (step.number, step.of, step.name)),
            Some((3, 4, "Backfill".to_owned()))
        );
        assert_eq!(phase_name(&typed), "Backfill");
    }

    const ANSWERING: &str = "# Goal\nx\n\n## Status\nphase: 2\nkind: read-only\n\n## Checklist\n### 1. Understand\n- [x] Read\n### 2. Answer\n- [~] Explain\n### 3. Done\n- [ ] Say it\n";

    fn labels(bars: &[Bar]) -> Vec<(&str, bool)> {
        bars.iter().map(|bar| (bar.label.as_str(), bar.current)).collect()
    }

    #[test]
    fn a_read_only_task_shows_understand_answer_and_done() {
        let read_only = StageShape { kind: Kind::ReadOnly, no_diff: false };
        let seen = bars(&ledger(ANSWERING), read_only);
        assert_eq!(labels(&seen), [("Understand", false), ("Answer", true), ("Done", false)]);
        let step = step(&ledger(ANSWERING), Kind::ReadOnly).unwrap();
        assert_eq!((step.number, step.of, step.name.as_str()), (2, 3, "Answer"));
    }

    #[test]
    fn after_promotion_the_answer_is_the_build_and_understand_stays_done() {
        let promoted = bars(&ledger(ANSWERING), StageShape::default());
        assert_eq!(labels(&promoted), [("Understand", false), ("Build", true), ("Done", false)]);
        assert_eq!((promoted[0].done, promoted[0].total), (1, 1));
        let answering = ledger(ANSWERING);
        let stages = stage_rows(&answering, Kind::Edit);
        let current: Vec<_> = stages.iter().filter(|stage| stage.current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].title, "Build");
        assert_eq!(current[0].rows.iter().map(|row| row.text).collect::<Vec<_>>(), ["Explain"]);
    }

    #[test]
    fn an_edit_with_no_diff_shows_build_and_pr_as_skipped() {
        let text = "# Goal\nx\n\n## Checklist\n### 1. Understand\n- [x] a\n### 2. Build\n- [x] b\n### 3. PR\n- [x] c\n### 4. Done\n- [x] d\n";
        let kinds =
            |shape| bars(&ledger(text), shape).iter().map(|bar| bar.kind).collect::<Vec<_>>();
        assert_eq!(kinds(StageShape::default()), [BarKind::Plain; 4]);
        assert_eq!(
            kinds(StageShape { kind: Kind::Edit, no_diff: true }),
            [BarKind::Plain, BarKind::Skipped, BarKind::Skipped, BarKind::Plain]
        );
    }

    #[test]
    fn every_stage_with_steps_lists_them_with_their_reasons_and_the_open_ones_show_first() {
        let ledger = ledger(MIDDLE);
        let stages = stage_rows(&ledger, Kind::Edit);
        let seen: Vec<_> = stages
            .iter()
            .map(|stage| {
                (
                    stage.title.as_str(),
                    stage.over,
                    stage.current,
                    stage.rows.iter().map(|row| (row.mark, row.text, row.why)).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "Understand",
                    true,
                    false,
                    vec![(Mark::Done, "Read", None), (Mark::Done, "Decide", None)]
                ),
                (
                    "Build",
                    false,
                    true,
                    vec![
                        (Mark::Done, "Skeleton", None),
                        (Mark::Doing, "Validator", Some("half done")),
                        (Mark::Todo, "Tests", None),
                        (Mark::Skipped, "Docs", Some("not needed")),
                    ]
                ),
                ("PR", true, false, vec![(Mark::Skipped, "Open the PR", Some("local only"))]),
                ("Done", false, false, vec![(Mark::Todo, "Commit", None)]),
            ]
        );
        assert_eq!(stage_rows(&Ledger::parse("# Goal\nx\n"), Kind::Edit), []);
        let open: Vec<_> =
            stages_shown(&stages, false).iter().map(|stage| stage.title.as_str()).collect();
        assert_eq!(open, ["Build", "Done"]);
        assert_eq!(stages_shown(&stages, true).len(), 4);
    }

    fn bar(id: u64, name: &str, right: &str, fraction: f32, detail: &str) -> Card {
        Card::Bar(BarCard {
            id,
            name: name.to_owned(),
            right: Some(right.to_owned()),
            fraction,
            detail: detail.to_owned(),
            stats: String::new(),
        })
    }

    fn with_stats(card: Card, stats: &str) -> Card {
        let Card::Bar(bar) = card else { return card };
        Card::Bar(BarCard { stats: stats.to_owned(), ..bar })
    }

    fn waiting_on(job: &str) -> Ledger {
        let mut ledger =
            ledger("# Goal\nx\n\n## Status\nstate: waiting\nnote: Backfill step 2 is running\n");
        ledger.waiting_on = Some(WaitingOn::Job(job.to_owned()));
        ledger
    }

    fn job_of(now: &Now) -> Option<(u64, Option<&str>, f32)> {
        now.job.as_ref().map(|job| (job.id, job.right.as_deref(), job.fraction))
    }

    #[test]
    fn the_now_line_takes_the_job_the_report_waits_on_with_its_percent_and_time_left() {
        let jobs = [
            bar(1, "checks", "50%", 0.5, "3 of 5"),
            with_stats(
                bar(2, "Recap-Backfill", "4%", 0.04, "12 of 300 rows"),
                "45/min \u{b7} 9h 46m left \u{b7} 3m 00s elapsed",
            ),
        ];
        let now = now_line(&waiting_on("recap-backfill"), Tone::Waiting, &jobs, false, None);
        assert_eq!((now.tone, now.text.as_str()), (Tone::Waiting, "Backfill step 2 is running"));
        assert_eq!(job_of(&now), Some((2, Some("4% \u{b7} 9h 46m left"), 0.04)));
        assert_eq!(now.job.map(|job| job.name), Some("Recap-Backfill".to_owned()));
    }

    #[test]
    fn with_no_named_job_the_first_running_job_leads_and_the_wait_is_never_inside_the_now_block() {
        let jobs = [bar(7, "import", "20%", 0.2, "")];
        let working = ledger("# Goal\nx\n\n## Status\nstate: working\nnote: Importing\n");
        assert_eq!(
            job_of(&now_line(&working, Tone::Working, &jobs, false, None)),
            Some((7, Some("20%"), 0.2))
        );
        let cases = [
            (WaitingOn::Pr(2340), "PR #2340"),
            (WaitingOn::Date(Date::parse("2026-11-01").unwrap()), "until 2026-11-01"),
            (WaitingOn::Event("the partner replies".into()), "the partner replies"),
            (WaitingOn::Job("missing".into()), "missing"),
        ];
        for (waiting, want) in cases {
            let mut ledger = ledger("# Goal\nx\n\n## Status\nstate: waiting\nnote: Waiting\n");
            ledger.waiting_on = Some(waiting);
            assert_eq!(now_line(&ledger, Tone::Waiting, &[], false, None).job, None);
            assert_eq!(waiting_for(&ledger, Tone::Waiting).as_deref(), Some(want));
        }
    }

    #[test]
    fn a_running_job_does_not_hide_what_the_report_waits_for() {
        let mut ledger = waiting_on("recap-backfill");
        ledger.waiting_on = Some(WaitingOn::Date(Date::parse("2026-11-02").unwrap()));
        let jobs = [bar(1, "import", "20%", 0.2, "")];
        assert_eq!(
            job_of(&now_line(&ledger, Tone::Working, &jobs, false, None)),
            Some((1, Some("20%"), 0.2))
        );
        assert_eq!(waiting_for(&ledger, Tone::Working).as_deref(), Some("until 2026-11-02"));
        assert_eq!(waiting_for(&ledger, Tone::Done), None, "a finished task waits for nothing");
    }

    #[test]
    fn a_done_report_reads_as_a_summary_and_the_now_block_is_never_hidden() {
        let done = ledger("# Goal\nx\n\n## Status\nstate: done\nnote: Shipped it\n");
        let now = now_line(&done, Tone::Done, &[], false, None);
        assert_eq!((now.tone, now.text.as_str(), now.job), (Tone::Done, "Shipped it", None));
        let bare = now_line(&ledger("# Goal\nx\n"), Tone::Working, &[], false, None);
        assert_eq!(bare, Now { tone: Tone::Working, text: String::new(), steps: None, job: None });
    }

    #[test]
    fn the_lead_bar_stays_across_a_new_turn_and_a_change_of_tone() {
        let jobs = [
            bar(1, "checks", "50%", 0.5, ""),
            bar(2, "recap-backfill", "4%", 0.04, ""),
            bar(3, "import", "20%", 0.2, ""),
        ];
        let named = waiting_on("recap-backfill");
        let turn_started = fresh(&named, true).into_owned();
        let cases = [
            ("waits on it, working", &named, Tone::Working, None, 2),
            ("new turn drops the wait", &turn_started, Tone::Working, Some(2), 2),
            ("new turn, nothing kept", &turn_started, Tone::Working, None, 1),
            ("the agent finished, the job runs", &named, Tone::Done, Some(2), 2),
            ("done, then working again", &turn_started, Tone::Working, Some(2), 2),
            ("kept job is no longer a bar", &named, Tone::Working, Some(9), 2),
            ("kept beats the wait", &named, Tone::Waiting, Some(3), 3),
        ];
        for (name, ledger, tone, kept, want) in cases {
            let lead = now_line(ledger, tone, &jobs, false, kept).job.map(|job| job.id);
            assert_eq!(lead, Some(want), "{name}");
        }
    }

    #[test]
    fn the_lead_moves_on_only_when_its_job_leaves_the_bars() {
        let ledger = ledger("# Goal\nx\n\n## Status\nstate: working\nnote: Importing\n");
        let jobs = [bar(1, "checks", "50%", 0.5, ""), bar(2, "import", "20%", 0.2, "")];
        let lead = |jobs: &[Card], kept| {
            now_line(&ledger, Tone::Working, jobs, false, kept).job.map(|job| job.id)
        };
        assert_eq!(lead(&jobs, Some(2)), Some(2));
        assert_eq!(lead(&jobs[..1], Some(2)), Some(1), "its job finished, the first bar leads");
        assert_eq!(lead(&[], Some(2)), None);
    }

    #[test]
    fn with_no_note_the_step_in_progress_is_the_now_text() {
        let ledger =
            ledger("# Goal\nx\n\n## Checklist\n### 1. Build\n- [x] a\n- [~] Write the test\n");
        assert_eq!(now_line(&ledger, Tone::Working, &[], false, None).text, "Write the test");
    }

    #[test]
    fn the_now_block_counts_the_steps_done_and_leaves_the_last_turns_note_out() {
        let ledger = ledger(MIDDLE);
        let now = now_line(&ledger, Tone::Working, &[], false, None);
        assert_eq!((now.steps, now.text.as_str()), (Some((3, 6)), "writing the validator"));
        let old = now_line(&ledger, Tone::Working, &[], true, None);
        assert_eq!((old.steps, old.text.as_str()), (Some((3, 6)), ""));
    }

    #[test]
    fn the_question_is_the_reports_first_one_with_the_rest_counted() {
        let two = ledger("# Goal\nx\n\n## Needs you\n- Pick a base -- why\n- Pick a name\n");
        let from_report = asked(&[], &two).unwrap();
        assert_eq!(from_report, Asked { text: "Pick a base".into(), more: 1 });
        assert_eq!(from_report.hint(), "Answer in the question card \u{b7} 1 more question");
        assert_eq!(asked(&[], &ledger("# Goal\nx\n\n## Needs you\n- Nothing\n")), None);
    }

    #[test]
    fn a_question_open_with_the_question_tool_leads_and_the_reports_same_question_is_not_counted_twice()
     {
        let report = ledger("# Goal\nx\n\n## Needs you\n- where should it live?\n- Pick a name\n");
        let open = ["Where should it live?".to_owned()];
        let found = asked(&open, &report).unwrap();
        assert_eq!(found, Asked { text: "Where should it live?".into(), more: 1 });
        let alone = asked(&open, &ledger("# Goal\nx\n")).unwrap();
        assert_eq!((alone.text.as_str(), alone.more), ("Where should it live?", 0));
    }

    #[test]
    fn a_card_shows_the_last_ticked_step_then_the_open_ones_in_order_and_counts_the_rest() {
        let text = "# Goal\nx\n\n## Checklist\n### 1. A\n- [x] one\n- [x] two\n### 2. B\n- [~] three\n- [ ] four\n- [!] five\n- [-] gone\n- [ ] six\n- [ ] seven\n";
        let list = card_checklist(&ledger(text));
        let texts: Vec<&str> = list.steps.iter().map(|step| step.text.as_str()).collect();
        assert_eq!(texts, ["two", "three", "four", "five"]);
        assert_eq!(list.more, 2);
        let mut stamped = ledger(text);
        stamped.checklist[0].items[0].done_at = Some(9);
        stamped.checklist[0].items[1].done_at = Some(5);
        assert_eq!(card_checklist(&stamped).steps[0].text, "one", "the latest tick wins");
        let finished = ledger("# Goal\nx\n\n## Checklist\n### 1. A\n- [x] one\n- [-] two\n");
        assert_eq!(card_checklist(&finished), CardChecklist::default());
        let fresh = card_checklist(&ledger(
            "# Goal\nx\n\n## Checklist\n### 1. A\n- [ ] a\n- [ ] b\n- [ ] c\n- [ ] d\n- [ ] e\n",
        ));
        assert_eq!(
            (fresh.steps.len(), fresh.more),
            (4, 1),
            "no tick leaves all four rows to open steps"
        );
    }

    #[test]
    fn a_step_tag_says_when_it_was_ticked_or_when_it_is_due() {
        fn row(mark: Mark, when: Option<&When>, done_at: Option<u64>) -> ItemRow<'_> {
            ItemRow { mark, text: "x", why: None, when, done_at }
        }
        let today = Date::parse("2026-11-08").unwrap();
        let day = |text: &str| Date::parse(text).unwrap();
        let noon = |date: Date| u64::try_from(date.day_number() * 86_400 + 43_200).unwrap();
        let whens = [
            When::Date(day("2026-11-07")),
            When::Date(today),
            When::Date(day("2026-11-09")),
            When::About(day("2026-11-14")),
            When::Date(day("2026-11-20")),
            When::On("the partner replies".to_owned()),
            When::Parked("the rewrite".to_owned()),
            When::You,
        ];
        let open: Vec<(String, TagTone)> = whens
            .iter()
            .map(|when| step_tag(&row(Mark::Todo, Some(when), None), today).unwrap())
            .map(|tag| (tag.text, tag.tone))
            .collect();
        let want = [
            ("late \u{b7} Sat 7", TagTone::Late),
            ("today", TagTone::Today),
            ("Mon 9", TagTone::Due),
            ("about Sat 14", TagTone::Due),
            ("Nov 20", TagTone::Due),
            ("when the partner replies", TagTone::Quiet),
            ("parked until the rewrite", TagTone::Quiet),
            ("you", TagTone::You),
        ];
        assert_eq!(open, want.map(|(text, tone)| (text.to_owned(), tone)));
        let ticked =
            step_tag(&row(Mark::Done, Some(&whens[2]), Some(noon(day("2026-11-07")))), today);
        assert_eq!(ticked, Some(StepTag { text: "Sat 7".to_owned(), tone: TagTone::Ticked }));
        assert_eq!(step_tag(&row(Mark::Done, None, None), today), None, "ticked before stamps");
        assert_eq!(step_tag(&row(Mark::Skipped, Some(&whens[2]), Some(1)), today), None);
        assert_eq!(step_tag(&row(Mark::Doing, None, None), today), None, "work for this turn");
    }

    #[test]
    fn when_every_stage_is_over_all_of_them_show() {
        let done = ledger("# Goal\nx\n\n## Checklist\n### 1. A\n- [x] a\n### 2. B\n- [x] b\n");
        let stages = stage_rows(&done, Kind::Edit);
        assert_eq!(stages_shown(&stages, false).len(), 2);
    }

    #[test]
    fn tags_count_real_entries_only_and_have_one_caption_each() {
        let text = "# Goal\nx\n\n## Decisions\n- one\n\n## Verified\n- a -- how\n- b\n\n## Not verified\n- nothing\n";
        let ledger = ledger(text);
        let counts: Vec<_> = TAGS.iter().map(|tag| entries(&ledger, *tag).len()).collect();
        assert_eq!(counts, [2, 0, 1]);
        let captions = TAGS.map(Tag::caption);
        assert_eq!(captions, ["Verified", "Not verified", "Decisions"]);
        assert_eq!(TAGS.map(Tag::index), [0, 1, 2]);
    }

    #[test]
    fn questions_skip_the_nothing_placeholder() {
        let none = ledger("# Goal\nx\n\n## Needs you\n- Nothing needs you today.\n");
        assert_eq!(questions(&none), Vec::<&Entry>::new());
        let some = ledger("# Goal\nx\n\n## Needs you\n- Pick one -- it blocks the merge\n");
        assert_eq!(questions(&some)[0].text, "Pick one");
    }

    #[test]
    fn a_stale_wait_gives_the_tab_ring_the_working_tone() {
        let waiting = ledger("# Goal\nx\n\n## Status\nstate: waiting\n\n## Needs you\n- Yes?\n");
        assert_eq!(tab_ring(&waiting, false).ring.tone, Tone::NeedsYou);
        assert_eq!(tab_ring(&waiting, true).ring.tone, Tone::Working);
    }

    #[test]
    fn the_tab_tip_names_the_phase_and_the_count() {
        assert_eq!(tab_tip(&ledger(MIDDLE)), "Build - 3/6 done");
        assert_eq!(tab_tip(&ledger("# Goal\nx\n\n## Status\nphase: 2 (wiring)\n")), "2 (wiring)");
        assert_eq!(tab_tip(&ledger("# Goal\nx\n\n## Status\nstate: working\n")), "working");
        assert_eq!(tab_tip(&ledger("# Goal\nx\n")), "Progress");
        let only_count = "# Goal\nx\n\n## Checklist\n- [x] a\n- [ ] b\n";
        assert!(tab_tip(&ledger(only_count)).ends_with("1/2 done"));
    }

    #[test]
    fn a_markdown_wait_reads_the_soonest_open_dated_item_else_the_first_event() {
        let wait = |scheduled: &str| {
            let text =
                format!("# Goal\nx\n\n## Status\nstate: waiting\n\n## Scheduled\n{scheduled}\n");
            look(&ledger(&text), false).waiting.map(|wait| (wait.label, wait.date.is_some()))
        };
        let cases = [
            ("- [ ] 2026-11-08 -- b\n- [ ] 2026-11-01 -- a", Some(("2026-11-01", true))),
            ("- [x] 2026-10-20 -- done\n- [ ] 2026-11-03 -- a", Some(("2026-11-03", true))),
            (
                "- [ ] on: the partner replies -- a\n- [ ] you -- b",
                Some(("the partner replies", false)),
            ),
            ("- [ ] parked: later -- a\n- [ ] you -- b", None),
            ("", None),
        ];
        for (scheduled, want) in cases {
            let want = want.map(|(label, dated)| (label.to_owned(), dated));
            assert_eq!(wait(scheduled), want, "{scheduled}");
        }
        let working =
            "# Goal\nx\n\n## Status\nstate: working\n\n## Scheduled\n- [ ] 2026-11-01 -- a\n";
        assert_eq!(look(&ledger(working), false).waiting, None);
    }

    #[test]
    fn a_card_says_question_before_anything_else() {
        let cases = [
            ("state: done\n\n## Needs you\n- Decide", CardTag::Question),
            ("state: blocked", CardTag::Blocked),
            ("state: done", CardTag::Done),
            ("state: waiting", CardTag::Waiting),
            ("state: waiting\n\n## Needs you\n- Decide", CardTag::Question),
            ("state: needs_you", CardTag::NeedsYou),
            ("state: working", CardTag::Working),
        ];
        for (rest, want) in cases {
            let text = format!("# Goal\nx\n\n## Status\n{rest}\n");
            let parsed = ledger(&text);
            assert_eq!(card_tag(&parsed, tone(&parsed)), want, "{rest}");
        }
        for rest in ["state: waiting\n\n## Needs you\n- Yes or changes?", "state: blocked"] {
            let text = format!("# Goal\nx\n\n## Status\n{rest}\n");
            let stale = look(&ledger(&text), true);
            assert_eq!(stale.tag, CardTag::Working, "{rest}");
            assert_eq!((stale.ring.tone, stale.questions), (Tone::Working, 0), "{rest}");
        }
        assert_eq!(CardTag::Question.label(1), "1 question");
        assert_eq!(CardTag::Question.label(3), "3 questions");
        assert_eq!(CardTag::Working.label(0), "Working");
    }

    #[test]
    fn a_wait_that_names_a_job_is_waiting_not_needs_you_and_a_blocked_step_does_not_change_it() {
        let args = serde_json::json!({
            "goal": "g", "state": "waiting", "now": "Backfill runs",
            "stages": [
                { "name": "Backfill", "kind": "ship", "status": "active" },
                { "name": "Verify", "kind": "verify", "status": "todo" }
            ],
            "steps": [{ "stage": "Backfill", "text": "Write rows", "status": "blocked" }],
            "waiting_on": { "date": "2026-11-01" }
        });
        let ledger =
            tidewatch_core::progress_report::ProgressReport::check(args.as_object().unwrap(), None)
                .unwrap()
                .to_ledger();
        assert_eq!(tone(&ledger), Tone::Waiting);
        let look = look(&ledger, false);
        assert_eq!(look.tag, CardTag::Waiting);
        assert_eq!(look.kind, Some(StageKind::Ship));
        assert_eq!(look.waiting.map(|wait| wait.label), Some("2026-11-01".to_owned()));
    }

    #[test]
    fn a_cards_line_is_the_note_after_the_phase_and_only_the_note_when_done() {
        let working = ledger(
            "# Goal\nx\n\n## Status\nphase: 2 Build\nstate: working\nnote: writing the validator\n\n## Checklist\n### 1. Understand\n- [x] a\n### 2. Build\n- [~] b\n",
        );
        assert_eq!(card_line(&working, tone(&working)), "Build \u{b7} writing the validator");
        let done = ledger(
            "# Goal\nx\n\n## Status\nphase: 4\nstate: done\nnote: Committed ec84557\n\n## Checklist\n### 4. Close out\n- [x] a\n",
        );
        assert_eq!(card_line(&done, tone(&done)), "Committed ec84557");
        let no_note = ledger(
            "# Goal\nx\n\n## Status\nphase: 2\nstate: working\n\n## Checklist\n### 1. A\n- [x] a\n### 2. Build\n- [~] b\n",
        );
        assert_eq!(card_line(&no_note, tone(&no_note)), "Build");
        let only = ledger("# Goal\nx\n\n## Status\nnote: only this\n");
        assert_eq!(card_line(&only, tone(&only)), "only this");
    }

    #[test]
    fn a_look_gathers_the_ring_the_line_the_tag_and_the_question_count() {
        let text = "# Goal\nx\n\n## Status\nphase: 1\nstate: done\nnote: Committed\n\n## Checklist\n### 1. A\n- [x] a\n\n## Needs you\n- One\n- Two\n";
        let look = look(&ledger(text), false);
        assert_eq!(look.tag, CardTag::Question);
        assert_eq!((look.questions, look.line.as_str()), (2, "Committed"));
        assert_eq!((look.ring.tone, look.ring.fraction), (Tone::Done, 1.0));
    }

    fn lane_row<'a>(
        text: &'a str,
        mark: Mark,
        when: Option<&'a When>,
        done_at: Option<u64>,
    ) -> ItemRow<'a> {
        ItemRow { mark, text, why: None, when, done_at }
    }

    fn stage_of<'a>(title: &str, rows: Vec<ItemRow<'a>>) -> StageRows<'a> {
        StageRows { title: title.to_owned(), over: false, current: false, rows }
    }

    fn texts(lane: &Lane<'_>) -> Vec<String> {
        lane.rows.iter().map(|step| step.row.text.to_owned()).collect()
    }

    #[test]
    fn every_status_and_when_lands_in_one_lane() {
        let day = Date::parse("2026-11-20").unwrap();
        let on = When::On("a reply".to_owned());
        let parked = When::Parked("later".to_owned());
        let cases = [
            (Mark::Doing, None, LaneKind::Doing),
            (Mark::Doing, Some(&When::You), LaneKind::Doing),
            (Mark::Doing, Some(&parked), LaneKind::Doing),
            (Mark::Doing, Some(&on), LaneKind::Doing),
            (Mark::Todo, None, LaneKind::UpNext),
            (Mark::Todo, Some(&When::Date(day)), LaneKind::UpNext),
            (Mark::Todo, Some(&When::About(day)), LaneKind::UpNext),
            (Mark::Todo, Some(&on), LaneKind::UpNext),
            (Mark::Todo, Some(&When::Unknown("x".to_owned())), LaneKind::UpNext),
            (Mark::Todo, Some(&When::You), LaneKind::NeedsYou),
            (Mark::Todo, Some(&parked), LaneKind::Parked),
            (Mark::Blocked, None, LaneKind::UpNext),
            (Mark::Blocked, Some(&on), LaneKind::UpNext),
            (Mark::Blocked, Some(&When::You), LaneKind::NeedsYou),
            (Mark::Blocked, Some(&parked), LaneKind::Parked),
            (Mark::Done, None, LaneKind::Done),
            (Mark::Done, Some(&When::You), LaneKind::Done),
            (Mark::Done, Some(&parked), LaneKind::Done),
            (Mark::Skipped, None, LaneKind::Parked),
            (Mark::Skipped, Some(&When::You), LaneKind::Parked),
        ];
        for (mark, when, want) in cases {
            assert_eq!(lane_of(&lane_row("x", mark, when, None)), want, "{mark:?} {when:?}");
        }
    }

    #[test]
    fn lanes_come_in_order_and_an_empty_lane_is_absent() {
        let parked = When::Parked("later".to_owned());
        let stages = [stage_of(
            "Build",
            vec![
                lane_row("skipped", Mark::Skipped, None, None),
                lane_row("parked", Mark::Todo, Some(&parked), None),
                lane_row("next", Mark::Todo, None, None),
                lane_row("ask", Mark::Todo, Some(&When::You), None),
                lane_row("now", Mark::Doing, None, None),
                lane_row("done", Mark::Done, None, Some(5)),
            ],
        )];
        let kinds: Vec<LaneKind> = lanes(&stages).iter().map(|lane| lane.kind).collect();
        assert_eq!(
            kinds,
            [
                LaneKind::Doing,
                LaneKind::NeedsYou,
                LaneKind::UpNext,
                LaneKind::Done,
                LaneKind::Parked
            ]
        );
        let open = [stage_of("Build", vec![lane_row("next", Mark::Todo, None, None)])];
        let kinds: Vec<LaneKind> = lanes(&open).iter().map(|lane| lane.kind).collect();
        assert_eq!(kinds, [LaneKind::UpNext]);
        assert_eq!(lanes(&[]), Vec::<Lane<'_>>::new());
        let parked_lane = &lanes(&stages)[4];
        assert_eq!(texts(parked_lane), ["skipped", "parked"], "plan order");
    }

    #[test]
    fn up_next_lists_dated_steps_soonest_first_then_the_rest_in_plan_order() {
        let day = |text: &str| Date::parse(text).unwrap();
        let (late, soon, about) = (
            When::Date(day("2026-11-10")),
            When::Date(day("2026-11-18")),
            When::About(day("2026-11-20")),
        );
        let event = When::On("a reply".to_owned());
        let stages = [
            stage_of(
                "A",
                vec![
                    lane_row("a1 plain", Mark::Todo, None, None),
                    lane_row("a2 about", Mark::Todo, Some(&about), None),
                    lane_row("a3 event", Mark::Blocked, Some(&event), None),
                ],
            ),
            stage_of(
                "B",
                vec![
                    lane_row("b1 soon", Mark::Todo, Some(&soon), None),
                    lane_row("b2 plain", Mark::Todo, None, None),
                    lane_row("b3 late", Mark::Todo, Some(&late), None),
                ],
            ),
        ];
        let all = lanes(&stages);
        assert_eq!(
            texts(&all[0]),
            ["b3 late", "b1 soon", "a2 about", "a1 plain", "a3 event", "b2 plain"]
        );
        assert_eq!(all[0].rows[0].stage, "B");
    }

    #[test]
    fn done_lists_the_newest_first_and_an_unstamped_step_counts_as_the_oldest() {
        let stages = [
            stage_of(
                "A",
                vec![
                    lane_row("a1 old", Mark::Done, None, Some(100)),
                    lane_row("a2 unstamped", Mark::Done, None, None),
                    lane_row("a3 new", Mark::Done, None, Some(300)),
                ],
            ),
            stage_of(
                "B",
                vec![
                    lane_row("b1 mid", Mark::Done, None, Some(200)),
                    lane_row("b2 unstamped", Mark::Done, None, None),
                ],
            ),
        ];
        assert_eq!(
            texts(&lanes(&stages)[0]),
            ["a3 new", "b1 mid", "a1 old", "b2 unstamped", "a2 unstamped"]
        );
    }

    #[test]
    fn only_a_typed_report_is_drawn_in_lanes() {
        assert!(!is_typed(&ledger(MIDDLE)));
        let typed = tidewatch_core::progress_report::ProgressReport::from_ledger(&ledger(MIDDLE));
        assert!(is_typed(&typed.to_ledger()));
    }

    fn job_bar(right: Option<&str>, detail: &str, stats: &str) -> BarCard {
        BarCard {
            id: 1,
            name: "golden branch".to_owned(),
            right: right.map(str::to_owned),
            fraction: 0.03,
            detail: detail.to_owned(),
            stats: stats.to_owned(),
        }
    }

    #[test]
    fn a_now_job_row_says_how_far_it_got_and_the_time_left() {
        let cases = [
            (
                job_bar(
                    Some("3.1%"),
                    "9 of 283 posters",
                    "2.00 posters/min \u{b7} 2h 16m left \u{b7} 9m elapsed",
                ),
                Some("9 of 283 posters \u{b7} 2h 16m left"),
            ),
            (
                job_bar(Some("64.6%"), "golden main", "48m 52s left \u{b7} 3m elapsed"),
                Some("64.6% \u{b7} 48m 52s left"),
            ),
            (
                job_bar(Some("6m 07s"), "deploy \u{b7} 13m 53s left", ""),
                Some("6m 07s \u{b7} 13m 53s left"),
            ),
            (job_bar(None, "Starting", job_model::ESTIMATING), Some(job_model::ESTIMATING)),
            (job_bar(None, "", ""), None),
        ];
        for (card, want) in cases {
            assert_eq!(job_right(&card).as_deref(), want, "{card:?}");
        }
    }

    #[test]
    fn the_wait_line_leaves_out_a_job_the_card_already_draws() {
        let waiting = |on: &str| {
            ledger(&format!(
                "# Goal\nx\n\n## Status\nphase: 1\nstate: waiting\nwaiting_on: {on}\n\n## Checklist\n### 1. A\n- [ ] a\n"
            ))
        };
        let jobs = [Card::Bar(job_bar(Some("3%"), "", ""))];
        let mut on_job = waiting("x");
        on_job.waiting_on = Some(WaitingOn::Job("Golden Branch".to_owned()));
        let mut on_other_job = waiting("x");
        on_other_job.waiting_on = Some(WaitingOn::Job("deploy".to_owned()));
        let mut on_event = waiting("x");
        on_event.waiting_on = Some(WaitingOn::Event("CI is green".to_owned()));
        let cases =
            [(on_job, None), (on_other_job, Some("deploy")), (on_event, Some("CI is green"))];
        for (report, want) in cases {
            assert_eq!(wait_line(&report, Tone::Waiting, &jobs).as_deref(), want);
        }
    }
}
