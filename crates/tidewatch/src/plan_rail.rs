//! The timeline of the Plan panel as plain data (pure, table-tested): a finished stage is one
//! compact node with its last finished step, the current stage and the ones after it list every
//! step, and the step the agent is on is lit.

use tidewatch_core::civil_date::Date;
use tidewatch_core::progress::{Mark, When};

use crate::progress_model::{ItemRow, StageRows, day_text};

/// A stage that is over: its name, the day its last step finished, that step, and every step for
/// the tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Compact<'s> {
    pub(crate) title: &'s str,
    pub(crate) date: Option<String>,
    pub(crate) last: Option<&'s str>,
    pub(crate) every: Vec<&'s str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step<'s> {
    pub(crate) row: ItemRow<'s>,
    /// The mark after Tidewatch's own ticks, and whether the tick is Tidewatch's.
    pub(crate) mark: Mark,
    pub(crate) by_tidewatch: bool,
    pub(crate) lit: bool,
    /// A step for the owner that they wrote back about.
    pub(crate) replied: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Full<'s> {
    pub(crate) title: &'s str,
    pub(crate) current: bool,
    pub(crate) steps: Vec<Step<'s>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node<'s> {
    Compact(Compact<'s>),
    Full(Full<'s>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rail<'s> {
    pub(crate) nodes: Vec<Node<'s>>,
    /// The node and step index of the lit step.
    pub(crate) lit: Option<(usize, usize)>,
}

fn open(mark: Mark) -> bool {
    !matches!(mark, Mark::Done | Mark::Skipped)
}

fn compact<'s>(
    stage: &'s StageRows<'_>,
    today: Date,
    tick: &impl Fn(&ItemRow<'_>) -> (Mark, bool),
) -> Compact<'s> {
    let date = stage
        .rows
        .iter()
        .filter_map(|row| row.done_at)
        .max()
        .and_then(|secs| i64::try_from(secs).ok())
        .map(|secs| day_text(Date::from_unix_secs(secs), today));
    let last = stage
        .rows
        .iter()
        .rev()
        .find(|row| tick(row).0 == Mark::Done)
        .or_else(|| stage.rows.last())
        .map(|row| row.text.trim());
    Compact {
        title: stage.title.as_str(),
        date,
        last,
        every: stage.rows.iter().map(|row| row.text.trim()).collect(),
    }
}

/// The timeline of `stages`. `tick` gives a step's mark after Tidewatch's own ticks and whether the
/// tick is Tidewatch's.
pub(crate) fn rail<'s>(
    stages: &'s [StageRows<'_>],
    today: Date,
    tick: impl Fn(&ItemRow<'_>) -> (Mark, bool),
    replied: impl Fn(&str) -> bool,
) -> Rail<'s> {
    let mut lit = None;
    let nodes = stages
        .iter()
        .enumerate()
        .map(|(at, stage)| {
            if stage.over {
                return Node::Compact(compact(stage, today, &tick));
            }
            let mut steps: Vec<Step<'s>> = stage
                .rows
                .iter()
                .map(|row| {
                    let (mark, by_tidewatch) = tick(row);
                    let replied =
                        open(mark) && matches!(row.when, Some(When::You)) && replied(row.text);
                    Step { row: row.clone(), mark, by_tidewatch, lit: false, replied }
                })
                .collect();
            if stage.current {
                let first = steps
                    .iter()
                    .position(|step| open(step.mark) && !matches!(step.row.when, Some(When::You)));
                if let Some(index) = first {
                    steps[index].lit = true;
                    lit = Some((at, index));
                }
            }
            Node::Full(Full { title: stage.title.as_str(), current: stage.current, steps })
        })
        .collect();
    Rail { nodes, lit }
}

#[cfg(test)]
mod tests;
