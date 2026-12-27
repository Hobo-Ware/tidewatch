use egui::{Event, PointerButton, RawInput, Rect, Shape, pos2, vec2};

use std::sync::Arc;

use super::*;
use crate::pane::Body;
use crate::test_support::painted_text_rects;

const MORE: &str = crate::icons::Icon::More.glyph();

const AGENTS: u32 = 3;
const WIDTH: f32 = LIST_W;
const HEIGHT: f32 = 760.0;

fn tabs() -> Tabs<Pane<u32>> {
    let mut tabs = Tabs::new(Pane::shell(0));
    for n in 1..=AGENTS {
        tabs.push(format!("task {n}"), agent_pane(n, tidewatch_core::status::AgentStatus::Working));
    }
    tabs
}

fn order_of(tab: &crate::tabs::Tab<Pane<u32>>) -> u32 {
    match tab.pane.body {
        Body::Shell(n) => n,
        _ => unreachable!("only shell bodies here"),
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
        terminal: terminal_button::State::default(),
        done_shown: false,
    }
}

#[derive(Default)]
struct Asked {
    today: bool,
    new_tab: bool,
    repo: Option<(usize, repo_menu::Pick)>,
    add: Option<Add>,
    fold: Option<usize>,
    terminal: Option<usize>,
    empty: Option<usize>,
    done_fold: Option<usize>,
}

/// One frame of the list over plain shells, as the window draws it in its left panel.
struct List {
    ctx: egui::Context,
    tabs: Tabs<Pane<u32>>,
    sections: Vec<Section>,
    today_on: bool,
    beside: Vec<u64>,
    time: f64,
    rects: Vec<Rect>,
    seen: Vec<Action>,
    out: ListOut,
    asked: Asked,
    texts: Vec<(String, Rect)>,
    dots: Vec<(egui::Pos2, f32, egui::Color32)>,
}

