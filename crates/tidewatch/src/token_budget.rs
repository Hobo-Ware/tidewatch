//! What the token budget says on screen (pure, table-tested): a tab's tokens and cost for its
//! tooltip and its Overview card, the plan limit meters of the status bar, and the tokens mark with
//! how full the tab's context window is.

use jiff::tz::TimeZone;
use tidewatch_core::save_mode::{PlanLimits, THRESHOLD_PCT, Which, Window};
use tidewatch_core::statusline::Context;
use tidewatch_core::token_usage::{self, Share, Tally};

const MINUTE_MS: i64 = 60_000;
const FIVE_HOUR: &str = "5h";
const WEEK: &str = "week";
const WIDEST_COUNTDOWN: &str = "4h 59m";
const MIN_COST_USD: f64 = 0.005;
const SAVING_TIP: &str = "Save mode is on: Auto sends, reminders and new Meeseeks wait until the limit resets. Turn it off in Settings, General.";
const SAVE_OFF_TIP: &str =
    "Save mode is off, so Tidewatch keeps sending. Turn it on in Settings, General.";

/// A tab's tokens: the short form for a card and the lines of its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabTokens {
    pub(crate) short: String,
    pub(crate) tip: String,
}

pub(crate) fn tab_tokens(tally: &Tally, share: Share) -> Option<TabTokens> {
    let short = token_usage::short(tally)?;
    let summary = token_usage::summary(tally)?;
    let tip = match token_usage::share_line(share) {
        Some(line) => format!("{summary}\n{line}"),
        None => summary,
    };
    Some(TabTokens { short, tip })
}

/// The two meters at the right of the status bar, one per window whose reading is current.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Meter {
    /// Which window it is, steady while the label counts down.
    pub(crate) key: String,
    pub(crate) label: String,
    /// The widest the label gets, so the track stays put as the countdown changes.
    pub(crate) widest: String,
    pub(crate) percent: u8,
    /// The window is at the save-mode threshold: the fill is drawn in the warning ink.
    pub(crate) hot: bool,
    pub(crate) tip: String,
}

impl Meter {
    pub(crate) fn fraction(&self) -> f32 {
        f32::from(self.percent) / 100.0
    }

    pub(crate) fn percent_text(&self) -> String {
        format!("{}%", self.percent)
    }
}

/// `2h 10m`, `45m`: how long until a reset, never `0m`.
fn resets_in(resets_at_ms: i64, now_ms: i64) -> String {
    let minutes = ((resets_at_ms - now_ms).max(0) + MINUTE_MS - 1) / MINUTE_MS;
    let minutes = minutes.max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

/// The five-hour meter's label: the time left to its reset, or `5h` while none is ahead.
fn five_hour_label(resets_at_ms: Option<i64>, now_ms: i64) -> String {
    match resets_at_ms {
        Some(at) if at > now_ms => resets_in(at, now_ms),
        _ => FIVE_HOUR.to_owned(),
    }
}

/// How long until the five-hour countdown shows another minute, while its meter counts down.
pub(crate) fn next_label_change_ms(limits: Option<PlanLimits>, now_ms: i64) -> Option<i64> {
    let (_, window) =
        limits?.current(now_ms).into_iter().find(|(which, _)| *which == Which::FiveHour)?;
    let left = window.resets_at_ms? - now_ms;
    Some((left - 1) % MINUTE_MS + 1)
}

/// When a paused agent goes on, in the local zone: `continues 23:00` today, `continues Thu 14:00`
/// on a later day. `None` when no window says.
pub(crate) fn continues_at(
    limits: Option<PlanLimits>,
    now_ms: i64,
    zone: &TimeZone,
) -> Option<String> {
    let at = limits?.paused_until(now_ms)?;
    let when = jiff::Timestamp::from_millisecond(at).ok()?.to_zoned(zone.clone());
    let now = jiff::Timestamp::from_millisecond(now_ms).ok()?.to_zoned(zone.clone());
    let format = if when.date() == now.date() { "%H:%M" } else { "%a %H:%M" };
    Some(format!("continues {}", when.strftime(format)))
}

/// `Work has 70% left`: of the accounts other than `current`, the one whose five-hour window has
/// the most room, when it has any. `others` are `(account id, name, limits)`; `None` is the CLI's
/// own sign-in.
pub(crate) fn most_room(
    current: Option<&str>,
    others: &[(Option<String>, String, PlanLimits)],
    now_ms: i64,
) -> Option<String> {
    others
        .iter()
        .filter(|(id, _, _)| id.as_deref() != current)
        .filter_map(|(_, name, limits)| {
            let (_, window) =
                limits.current(now_ms).into_iter().find(|(which, _)| *which == Which::FiveHour)?;
            let left = (100.0 - window.used_pct.clamp(0.0, 100.0)).floor() as u8;
            (left > 0).then_some((left, name))
        })
        .max_by_key(|(left, _)| *left)
        .map(|(left, name)| format!("{name} has {left}% left"))
}

/// `Thu 14:00` in the local zone.
fn resets_on(resets_at_ms: i64, zone: &TimeZone) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(resets_at_ms).ok()?.to_zoned(zone.clone());
    Some(at.strftime("%a %H:%M").to_string())
}

