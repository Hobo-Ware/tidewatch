use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, pos2, vec2};
use jiff::tz::TimeZone;
use tidewatch_core::job::{Agent, JobState, Report};

use super::*;
use crate::job_glue::fake_board;
use crate::job_model::cards;

const NOW: i64 = 1_760_875_200_000;

struct Frame {
    ctx: egui::Context,
    cards: Vec<Card>,
    width: f32,
    texts: Vec<(String, Rect)>,
    height: f32,
}

fn collect(shape: &Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(text) => out.push((
            text.galley.text().to_owned(),
            Rect::from_min_size(text.pos, text.galley.size()),
        )),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
        _ => {}
    }
}

impl Frame {
    fn new(cards: Vec<Card>, width: f32) -> Self {
        let mut frame = Self {
            ctx: crate::fonts::test_context(),
            cards,
            width,
            texts: Vec::new(),
            height: 0.0,
        };
        frame.run(Vec::new());
        frame.run(Vec::new());
        frame
    }

    fn run(&mut self, events: Vec<Event>) -> Option<(u64, String)> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width + 40.0, 900.0))),
            events,
            focused: true,
            ..RawInput::default()
        };
        let (cards, width) = (&self.cards, self.width);
        let mut asked = None;
        let mut height = 0.0;
        let output = self.ctx.run_ui(raw, |ui| {
            ui.set_max_width(width);
            let top = ui.cursor().top();
            asked = show(ui, width, false, cards);
            height = ui.cursor().top() - top;
        });
        self.height = height;
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
        asked
    }

    fn center_of(&self, text: &str) -> Pos2 {
        self.texts
            .iter()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text}: {:?}", self.texts))
            .1
            .center()
    }

    fn click(&mut self, at: Pos2) -> Option<(u64, String)> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.run(vec![Event::PointerMoved(at)]);
        self.run(vec![button(true)]);
        self.run(vec![button(false)])
    }
}

#[test]
fn the_mockup_cards_say_what_the_mockup_says() {
    let frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), 400.0);
    for want in [
        "Backfill orders",
        "21.1%",
        "12,431 of 58,650 rows",
        "7.76 rows/s \u{b7} 1h 39m left \u{b7} 30m 00s elapsed",
        "PR checks",
        "3 of 5 checks",
        "Import users stuck at 97% for 6m",
        "Ask agent",
        "Worktree setup",
        "Deploy staging",
        "14m 00s left",
        "cargo test",
        "2,246 passed \u{b7} 4m",
    ] {
        assert!(frame.texts.iter().any(|(text, _)| text == want), "{want}: {:?}", frame.texts);
    }
}

#[test]
fn no_card_ever_says_estimating_or_a_bare_zero() {
    for width in [240.0, 400.0] {
        let frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), width);
        for (text, _) in &frame.texts {
            assert!(!text.contains("estimating") && !text.contains("ETA"), "{text:?}");
            assert!(!matches!(text.as_str(), "0" | "0%" | "0.0%" | "0s"), "{text:?}");
        }
    }
}

#[test]
fn ask_agent_hands_back_the_job_and_its_message() {
    let mut frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), 400.0);
    let at = frame.center_of("Ask agent");
    let (job, message) = frame.click(at).expect("a click on the button asks");
    assert_eq!(message, "Import users has not moved for 6m. Check on it.");
    let stalled = frame.cards.iter().find_map(|card| match card {
        Card::Stalled(card) => Some(card.id),
        _ => None,
    });
    assert_eq!(Some(job), stalled);
}

#[test]
fn a_click_anywhere_else_asks_nothing() {
    let mut frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), 400.0);
    let at = frame.center_of("Backfill orders");
    assert_eq!(frame.click(at), None);
}

#[test]
fn no_text_overlaps_at_any_width_from_narrow_to_wide() {
    for width in [180.0, 240.0, 320.0, 400.0, 600.0] {
        let frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), width);
        for (index, (a, rect_a)) in frame.texts.iter().enumerate() {
            for (b, rect_b) in &frame.texts[index + 1..] {
                let overlap = rect_a.intersect(*rect_b);
                assert!(
                    overlap.width() < 1.0 || overlap.height() < 1.0,
                    "{a:?} over {b:?} at {width}"
                );
            }
            assert!(rect_a.right() <= width + 41.0, "{a:?} runs out at {width}");
        }
    }
}

#[test]
fn a_card_for_every_kind_takes_height_and_nothing_means_none() {
    let none = Frame::new(Vec::new(), 400.0);
    assert_eq!(none.height, 0.0);
    let mut board = fake_board(NOW);
    let all = Frame::new(cards(&board, NOW, Agent::Working, &TimeZone::UTC), 400.0);
    board.remove_finished();
    let without_finished = Frame::new(cards(&board, NOW, Agent::Working, &TimeZone::UTC), 400.0);
    assert!(all.height > without_finished.height);
    assert!(without_finished.height > 150.0);
}

