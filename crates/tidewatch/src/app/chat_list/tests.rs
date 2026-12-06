use egui::{Event, PointerButton, RawInput, Rect, Shape, pos2, vec2};

use std::sync::Arc;

use super::*;
use crate::test_support::painted_text_rects;

const SHELLS: u32 = 3;
const WIDTH: f32 = LIST_W;
const HEIGHT: f32 = 760.0;

fn tabs() -> Tabs<Pane<u32>> {
    let mut tabs = Tabs::new(Pane::shell(0));
    for n in 1..=SHELLS {
        tabs.apply(Action::New, || Pane::shell(n));
    }
    tabs
}

fn order_of(tab: &crate::tabs::Tab<Pane<u32>>) -> u32 {
    match tab.pane.body {
        Body::Shell(n) => n,
        _ => unreachable!("only shells here"),
    }
}

fn order(tabs: &Tabs<Pane<u32>>) -> Vec<u32> {
    tabs.items().iter().map(order_of).collect()
}

fn section(group: usize, label: &str, folded: bool) -> Section {
    Section {
        group,
        label: label.to_owned(),
        folded,
        main: (false, "main tip".to_owned()),
        branch: "main".to_owned(),
    }
}

#[derive(Default)]
struct Asked {
    today: bool,
    new_tab: bool,
    repo: Option<(usize, repo_menu::Pick)>,
    open_repo: bool,
    fold: Option<usize>,
}

/// One frame of the list over plain shells, as the window draws it in its left panel.
struct List {
    ctx: egui::Context,
    tabs: Tabs<Pane<u32>>,
    sections: Vec<Section>,
    today_on: bool,
    time: f64,
    rects: Vec<Rect>,
    seen: Vec<Action>,
    out: ListOut,
    asked: Asked,
    texts: Vec<(String, Rect)>,
    dots: Vec<(egui::Pos2, f32, egui::Color32)>,
    tone: crate::park::Tone,
}

impl List {
    fn new() -> Self {
        let mut list = Self {
            ctx: crate::fonts::test_context(),
            tabs: tabs(),
            sections: vec![section(0, "web", false)],
            today_on: false,
            time: 0.0,
            rects: Vec::new(),
            seen: Vec::new(),
            out: ListOut::default(),
            asked: Asked::default(),
            texts: Vec::new(),
            dots: Vec::new(),
            tone: crate::park::Tone::Muted,
        };
        list.frame(Vec::new());
        list
    }

    fn rows(&self) -> Vec<pill::Row> {
        (0..self.sections.len())
            .flat_map(|group| self.tabs.parked_in(group))
            .map(|(index, tab)| pill::Row {
                index,
                name: tab.title.clone(),
                face: Face::of("Builder", "claude", None),
                line: crate::park::Line { text: "Idle 6h".into(), tone: self.tone },
            })
            .collect()
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
            events,
            time: Some(self.time),
            focused: true,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let rows = self.rows();
        let needs = [("web".to_owned(), 0)];
        let mut out = ListOut::default();
        let output = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let inputs = Inputs {
                    tabs: &self.tabs,
                    sections: &self.sections,
                    parked: (!rows.is_empty())
                        .then_some((rows.as_slice(), crate::remote_pill::Popover::OnClick)),
                    today: Today { on: self.today_on, line: today_line(0, 0), needs: &needs },
                    now: self.time,
                    signals: |_: &Pane<u32>| (Progress::default(), CmdState::default()),
                    extras: |_| TabExtras::default(),
                    marker: std::marker::PhantomData,
                };
                out = chat_list(ui, &inputs, &mut actions);
            });
        });
        self.texts.clear();
        self.dots.clear();
        for clipped in &output.shapes {
            painted_text_rects(&clipped.shape, &mut self.texts);
            collect_dots(&clipped.shape, &mut self.dots);
        }
        let mut rows = out.rows.clone();
        rows.sort_by_key(|(index, _)| *index);
        self.rects = rows.into_iter().map(|(_, rect)| rect).collect();
        self.asked.today |= out.today;
        self.asked.new_tab |= out.new_tab;
        self.asked.repo = self.asked.repo.or(out.repo);
        self.asked.open_repo |= out.open_repo;
        self.asked.fold = self.asked.fold.or(out.fold);
        self.out = out;
        for action in actions {
            self.tabs.apply(action, || unreachable!());
            self.seen.push(action);
        }
    }

    fn park(&mut self, pane: u32) {
        let id = self.tabs.items().iter().find(|tab| order_of(tab) == pane).unwrap().id;
        self.tabs.set_park(id, crate::park::Park { why: crate::park::Why::Idle, since_ms: 0 });
    }

    fn placed(&self) -> pill::Placed {
        self.ctx.data(|data| data.get_temp(pill::placed_id())).unwrap_or_default()
    }

    fn pill_center(&self) -> egui::Pos2 {
        self.placed().pill.expect("the pill is drawn").center()
    }

    fn click(&mut self, at: egui::Pos2) {
        self.pointer(at);
        self.button(at, true);
        self.button(at, false);
        self.frame(Vec::new());
    }

    fn parked(&self) -> Vec<u32> {
        self.tabs.parked_in(0).map(|(_, tab)| order_of(tab)).collect()
    }

    fn center(&self, position: usize) -> egui::Pos2 {
        self.rects[position].center()
    }

    fn text(&self, label: &str) -> Option<Rect> {
        self.texts.iter().find(|(text, _)| text == label).map(|(_, rect)| *rect)
    }

    fn pointer(&mut self, to: egui::Pos2) {
        self.frame(vec![Event::PointerMoved(to)]);
    }

    fn button(&mut self, at: egui::Pos2, pressed: bool) {
        self.press(at, PointerButton::Primary, pressed);
    }

    fn press(&mut self, at: egui::Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::default(),
        }]);
    }

    fn right_click(&mut self, at: egui::Pos2) {
        self.pointer(at);
        self.press(at, PointerButton::Secondary, true);
        self.press(at, PointerButton::Secondary, false);
        self.frame(Vec::new());
    }

    fn menu_placed(&self) -> repo_menu::Placed {
        self.ctx.data(|data| data.get_temp(repo_menu::placed_id())).unwrap_or_default()
    }

    fn more_button(&self, group: usize) -> Option<Rect> {
        self.menu_placed().buttons.iter().find(|(g, _)| *g == group).map(|(_, rect)| *rect)
    }

    fn menu_row(&self, name: &str) -> Option<Rect> {
        self.menu_placed().rows.iter().find(|(n, _)| *n == name).map(|(_, rect)| *rect)
    }

    fn open_menu(&mut self, group: usize, head: &str) {
        let at = self.text(head).expect("the head").center();
        self.pointer(at);
        let more = self.more_button(group).expect("the more button under the pointer");
        self.click(more.center());
        assert!(egui::Popup::is_id_open(&self.ctx, repo_menu::menu_id(group)), "the menu opened");
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.pointer(from);
        self.button(from, true);
        for step in 1..=8 {
            self.pointer(from + (to - from) * (step as f32 / 8.0));
        }
        self.button(to, false);
        self.frame(Vec::new());
    }

    fn moves(&self) -> Vec<Action> {
        self.seen.iter().copied().filter(|a| matches!(a, Action::Move(..))).collect()
    }
}