impl List {
    fn new() -> Self {
        let mut list = Self {
            ctx: crate::fonts::test_context(),
            tabs: tabs(),
            sections: vec![section(0, "web", false)],
            today_on: false,
            beside: Vec::new(),
            time: 0.0,
            rects: Vec::new(),
            seen: Vec::new(),
            out: ListOut::default(),
            asked: Asked::default(),
            texts: Vec::new(),
            dots: Vec::new(),
        };
        list.frame(Vec::new());
        list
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
        let needs = [("web".to_owned(), 0)];
        let mut out = ListOut::default();
        let output = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let inputs = Inputs {
                    beside: &self.beside,
                    tabs: &self.tabs,
                    sections: &self.sections,
                    today: Today { on: self.today_on, line: today_line(0, 0), needs: &needs },
                    now: self.time,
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
        self.asked.add = out.add.or(self.asked.add);
        self.asked.fold = self.asked.fold.or(out.fold);
        self.asked.terminal = self.asked.terminal.or(out.terminal);
        self.asked.empty = self.asked.empty.or(out.empty);
        self.asked.done_fold = self.asked.done_fold.or(out.done_fold);
        self.out = out;
        for action in actions {
            self.tabs.apply(action, || unreachable!());
            self.seen.push(action);
        }
    }

    fn click(&mut self, at: egui::Pos2) {
        self.pointer(at);
        self.button(at, true);
        self.button(at, false);
        self.frame(Vec::new());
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

    fn terminal_button(&self, group: usize) -> Option<Rect> {
        self.menu_placed().terminals.iter().find(|(g, _)| *g == group).map(|(_, rect)| *rect)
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

    fn caret(&self, head: &str) -> egui::Pos2 {
        let label = self.text(head).expect("the head");
        pos2(label.left() - 12.0, label.center().y)
    }

    fn fold(&mut self, group: usize) {
        self.sections[group].folded = true;
        self.frame(Vec::new());
    }

    fn open_add_menu(&mut self) {
        let plus = self.text(MORE).expect("the + button");
        self.click(plus.center());
        assert!(egui::Popup::is_id_open(&self.ctx, egui::Id::new("chat-list-add-menu")), "opened");
    }

    fn moves(&self) -> Vec<Action> {
        self.seen.iter().copied().filter(|a| matches!(a, Action::Move(..))).collect()
    }
}

fn two_repos() -> List {
    let mut list = List::new();
    list.tabs.add_group(Pane::shell(10));
    list.tabs.push_in(
        1,
        "api".into(),
        agent_pane(11, tidewatch_core::status::AgentStatus::Working),
    );
    list.sections = vec![section(0, "web", false), section(1, "api", false)];
    list.frame(Vec::new());
    list
}

#[test]
fn every_repo_gets_a_section_of_agent_rows_and_no_main_row() {
    let list = two_repos();
    assert_eq!(list.rects.len(), 4, "three agents in web and one in api");
    let web = list.text("web").expect("the web head");
    let api = list.text("api").expect("the api head");
    assert!(web.bottom() <= list.rects[0].top(), "the head sits over its rows");
    assert!(list.rects[2].bottom() <= api.top(), "web's rows end before api's head");
    assert!(api.bottom() <= list.rects[3].top(), "api's row follows its head");
    assert!(list.text("main").is_none(), "no main row: {:?}", list.texts);
    for pair in list.rects.windows(2) {
        assert!(pair[0].bottom() <= pair[1].top(), "rows never overlap: {pair:?}");
    }
}

#[test]
fn no_shell_tab_is_a_row_and_none_is_counted() {
    let mut list = two_repos();
    list.tabs.push_in(0, "shell 1".into(), Pane::shell(20));
    list.tabs.push_in(1, "shell 2".into(), Pane::shell(21));
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 4, "the same rows with two more shells open");
    for label in ["main", "shell 1", "shell 2", "Shell", "Running a command"] {
        assert!(list.text(label).is_none(), "{label} in {:?}", list.texts);
    }
    list.fold(0);
    list.fold(1);
    assert!(list.text("3").is_some(), "web still counts three: {:?}", list.texts);
    assert!(list.text("1").is_some(), "api still counts one: {:?}", list.texts);
}

#[test]
fn an_open_head_shows_no_count_and_a_folded_one_counts_its_agents() {
    let mut list = two_repos();
    assert!(list.text("3").is_none(), "open, the rows say it: {:?}", list.texts);
    list.fold(0);
    list.fold(1);
    assert!(list.text("3").is_some(), "web has three tabs: {:?}", list.texts);
    assert!(list.text("1").is_some(), "api has one: {:?}", list.texts);
}

#[test]
fn a_click_on_a_heads_caret_asks_to_fold_it_and_a_folded_section_draws_no_rows() {
    let mut list = two_repos();
    let caret = list.caret("api");
    list.click(caret);
    assert_eq!(list.asked.fold, Some(1));
    assert_eq!(list.asked.terminal, None, "the caret only folds");
    list.sections[1].folded = true;
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 3, "only web's rows");
    assert!(list.text("api").is_some(), "the head stays to unfold it");
    list.sections[1].folded = false;
    list.frame(Vec::new());
    assert_eq!(list.rects.len(), 4, "unfolded, the rows come back");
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
    let today = list.text("Overview").expect("the Overview row");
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
fn a_rows_line_joins_what_the_dot_cannot_say_the_plan_and_the_job() {
    let plan = || Some("Build \u{b7} 2/4".to_owned());
    let job = || Some("21% \u{b7} 1h".to_owned());
    let cases = [
        ([None, plan(), job()], "Working", "Build \u{b7} 2/4 \u{b7} 21% \u{b7} 1h"),
        (
            [Some("Needs you".into()), plan(), None],
            "Needs you",
            "Needs you \u{b7} Build \u{b7} 2/4",
        ),
        ([None, None, job()], "Working", "21% \u{b7} 1h"),
        ([None, None, None], "Done", "Done"),
        ([Some(String::new()), None, None], "Working", "Working"),
    ];
    for (parts, status, want) in cases {
        assert_eq!(row_line(parts, status.into()), want);
    }
}

#[test]
fn the_status_word_shows_only_when_the_dot_does_not_say_it() {
    use crate::pane::FirstPrompt::{Awaiting, Sent};
    let cases = [
        (Sent, Tone::Working, false),
        (Sent, Tone::Done, false),
        (Awaiting, Tone::Done, true),
        (Sent, Tone::Needs, true),
        (Sent, Tone::Waiting, true),
        (Sent, Tone::Blocked, true),
        (Sent, Tone::Failed, true),
        (Sent, Tone::Stopped, true),
    ];
    for (first, tone, want) in cases {
        assert_eq!(says_more_than_its_dot(first, tone), want, "{first:?} {tone:?}");
    }
}

#[test]
fn the_footer_holds_new_agent_and_the_plus_under_a_line_below_the_rows() {
    let mut list = List::new();
    let button = list.text(NEW_AGENT).expect("the New agent button");
    let plus = list.text(MORE).expect("the + button");
    assert!(button.top() > list.rects[2].bottom() + DOCK_GAP - 1.0, "a gap over the footer");
    assert!(plus.left() > button.right(), "the + sits right of New agent");
    assert!((plus.center().y - button.center().y).abs() < 2.0, "on one line");
    assert!(button.top() > HEIGHT - 8.0 - FOOTER_H, "inside the footer");
    assert!(list.text(repo_menu::OPEN_REPO).is_none(), "no add row in the list: {:?}", list.texts);
    assert!(list.text(repo_menu::NEW_TASK).is_none(), "no add row in the list");
    list.click(button.center());
    assert!(list.asked.new_tab);
}

#[test]
fn the_plus_menu_offers_open_repo_with_its_keys_and_new_task() {
    let mut list = two_repos();
    list.open_add_menu();
    let rows: Vec<&str> = list.menu_placed().rows.iter().map(|(name, _)| *name).collect();
    assert_eq!(rows, [repo_menu::OPEN_REPO, repo_menu::NEW_TASK]);
    let open = list.menu_row(repo_menu::OPEN_REPO).unwrap();
    let keys = Command::OpenRepo.keys();
    let last_key = crate::screen_kit::chord_keys(&keys).last().copied().unwrap().to_owned();
    let cap = list.text(&last_key).expect("the chord as key caps");
    assert!(open.contains(cap.center()), "the caps sit in the Open repo row");
    let plus = list.text(MORE).unwrap();
    assert!(open.bottom() <= plus.top(), "the menu opens over the button");
}

#[test]
fn each_plus_menu_row_asks_for_its_own_add_and_touches_no_tab() {
    for (name, want) in [(repo_menu::OPEN_REPO, Add::Repo), (repo_menu::NEW_TASK, Add::Task)] {
        let mut list = two_repos();
        list.open_add_menu();
        let row = list.menu_row(name).expect(name);
        list.click(row.center());
        assert_eq!(list.asked.add, Some(want), "{name}");
        assert_eq!(list.seen, Vec::<Action>::new(), "{name}: no tab is touched");
    }
}

#[test]
fn a_heads_more_button_shows_under_the_pointer_and_stays_while_its_menu_is_open() {
    let mut list = two_repos();
    assert_eq!(list.more_button(1), None, "hidden at rest");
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
fn dragging_a_row_past_its_neighbours_middle_moves_it_once_and_it_keeps_the_selection() {
    let mut list = List::new();
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
    let (from, past) = (list.center(1), list.center(2) + vec2(0.0, 10.0));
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
    let (from, far) = (list.center(2), list.center(0) - vec2(0.0, 10.0));
    list.drag(from, far);
    assert_eq!(order(&list.tabs), [0, 3, 1, 2]);
    assert_eq!(list.moves().len(), 2);
}

#[test]
fn a_plain_or_sloppy_click_selects_and_never_reorders() {
    let mut list = List::new();
    let at = list.center(0);
    list.click(at);
    assert_eq!(list.seen, [Action::Select(1)]);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);

    let mut sloppy = List::new();
    let at = sloppy.center(1);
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
fn nothing_moves_the_first_row_up_past_the_pinned_main_shell() {
    let mut list = List::new();
    let (from, above) = (list.center(0), list.center(0) - vec2(0.0, 10.0));
    list.drag(from, above);
    assert_eq!(list.moves(), Vec::<Action>::new());
    assert_eq!(order(&list.tabs), [0, 1, 2, 3]);
}

#[test]
fn a_drag_moves_a_row_only_within_its_own_repo() {
    let mut list = two_repos();
    let (from, past) = (list.center(0), list.center(1) + vec2(0.0, 10.0));
    list.drag(from, past);
    assert_eq!(order(&list.tabs), [0, 2, 1, 3, 10, 11]);
    let mut list = two_repos();
    let (from, into_api) = (list.center(2), list.center(3) + vec2(0.0, 10.0));
    list.drag(from, into_api);
    assert_eq!(order(&list.tabs), [0, 1, 2, 3, 10, 11], "never across repos");
}

fn fills(shape: &Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        Shape::Rect(rect) => out.push(rect.fill),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| fills(shape, out)),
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
            beside: &[],
            tabs: &list.tabs,
            sections: &list.sections,
            today: Today { on: false, line: String::new(), needs: &needs },
            now: 0.0,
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
    let today = list.text("Overview").unwrap();
    assert!(list.rects.iter().all(|rect| !rect.contains(today.center())));
}

fn circle_fills(shape: &Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        Shape::Circle(circle) => out.push(circle.fill),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| circle_fills(shape, out)),
        _ => {}
    }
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
        (
            [Some("Build \u{b7} stage 2 of 4"), None, Some("1.2M tokens")],
            "tab\nBuild \u{b7} stage 2 of 4\n1.2M tokens",
        ),
        ([None, Some("4 agents running"), None], "tab\n4 agents running"),
        (
            [Some("Build \u{b7} stage 2 of 4"), Some("1 agent running"), Some("1.2M tokens")],
            "tab\nBuild \u{b7} stage 2 of 4\n1 agent running\n1.2M tokens",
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

fn row_rects(list: &List) -> Vec<(usize, Rect)> {
    let mut rows = list.out.rows.clone();
    rows.sort_by_key(|(index, _)| *index);
    rows
}

#[test]
fn selecting_a_row_in_another_repo_moves_no_row_and_no_head() {
    let mut list = two_repos();
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.frame(Vec::new());
    list.frame(Vec::new());
    let before = row_rects(&list);
    let heads = (list.text("web"), list.text("api"));
    let api_tab = before.iter().find(|(index, _)| *index == 5).expect("api's tab row").1;
    list.click(api_tab.center());
    assert_eq!(list.tabs.active(), 5, "the api tab is selected");
    list.frame(Vec::new());
    assert_eq!(row_rects(&list), before, "every row keeps its place");
    assert_eq!((list.text("web"), list.text("api")), heads, "both heads keep their place");
}

#[test]
fn a_hovered_row_shows_its_close_button_and_a_click_on_it_closes_that_tab() {
    let mut list = List::new();
    let row = list.rects[1];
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
                beside: &[],
                tabs,
                sections: &sections,
                today: Today { on: false, line: String::new(), needs: &needs },
                now: 0.0,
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

#[test]
fn a_row_with_a_long_step_has_an_orange_mark_and_says_which_command() {
    let tabs = agent_tabs();
    let shapes = agent_shapes(&tabs, |_| TabExtras {
        line: "pytest for 14m".into(),
        long: true,
        ring: Some((0.21, false)),
        ..TabExtras::default()
    });
    let mut texts = Vec::new();
    for clipped in &shapes {
        painted_text_rects(&clipped.shape, &mut texts);
    }
    assert!(texts.iter().any(|(text, _)| text == "pytest for 14m"), "{texts:?}");
    let is_mark =
        |shape: &Shape| matches!(shape, Shape::Circle(dot) if dot.fill == brand::orange());
    assert_eq!(shapes.iter().filter(|clipped| is_mark(&clipped.shape)).count(), 1);
}

fn count_paths(shape: &Shape, out: &mut usize) {
    match shape {
        Shape::Path(_) => *out += 1,
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| count_paths(shape, out)),
        _ => {}
    }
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
fn the_avatar_menu_is_a_table_of_picture_and_tool() {
    let cases = [
        (true, true, AvatarMenu::Picture),
        (true, false, AvatarMenu::Picture),
        (false, true, AvatarMenu::Letter),
        (false, false, AvatarMenu::None),
    ];
    for (picture, can_draw, want) in cases {
        assert_eq!(avatar_menu(picture, can_draw), want, "picture {picture} can_draw {can_draw}");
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
                beside: &[],
                tabs: &tabs,
                sections: &sections,
                today: Today { on: false, line: String::new(), needs: &needs },
                now: 0.0,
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

fn agent_pane(n: u32, status: tidewatch_core::status::AgentStatus) -> Pane<u32> {
    use crate::agent_run::AgentRun;
    use crate::pane::AgentTab;
    let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
    agent.run.set_status(status);
    let mut pane = Pane::shell(n);
    pane.agent = Some(agent);
    pane
}

/// `web` holds alpha (working) and bravo (working); `api` holds charlie (working) and delta.
fn agents_in_two_repos(delta: tidewatch_core::status::AgentStatus) -> List {
    use tidewatch_core::status::AgentStatus::Working;
    let mut list = List::new();
    list.tabs = Tabs::new(Pane::shell(0));
    list.tabs.push_in(0, "alpha".into(), agent_pane(1, Working));
    list.tabs.push_in(0, "bravo".into(), agent_pane(2, Working));
    list.tabs.add_group(Pane::shell(10));
    list.tabs.push_in(1, "charlie".into(), agent_pane(3, Working));
    list.tabs.push_in(1, "delta".into(), agent_pane(4, delta));
    list.sections = vec![section(0, "web", false), section(1, "api", false)];
    list.frame(Vec::new());
    list
}

fn needs_tints(list: &List) -> usize {
    let tint = needs_row_fill();
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
        focused: true,
        ..Default::default()
    };
    let output = list.ctx.run_ui(raw, |ui| {
        let needs = [];
        let inputs = Inputs {
            beside: &[],
            tabs: &list.tabs,
            sections: &list.sections,
            today: Today { on: false, line: String::new(), needs: &needs },
            now: 0.0,
            extras: |_| TabExtras::default(),
            marker: std::marker::PhantomData,
        };
        chat_list(ui, &inputs, &mut Vec::new());
    });
    let mut seen = Vec::new();
    for clipped in &output.shapes {
        fills(&clipped.shape, &mut seen);
    }
    seen.iter().filter(|fill| **fill == tint).count()
}

#[test]
fn an_agent_that_needs_you_stays_in_its_own_place_and_is_marked_there() {
    use tidewatch_core::status::{AgentStatus, Reason};
    let list = agents_in_two_repos(AgentStatus::NeedsYou(Reason::Permission));
    assert!(list.text("NEEDS YOU \u{b7} 1").is_none(), "no group of its own: {:?}", list.texts);
    let api = list.text("api").expect("the api head");
    let charlie = list.text("charlie").expect("charlie's row");
    let delta = list.text("delta").expect("delta's row");
    assert!(api.bottom() <= charlie.top() && charlie.bottom() <= delta.top(), "after charlie");
    assert_eq!(list.texts.iter().filter(|(text, _)| text == "delta").count(), 1, "drawn once");
    assert_eq!(needs_tints(&list), 1, "delta alone wears the amber tint");
    let calm = agents_in_two_repos(AgentStatus::Working);
    assert_eq!(needs_tints(&calm), 0, "no tint once it stops asking");
}

#[test]
fn a_row_that_needs_you_takes_the_solid_amber_on_the_light_ground() {
    use tidewatch_core::status::{AgentStatus, Reason};
    brand::set_mode(brand::Mode::Light);
    let list = agents_in_two_repos(AgentStatus::NeedsYou(Reason::Permission));
    assert_eq!(needs_row_fill(), brand::needs_fill());
    assert_eq!(needs_tints(&list), 1);
}

#[test]
fn a_folded_repo_still_shows_its_agent_that_needs_you_and_says_so_on_its_head() {
    use tidewatch_core::status::{AgentStatus, Reason};
    let mut list = agents_in_two_repos(AgentStatus::NeedsYou(Reason::Permission));
    list.fold(1);
    assert!(list.text("delta").is_some(), "folding never hides it: {:?}", list.texts);
    assert!(list.text("charlie").is_none(), "the calm rows fold away");
    assert!(list.text("1 waiting").is_some(), "the head names it: {:?}", list.texts);
    let delta = list.text("delta").unwrap().center();
    list.click(delta);
    assert!(list.seen.contains(&Action::Select(5)), "{:?}", list.seen);
}

#[test]
fn next_needing_walks_the_agents_that_need_you_round_from_the_active_tab() {
    use tidewatch_core::status::{AgentStatus, Reason};
    let mut list = agents_in_two_repos(AgentStatus::NeedsYou(Reason::Permission));
    list.tabs.items_mut()[1]
        .pane
        .agent
        .as_mut()
        .unwrap()
        .run
        .set_status(AgentStatus::NeedsYou(Reason::Permission));
    list.tabs.apply(Action::Select(1), || unreachable!());
    assert_eq!(next_needing(&list.tabs), Some(5), "after the active one");
    list.tabs.apply(Action::Select(5), || unreachable!());
    assert_eq!(next_needing(&list.tabs), Some(1), "round to the start");
    let calm = agents_in_two_repos(AgentStatus::Working);
    assert_eq!(next_needing(&calm.tabs), None);
}

#[test]
fn the_overview_count_asks_for_the_next_agent_that_needs_you_not_for_the_overview() {
    let mut list = List::new();
    let raw = |events| RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))),
        events,
        focused: true,
        ..Default::default()
    };
    let mut asked = ListOut::default();
    let mut run = |list: &mut List, events| {
        let output = list.ctx.run_ui(raw(events), |ui| {
            let needs = [("web".to_owned(), 1)];
            let inputs = Inputs {
                beside: &[],
                tabs: &list.tabs,
                sections: &list.sections,
                today: Today { on: false, line: today_line(1, 0), needs: &needs },
                now: 0.0,
                extras: |_| TabExtras::default(),
                marker: std::marker::PhantomData,
            };
            let out = chat_list(ui, &inputs, &mut Vec::new());
            asked.today |= out.today;
            asked.next_needs |= out.next_needs;
        });
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            painted_text_rects(&clipped.shape, &mut texts);
        }
        texts
    };
    let texts = run(&mut list, Vec::new());
    let count = texts.iter().find(|(text, _)| text == "1").expect("the count").1.center();
    run(&mut list, vec![Event::PointerMoved(count)]);
    for pressed in [true, false] {
        let press = Event::PointerButton {
            pos: count,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run(&mut list, vec![press]);
    }
    assert!(asked.next_needs);
    assert!(!asked.today, "the count does not open the overview");
}

