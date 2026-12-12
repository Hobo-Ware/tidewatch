use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;

const SVG: &str =
    "<svg viewBox=\"0 0 64 64\"><circle cx=\"32\" cy=\"32\" r=\"20\" fill=\"#2dd4bf\"/></svg>";
const DARK: &str =
    "<svg viewBox=\"0 0 64 64\"><circle cx=\"32\" cy=\"32\" r=\"20\" fill=\"#2a2f3a\"/></svg>";
const SPILLING: &str =
    "<svg viewBox=\"0 0 64 64\"><rect width=\"64\" height=\"64\" fill=\"#2dd4bf\"/></svg>";

struct Fx {
    dir: tempfile::TempDir,
    ctx: egui::Context,
}

impl Fx {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().unwrap(), ctx: egui::Context::default() }
    }

    fn notes(&self) -> PathBuf {
        self.dir.path().join("notes.json")
    }

    fn file(&self) -> PathBuf {
        avatar_file_beside(&self.notes())
    }

    fn tick(&self, host: &mut Host, ids: &[u64]) {
        let notes = self.notes();
        let facts: Vec<Facts<'_>> =
            ids.iter().map(|id| Facts { id: *id, notes_file: &notes, words: None }).collect();
        host.tick(&facts, &self.ctx);
    }

    fn until_worded(&self, host: &mut Host, words: &str) {
        let notes = self.notes();
        let deadline = Instant::now() + Duration::from_secs(5);
        while host.get(1).is_none() && Instant::now() < deadline {
            host.tick(&[Facts { id: 1, notes_file: &notes, words: Some(words) }], &self.ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(host.get(1).is_some());
    }

    fn until(&self, host: &mut Host, id: u64, ready: impl Fn(&Host) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready(host) && Instant::now() < deadline {
            self.tick(host, &[id]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ready(host));
    }
}

#[test]
fn a_tab_shows_its_saved_avatar_once_the_file_is_read() {
    let fx = Fx::new();
    avatar_store::save(&fx.file(), &clean(SVG, "a dot").unwrap()).unwrap();
    let mut host = Host::new(true, false);
    fx.tick(&mut host, &[1]);
    assert!(host.get(1).is_none());
    fx.until(&mut host, 1, |host| host.get(1).is_some());
    assert_eq!(host.get(1).unwrap().reason, "a dot");
}

#[test]
fn a_tab_with_no_file_has_no_avatar_and_keeps_the_letter() {
    let fx = Fx::new();
    let mut host = Host::new(true, false);
    fx.tick(&mut host, &[1]);
    std::thread::sleep(Duration::from_millis(50));
    fx.tick(&mut host, &[1]);
    assert!(host.get(1).is_none());
}

#[test]
fn an_avatar_from_the_agent_replaces_what_was_there_and_a_late_read_does_not_win() {
    let fx = Fx::new();
    let mut host = Host::new(true, false);
    avatar_store::save(&fx.file(), &clean(SVG, "old").unwrap()).unwrap();
    fx.tick(&mut host, &[1]);
    host.arrived(1, clean(SVG, "new").unwrap());
    std::thread::sleep(Duration::from_millis(50));
    fx.tick(&mut host, &[1]);
    assert_eq!(host.get(1).unwrap().reason, "new");
}

#[test]
fn an_avatar_for_a_tab_that_is_not_open_is_dropped() {
    let mut host = Host::new(true, false);
    host.arrived(7, clean(SVG, "x").unwrap());
    assert!(host.get(7).is_none());
}

#[test]
fn use_letter_clears_the_tab_and_the_file() {
    let fx = Fx::new();
    avatar_store::save(&fx.file(), &clean(SVG, "a dot").unwrap()).unwrap();
    let mut host = Host::new(true, false);
    fx.until(&mut host, 1, |host| host.get(1).is_some());
    host.clear(1, &fx.notes(), &fx.ctx);
    assert!(host.get(1).is_none());
    let deadline = Instant::now() + Duration::from_secs(5);
    while fx.file().exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!fx.file().exists());
}

#[test]
fn use_letter_leaves_the_file_when_the_host_may_not_write() {
    let fx = Fx::new();
    avatar_store::save(&fx.file(), &clean(SVG, "a dot").unwrap()).unwrap();
    let mut host = Host::new(false, false);
    fx.until(&mut host, 1, |host| host.get(1).is_some());
    host.clear(1, &fx.notes(), &fx.ctx);
    std::thread::sleep(Duration::from_millis(50));
    assert!(fx.file().exists());
}

#[test]
fn a_closed_tab_takes_its_avatar_with_it() {
    let fx = Fx::new();
    let mut host = Host::new(true, true);
    fx.tick(&mut host, &[1]);
    assert!(host.get(1).is_some());
    fx.tick(&mut host, &[]);
    assert!(host.get(1).is_none());
}

#[test]
fn the_fake_switch_hands_out_the_icons_in_turn_and_writes_nothing() {
    let fx = Fx::new();
    let mut host = Host::new(true, true);
    fx.tick(&mut host, &[1, 2, 3, 4, 5, 6, 7, 8]);
    let reasons: Vec<_> = FAKE.iter().map(|(_, reason)| (*reason).to_owned()).collect();
    for id in [1, 2, 4, 5, 6, 7] {
        assert_eq!(host.get(id).unwrap().reason, reasons[(id - 1) as usize], "tab {id}");
    }
    assert!(host.get(3).is_none(), "the dark sample shows the letter");
    assert_eq!(host.get(8).unwrap().reason, reasons[0]);
    let mut unique = reasons.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), FAKE.len());
    host.clear(2, &fx.notes(), &fx.ctx);
    std::thread::sleep(Duration::from_millis(30));
    assert!(!fx.file().exists());
}

