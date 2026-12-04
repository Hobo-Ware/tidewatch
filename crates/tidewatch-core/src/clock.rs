//! The wall clock as unix time, the one place the workspace asks for "now".

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Below this a gap between the wall clock and the steady clock is jitter, not sleep.
const SLEEP_MIN_MS: i64 = 2_000;

/// Milliseconds since the unix epoch, 0 when the clock is set before 1970.
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// Seconds since the unix epoch, 0 when the clock is set before 1970.
#[must_use]
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Finds stretches the Mac slept through: the steady clock stops during sleep, the wall clock
/// does not, so the gap between the two since the last reading is the sleep.
#[derive(Debug, Default)]
pub struct SleepClock {
    last: Option<(i64, Instant)>,
}

impl SleepClock {
    /// Milliseconds slept since the last call, 0 when none.
    pub fn slept_ms(&mut self, wall_ms: i64) -> i64 {
        let now = Instant::now();
        let slept = self.last.map_or(0, |(wall, at)| {
            let steady = i64::try_from(now.duration_since(at).as_millis()).unwrap_or(i64::MAX);
            sleep_gap(wall_ms - wall, steady)
        });
        self.last = Some((wall_ms, now));
        slept
    }
}

/// The part of a wall-clock step the steady clock did not see, when it is long enough to be sleep.
#[must_use]
pub fn sleep_gap(wall_ms: i64, steady_ms: i64) -> i64 {
    let gap = wall_ms - steady_ms;
    if gap >= SLEEP_MIN_MS { gap } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Y2020_MS: i64 = 1_577_836_800_000;

    #[test]
    fn only_a_wall_clock_step_the_steady_clock_missed_by_two_seconds_counts_as_sleep() {
        let cases =
            [(1_000, 1_000, 0), (3_000, 1_500, 0), (3_600_000, 1_000, 3_599_000), (-5_000, 10, 0)];
        for (wall, steady, want) in cases {
            assert_eq!(sleep_gap(wall, steady), want, "{wall} {steady}");
        }
        let mut clock = SleepClock::default();
        assert_eq!(clock.slept_ms(now_ms()), 0);
        assert_eq!(clock.slept_ms(now_ms()), 0);
    }

    #[test]
    fn both_readings_are_current_unix_time() {
        let (before, secs, after) = (now_ms(), now_secs(), now_ms());
        assert!(before > Y2020_MS);
        assert!(i64::try_from(secs).unwrap() * 1000 >= before - 1000);
        assert!(i64::try_from(secs).unwrap() * 1000 <= after);
    }

    #[test]
    fn milliseconds_never_go_backwards_between_two_reads() {
        let first = now_ms();
        assert!(now_ms() >= first);
    }
}