fn two_repos() -> List {
    let mut list = List::new();
    list.tabs.add_group(Pane::shell(10));
    list.tabs.push_in(1, "api".into(), Pane::shell(11));
    list.sections = vec![section(0, "web", false), section(1, "api", false)];
    list.frame(Vec::new());
    list
}

#[test]
fn every_repo_gets_a_section_with_its_main_row_first_then_its_tabs() {
    let list = two_repos();
    assert_eq!(list.rects.len(), 6, "two main rows and four tabs");
    let web = list.text("web").expect("the web head");
    let api = list.text("api").expect("the api head");
    assert!(web.bottom() <= list.rects[0].top(), "the head sits over its main row");
    assert!(list.rects[3].bottom() <= api.top(), "web's tabs end before api's head");
    assert!(api.bottom() <= list.rects[4].top(), "api's main row follows its head");
    assert!(list.rects[4].bottom() <= list.rects[5].top());
    let mains = list.texts.iter().filter(|(text, _)| text == "main").count();
    assert!(mains >= 2, "a main row per repo: {:?}", list.texts);
    for pair in list.rects.windows(2) {
        assert!(pair[0].bottom() <= pair[1].top(), "rows never overlap: {pair:?}");
    }
}

#[test]
fn a_section_head_counts_the_repos_tabs_without_its_main_row() {
    let list = two_repos();
    assert!(list.text("3").is_some(), "web has three tabs: {:?}", list.texts);
    assert!(list.text("1").is_some(), "api has one: {:?}", list.texts);
}

#[test]
fn a_click_on_a_section_head_asks_to_fold_it_and_a_folded_section_draws_no_rows() {
    let mut list = two_repos();
    let head = list.text("api").unwrap().center();
    list.click(head);
    assert_eq!(list.asked.fold, Some(1));
    list.sections[1].folded = true;
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 4, "only web's rows");
    assert!(list.text("api").is_some(), "the head stays to unfold it");
    list.sections[1].folded = false;
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 6, "unfolded, the rows come back");
}

#[test]
fn a_folded_repo_comes_back_folded_after_a_restart() {
    let dir = std::path::Path::new("/work/api");
    let mut folds = crate::today_folds::Folds::default();
    folds.flip(dir, Fold::ChatsFolded);
    let saved: Vec<String> = folds.of(dir).iter().map(|fold| fold.name().to_owned()).collect();
    let mut restored = crate::today_folds::Folds::default();
    restored.restore(dir, &saved);
    assert!(restored.has(dir, Fold::ChatsFolded));
}

#[test]
fn the_today_row_comes_first_and_a_click_on_it_asks_for_today() {
    let mut list = List::new();
    let today = list.text("Today").expect("the Today row");
    assert!(today.bottom() < list.rects[0].top());
    assert!(list.text("Nothing waits on you").is_some());
    list.click(today.center());
    assert!(list.asked.today);
    assert_eq!(list.seen, Vec::<Action>::new(), "no tab is selected");
}

#[test]
fn the_today_line_says_who_needs_you_and_who_works() {
    let cases = [
        (0, 0, "Nothing waits on you"),
        (1, 0, "1 needs you"),
        (2, 4, "2 need you \u{b7} 4 working"),
        (0, 3, "3 working"),
    ];
    for (needs, working, want) in cases {
        assert_eq!(today_line(needs, working), want);
    }
}

#[test]
fn a_rows_second_line_is_the_lead_job_else_the_status() {
    assert_eq!(row_line(Some("21% \u{b7} 1h".into()), "Working".into()), "21% \u{b7} 1h");
    assert_eq!(row_line(None, "Needs you".into()), "Needs you");
}

#[test]
fn the_list_parks_by_the_rows_that_fit_and_one_less_while_the_pill_shows() {
    let fit = fits(ROW_H * 8.0 + HEAD_H + ROW_H);
    assert_eq!(fit, Fits { alone: 8, with_pill: 7 });
    assert_eq!(fits(10.0), Fits { alone: 1, with_pill: 1 }, "never below one");
    let list = List::new();
    assert!(list.out.fits.is_some_and(|fits| fits.alone >= 1));
}

#[test]
fn the_footer_holds_only_new_agent_at_its_place_and_a_click_asks_for_one() {
    let mut list = List::new();
    let button = list.text(NEW_AGENT).expect("the New agent button");
    assert!(button.top() > list.rects[3].bottom());
    let full_bottom = HEIGHT - 8.0;
    let button_top = full_bottom - FOOTER_H + 8.0;
    let want = button_top + Size::Compact.height() / 2.0;
    assert!((button.center().y - want).abs() < 1.0, "{} vs {want}", button.center().y);
    assert!(list.text("Find an agent").is_none(), "no hint line: {:?}", list.texts);
    assert!(list.text(&crate::commands::palette_keys()).is_none(), "no palette cap");
    list.click(button.center());
    assert!(list.asked.new_tab);
}