#[test]
fn a_repo_with_no_agent_offers_one_in_its_place() {
    let mut list = two_repos();
    assert!(list.text(EMPTY_LINE).is_none(), "web and api have agents");
    list.tabs = Tabs::new(Pane::shell(0));
    list.tabs.add_group(Pane::shell(10));
    list.tabs.push_in(
        1,
        "api".into(),
        agent_pane(11, tidewatch_core::status::AgentStatus::Working),
    );
    list.frame(Vec::new());
    let empty = list.text(EMPTY_LINE).expect("web says it has none");
    let api = list.text("api").unwrap();
    assert!(empty.bottom() <= api.top(), "in web's section");
    list.click(empty.center());
    assert_eq!(list.asked.empty, Some(0));
    assert_eq!(list.seen, Vec::<Action>::new(), "the window opens the form");
}

fn finished_list(count: usize) -> List {
    let mut list = List::new();
    list.tabs = Tabs::new(Pane::shell(0));
    list.tabs.push_in(
        0,
        "live".into(),
        agent_pane(1, tidewatch_core::status::AgentStatus::Working),
    );
    for n in 0..count {
        let mut pane = agent_pane(2 + n as u32, tidewatch_core::status::AgentStatus::Done);
        pane.agent.as_mut().unwrap().first_prompt = crate::pane::FirstPrompt::Sent;
        list.tabs.push_in(0, format!("done {n}"), pane);
    }
    list.tabs.apply(Action::Select(1), || unreachable!());
    list.frame(Vec::new());
    list
}

