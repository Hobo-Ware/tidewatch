//! The repaint a deadline needs: a little after the moment, so the frame lands past it.

use std::time::Duration;

pub(crate) const WAKE_SLACK_S: f64 = 0.02;

const AGE_STEP: Duration = Duration::from_secs(60);

/// Keeps labels such as `2m ago` true on a screen where nothing else happens.
pub(crate) fn keep_ages_fresh(ctx: &egui::Context) {
    ctx.request_repaint_after(AGE_STEP);
}

pub(crate) fn request_wake(ctx: &egui::Context, secs: f64) {
    ctx.request_repaint_after(wake_delay(secs));
}

fn wake_delay(secs: f64) -> Duration {
    Duration::from_secs_f64(secs + WAKE_SLACK_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_is_the_wait_plus_the_slack() {
        let cases = [(0.0, 20), (0.5, 520), (1.0, 1020), (29.98, 30_000)];
        for (secs, millis) in cases {
            assert_eq!(wake_delay(secs).as_millis(), millis, "wait {secs}");
        }
    }

    #[test]
    fn ages_ask_for_one_frame_a_minute() {
        use std::sync::{Arc, Mutex};

        let ctx = egui::Context::default();
        let waits = Arc::new(Mutex::new(Vec::new()));
        let seen = waits.clone();
        ctx.set_request_repaint_callback(move |info| seen.lock().unwrap().push(info.delay));
        keep_ages_fresh(&ctx);
        let waits = waits.lock().unwrap();
        assert_eq!(waits.len(), 1);
        assert_eq!(waits[0].as_secs_f64().round(), 60.0, "egui takes a frame off the wait");
    }
}