#[test]
fn a_heads_more_button_shows_under_the_pointer_and_stays_while_its_menu_is_open() {
    let mut list = two_repos();
    assert_eq!(list.more_button(1), None, "hidden at rest");
    assert!(list.text("1").is_some(), "the count shows instead");
    list.open_menu(1, "api");
    let away = list.rects[0].center();
    list.pointer(away);
    assert!(list.more_button(1).is_some(), "kept while the menu is open");
    assert_eq!(list.more_button(0), None, "only the pointed or open head has one");
    assert!(list.text("Close api").is_some(), "{:?}", list.texts);
}

#[test]
fn a_heads_menu_lists_new_agent_add_service_and_close_with_the_tabs_it_closes() {
    let mut list = two_repos();
    list.open_menu(1, "api");
    for text in ["New agent here", "Add service...", "Close api", "closes 1 tab"] {
        assert!(list.text(text).is_some(), "{text} in {:?}", list.texts);
    }
    let rows: Vec<&str> = list.menu_placed().rows.iter().map(|(name, _)| *name).collect();
    assert_eq!(rows, ["New agent here", "Add service", "Close"]);
    let head = list.text("api").unwrap();
    assert!(list.menu_row("New agent here").unwrap().top() > head.bottom(), "under the head");
}

#[test]
fn each_menu_item_asks_for_its_own_repo_not_the_one_on_show() {
    for (name, want) in [
        ("New agent here", repo_menu::Pick::NewAgent),
        ("Add service", repo_menu::Pick::AddService),
        ("Close", repo_menu::Pick::Close),
    ] {
        let mut list = two_repos();
        assert_eq!(list.tabs.active_group(), 0);
        list.open_menu(1, "api");
        let row = list.menu_row(name).expect(name);
        list.click(row.center());
        assert_eq!(list.asked.repo, Some((1, want)), "{name}");
        assert!(!egui::Popup::is_id_open(&list.ctx, repo_menu::menu_id(1)), "{name} closes it");
        assert_eq!(list.asked.fold, None, "{name} folds nothing");
    }
}

#[test]
fn a_pick_shows_its_repo_then_does_what_the_repo_on_show_would() {
    use repo_menu::Pick;
    let show = Action::ShowGroup(2);
    let cases = [
        (Pick::NewAgent, vec![show, Action::New], None),
        (Pick::AddService, vec![show], Some(RepoCommand::AddService)),
        (Pick::Close, vec![show], Some(RepoCommand::Close)),
    ];
    for (pick, actions, command) in cases {
        assert_eq!(repo_pick(2, pick), (actions, command), "{pick:?}");
    }
}

#[test]
fn with_one_repo_close_is_offered_but_takes_no_click() {
    let mut list = List::new();
    list.open_menu(0, "web");
    let close = list.menu_row("Close").expect("the Close row");
    assert!(list.text("closes 3 tabs").is_none(), "no note on a disabled Close");
    list.click(close.center());
    assert_eq!(list.asked.repo, None);
}

#[test]
fn a_right_click_on_a_head_opens_its_menu_and_folds_nothing() {
    let mut list = two_repos();
    let head = list.text("web").unwrap().center();
    list.right_click(head);
    assert!(egui::Popup::is_id_open(&list.ctx, repo_menu::menu_id(0)));
    assert!(list.text("Close web").is_some(), "{:?}", list.texts);
    assert_eq!(list.asked.fold, None);
    let row = list.menu_row("Add service").unwrap();
    list.click(row.center());
    assert_eq!(list.asked.repo, Some((0, repo_menu::Pick::AddService)));
}

#[test]
fn the_open_repo_row_ends_the_list_with_its_keys_and_asks_to_open_a_repo() {
    let mut list = two_repos();
    let row = list.text(repo_menu::OPEN_REPO).expect("the Open repo row");
    assert!(row.top() > list.rects[5].bottom(), "after the last section's rows");
    let keys = Command::OpenRepo.keys();
    let last_key = crate::screen_kit::chord_keys(&keys).last().copied().unwrap().to_owned();
    let cap = list.text(&last_key).expect("the chord as key caps");
    assert!(cap.left() > row.right() && (cap.center().y - row.center().y).abs() < 2.0);
    list.click(row.center());
    assert!(list.asked.open_repo);
    assert_eq!(list.seen, Vec::<Action>::new(), "no tab is touched");
}

#[test]
fn dragging_a_row_past_its_neighbours_middle_moves_it_once_and_it_keeps_the_selection() {
    let mut list = List::new();
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
    let (from, past) = (list.center(2), list.center(3) + vec2(0.0, 10.0));
    list.drag(from, past);
    assert_eq!(list.moves(), [Action::Move(2, Step::Right)]);
    assert_eq!(order(&list.tabs), [0, 1, 3, 2]);
    assert_eq!(list.tabs.active(), 2, "the index follows the tab it swapped with");
    assert_eq!(
        order(&list.tabs)[list.tabs.active()],
        3,
        "the selected tab is still the one that was"
    );
}

#[test]
fn a_long_drag_walks_the_row_across_every_row_it_passes() {
    let mut list = List::new();
    let (from, far) = (list.center(3), list.center(1) - vec2(0.0, 10.0));
    list.drag(from, far);
    assert_eq!(order(&list.tabs), [0, 3, 1, 2]);
    assert_eq!(list.moves().len(), 2);
}

#[test]
fn a_plain_or_sloppy_click_selects_and_never_reorders() {
    let mut list = List::new();
    let at = list.center(1);
    list.click(at);
    assert_eq!(list.seen, [Action::Select(1)]);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);

    let mut sloppy = List::new();
    let at = sloppy.center(2);
    sloppy.pointer(at);
    sloppy.button(at, true);
    sloppy.pointer(at + vec2(1.0, 3.0));
    sloppy.pointer(at + vec2(0.0, -3.0));
    sloppy.button(at, false);
    sloppy.frame(Vec::new());
    assert_eq!(sloppy.moves(), Vec::<Action>::new());
    assert_eq!(order(&sloppy.tabs), [0, 1, 2, 3]);
}