#[test]
fn three_finished_agents_fold_into_one_row_and_fewer_stay_listed() {
    let two = finished_list(2);
    assert!(two.text("done 0").is_some() && two.text("done 1").is_some());
    assert!(two.text("2 done").is_none(), "{:?}", two.texts);
    let mut three = finished_list(3);
    assert!(three.text("done 0").is_none(), "folded: {:?}", three.texts);
    assert!(three.text("live").is_some(), "the live one stays");
    let row = three.text("3 done").expect("the fold row");
    three.click(row.center());
    assert_eq!(three.asked.done_fold, Some(0));
    assert_eq!(three.asked.fold, None);
    three.sections[0].done_shown = true;
    three.frame(Vec::new());
    assert!(three.text("done 2").is_some(), "listed once shown");
    assert!(three.text("Hide 3 done").is_some(), "{:?}", three.texts);
}

#[test]
fn a_selected_finished_agent_is_never_folded_away() {
    let mut list = finished_list(3);
    list.tabs.apply(Action::Select(3), || unreachable!());
    list.frame(Vec::new());
    assert!(list.text("done 1").is_some(), "{:?}", list.texts);
    assert!(list.text("2 done").is_none() && list.text("3 done").is_some());
}

#[test]
fn a_finished_agent_on_screen_side_by_side_is_never_folded_away() {
    let mut list = finished_list(3);
    list.beside = vec![list.tabs.items()[3].id];
    list.frame(Vec::new());
    assert!(list.text("done 1").is_some(), "{:?}", list.texts);
    assert!(list.text("done 0").is_none(), "the others still fold");
}

