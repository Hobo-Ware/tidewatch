use egui::{Event, PointerButton, RawInput, Rect, pos2, vec2};
use stdusk_egui::ui::icons::X;

use super::*;
use crate::test_support::painted_text_rects;

const WIDTH: f32 = 900.0;
const PUSH_PIN: &str = "\u{E3E2}";

fn tab(id: u64, title: &str, pinned: bool) -> StripTab {
    StripTab { id, title: title.to_owned(), pinned, progress: Progress::None, cmd: CmdState::Idle }
}

struct Strip {
    ctx: egui::Context,
    tabs: Vec<StripTab>,
    active: usize,
    time: f64,
    texts: Vec<(String, Rect)>,
    asked: Out,
}

impl Strip {
    fn new(titles: &[&str]) -> Self {
        let tabs =
            titles.iter().enumerate().map(|(n, title)| tab(n as u64, title, n == 0)).collect();
        let mut strip = Self {
            ctx: crate::fonts::test_context(),
            tabs,
            active: 0,
            time: 0.0,
            texts: Vec::new(),
            asked: Out::default(),
        };
        strip.frame(Vec::new());
        strip
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 200.0))),
            events,
            time: Some(self.time),
            focused: true,
            ..RawInput::default()
        };
        let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT));
        let mut out = Out::default();
        let output = self.ctx.run_ui(raw, |ui| {
            out = show(ui, band, &self.tabs, self.active, "New shell tab");
        });
        self.texts.clear();
        for clipped in &output.shapes {
            painted_text_rects(&clipped.shape, &mut self.texts);
        }
        self.asked.select = out.select.or(self.asked.select);
        self.asked.close = out.close.or(self.asked.close);
        self.asked.new |= out.new;
    }

    fn text(&self, label: &str) -> Rect {
        self.texts
            .iter()
            .find(|(text, _)| text == label)
            .map_or_else(|| panic!("{label} in {:?}", self.texts), |(_, rect)| *rect)
    }

    fn click(&mut self, at: egui::Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(Vec::new());
    }
}

#[test]
fn every_shell_is_a_numbered_tab_and_the_plus_button_comes_after_the_last() {
    let strip = Strip::new(&["web", "build", "logs"]);
    let rects: Vec<Rect> =
        ["1  web", "2  build", "3  logs"].map(|label| strip.text(label)).to_vec();
    for pair in rects.windows(2) {
        assert!(pair[0].right() < pair[1].left(), "tabs in order, never overlapping: {pair:?}");
    }
    let plus = strip.text(Icon::Add.glyph());
    assert!(plus.left() > rects[2].right(), "the plus button follows the tabs");
    assert!(plus.right() < WIDTH, "inside the strip");
    for rect in rects.iter().chain([&plus]) {
        assert!(rect.top() >= 0.0 && rect.bottom() <= HEIGHT, "inside the band: {rect:?}");
    }
}

#[test]
fn a_click_on_a_tab_selects_it_and_a_click_on_the_plus_asks_for_a_new_shell() {
    let mut strip = Strip::new(&["web", "build", "logs"]);
    let build = strip.text("2  build").center();
    strip.click(build);
    assert_eq!(strip.asked, Out { select: Some(1), close: None, new: false });
    let plus = strip.text(Icon::Add.glyph()).center();
    strip.click(plus);
    assert!(strip.asked.new);
    assert_eq!(strip.asked.close, None);
}

#[test]
fn a_hovered_tab_shows_its_close_x_and_a_click_on_it_closes_that_tab_only() {
    let mut strip = Strip::new(&["web", "build", "logs"]);
    let build = strip.text("2  build").center();
    strip.frame(vec![Event::PointerMoved(build)]);
    strip.frame(Vec::new());
    let x = strip.text(X).center();
    strip.click(x);
    assert_eq!(strip.asked.close, Some(1));
    assert_eq!(strip.asked.select, None, "the close does not also select");
}

#[test]
fn the_main_shell_draws_its_pin_and_the_others_do_not() {
    let strip = Strip::new(&["web", "build"]);
    let pins = strip.texts.iter().filter(|(text, _)| text == PUSH_PIN).count();
    assert_eq!(pins, 1);
}

#[test]
fn tabs_share_the_room_evenly_within_stdusks_widths() {
    assert_eq!(tab_width(2000.0, 3), TAB_FIXED_W);
    let share = tab_width(500.0, 4);
    assert!((share - (500.0 - 3.0 * GAP) / 4.0).abs() < 1e-4);
    assert_eq!(tab_width(100.0, 10), TAB_MIN_W);
    assert_eq!(tab_width(300.0, 0), TAB_FIXED_W);
}

#[test]
fn many_tabs_stay_inside_the_strip_with_the_plus_reachable() {
    let titles: Vec<String> = (1..=14).map(|n| format!("shell {n}")).collect();
    let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
    let strip = Strip::new(&refs);
    let plus = strip.text(Icon::Add.glyph());
    assert!(plus.right() <= WIDTH - SIDE + 1.0, "{plus:?}");
    assert!(plus.left() > 0.0);
}