#[test]
fn every_fake_icon_but_the_dark_sample_passes_the_readability_check() {
    for (index, (svg, reason)) in FAKE.iter().enumerate() {
        let avatar = clean(svg, reason).unwrap_or_else(|e| panic!("{reason}: {e}"));
        assert_eq!(avatar.svg.matches("script").count(), 0);
        let readable = avatar_check::check(&avatar.svg);
        assert_eq!(readable.is_ok(), index != 2, "{reason}: {readable:?}");
    }
}

#[test]
fn a_saved_avatar_that_cannot_be_read_is_removed_and_the_picked_icon_takes_its_place() {
    for (what, svg) in [("dark on the plate", DARK), ("past the circle", SPILLING)] {
        let fx = Fx::new();
        avatar_store::save(&fx.file(), &clean(svg, "old").unwrap()).unwrap();
        let mut host = Host::new(true, false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while fx.file().exists() && Instant::now() < deadline {
            fx.tick(&mut host, &[1]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!fx.file().exists(), "{what}: the old file is gone");
        assert!(host.get(1).is_none(), "{what}: the letter shows");
        fx.until_worded(&mut host, "Fix the crash on startup");
        assert_eq!(host.get(1).unwrap().reason, avatar_fallback::REASON, "{what}");
    }
}

#[test]
fn a_host_that_writes_nothing_keeps_the_file_of_an_unreadable_avatar() {
    let fx = Fx::new();
    avatar_store::save(&fx.file(), &clean(DARK, "old").unwrap()).unwrap();
    let mut host = Host::new(false, false);
    for _ in 0..40 {
        fx.tick(&mut host, &[1]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(host.get(1).is_none());
    assert!(fx.file().exists());
}

#[test]
fn the_fake_switch_value_picks_the_mockups_or_the_bundled_icons() {
    let cases = [
        (None, Fake::Off),
        (Some(""), Fake::Off),
        (Some("0"), Fake::Off),
        (Some("1"), Fake::Mockups),
        (Some("icons"), Fake::Icons),
    ];
    for (value, want) in cases {
        assert_eq!(fake_mode_of(value), want, "{value:?}");
    }
}

#[test]
fn every_fake_bundled_icon_is_drawn_in_its_own_color_and_reads_on_the_plate() {
    let reasons: Vec<_> = FAKE_ICONS.iter().map(|(_, _, reason)| *reason).collect();
    let mut unique = reasons.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), FAKE_ICONS.len());
    for (index, (icon, color, reason)) in FAKE_ICONS.iter().enumerate() {
        let face = fake_icon_face(index).unwrap_or_else(|| panic!("{icon} in {color}"));
        assert_eq!(face.reason, *reason);
        assert!(face.svg.contains(&avatar_icons::color_hex(color).unwrap()), "{icon}");
    }
    assert_eq!(
        fake_icon_face(FAKE_ICONS.len()).map(|f| f.reason.clone()),
        Some(FAKE_ICONS[0].2.to_owned())
    );
}

fn marker(fx: &Fx) -> PathBuf {
    avatar_asked_file_beside(&fx.notes())
}

#[test]
fn draw_avatar_leaves_the_marker_that_keeps_the_next_prompt_from_asking_again() {
    let fx = Fx::new();
    let mut host = Host::new(true, false);
    host.mark_asked(&fx.notes(), &fx.ctx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !marker(&fx).exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        host.tick(&[], &fx.ctx);
    }
    assert!(marker(&fx).exists());
}

#[test]
fn a_host_that_writes_nothing_leaves_no_marker() {
    let fx = Fx::new();
    let mut host = Host::new(false, false);
    host.mark_asked(&fx.notes(), &fx.ctx);
    std::thread::sleep(Duration::from_millis(100));
    host.tick(&[], &fx.ctx);
    assert!(!marker(&fx).exists());
}

#[test]
fn no_tab_is_exempt_from_the_ask_except_every_tab_in_a_host_that_writes_nothing() {
    let fx = Fx::new();
    let notes = fx.notes();
    let facts = [1, 2].map(|id| Facts { id, notes_file: &notes, words: None });
    assert_eq!(Host::new(true, false).exempt_from_ask(&facts), Vec::<u64>::new());
    assert_eq!(Host::new(false, false).exempt_from_ask(&facts), [1, 2]);
}

fn save_goal(fx: &Fx, goal: &str) {
    let text = format!("# Goal\n{goal}\n\n## Status\nstate: working\n");
    let ledger = tidewatch_core::progress::Ledger::parse(&text);
    let progress = tidewatch_core::paths::progress_file_beside(&fx.notes());
    tidewatch_core::progress_store::save(&progress, &ledger).unwrap();
}

fn settle_jobs(fx: &Fx, host: &mut Host, ids: &[u64]) {
    for _ in 0..20 {
        fx.tick(host, ids);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_tab_on_its_letter_with_a_goal_gets_the_icon_picked_from_it_at_once() {
    let fx = Fx::new();
    save_goal(&fx, "Fix the crash on startup");
    let mut host = Host::new(true, false);
    fx.until(&mut host, 1, |host| host.get(1).is_some());
    let want = avatar_fallback::face("Fix the crash on startup").unwrap();
    assert_eq!(**host.get(1).unwrap(), want);
    assert_eq!(avatar_store::load(&fx.file()), Some(want));
}

#[test]
fn the_first_message_draws_the_icon_at_once_even_right_after_a_check_that_found_no_words() {
    let fx = Fx::new();
    let mut host = Host::new(true, false);
    settle_jobs(&fx, &mut host, &[1]);
    assert!(host.get(1).is_none(), "nothing to pick from yet");
    fx.until_worded(&mut host, "Fix the crash on startup");
    let want = avatar_fallback::face("Fix the crash on startup").unwrap();
    assert_eq!(**host.get(1).unwrap(), want);
    assert_eq!(avatar_store::load(&fx.file()), Some(want));
}

#[test]
fn a_host_that_writes_nothing_never_gets_the_fallback_icon() {
    let fx = Fx::new();
    save_goal(&fx, "Fix the crash on startup");
    let mut screenshot = Host::new(false, false);
    settle_jobs(&fx, &mut screenshot, &[1]);
    assert!(screenshot.get(1).is_none());
    assert!(!fx.file().exists());
}

#[test]
fn use_letter_keeps_the_letter_for_good_and_a_later_set_avatar_replaces_the_fallback() {
    let fx = Fx::new();
    save_goal(&fx, "Fix the crash on startup");
    let mut host = Host::new(true, false);
    fx.until(&mut host, 1, |host| host.get(1).is_some());
    host.arrived(1, clean(SVG, "the agent's own").unwrap());
    assert_eq!(host.get(1).unwrap().reason, "the agent's own");

    host.clear(1, &fx.notes(), &fx.ctx);
    settle_jobs(&fx, &mut host, &[1]);
    assert!(host.get(1).is_none());

    let mut restarted = Host::new(true, false);
    settle_jobs(&fx, &mut restarted, &[1]);
    assert!(restarted.get(1).is_none());
    assert!(!fx.file().exists());
}