#[test]
fn every_agent_row_is_one_height_with_its_line_under_the_title() {
    let tabs = agent_tabs();
    let shapes = agent_shapes(&tabs, |_| TabExtras {
        line: "Build \u{b7} 2/4 \u{b7} 21%".into(),
        ..TabExtras::default()
    });
    let mut texts = Vec::new();
    for clipped in &shapes {
        painted_text_rects(&clipped.shape, &mut texts);
    }
    let line = texts.iter().find(|(text, _)| text.starts_with("Build")).expect("the line").1;
    assert!(texts.iter().any(|(_, rect)| rect.bottom() <= line.top()), "a title over it");
    assert_eq!(texts.iter().filter(|(text, _)| text.starts_with("Build")).count(), 1);
}

#[test]
fn a_row_says_ready_exactly_when_the_header_does() {
    use crate::pane::FirstPrompt;
    use tidewatch_core::panel_view::Tone;
    use tidewatch_core::status::AgentStatus;
    let working = AgentStatus::Working;
    assert_eq!(status_words(FirstPrompt::Awaiting, &working, Tone::Working), "Ready");
    assert_eq!(status_words(FirstPrompt::Awaiting, &AgentStatus::Done, Tone::Done), "Ready");
    assert_ne!(status_words(FirstPrompt::Sent, &working, Tone::Working), "Ready");
    for (reason, want) in
        [(Reason::Permission, "Wants permission"), (Reason::Question, "Asked a question")]
    {
        let status = AgentStatus::NeedsYou(reason);
        assert_eq!(status_words(FirstPrompt::Sent, &status, Tone::Needs), want);
    }
    let asked = status_words(FirstPrompt::Awaiting, &working, Tone::Needs);
    assert_eq!(asked, crate::status_view::label(Tone::Needs));
}