#[test]
fn a_failed_job_reads_failed_in_its_line() {
    let mut board = tidewatch_core::job::JobBoard::default();
    board.report(&Report { state: Some(JobState::Failed), ..Report::named("lint") }, NOW);
    let frame = Frame::new(cards(&board, NOW + 61_000, Agent::Working, &TimeZone::UTC), 400.0);
    assert!(frame.texts.iter().any(|(text, _)| text == "failed \u{b7} 0s"), "{:?}", frame.texts);
}

#[test]
fn a_job_with_no_total_is_one_short_line_with_its_name_and_time() {
    let mut board = tidewatch_core::job::JobBoard::default();
    board.report(&Report::named("Worktree setup"), NOW);
    let frame = Frame::new(cards(&board, NOW + 90_000, Agent::Working, &TimeZone::UTC), 400.0);
    let names: Vec<_> = frame.texts.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(names, ["Worktree setup", "1m"]);
    assert!(frame.height < 30.0, "{}", frame.height);
}

#[test]
fn the_card_after_the_stalled_one_starts_below_it() {
    let mut frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), 400.0);
    frame.run(Vec::new());
    let ask = frame.texts.iter().find(|(text, _)| text == "Ask agent").unwrap().1;
    let finished = frame.texts.iter().find(|(text, _)| text == "cargo test").unwrap().1;
    assert!(finished.top() > ask.bottom() + 8.0, "{finished:?} under {ask:?}");
}

#[test]
fn a_done_agents_board_has_no_orange_card_and_no_ask_button() {
    let mut board = fake_board(NOW);
    board.tick(NOW, Agent::Done);
    let frame = Frame::new(cards(&board, NOW, Agent::Working, &TimeZone::UTC), 400.0);
    let texts: Vec<_> = frame.texts.iter().map(|(text, _)| text.as_str()).collect();
    assert!(!texts.contains(&"Ask agent"), "{texts:?}");
    assert!(texts.iter().all(|text| !text.contains("stuck")), "{texts:?}");
    assert!(texts.contains(&"ended, no final report \u{b7} 20m"), "{texts:?}");
}

#[test]
fn an_idle_agents_quiet_job_is_one_muted_line_with_no_ask_button() {
    let frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Idle, &TimeZone::UTC), 400.0);
    let texts: Vec<_> = frame.texts.iter().map(|(text, _)| text.as_str()).collect();
    assert!(texts.contains(&"Import users \u{b7} no report for 6m"), "{texts:?}");
    assert!(!texts.contains(&"Ask agent"), "{texts:?}");
    assert!(texts.iter().all(|text| !text.contains("stuck")), "{texts:?}");
}

#[test]
fn quiet_and_finished_lines_keep_the_cards_inner_edges() {
    let frame = Frame::new(cards(&fake_board(NOW), NOW, Agent::Working, &TimeZone::UTC), 400.0);
    let right = |text: &str| {
        frame
            .texts
            .iter()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text}: {:?}", frame.texts))
            .1
            .right()
    };
    let card = right("3 of 5 checks");
    assert!((right("2,246 passed \u{b7} 4m") - card).abs() < 0.01);
    assert!((right("2m") - card).abs() < 0.01);
}

#[test]
fn a_value_that_leaves_a_job_name_under_80_px_goes_under_the_name_and_the_name_stays_whole() {
    let card = Card::Bar(crate::job_model::BarCard {
        id: 1,
        name: "recap-people-backfill".to_owned(),
        right: Some("4% \u{b7} about 9h 46m left".to_owned()),
        fraction: 0.04,
        detail: String::new(),
        stats: String::new(),
    });
    let narrow = Frame::new(vec![card.clone()], 200.0);
    let name = narrow.texts.iter().find(|(t, _)| t == "recap-people-backfill").unwrap().1;
    let right = narrow.texts.iter().find(|(t, _)| t.starts_with("4%")).unwrap().1;
    assert!(
        right.top() >= name.bottom() - 0.5 && right.left() == name.left(),
        "{name:?} {right:?}"
    );
    let wide = Frame::new(vec![card], 520.0);
    let name = wide.texts.iter().find(|(t, _)| t == "recap-people-backfill").unwrap().1;
    let right = wide.texts.iter().find(|(t, _)| t.starts_with("4%")).unwrap().1;
    assert!((name.center().y - right.center().y).abs() < 2.0);
}

#[test]
fn a_quiet_line_with_no_room_for_both_stacks_its_elapsed_time_and_keeps_the_name() {
    let line = Card::Quiet(crate::job_model::QuietLine {
        id: 2,
        name: "deploy-the-staging-environment".to_owned(),
        elapsed: "3m".to_owned(),
        no_total: false,
    });
    let narrow = Frame::new(vec![line], 140.0);
    let (_, name) = narrow.texts.iter().find(|(t, _)| t.starts_with("deploy")).unwrap();
    let (_, elapsed) = narrow.texts.iter().find(|(t, _)| t == "3m").unwrap();
    assert!(elapsed.top() >= name.bottom() - 0.5, "{name:?} {elapsed:?}");
    assert!(narrow.texts.iter().all(|(_, r)| r.right() <= 140.5));
}