fn meter(which: Which, window: Window, save_mode_on: bool, now_ms: i64, zone: &TimeZone) -> Meter {
    let percent = window.used_pct.floor().clamp(0.0, 100.0) as u8;
    let hot = window.used_pct >= THRESHOLD_PCT;
    let (key, label, widest, name) = match which {
        Which::FiveHour => (
            FIVE_HOUR,
            five_hour_label(window.resets_at_ms, now_ms),
            WIDEST_COUNTDOWN,
            "5-hour limit",
        ),
        Which::Week => (WEEK, WEEK.to_owned(), WEEK, "Week limit"),
    };
    let reset = window.resets_at_ms.and_then(|at| match which {
        Which::FiveHour => Some(format!("resets in {}", resets_in(at, now_ms))),
        Which::Week => resets_on(at, zone).map(|when| format!("resets {when}")),
    });
    let first = match reset {
        Some(reset) => format!("{name} {percent}%, {reset}"),
        None => format!("{name} {percent}%"),
    };
    let save = match (hot, save_mode_on) {
        (true, true) => SAVING_TIP.to_owned(),
        (true, false) => SAVE_OFF_TIP.to_owned(),
        (false, _) => format!("Save mode starts at {THRESHOLD_PCT}% of a limit."),
    };
    Meter {
        key: key.to_owned(),
        label,
        widest: widest.to_owned(),
        percent,
        hot,
        tip: format!("{first}\n{save}"),
    }
}

/// The five-hour meter of each named account, its name in the label: `Work 2h 10m`.
pub(crate) fn account_meters(
    accounts: &[(String, PlanLimits)],
    save_mode_on: bool,
    now_ms: i64,
    zone: &TimeZone,
) -> Vec<Meter> {
    accounts
        .iter()
        .filter_map(|(name, limits)| {
            let (_, window) =
                limits.current(now_ms).into_iter().find(|(which, _)| *which == Which::FiveHour)?;
            let plain = meter(Which::FiveHour, window, save_mode_on, now_ms, zone);
            Some(Meter {
                key: format!("account {name}"),
                label: format!("{name} {}", plain.label),
                widest: format!("{name} {WIDEST_COUNTDOWN}"),
                tip: format!("{name}: {}", plain.tip),
                ..plain
            })
        })
        .collect()
}

/// Every window whose reading is current, five-hour first.
pub(crate) fn meters(
    limits: Option<PlanLimits>,
    save_mode_on: bool,
    now_ms: i64,
    zone: &TimeZone,
) -> Vec<Meter> {
    limits
        .map_or_default(|limits| limits.current(now_ms))
        .into_iter()
        .map(|(which, window)| meter(which, window, save_mode_on, now_ms, zone))
        .collect()
}

/// `$20.51 this session`.
pub(crate) fn cost_line(cost_usd: f64) -> String {
    format!("${cost_usd:.2} this session")
}

fn context_percent(context: Context) -> u8 {
    context.used_pct.floor().clamp(0.0, 100.0) as u8
}