#[test]
fn a_heads_terminal_button_shows_under_the_pointer_and_a_click_asks_for_that_repo() {
    let mut list = two_repos();
    assert_eq!(list.terminal_button(0), None, "quiet heads hide it at rest");
    for (group, head) in [(0, "web"), (1, "api")] {
        list.pointer(list.text(head).unwrap().center());
        let button = list.terminal_button(group).expect("a button under the pointer");
        let label = list.text(head).unwrap();
        assert!(button.left() > label.right(), "{head}: the button is after the name");
        assert!((button.center().y - label.center().y).abs() < 2.0, "{head}: on the head's line");
        assert!(button.right() <= LIST_W, "inside the column");
    }
    let api = list.terminal_button(1).unwrap();
    list.click(api.center());
    assert_eq!(list.asked.terminal, Some(1));
    assert_eq!(list.asked.fold, None, "the head does not fold under the button");
    assert_eq!(list.seen, Vec::<Action>::new(), "the window decides what the press does");
}

#[test]
fn a_head_keeps_its_terminal_button_while_on_show_or_after_a_command() {
    use crate::repo_terminal::Mark;
    let mut list = List::new();
    for state in [
        terminal_button::State { on: true, mark: Mark::Quiet },
        terminal_button::State { on: false, mark: Mark::Running },
        terminal_button::State { on: false, mark: Mark::Failed },
    ] {
        list.sections[0].terminal = state;
        list.frame(Vec::new());
        assert!(list.terminal_button(0).is_some(), "{state:?}");
    }
}