#[test]
fn nothing_moves_the_pinned_main_row_or_goes_past_it() {
    let mut list = List::new();
    let (from, over_main) = (list.center(1), list.center(0) - vec2(0.0, 10.0));
    list.drag(from, over_main);
    assert_eq!(list.moves(), Vec::<Action>::new());
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);

    let mut list = List::new();
    let (main, over) = (list.center(0), list.center(2));
    list.drag(main, over);
    assert_eq!(list.moves(), Vec::<Action>::new());
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
}

#[test]
fn a_drag_moves_a_row_only_within_its_own_repo() {
    let mut list = two_repos();
    let (from, past) = (list.center(1), list.center(2) + vec2(0.0, 10.0));
    list.drag(from, past);
    assert_eq!(order(&list.tabs), [0, 2, 1, 3, 10, 11]);
    let mut list = two_repos();
    let (from, into_api) = (list.center(3), list.center(5) + vec2(0.0, 10.0));
    list.drag(from, into_api);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3, 10, 11], "never across repos");
}

#[test]
fn a_click_on_the_main_row_selects_main_and_never_reorders_or_closes() {
    let mut list = List::new();
    list.tabs.apply(Action::Select(2), || unreachable!());
    list.frame(Vec::new());
    list.seen.clear();
    let at = list.center(0);
    list.click(at);
    assert_eq!(list.seen, [Action::Select(0)]);
    assert_eq!(list.tabs.active(), 0);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
}

#[test]
fn a_click_on_another_repos_main_row_selects_it() {
    let mut list = two_repos();
    let at = list.center(4);
    list.click(at);
    assert_eq!(list.seen, [Action::Select(4)]);
    assert_eq!(list.tabs.active_group(), 1);
}

#[test]
fn cmd_1_selects_main_and_cmd_2_to_9_select_the_agent_tabs_in_order() {
    let mut list = List::new();
    list.tabs.apply(Action::Select(3), || unreachable!());
    let nth = |n: usize| Command::SelectTab(n).action();
    assert_eq!(nth(0), Some(Action::SelectNth(0)));
    for (key, want) in [(1, 1), (2, 2), (0, 0)] {
        list.tabs.apply(nth(key).unwrap(), || unreachable!());
        assert_eq!(list.tabs.active(), want, "SelectTab({key})");
    }
}

fn fills(shape: &Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        Shape::Rect(rect) => out.push(rect.fill),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| fills(shape, out)),
        _ => {}
    }
}

fn strokes(shape: &Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        Shape::Rect(rect) if rect.stroke.width > 0.0 => out.push(rect.stroke.color),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| strokes(shape, out)),
        _ => {}
    }
}

fn collect_dots(shape: &Shape, found: &mut Vec<(egui::Pos2, f32, egui::Color32)>) {
    match shape {
        Shape::Circle(circle) if circle.fill != egui::Color32::TRANSPARENT => {
            found.push((circle.center, circle.radius, circle.fill));
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_dots(shape, found)),
        _ => {}
    }
}

#[test]
fn the_selected_row_has_the_teal_nav_fill_and_no_other_row_does() {
    let mut list = List::new();
    list.tabs.apply(Action::Select(2), || unreachable!());
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
        focused: true,
        ..Default::default()
    };
    let mut seen = Vec::new();
    let output = list.ctx.run_ui(raw, |ui| {
        let needs = [];
        let inputs = Inputs {
            tabs: &list.tabs,
            sections: &list.sections,
            parked: None,
            today: Today { on: false, line: String::new(), needs: &needs },
            now: 0.0,
            signals: |_: &Pane<u32>| (Progress::default(), CmdState::default()),
            extras: |_| TabExtras::default(),
            marker: std::marker::PhantomData,
        };
        chat_list(ui, &inputs, &mut Vec::new());
    });
    for clipped in &output.shapes {
        fills(&clipped.shape, &mut seen);
    }
    assert_eq!(seen.iter().filter(|fill| **fill == brand::teal_nav()).count(), 1, "{seen:?}");
}

#[test]
fn while_today_shows_no_tab_row_looks_selected_but_the_today_row_does() {
    let mut list = List::new();
    list.today_on = true;
    list.frame(Vec::new());
    let today = list.text("Today").unwrap();
    assert!(list.rects.iter().all(|rect| !rect.contains(today.center())));
}

fn main_row_shapes(selected: bool, running: bool) -> (Vec<egui::Color32>, Vec<egui::Color32>) {
    let ctx = crate::fonts::test_context();
    let (mut rects, mut circles) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 100.0))),
            focused: true,
            ..RawInput::default()
        };
        let output = ctx.run_ui(raw, |ui| {
            main_row::draw(ui, 0, selected, &(running, String::new()), "main");
        });
        (rects, circles) = (Vec::new(), Vec::new());
        for clipped in &output.shapes {
            fills(&clipped.shape, &mut rects);
            circle_fills(&clipped.shape, &mut circles);
        }
    }
    (rects, circles)
}

fn circle_fills(shape: &Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        Shape::Circle(circle) => out.push(circle.fill),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| circle_fills(shape, out)),
        _ => {}
    }
}

#[test]
fn the_main_row_is_filled_only_while_main_is_selected() {
    let (on, _) = main_row_shapes(true, false);
    assert_eq!(on, [brand::teal_nav()]);
    let (off, _) = main_row_shapes(false, false);
    assert_eq!(off, Vec::<egui::Color32>::new());
}

#[test]
fn a_dot_shows_on_the_main_row_only_while_its_shell_runs_a_command() {
    let (_, running) = main_row_shapes(false, true);
    assert!(running.ends_with(&[brand::sidebar(), brand::teal()]), "{running:?}");
    let (_, idle) = main_row_shapes(false, false);
    assert!(!idle.contains(&brand::teal()), "{idle:?}");
}

#[test]
fn the_main_row_tip_names_the_repo_the_branch_the_chord_and_a_running_command() {
    let keys = Command::SelectTab(0).keys();
    assert_eq!(
        main_row::tip("acme-web", Some("feat/auth"), false),
        format!("main \u{b7} acme-web \u{b7} feat/auth \u{b7} {keys}")
    );
    assert_eq!(
        main_row::tip("Other: notes", None, true),
        format!("main \u{b7} Other: notes \u{b7} {keys}\nRunning a command")
    );
}