/// `Context 38% full · 380k of 1M tokens`, or `Context 38% full` with no counts.
pub(crate) fn context_line(context: Context) -> String {
    let percent = context_percent(context);
    match (context.used_tokens, context.size) {
        (Some(used), Some(size)) => format!(
            "Context {percent}% full \u{b7} {} of {} tokens",
            token_usage::compact(used),
            token_usage::compact(size)
        ),
        _ => format!("Context {percent}% full"),
    }
}

/// The lines of a tab's tooltip about what it spent: its tokens, how full its context is, then its
/// cost once it is a cent.
pub(crate) fn tab_tip(
    tab: Option<&TabTokens>,
    cost_usd: Option<f64>,
    context: Option<Context>,
) -> Option<String> {
    let cost = cost_usd.filter(|cost| *cost >= MIN_COST_USD);
    let lines: Vec<String> = tab
        .map(|tab| tab.tip.clone())
        .into_iter()
        .chain(context.map(context_line))
        .chain(cost.map(cost_line))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The one mark at the left of the status bar: the active tab's tokens and context fill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) text: String,
    pub(crate) tip: String,
}

pub(crate) fn bar_mark(
    tab: Option<&TabTokens>,
    cost_usd: Option<f64>,
    context: Option<Context>,
) -> Option<Mark> {
    let parts: Vec<String> = tab
        .map(|tab| tab.short.clone())
        .into_iter()
        .chain(context.map(|context| format!("{}% context", context_percent(context))))
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some(Mark { text: parts.join(" \u{b7} "), tip: tab_tip(tab, cost_usd, context)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::token_usage::Usage;

    const NOW: i64 = 1_793_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn window(used_pct: f64, resets_in_ms: i64) -> Window {
        Window { used_pct, resets_at_ms: Some(NOW + resets_in_ms) }
    }

    fn tally() -> Tally {
        Tally {
            total: Usage {
                input: 2_000,
                cache_read: 1_100_000,
                cache_write: 40_000,
                output: 58_000,
            },
            calls: 40,
            turn_count: 18,
            turns: Vec::new(),
        }
    }

    #[test]
    fn a_tab_with_tokens_has_a_short_form_and_a_tooltip_that_adds_what_tidewatch_cost() {
        assert_eq!(tab_tokens(&Tally::default(), Share::default()), None);
        let plain = tab_tokens(&tally(), Share::default()).unwrap();
        assert_eq!(plain.short, "1.2M tokens");
        assert_eq!(plain.tip, "1.2M tokens \u{b7} 96% cached \u{b7} 18 turns");
        let share = Share { messages: 4, usage: Usage { output: 14_000, ..Usage::default() } };
        let with = tab_tokens(&tally(), share).unwrap();
        assert_eq!(
            with.tip,
            "1.2M tokens \u{b7} 96% cached \u{b7} 18 turns\nTidewatch cost this tab 14k tokens (4 messages)"
        );
    }

    #[test]
    fn a_reset_is_counted_down_in_hours_and_minutes_and_is_never_zero() {
        let cases = [
            (2 * HOUR + 10 * 60_000, "2h 10m"),
            (HOUR, "1h"),
            (45 * 60_000, "45m"),
            (59 * 60_000 + 1, "1h"),
            (1_000, "1m"),
            (0, "1m"),
            (-5, "1m"),
        ];
        for (ahead, want) in cases {
            assert_eq!(resets_in(NOW + ahead, NOW), want, "{ahead}");
        }
    }

    #[test]
    fn a_week_reset_reads_as_a_weekday_and_a_clock_in_the_zone() {
        assert_eq!(resets_on(NOW + 3 * 24 * HOUR, &TimeZone::UTC).as_deref(), Some("Thu 07:33"));
        assert_eq!(resets_on(NOW + 25 * HOUR, &TimeZone::UTC).as_deref(), Some("Tue 08:33"));
    }

    fn both(five: f64, week: f64) -> PlanLimits {
        PlanLimits {
            five_hour: Some(window(five, 2 * HOUR + 10 * 60_000)),
            week: Some(window(week, 3 * 24 * HOUR)),
        }
    }

    #[test]
    fn each_current_window_is_a_meter_with_its_percent_and_its_reset_in_the_tooltip() {
        let utc = TimeZone::UTC;
        let got = meters(Some(both(31.4, 70.0)), true, NOW, &utc);
        assert_eq!(
            got.iter().map(|m| (m.label.as_str(), m.percent_text(), m.hot)).collect::<Vec<_>>(),
            [("2h 10m", "31%".to_owned(), false), ("week", "70%".to_owned(), false)]
        );
        assert_eq!(
            got.iter().map(|m| (m.key.as_str(), m.widest.as_str())).collect::<Vec<_>>(),
            [("5h", "4h 59m"), ("week", "week")]
        );
        assert_eq!(
            got[0].tip,
            "5-hour limit 31%, resets in 2h 10m\nSave mode starts at 80% of a limit."
        );
        assert_eq!(
            got[1].tip,
            "Week limit 70%, resets Thu 07:33\nSave mode starts at 80% of a limit."
        );
        assert_eq!(got[0].fraction(), 0.31);
    }

    #[test]
    fn a_window_with_no_reading_or_a_reset_in_the_past_has_no_meter() {
        let utc = TimeZone::UTC;
        assert_eq!(meters(None, true, NOW, &utc), Vec::<Meter>::new());
        assert_eq!(meters(Some(PlanLimits::default()), true, NOW, &utc), Vec::<Meter>::new());
        let week_only = PlanLimits { five_hour: None, week: both(0.0, 12.0).week };
        assert_eq!(meters(Some(week_only), true, NOW, &utc).len(), 1);
        let stale = PlanLimits {
            five_hour: Some(window(99.0, -HOUR)),
            week: Some(window(50.0, 3 * 24 * HOUR)),
        };
        let got = meters(Some(stale), true, NOW, &utc);
        assert_eq!(got.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["week"]);
    }

    #[test]
    fn a_paused_agent_hears_which_other_account_has_the_most_room() {
        let full = PlanLimits { five_hour: Some(window(100.0, HOUR)), week: None };
        let others = [
            (None, "Own sign-in".to_owned(), both(90.0, 10.0)),
            (Some("work".to_owned()), "Work".to_owned(), both(30.4, 10.0)),
            (Some("side".to_owned()), "Side".to_owned(), full),
        ];
        assert_eq!(most_room(None, &others, NOW).as_deref(), Some("Work has 69% left"));
        assert_eq!(
            most_room(Some("work"), &others, NOW).as_deref(),
            Some("Own sign-in has 10% left")
        );
        assert_eq!(most_room(None, &others[2..], NOW), None, "a full account offers no room");
    }

    #[test]
    fn each_named_account_shows_its_own_five_hour_meter_with_its_name() {
        let utc = TimeZone::UTC;
        let stale = PlanLimits { five_hour: Some(window(99.0, -HOUR)), week: None };
        let accounts = [("Work".to_owned(), both(62.0, 10.0)), ("Side".to_owned(), stale)];
        let got = account_meters(&accounts, true, NOW, &utc);
        assert_eq!(
            got.iter().map(|m| (m.label.as_str(), m.percent)).collect::<Vec<_>>(),
            [("Work 2h 10m", 62)]
        );
        assert_eq!(got[0].widest, "Work 4h 59m");
        assert!(got[0].tip.starts_with("Work: 5-hour limit 62%"), "{}", got[0].tip);
    }

    #[test]
    fn the_five_hour_label_counts_down_to_its_reset_and_reads_5h_without_one_ahead() {
        let cases = [
            (Some(NOW + 4 * HOUR + 59 * 60_000 + 30_000), "5h"),
            (Some(NOW + 4 * HOUR + 59 * 60_000), "4h 59m"),
            (Some(NOW + HOUR + 16 * 60_000), "1h 16m"),
            (Some(NOW + 42 * 60_000), "42m"),
            (Some(NOW + 1), "1m"),
            (Some(NOW), "5h"),
            (Some(NOW - HOUR), "5h"),
            (None, "5h"),
        ];
        for (at, want) in cases {
            assert_eq!(five_hour_label(at, NOW), want, "{at:?}");
        }
        let limits = |at: Option<i64>| PlanLimits {
            five_hour: Some(Window { used_pct: 31.0, resets_at_ms: at }),
            week: both(0.0, 12.0).week,
        };
        let labels = |at| {
            meters(Some(limits(at)), true, NOW, &TimeZone::UTC)
                .into_iter()
                .map(|m| m.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(Some(NOW + 42 * 60_000)), ["42m", "week"]);
        assert_eq!(labels(None), ["5h", "week"]);
    }

    #[test]
    fn the_next_wake_lands_where_the_countdown_shows_another_minute() {
        let five = |at: Option<i64>| PlanLimits {
            five_hour: Some(Window { used_pct: 31.0, resets_at_ms: at }),
            week: both(0.0, 12.0).week,
        };
        let cases = [
            (Some(five(Some(NOW + HOUR + 16 * 60_000))), Some(60_000)),
            (Some(five(Some(NOW + HOUR + 16 * 60_000 + 1))), Some(1)),
            (Some(five(Some(NOW + 42 * 60_000 + 59_999))), Some(59_999)),
            (Some(five(Some(NOW + 30_000))), Some(30_000)),
            (Some(five(Some(NOW))), None),
            (Some(five(Some(NOW - HOUR))), None),
            (Some(five(None)), None),
            (Some(PlanLimits { five_hour: None, week: both(0.0, 12.0).week }), None),
            (None, None),
        ];
        for (limits, want) in cases {
            assert_eq!(next_label_change_ms(limits, NOW), want, "{limits:?}");
        }
        let at = NOW + HOUR + 16 * 60_000 + 1;
        let before = five_hour_label(Some(at), NOW);
        let wake = next_label_change_ms(Some(five(Some(at))), NOW).unwrap();
        assert_eq!(five_hour_label(Some(at), NOW + wake - 1), before);
        assert_ne!(five_hour_label(Some(at), NOW + wake), before);
    }

    #[test]
    fn a_meter_turns_hot_at_the_save_mode_threshold_and_says_what_save_mode_does() {
        let utc = TimeZone::UTC;
        let cases = [(79.9, false), (80.0, true), (84.0, true), (100.0, true)];
        for (used, hot) in cases {
            let got = meters(Some(both(10.0, used)), true, NOW, &utc);
            assert_eq!((got[0].hot, got[1].hot), (false, hot), "{used}");
        }
        let on = meters(Some(both(10.0, 84.0)), true, NOW, &utc);
        assert_eq!(on[1].tip.lines().nth(1), Some(SAVING_TIP));
        let off = meters(Some(both(10.0, 84.0)), false, NOW, &utc);
        assert_eq!(off[1].tip.lines().nth(1), Some(SAVE_OFF_TIP));
        assert_eq!(on[1].percent_text(), "84%");
    }

    #[test]
    fn a_percent_shows_whole_and_never_rounds_up_into_the_next_threshold() {
        let utc = TimeZone::UTC;
        let got = meters(Some(both(79.99, 100.4)), true, NOW, &utc);
        assert_eq!((got[0].percent, got[0].hot), (79, false));
        assert_eq!(got[1].percent, 100);
    }

    #[test]
    fn a_window_without_a_reset_time_has_a_tooltip_of_its_percent_alone() {
        let limits = PlanLimits {
            five_hour: Some(Window { used_pct: 40.0, resets_at_ms: None }),
            week: None,
        };
        let got = meters(Some(limits), true, NOW, &TimeZone::UTC);
        assert_eq!(got[0].tip.lines().next(), Some("5-hour limit 40%"));
    }

    #[test]
    fn the_cost_reads_in_dollars_and_cents_and_joins_the_tokens_in_a_tab_tooltip() {
        assert_eq!(cost_line(20.514), "$20.51 this session");
        assert_eq!(cost_line(0.004), "$0.00 this session");
        let tab = tab_tokens(&tally(), Share::default()).unwrap();
        assert_eq!(
            tab_tip(Some(&tab), Some(20.51), None).as_deref(),
            Some("1.2M tokens \u{b7} 96% cached \u{b7} 18 turns\n$20.51 this session")
        );
        assert_eq!(tab_tip(None, Some(1.0), None).as_deref(), Some("$1.00 this session"));
        assert_eq!(tab_tip(Some(&tab), None, None).as_deref(), Some(tab.tip.as_str()));
        assert_eq!(tab_tip(None, None, None), None);
        assert_eq!(tab_tip(None, Some(0.0), None), None, "a fresh session has cost nothing yet");
        assert_eq!(tab_tip(Some(&tab), Some(0.004), None).as_deref(), Some(tab.tip.as_str()));
    }

    #[test]
    fn the_bar_shows_the_active_tabs_tokens_with_its_cost_in_the_tooltip_or_nothing() {
        assert_eq!(bar_mark(None, Some(3.0), None), None);
        let tab = tab_tokens(&tally(), Share::default()).unwrap();
        let mark = bar_mark(Some(&tab), None, None).unwrap();
        assert_eq!((mark.text.as_str(), mark.tip.as_str()), ("1.2M tokens", tab.tip.as_str()));
        let priced = bar_mark(Some(&tab), Some(20.51), None).unwrap();
        assert_eq!(priced.tip.lines().last(), Some("$20.51 this session"));
    }

    fn context(used_pct: f64, used: Option<u64>, size: Option<u64>) -> Context {
        Context { used_pct, used_tokens: used, size }
    }

    #[test]
    fn the_context_line_names_the_fill_and_the_counts_when_known() {
        let cases = [
            (
                context(38.4, Some(384_000), Some(1_000_000)),
                "Context 38% full \u{b7} 384k of 1M tokens",
            ),
            (
                context(12.0, Some(24_000), Some(200_000)),
                "Context 12% full \u{b7} 24k of 200k tokens",
            ),
            (context(99.9, None, Some(200_000)), "Context 99% full"),
            (context(0.0, Some(0), None), "Context 0% full"),
        ];
        for (context, want) in cases {
            assert_eq!(context_line(context), want);
        }
    }

    #[test]
    fn the_bar_shows_the_context_fill_beside_the_tokens_and_its_line_in_the_tooltip() {
        let tab = tab_tokens(&tally(), Share::default()).unwrap();
        let fill = context(38.0, Some(380_000), Some(1_000_000));
        let mark = bar_mark(Some(&tab), Some(20.51), Some(fill)).unwrap();
        assert_eq!(mark.text, "1.2M tokens \u{b7} 38% context");
        assert_eq!(
            mark.tip.lines().collect::<Vec<_>>(),
            [tab.tip.as_str(), "Context 38% full \u{b7} 380k of 1M tokens", "$20.51 this session"]
        );
        let alone = bar_mark(None, None, Some(fill)).unwrap();
        assert_eq!(alone.text, "38% context");
        assert_eq!(alone.tip, "Context 38% full \u{b7} 380k of 1M tokens");
    }

    #[test]
    fn a_paused_agent_continues_at_the_full_windows_reset_said_with_a_day_only_when_not_today() {
        let utc = TimeZone::UTC;
        let full_five = PlanLimits {
            five_hour: Some(Window { used_pct: 100.0, resets_at_ms: Some(NOW + 2 * HOUR) }),
            week: Some(Window { used_pct: 40.0, resets_at_ms: Some(NOW + 3 * 24 * HOUR) }),
        };
        let full_week = PlanLimits {
            five_hour: Some(Window { used_pct: 100.0, resets_at_ms: Some(NOW + 2 * HOUR) }),
            week: Some(Window { used_pct: 100.0, resets_at_ms: Some(NOW + 25 * HOUR) }),
        };
        let none_full = PlanLimits {
            five_hour: Some(Window { used_pct: 80.0, resets_at_ms: Some(NOW + HOUR) }),
            week: None,
        };
        let cases = [
            (Some(full_five), Some("continues 09:33")),
            (Some(full_week), Some("continues Tue 08:33")),
            (Some(none_full), Some("continues 08:33")),
            (Some(PlanLimits::default()), None),
            (None, None),
        ];
        for (limits, want) in cases {
            assert_eq!(continues_at(limits, NOW, &utc).as_deref(), want, "{limits:?}");
        }
    }
}