#[test]
fn a_click_on_a_heads_name_shows_its_terminal_and_the_head_on_show_is_filled() {
    let mut list = two_repos();
    let name = list.text("api").unwrap().center();
    list.click(name);
    assert_eq!(list.asked.terminal, Some(1));
    assert_eq!(list.asked.fold, None, "the name does not fold");
    let mut on = two_repos();
    on.sections[1].terminal.on = true;
    on.tabs.apply(Action::Select(0), || unreachable!());
    on.frame(Vec::new());
    on.asked = Asked::default();
    let name = on.text("api").unwrap().center();
    on.click(name);
    assert_eq!(on.asked.terminal, None, "a second click does not leave it");
}

#[test]
fn the_terminal_button_stays_beside_the_more_button_and_the_name_makes_room() {
    let mut list = two_repos();
    list.pointer(list.text("api").unwrap().center());
    let button = list.terminal_button(1).unwrap();
    let more = list.more_button(1).expect("the more button under the pointer");
    assert!(button.right() <= more.left(), "{button:?} vs {more:?}");
}

#[test]
fn the_terminal_tooltip_says_terminal_and_what_the_shells_did() {
    use crate::repo_terminal::Mark;
    let cases = [
        (Mark::Quiet, "Terminal"),
        (Mark::Running, "Terminal\nRunning a command"),
        (Mark::Done, "Terminal\nA command finished"),
        (Mark::Failed, "Terminal\nA command failed"),
    ];
    for (mark, want) in cases {
        assert_eq!(terminal_button::tip(mark), want);
    }
}