#[test]
fn the_tooltip_names_the_number_the_chord_and_the_job() {
    let job =
        TabJob { fraction: 0.2, label: "21%".into(), stalled: false, tip: "orders: 21%".into() };
    let cases = [
        ("backfill", 3, None, "backfill\nTab 3 (Cmd+3)"),
        ("backfill", 3, Some(&job), "backfill\nTab 3 (Cmd+3)\norders: 21%"),
        ("backfill", 10, None, "backfill\nTab 10"),
    ];
    for (title, number, job, want) in cases {
        let got = tab_tip(title, title, number, job);
        if cfg!(target_os = "macos") {
            assert_eq!(got, want);
        } else {
            assert!(got.starts_with(&format!("{title}\nTab {number}")), "{got}");
        }
    }
}

#[test]
fn the_tooltip_lists_the_ledger_then_the_running_agents_then_the_tokens() {
    let cases = [
        ([None, None, None], "tab"),
        ([Some("Step 2 of 4"), None, Some("1.2M tokens")], "tab\nStep 2 of 4\n1.2M tokens"),
        ([None, Some("4 agents running"), None], "tab\n4 agents running"),
        (
            [Some("Step 2 of 4"), Some("1 agent running"), Some("1.2M tokens")],
            "tab\nStep 2 of 4\n1 agent running\n1.2M tokens",
        ),
    ];
    for (lines, want) in cases {
        assert_eq!(tip_lines("tab", lines), want);
    }
}

#[test]
fn the_tooltip_names_the_worktree_under_the_work() {
    let got = tab_tip("Fix login", "brave-otter", 12, None);
    assert_eq!(got, "Fix login\nbrave-otter\nTab 12");
}

fn parked_list() -> List {
    let mut list = List::new();
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.park(2);
    list.park(3);
    list.frame(Vec::new());
    list.frame(Vec::new());
    list
}

#[test]
fn the_list_draws_the_tabs_that_are_not_parked_and_a_pill_under_them_that_counts_the_rest() {
    let list = parked_list();
    assert_eq!(list.rects.len(), 2);
    let placed = list.placed();
    let pill = placed.pill.expect("a pill");
    assert!(pill.top() >= list.rects[1].bottom());
    assert!(list.text("Parked 2").is_some(), "{:?}", list.texts);
    assert_eq!(placed.rows, Vec::<Rect>::new(), "the list is closed until it is clicked");
}

#[test]
fn today_is_a_row_like_the_tabs_a_click_shows_it_and_a_click_on_a_tab_leaves_it() {
    let cases = [
        ((false, true, false), true),
        ((true, true, false), true),
        ((true, false, true), false),
        ((true, false, false), true),
        ((false, false, true), false),
        ((false, false, false), false),
    ];
    for ((on, clicked_today, picked_a_row), want) in cases {
        assert_eq!(
            today_after(on, clicked_today, picked_a_row),
            want,
            "{on} {clicked_today} {picked_a_row}"
        );
    }
}

#[test]
fn the_parked_row_spans_the_list_and_keeps_clear_of_new_agent_and_the_rows() {
    let list = parked_list();
    let pill = list.placed().pill.expect("a pill");
    let button = list.text(NEW_AGENT).expect("the New agent button");
    let button_top = HEIGHT - 8.0 - FOOTER_H + 8.0;
    assert!(button.top() >= button_top, "{button:?}");
    assert!(button_top - pill.bottom() >= 12.0, "a clear gap above New agent: {pill:?}");
    assert!(pill.top() >= list.rects.last().unwrap().bottom(), "{pill:?}");
    assert!((pill.width() - (WIDTH - 16.0 - 2.0 * ROW_INSET)).abs() < 1.0, "full width: {pill:?}");
}

#[test]
fn nothing_parked_and_nothing_dragged_draws_no_pill() {
    let list = List::new();
    assert_eq!(list.placed().pill, None);
    assert!(list.texts.iter().all(|(text, _)| !text.starts_with("Parked")));
}

#[test]
fn the_pill_sits_under_every_section_whichever_repo_is_on_show() {
    let mut list = two_repos();
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.park(3);
    list.frame(Vec::new());
    list.frame(Vec::new());
    let pill = list.placed().pill.expect("web's pill");
    let last = list.rects.last().unwrap();
    assert!(pill.top() >= last.bottom(), "under api's rows too: {pill:?} {last:?}");
    list.tabs.apply(Action::Select(5), || unreachable!());
    list.frame(Vec::new());
    assert_eq!(list.placed().pill, Some(pill), "api on show keeps web's parked tab in the pill");
    assert!(list.text("Parked 1").is_some(), "{:?}", list.texts);
}

fn row_rects(list: &List) -> Vec<(usize, Rect)> {
    let mut rows = list.out.rows.clone();
    rows.sort_by_key(|(index, _)| *index);
    rows
}

#[test]
fn selecting_a_row_in_another_repo_moves_no_row_and_no_head() {
    let mut list = two_repos();
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.park(3);
    list.frame(Vec::new());
    list.frame(Vec::new());
    let before = row_rects(&list);
    let heads = (list.text("web"), list.text("api"));
    let pill = list.placed().pill.expect("the pill shows a parked tab");
    let api_tab = before.iter().find(|(index, _)| *index == 5).expect("api's tab row").1;
    list.click(api_tab.center());
    assert_eq!(list.tabs.active(), 5, "the api tab is selected");
    list.frame(Vec::new());
    assert_eq!(row_rects(&list), before, "every row keeps its place");
    assert_eq!((list.text("web"), list.text("api")), heads, "both heads keep their place");
    assert_eq!(list.placed().pill, Some(pill), "the pill keeps its place");
}

fn open_parked_list() -> List {
    let mut list = parked_list();
    let at = list.pill_center();
    list.click(at);
    list.frame(Vec::new());
    list
}

#[test]
fn the_parked_list_has_a_section_label_and_48_px_rows_that_never_overlap() {
    let list = open_parked_list();
    let placed = list.placed();
    let label = list.text("PARKED \u{b7} 2").unwrap_or_else(|| panic!("{:?}", list.texts));
    assert!(list.text("Click to bring back").is_some());
    assert_eq!(placed.rows.len(), 2);
    assert!(placed.rows[0].top() >= label.bottom(), "room under the label: {label:?}");
    for rect in &placed.rows {
        assert_eq!(rect.height(), 48.0);
    }
    assert!(placed.rows[0].bottom() <= placed.rows[1].top());
}

