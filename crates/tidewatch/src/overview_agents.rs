//! What the Overview keeps of its old rows as plain data (pure): the state line of a row in its
//! lane, the progress text and bar segments, and the steps ticked today.

use egui::Color32;
use jiff::tz::TimeZone;
use tidewatch_core::panel_view::Tone;

use crate::brand;
use crate::overview::{Row, card_view, idle_line, waiting_line};

/// The state group an agent is listed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lane {
    Working,
    Waiting,
    Idle,
}

/// The state line of a row in its group. Empty when the report and the status say nothing.
pub(crate) fn lead_of(row: &Row, lane: Lane) -> (String, Color32) {
    let view = card_view(row);
    match lane {
        Lane::Working if row.job_line.is_some() => (view.line, brand::teal_text()),
        Lane::Working => (view.line, brand::muted()),
        Lane::Waiting => {
            match (&row.job_line, row.look.as_ref().and_then(|l| l.waiting.as_ref())) {
                (Some(job), Some(_)) => {
                    (format!("{} \u{b7} {job}", waiting_line(row, &view.line)), brand::waiting())
                }
                _ => (waiting_line(row, &view.line), brand::waiting()),
            }
        }
        Lane::Idle => {
            let ink = if row.tone == Tone::Failed { brand::red() } else { brand::muted() };
            (idle_line(row), ink)
        }
    }
}

/// `9 of 18 \u{b7} 567M tokens`, whichever parts the row has.
pub(crate) fn progress_text(row: &Row) -> Option<String> {
    let steps = row
        .look
        .as_ref()
        .filter(|look| look.ring.total > 0)
        .map(|look| format!("{} of {}", look.ring.done, look.ring.total));
    let tokens = row.tokens.as_ref().map(|tokens| tokens.short.clone());
    let parts: Vec<String> = steps.into_iter().chain(tokens).collect();
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// How many of the mini bar's segments there are and how many are filled, for `done` of `total`
/// steps: one segment per step up to 24, and a step done always fills one.
pub(crate) fn segments(done: usize, total: usize) -> (usize, usize) {
    if total == 0 {
        return (0, 0);
    }
    let count = total.min(24);
    let filled = (done * count).div_ceil(total).min(count);
    (filled, count)
}

/// A step ticked today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finished {
    pub(crate) at: u64,
    pub(crate) text: String,
    pub(crate) agent: String,
    pub(crate) tab_id: u64,
}

fn local_date(secs: i64, zone: &TimeZone) -> Option<jiff::civil::Date> {
    Some(jiff::Timestamp::from_second(secs).ok()?.to_zoned(zone.clone()).date())
}

/// Every step the agents ticked today (by the clock of `zone`), newest first.
pub(crate) fn finished_today<'a>(
    rows: impl Iterator<Item = &'a Row>,
    now_secs: i64,
    zone: &TimeZone,
) -> Vec<Finished> {
    let today = local_date(now_secs, zone);
    let mut found: Vec<Finished> = rows
        .flat_map(|row| {
            row.look.iter().flat_map(|look| &look.ticked).map(move |step| Finished {
                at: step.at,
                text: step.text.clone(),
                agent: row.title.clone(),
                tab_id: row.tab_id,
            })
        })
        .filter(|done| {
            i64::try_from(done.at)
                .ok()
                .and_then(|at| local_date(at, zone))
                .is_some_and(|d| Some(d) == today)
        })
        .collect();
    found.sort_by_key(|done| std::cmp::Reverse(done.at));
    found
}

/// `14:02`.
pub(crate) fn clock(at: u64, zone: &TimeZone) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|at| jiff::Timestamp::from_second(at).ok())
        .map_or_else(String::new, |stamp| {
            stamp.to_zoned(zone.clone()).strftime("%H:%M").to_string()
        })
}

pub(crate) const FINISHED_ROW_H: f32 = 26.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview::test_row;
    use crate::progress_model::look;
    use tidewatch_core::progress::Ledger;
    use tidewatch_core::status::AgentStatus;

    const STEPS: &str = "# Goal\nx\n\n## Status\nstate: working\nnote: building\n\n## Checklist\n### 1. Build\n- [x] Read the code\n- [~] Write the reader\n- [ ] Add tests\n- [ ] Open the PR\n- [ ] Merge\n";

    fn working(markdown: &str) -> Row {
        let mut row = test_row(1, "album-covers", "acme-api", AgentStatus::Working);
        row.look = Some(look(&Ledger::parse(markdown), false));
        row
    }

    #[test]
    fn progress_says_steps_and_tokens_and_the_bar_fills_a_segment_per_step() {
        let mut row = working(STEPS);
        assert_eq!(progress_text(&row).as_deref(), Some("1 of 5"));
        row.tokens = Some(crate::token_budget::TabTokens {
            short: "567M tokens".into(),
            tip: String::new(),
        });
        assert_eq!(progress_text(&row).as_deref(), Some("1 of 5 \u{b7} 567M tokens"));
        let cases = [
            ((0, 0), (0, 0)),
            ((0, 5), (0, 5)),
            ((1, 5), (1, 5)),
            ((9, 18), (9, 18)),
            ((1, 100), (1, 24)),
            ((100, 100), (24, 24)),
        ];
        for ((done, total), want) in cases {
            assert_eq!(segments(done, total), want, "{done} of {total}");
        }
    }

    fn ticked(row: &mut Row, steps: &[(u64, &str)]) {
        let look = row.look.as_mut().expect("a look");
        look.ticked = steps
            .iter()
            .map(|(at, text)| crate::progress_model::Ticked { at: *at, text: (*text).to_owned() })
            .collect();
    }

    #[test]
    fn finished_today_keeps_only_todays_steps_newest_first() {
        let zone = TimeZone::UTC;
        let now = 1_800_000_000_i64;
        let midnight = now - now.rem_euclid(86_400);
        let (at, early, yesterday) = (now as u64, midnight as u64 + 60, midnight as u64 - 60);
        let mut one = working(STEPS);
        ticked(&mut one, &[(early, "Early"), (yesterday, "Yesterday"), (at - 30, "Recent")]);
        let mut two = working(STEPS);
        two.tab_id = 2;
        two.title = "import-backfill".into();
        ticked(&mut two, &[(at, "Newest")]);
        let found = finished_today([&one, &two].into_iter(), now, &zone);
        let shown: Vec<(&str, &str)> =
            found.iter().map(|done| (done.text.as_str(), done.agent.as_str())).collect();
        assert_eq!(
            shown,
            [("Newest", "import-backfill"), ("Recent", "album-covers"), ("Early", "album-covers")]
        );
        assert_eq!(clock(midnight as u64 + 14 * 3600 + 2 * 60, &zone), "14:02");
    }
}