struct ButtonShapes {
    fills: Vec<egui::Color32>,
    dots: Vec<egui::Color32>,
    strokes: Vec<f32>,
}

fn button_shapes(state: terminal_button::State, hover: bool, focus: bool) -> ButtonShapes {
    let ctx = crate::fonts::test_context();
    let head = Rect::from_min_size(pos2(8.0, 10.0), vec2(WIDTH - 16.0, HEAD_H));
    let at = terminal_button::rect(head).center();
    let id = Id::new(("repo-terminal", 0));
    if focus {
        kelp_ui::widgets::enter_keyboard_mode(&ctx);
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
    let mut shown = ButtonShapes { fills: Vec::new(), dots: Vec::new(), strokes: Vec::new() };
    for frame in 0..3 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 100.0))),
            events: if hover && frame > 0 { vec![Event::PointerMoved(at)] } else { Vec::new() },
            focused: true,
            ..RawInput::default()
        };
        let output = ctx.run_ui(raw, |ui| {
            terminal_button::button(ui, 0, terminal_button::rect(head), state);
        });
        shown = ButtonShapes { fills: Vec::new(), dots: Vec::new(), strokes: Vec::new() };
        for clipped in &output.shapes {
            fills(&clipped.shape, &mut shown.fills);
            circle_fills(&clipped.shape, &mut shown.dots);
            strokes(&clipped.shape, &mut shown.strokes);
        }
    }
    shown
}

fn strokes(shape: &Shape, out: &mut Vec<f32>) {
    match shape {
        Shape::Rect(rect) => out.push(rect.stroke.width),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| strokes(shape, out)),
        _ => {}
    }
}

#[test]
fn the_terminal_button_is_filled_teal_only_while_its_terminal_is_on_show() {
    use crate::repo_terminal::Mark;
    let on = terminal_button::State { on: true, mark: Mark::Quiet };
    assert_eq!(button_shapes(on, false, false).fills, [brand::teal_nav()]);
    let off = button_shapes(terminal_button::State::default(), false, false);
    assert_eq!(off.fills, [egui::Color32::TRANSPARENT]);
}

#[test]
fn a_hovered_terminal_button_takes_the_item_fill() {
    let hovered = button_shapes(terminal_button::State::default(), true, false);
    assert_eq!(hovered.fills, [brand::item()]);
}

#[test]
fn a_focused_terminal_button_draws_a_focus_ring_and_an_unfocused_one_does_not() {
    let ring = |shown: &ButtonShapes| shown.strokes.iter().any(|width| *width > 1.0);
    assert!(ring(&button_shapes(terminal_button::State::default(), false, true)));
    assert!(!ring(&button_shapes(terminal_button::State::default(), false, false)));
}

#[test]
fn the_terminal_button_shows_a_dot_for_a_running_a_finished_and_a_failed_command() {
    use crate::repo_terminal::Mark;
    let cases = [
        (Mark::Quiet, None),
        (Mark::Running, Some(brand::working())),
        (Mark::Done, Some(brand::done())),
        (Mark::Failed, Some(brand::failed())),
    ];
    for (mark, want) in cases {
        let shown = button_shapes(terminal_button::State { on: false, mark }, false, false);
        match want {
            Some(ink) => assert!(shown.dots.ends_with(&[brand::sidebar(), ink]), "{mark:?}"),
            None => assert!(shown.dots.is_empty(), "{mark:?} {:?}", shown.dots),
        }
    }
}