#[test]
fn a_parked_row_has_a_dot_in_its_reasons_colour_before_a_muted_line() {
    use crate::park::Tone;
    let cases =
        [(Tone::Teal, brand::teal()), (Tone::Blue, brand::blue()), (Tone::Muted, brand::faint())];
    for (tone, want) in cases {
        let mut list = parked_list();
        list.tone = tone;
        let at = list.pill_center();
        list.click(at);
        for _ in 0..8 {
            list.frame(Vec::new());
        }
        let rows = list.placed().rows;
        let line = list
            .texts
            .iter()
            .find(|(text, rect)| text == "Idle 6h" && rows[0].contains_rect(*rect))
            .map(|(_, rect)| *rect)
            .expect("the first row's reason line");
        let dot = list
            .dots
            .iter()
            .find(|(center, radius, fill)| {
                *radius == 3.0 && *fill == want && rows[0].contains(*center)
            })
            .unwrap_or_else(|| panic!("no {want:?} dot in {:?}", list.dots));
        assert!(dot.0.x < line.left(), "{dot:?} {line:?}");
        assert!((dot.0.y - line.center().y).abs() <= 1.5, "{dot:?} {line:?}");
    }
}

#[test]
fn a_click_on_the_pill_opens_the_list_and_a_click_on_a_row_brings_that_tab_back_selected() {
    let mut list = parked_list();
    let at = list.pill_center();
    list.click(at);
    list.frame(Vec::new());
    let rows = list.placed().rows;
    assert_eq!(rows.len(), 2, "one row per parked tab, in the order of the tabs");
    let pill = list.placed().pill.unwrap();
    assert!(
        rows[1].bottom() < pill.top(),
        "the list opens over the pinned pill: {rows:?} {pill:?}"
    );
    assert!(list.text("Idle 6h").is_some());
    let second = rows[1].center();
    list.seen.clear();
    list.click(second);
    assert_eq!(list.seen, [Action::Select(3)]);
    assert_eq!(list.parked(), [2], "the other one is still parked");
    assert_eq!(order_of(&list.tabs.items()[list.tabs.active()]), 3);
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 3, "the tab is back in the list");
}

#[test]
fn the_pill_list_names_each_tab_and_says_why_it_left() {
    let list = open_parked_list();
    let names: Vec<_> = list.texts.iter().map(|(text, _)| text.as_str()).collect();
    assert!(names.contains(&"shell 2") && names.contains(&"shell 3"), "{names:?}");
}

#[test]
fn a_row_dragged_onto_the_pill_is_parked_and_the_rows_it_passed_stay_in_order() {
    let mut list = List::new();
    list.tabs.apply(Action::Select(2), || unreachable!());
    list.park(3);
    list.frame(Vec::new());
    list.frame(Vec::new());
    let (from, onto) = (list.center(2), list.pill_center());
    list.seen.clear();
    list.drag(from, onto);
    assert_eq!(list.seen.iter().filter(|a| matches!(a, Action::Park(_))).count(), 1);
    assert_eq!(list.moves(), Vec::<Action>::new(), "nothing swapped on the way");
    assert_eq!(list.parked(), [2, 3]);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
}

#[test]
fn with_nothing_parked_a_drag_shows_a_place_to_drop_and_dropping_there_parks_the_tab() {
    let mut list = List::new();
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.frame(Vec::new());
    let from = list.center(3);
    list.pointer(from);
    list.button(from, true);
    for step in 1..=4 {
        list.pointer(from + vec2(step as f32 * 3.0, 1.0));
    }
    list.frame(Vec::new());
    assert!(list.text("Drop to park").is_some(), "{:?}", list.texts);
    let onto = list.pill_center();
    list.pointer(onto);
    list.frame(Vec::new());
    list.button(onto, false);
    list.frame(Vec::new());
    list.frame(Vec::new());
    assert_eq!(list.parked(), [3]);
    assert!(list.text("Parked 1").is_some(), "{:?}", list.texts);
}

#[test]
fn a_row_let_go_beside_the_pill_is_not_parked() {
    let mut list = parked_list();
    let (from, beside) = (list.center(1), list.pill_center() + vec2(0.0, 80.0));
    list.drag(from, beside);
    assert_eq!(list.parked(), [2, 3]);
}

#[test]
fn the_main_row_cannot_be_dropped_on_the_pill() {
    let mut list = parked_list();
    let (main, onto) = (list.center(0), list.pill_center());
    list.drag(main, onto);
    assert_eq!(list.seen.iter().filter(|action| matches!(action, Action::Park(_))).count(), 0);
    assert_eq!(list.parked(), [2, 3]);
}

fn open_menu(list: &mut List, at: egui::Pos2) {
    list.pointer(at);
    for pressed in [true, false] {
        list.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        }]);
    }
    list.frame(Vec::new());
}

#[test]
fn a_right_click_on_a_row_offers_park_and_never_park_and_the_main_row_offers_neither() {
    let mut list = List::new();
    let at = list.center(1);
    open_menu(&mut list, at);
    assert!(list.text("Park").is_some(), "{:?}", list.texts);
    let keep = list.text("Never park this tab").expect("never park").center();
    list.seen.clear();
    list.click(keep);
    assert_eq!(list.seen, [Action::ToggleKeep(1)]);
    assert!(list.tabs.items()[1].keep);

    let mut main = List::new();
    let at = main.center(0);
    open_menu(&mut main, at);
    assert!(main.texts.iter().all(|(text, _)| text != "Park"), "{:?}", main.texts);
}

#[test]
fn a_right_click_on_a_shell_row_offers_change_this_tab_and_pressing_it_asks_for_that_tab() {
    let mut list = List::new();
    let at = list.center(1);
    open_menu(&mut list, at);
    let entry = list.text("Change this tab...").expect("the entry is in the menu").center();
    list.seen.clear();
    list.click(entry);
    assert_eq!(list.seen, [Action::Change(1)]);

    let mut main = List::new();
    let at = main.center(0);
    open_menu(&mut main, at);
    assert!(main.texts.iter().all(|(text, _)| text != "Change this tab..."), "{:?}", main.texts);
}

