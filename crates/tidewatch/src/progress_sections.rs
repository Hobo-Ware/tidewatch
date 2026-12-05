//! What the calmer Progress page groups, as plain data (pure, table-tested): the tabs under the Now
//! card and their counts, the stage chip of a run of steps, which `when` is a pill and which a quiet
//! line, and the decisions with the unconfirmed ones first.

use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::{Entry, Mark, When};

use crate::progress_model::{ItemRow, Lane, LaneKind, LaneRow, StepTag, step_tag};

/// The tabs under the Now card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    Plan,
    Done,
    Decisions,
    Links,
}

impl Section {
    pub(crate) const ALL: [Self; 4] = [Self::Plan, Self::Done, Self::Decisions, Self::Links];

    /// `TIDEWATCH_DEV_PROGRESS_TAB=plan|done|decisions|links` for captures.
    pub(crate) fn from_dev(text: Option<&str>) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|section| text.is_some_and(|t| t.eq_ignore_ascii_case(section.title())))
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Plan => "Plan",
            Self::Done => "Done",
            Self::Decisions => "Decisions",
            Self::Links => "Links",
        }
    }
}

/// How much each tab holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) plan: usize,
    pub(crate) done: usize,
    pub(crate) parked: usize,
    /// The Verified and Not verified entries, which the Done tab lists under its steps.
    pub(crate) checked: usize,
    pub(crate) decisions: usize,
    pub(crate) unconfirmed: usize,
    pub(crate) links: usize,
}

impl Counts {
    pub(crate) fn of(
        lanes: &[Lane<'_>],
        decisions: &[&Entry],
        checked: usize,
        links: usize,
    ) -> Self {
        let len = |kind| lane(lanes, kind).map_or(0, |lane| lane.rows.len());
        Self {
            plan: len(LaneKind::Doing) + len(LaneKind::UpNext),
            done: len(LaneKind::Done),
            parked: len(LaneKind::Parked),
            checked,
            decisions: decisions.len(),
            unconfirmed: decisions
                .iter()
                .filter(|entry| is_unconfirmed(entry.why.as_deref()))
                .count(),
            links,
        }
    }

    /// Whether `section` gets a tab: Plan always, every other tab once it holds something.
    pub(crate) const fn has(&self, section: Section) -> bool {
        match section {
            Section::Plan => true,
            Section::Done => self.done + self.parked + self.checked > 0,
            Section::Decisions => self.decisions > 0,
            Section::Links => self.links > 0,
        }
    }

    pub(crate) fn sections(&self) -> Vec<Section> {
        Section::ALL.into_iter().filter(|section| self.has(*section)).collect()
    }

    /// A tab's label, and the orange note after it: `Decisions 8` and `· 2 ?`.
    pub(crate) fn label(&self, section: Section) -> (String, Option<String>) {
        let count = match section {
            Section::Plan => self.plan,
            Section::Done => self.done,
            Section::Decisions => self.decisions,
            Section::Links => self.links,
        };
        let note = (section == Section::Decisions && self.unconfirmed > 0)
            .then(|| format!("\u{b7} {} ?", self.unconfirmed));
        (format!("{} {count}", section.title()), note)
    }
}

/// The tab on show: the one chosen while it still has a tab, else Plan.
pub(crate) const fn section_shown(chosen: Section, counts: &Counts) -> Section {
    if counts.has(chosen) { chosen } else { Section::Plan }
}

pub(crate) fn lane<'l, 'a>(lanes: &'l [Lane<'a>], kind: LaneKind) -> Option<&'l Lane<'a>> {
    lanes.iter().find(|lane| lane.kind == kind)
}

/// Where the stage chips of a section go: once on its heading when every row shares one stage,
/// else on the first row of each run of the same stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chips<'a> {
    pub(crate) heading: Option<&'a str>,
    pub(crate) rows: Vec<Option<&'a str>>,
}

pub(crate) fn stage_chips<'a>(rows: &[LaneRow<'a>]) -> Chips<'a> {
    let first = rows.first().map(|row| row.stage);
    if rows.iter().all(|row| Some(row.stage) == first) {
        return Chips { heading: first, rows: vec![None; rows.len()] };
    }
    let mut before = None;
    let rows = rows
        .iter()
        .map(|row| {
            let chip = (before != Some(row.stage)).then_some(row.stage);
            before = Some(row.stage);
            chip
        })
        .collect();
    Chips { heading: None, rows }
}

/// How a step's `when` reads: a day is a pill at the right, a wait on anything else one quiet
/// line under the step. A `you` step says neither: the Needs you box holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WhenLook {
    pub(crate) pill: Option<StepTag>,
    pub(crate) line: Option<String>,
}

pub(crate) fn when_look(row: &ItemRow<'_>, today: Date) -> WhenLook {
    let pill = || WhenLook { pill: step_tag(row, today), line: None };
    let line = |text: String| WhenLook { pill: None, line: Some(text) };
    if row.mark == Mark::Done {
        return pill();
    }
    match row.when {
        Some(When::Date(_) | When::About(_)) if row.mark != Mark::Skipped => pill(),
        None | Some(When::You | When::Date(_) | When::About(_)) => WhenLook::default(),
        Some(When::On(event)) => line(format!("after {}", event.trim())),
        Some(When::Parked(until)) => line(format!("parked until {}", until.trim())),
        Some(When::Unknown(text)) => line(text.trim().to_owned()),
    }
}

/// A decision whose reason says the owner has not confirmed it yet.
pub(crate) fn is_unconfirmed(why: Option<&str>) -> bool {
    why.is_some_and(|why| why.trim_start().to_lowercase().starts_with("unconfirmed"))
}

/// The decisions with the unconfirmed ones first, each group in the report's order.
pub(crate) fn decisions_in_order<'a>(list: &[&'a Entry]) -> Vec<&'a Entry> {
    let (mut open, settled): (Vec<&Entry>, Vec<&Entry>) =
        list.iter().partition(|entry| is_unconfirmed(entry.why.as_deref()));
    open.extend(settled);
    open
}

const WHY_CHARS: usize = 48;

/// A decision's reason on one short line, and whether it was cut.
pub(crate) fn short_why(why: &str) -> (String, bool) {
    let one = why.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = tidewatch_core::text::clip(&one, WHY_CHARS);
    let cut = shown != one;
    (shown, cut)
}

#[cfg(test)]
mod tests;