#[test]
fn a_hovered_row_shows_its_close_button_and_a_click_on_it_closes_that_tab() {
    let mut list = List::new();
    let row = list.rects[2];
    list.pointer(row.center());
    list.frame(Vec::new());
    let close = list
        .texts
        .iter()
        .find(|(text, rect)| text == CLOSE_GLYPH && row.contains(rect.center()))
        .map_or_else(|| panic!("a close button: {:?}", list.texts), |(_, rect)| rect.center());
    list.seen.clear();
    list.click(close);
    assert_eq!(list.seen, [Action::Close(2)]);
}

fn agent_shapes<'b>(
    tabs: &Tabs<Pane<u32>>,
    extras: impl Fn(u64) -> TabExtras<'b>,
) -> Vec<egui::epaint::ClippedShape> {
    let ctx = crate::fonts::test_context();
    let mut shapes = Vec::new();
    let sections = [section(0, "web", false)];
    for _ in 0..2 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
            focused: true,
            ..RawInput::default()
        };
        let output = ctx.run_ui(raw, |ui| {
            let needs = [];
            let inputs = Inputs {
                tabs,
                sections: &sections,
                parked: None,
                today: Today { on: false, line: String::new(), needs: &needs },
                now: 0.0,
                signals: |_: &Pane<u32>| (Progress::default(), CmdState::default()),
                extras: &extras,
                marker: std::marker::PhantomData,
            };
            chat_list(ui, &inputs, &mut Vec::new());
        });
        shapes = output.shapes;
    }
    shapes
}

fn agent_tabs() -> Tabs<Pane<u32>> {
    use crate::agent_run::AgentRun;
    use crate::pane::AgentTab;
    let mut pane = Pane::shell(1_u32);
    pane.agent = Some(AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0)));
    let mut tabs = Tabs::new(Pane::shell(0));
    tabs.push_in(0, "rename".into(), pane);
    tabs
}

#[test]
fn a_struggling_row_has_no_orange_tint_its_outline_says_it() {
    let tabs = agent_tabs();
    let orange = brand::orange().gamma_multiply(0.16);
    let look = |mood| {
        let shapes = agent_shapes(&tabs, |_| TabExtras { mood, ..TabExtras::default() });
        let (mut fill, mut line) = (Vec::new(), Vec::new());
        for clipped in &shapes {
            fills(&clipped.shape, &mut fill);
            strokes(&clipped.shape, &mut line);
        }
        (fill, line)
    };
    let (calm_fills, calm_lines) = look(Mood::default());
    assert!(!calm_fills.contains(&orange));
    assert!(!calm_lines.contains(&brand::orange()));
    let (fills_seen, lines) = look(Mood { struggling: true });
    assert!(!fills_seen.contains(&orange), "no tint over the row");
    assert!(lines.contains(&brand::orange()), "the orange outline: {lines:?}");
}

#[test]
fn an_agent_row_shows_its_job_ring_in_place_of_the_status_dot() {
    let tabs = agent_tabs();
    let shapes = agent_shapes(&tabs, |_| TabExtras {
        line: "21% \u{b7} 1h 52m".into(),
        ring: Some((0.21, false)),
        ..TabExtras::default()
    });
    let mut texts = Vec::new();
    let mut lines = 0;
    for clipped in &shapes {
        painted_text_rects(&clipped.shape, &mut texts);
        count_paths(&clipped.shape, &mut lines);
    }
    assert!(texts.iter().any(|(text, _)| text == "21% \u{b7} 1h 52m"), "{texts:?}");
    assert!(lines >= 1, "the ring's arc");
}

fn count_paths(shape: &Shape, out: &mut usize) {
    match shape {
        Shape::Path(_) => *out += 1,
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| count_paths(shape, out)),
        _ => {}
    }
}

#[test]
fn a_poofed_row_keeps_its_title_under_a_dimmed_face_and_has_no_status_dot() {
    use tidewatch_core::civil_date::Date;
    use tidewatch_core::meeseeks_log::Poofed;
    let record = Poofed::bare("promo-test", "Done.", None, 60, Date::new(2026, 10, 25).unwrap());
    let poofed = Pane::<u32> { body: Body::Poofed(Box::new(record)), worktree: None, agent: None };
    let mut tabs = Tabs::new(Pane::shell(0));
    tabs.push_in(0, "promo-test".into(), poofed);
    let shapes = agent_shapes(&tabs, |_| TabExtras::default());
    let (mut seen, mut texts) = (Vec::new(), Vec::new());
    for clipped in &shapes {
        circle_fills(&clipped.shape, &mut seen);
        painted_text_rects(&clipped.shape, &mut texts);
    }
    assert!(seen.contains(&brand::sidebar().gamma_multiply(POOFED_VEIL)), "the dimmed round face");
    let teal = seen.iter().filter(|fill| **fill == brand::teal()).count();
    assert_eq!(teal, 1, "only the Today face, no status dot: {seen:?}");
    assert!(texts.iter().any(|(text, _)| text == "promo-test"), "{texts:?}");
    assert!(texts.iter().any(|(text, _)| text == "Poofed"), "{texts:?}");
}

fn titled_list(prepare: impl FnOnce(&mut crate::pane::AgentTab)) -> (Vec<(String, Rect)>, String) {
    use crate::agent_run::AgentRun;
    use crate::pane::AgentTab;
    let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
    prepare(&mut agent);
    let mut pane = Pane::shell(1_u32);
    pane.agent = Some(agent);
    let mut tabs = Tabs::new(Pane::shell(0));
    tabs.push_in(0, "brave-otter".into(), pane);
    let shapes = agent_shapes(&tabs, |_| TabExtras::default());
    let mut texts = Vec::new();
    for clipped in &shapes {
        painted_text_rects(&clipped.shape, &mut texts);
    }
    let label = tabs.items()[1]
        .pane
        .agent
        .as_ref()
        .map_or_default(|agent| crate::tab_title::label(Some(agent), &tabs.items()[1].title));
    (texts, label)
}

#[test]
fn an_agent_row_is_labelled_by_its_work_and_not_by_the_worktree_name() {
    use crate::agent_run::TermSnapshot;
    let (texts, _) = titled_list(|_| {});
    assert!(texts.iter().any(|(text, _)| text.contains("brave-otter")), "{texts:?}");
    let (texts, label) = titled_list(|agent| agent.run.set_goal(Some("Fix the login redirect")));
    assert!(texts.iter().any(|(text, _)| text.contains("fix-login-redirect")), "{texts:?}");
    assert!(texts.iter().all(|(text, _)| !text.contains("brave-otter")), "{texts:?}");
    assert_eq!(label, "fix-login-redirect");
    let (texts, _) = titled_list(|agent| {
        let title = Some("\u{2733} Add retry to sync".to_owned());
        agent.run.feed(TermSnapshot { title, ..TermSnapshot::default() }, 1.0);
    });
    assert!(texts.iter().any(|(text, _)| text.contains("Add retry to sync")), "{texts:?}");
    let (texts, _) = titled_list(|agent| {
        agent.run.set_goal(Some("Ledger goal"));
        let title = Some("\u{2733} Add retry to sync".to_owned());
        agent.run.feed(TermSnapshot { title, ..TermSnapshot::default() }, 1.0);
    });
    assert!(texts.iter().any(|(text, _)| text.contains("ledger-goal")), "{texts:?}");
    assert!(texts.iter().all(|(text, _)| !text.contains("Add retry to sync")), "{texts:?}");
}

#[test]
fn a_meeseeks_row_is_labelled_by_its_chosen_name_then_a_slug_of_its_task_and_never_its_title() {
    use tidewatch_core::meeseeks::{Criteria, Meeseeks};
    let meeseeks = |name: Option<&str>| {
        Some(Meeseeks {
            name: name.map(str::to_owned),
            ..Meeseeks::summon("Open a PR to fix https validation", Criteria::default(), 0)
        })
    };
    let (texts, label) = titled_list(|agent| {
        agent.run.set_goal(Some("Fix the https validation sentence"));
        agent.meeseeks = meeseeks(Some("fix-https-validation"));
    });
    assert_eq!(label, "fix-https-validation");
    assert!(texts.iter().any(|(text, _)| text.contains("fix-https-validation")), "{texts:?}");
    assert!(texts.iter().all(|(text, _)| !text.contains("sentence")), "{texts:?}");
    let (texts, label) = titled_list(|agent| {
        agent.run.set_goal(Some("Fix the https validation sentence"));
        agent.meeseeks = meeseeks(None);
    });
    assert_eq!(label, "fix-https-validation");
    assert!(texts.iter().any(|(text, _)| text.contains("fix-https-validation")), "{texts:?}");
}

#[test]
fn the_avatar_menu_is_a_table_of_picture_tool_and_lock() {
    let cases = [
        (true, true, false, AvatarMenu::Picture),
        (true, false, false, AvatarMenu::Picture),
        (false, true, false, AvatarMenu::Letter),
        (false, false, false, AvatarMenu::None),
        (true, true, true, AvatarMenu::None),
        (false, true, true, AvatarMenu::None),
    ];
    for (picture, can_draw, locked, want) in cases {
        assert_eq!(
            avatar_menu(picture, can_draw, locked),
            want,
            "picture {picture} can_draw {can_draw} locked {locked}"
        );
    }
}

#[test]
fn the_repo_menu_counts_tabs_in_the_plural() {
    let cases = [(0, "0 tabs"), (1, "1 tab"), (2, "2 tabs"), (12, "12 tabs")];
    for (count, want) in cases {
        assert_eq!(repo_menu::tabs_text(count), want);
    }
}

#[test]
fn redraw_in_an_agent_rows_right_click_menu_hands_the_choice_to_the_frame() {
    let ctx = crate::fonts::test_context();
    let tabs = agent_tabs();
    let id = tabs.items()[1].id;
    let avatar = {
        let (svg, reason) = crate::avatar_glue::FAKE[0];
        Arc::new(tidewatch_core::avatar::clean(svg, reason).unwrap())
    };
    let sections = [section(0, "web", false)];
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
            events,
            time: Some(time),
            focused: true,
            ..RawInput::default()
        };
        let mut out = ListOut::default();
        let output = ctx.run_ui(raw, |ui| {
            let needs = [];
            let inputs = Inputs {
                tabs: &tabs,
                sections: &sections,
                parked: None,
                today: Today { on: false, line: String::new(), needs: &needs },
                now: 0.0,
                signals: |_: &Pane<u32>| (Progress::default(), CmdState::default()),
                extras: |_| TabExtras {
                    avatar: Some(avatar.clone()),
                    can_draw: true,
                    ..TabExtras::default()
                },
                marker: std::marker::PhantomData,
            };
            out = chat_list(ui, &inputs, &mut Vec::new());
        });
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            painted_text_rects(&clipped.shape, &mut texts);
        }
        let row = out.rows.iter().find(|(index, _)| *index == 1).map(|(_, rect)| *rect);
        (row, texts)
    };
    let (row, _) = frame(Vec::new());
    let row = row.expect("the agent row");
    for at in [row.center(), face_rect(row).center()] {
        let press = |pressed, button| Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![press(true, PointerButton::Secondary)]);
        frame(vec![press(false, PointerButton::Secondary)]);
        let (_, texts) = frame(Vec::new());
        let redraw = texts
            .iter()
            .find(|(text, _)| text == "Redraw")
            .map_or_else(|| panic!("Redraw is in the menu: {texts:?}"), |(_, rect)| rect.center());
        let click = |pressed| Event::PointerButton {
            pos: redraw,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![Event::PointerMoved(redraw)]);
        frame(vec![click(true)]);
        frame(vec![click(false)]);
        frame(Vec::new());
        assert_eq!(
            crate::agent_avatar::take_choice(&ctx),
            Some((id, crate::agent_avatar::Choice::Redraw)),
            "right-click at {at:?}"
        );
    }
}
