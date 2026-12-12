use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;

use egui::{Event, Modifiers, PointerButton, RawInput, pos2};
use tidewatch_core::prefs::NewTabPrefs;
use tidewatch_core::providers::{CustomModel, ProviderDefaults, Providers};

use crate::new_tab_pickers::{effort_menu_id, model_menu_id};

use super::*;
use crate::new_tab::Group;

struct Harness {
    ctx: egui::Context,
    state: NewTab,
    catalog: Catalog,
    facts: Option<RepoFacts>,
    resumable: Vec<ClosedRow>,
    keys_free: bool,
    area: Rect,
    clock: f64,
    shapes: Vec<egui::epaint::ClippedShape>,
}

fn key_with(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
}

fn key(k: Key) -> Event {
    key_with(k, Modifiers::NONE)
}

impl Harness {
    fn new(group: Group) -> Self {
        Self::sized(group, 900.0, 800.0)
    }

    /// The form with the keyboard out of the message box and the fields behind More options open.
    fn sized(group: Group, width: f32, height: f32) -> Self {
        let mut harness = Self::as_it_opens(group, width, height);
        assert_eq!(harness.press(Key::Escape), None);
        harness.state.open_details();
        harness.frame(Vec::new());
        harness.frame(Vec::new());
        harness
    }

    fn as_it_opens(group: Group, width: f32, height: f32) -> Self {
        let mut catalog = Catalog::new(OsString::from("/usr/bin"));
        let mut providers = Providers::seeded(&[
            "claude".to_owned(),
            "codex".to_owned(),
            "gemini".to_owned(),
            "copilot".to_owned(),
        ]);
        providers.provider.insert(
            "copilot".into(),
            ProviderDefaults { level: Level::Plan, ..ProviderDefaults::default() },
        );
        catalog.set_providers(providers);
        let state =
            NewTab::open(group, "web".into(), PathBuf::from("/work/web"), Vec::new(), None, 3);
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
        let mut harness = Self {
            ctx,
            state,
            catalog,
            facts: None,
            resumable: Vec::new(),
            keys_free: true,
            area,
            clock: 0.0,
            shapes: Vec::new(),
        };
        harness.frame(Vec::new());
        harness.frame(Vec::new());
        harness
    }

    fn unfocused(group: Group) -> Self {
        Self::unfocused_sized(group, 900.0, 800.0)
    }

    fn unfocused_sized(group: Group, width: f32, height: f32) -> Self {
        Self::sized(group, width, height)
    }

    fn in_the_box(group: Group) -> Self {
        let mut harness = Self::new(group);
        assert_eq!(harness.press(Key::Enter), None);
        assert!(harness.typing());
        harness
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Out> {
        self.frame_dropping(events, Vec::new())
    }

    fn frame_dropping(&mut self, events: Vec<Event>, dropped: Vec<PathBuf>) -> Option<Out> {
        self.clock += 0.1;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                self.area.size() + vec2(100.0, 0.0),
            )),
            events,
            focused: true,
            time: Some(self.clock),
            dropped_files: dropped
                .into_iter()
                .map(|path| egui::DroppedFile { path: Some(path), ..Default::default() })
                .collect(),
            ..RawInput::default()
        };
        let mut out = None;
        let full = self.ctx.run_ui(raw, |ui| {
            out = show(
                ui,
                self.area,
                &mut self.state,
                &self.catalog,
                self.facts.as_ref(),
                &self.resumable,
                self.keys_free,
            );
        });
        self.shapes = full.shapes;
        out
    }

    fn drop_files(&mut self, paths: Vec<PathBuf>) {
        self.frame_dropping(Vec::new(), paths);
        let dropped = crate::file_drop::dropped(&self.ctx);
        self.state.insert_files(&self.ctx, dropped);
        self.frame(Vec::new());
    }

    fn chips(&self) -> usize {
        self.shapes
            .iter()
            .filter(|clipped| {
                matches!(&clipped.shape, egui::Shape::Rect(r)
                    if r.fill == brand::sunken()
                        && r.rect.height() == crate::screen_kit::Size::Tag.height())
            })
            .count()
    }

    fn press(&mut self, k: Key) -> Option<Out> {
        self.frame(vec![key(k)])
    }

    fn click(&mut self, at: egui::Pos2) -> Option<Out> {
        self.frame(vec![Event::PointerMoved(at)]);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.to_owned())]);
    }

    fn typing(&self) -> bool {
        self.ctx.text_edit_focused()
    }

    fn placed(&self) -> Placed {
        self.ctx.data(|data| data.get_temp(placed_id())).expect("the form has drawn")
    }

    fn row_center(&self, index: usize) -> egui::Pos2 {
        let entries = new_tab_lane::entries(&self.state, &self.catalog);
        let (slots, _) = layout::lane_slots(entries.len());
        let at = entries.iter().position(|row| row.index == index).expect("a row");
        let list = layout::lane_parts(self.placed().lane.unwrap()).1;
        let (top, height) = slots[at];
        pos2(list.left() + 40.0, list.top() + top + height / 2.0)
    }

    fn click_row(&mut self, index: usize) -> Option<Out> {
        let at = self.row_center(index);
        self.click(at)
    }

    fn click_start(&mut self) -> Option<Out> {
        let at = self.placed().start.expect("the footer").center();
        self.click(at)
    }
}

fn started(out: Option<Out>) -> Request {
    match out {
        Some(Out::Start(request)) => request,
        Some(Out::Resume(id)) => panic!("resumed {id}"),
        Some(Out::Close) => panic!("closed"),
        None => panic!("nothing started"),
    }
}

#[test]
fn the_form_opens_in_the_message_box_with_the_other_fields_folded_behind_more_options() {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    assert!(harness.typing());
    let placed = harness.placed();
    for folded in [placed.lane, placed.model, placed.effort, placed.name, placed.base] {
        assert_eq!(folded, None);
    }
    let order =
        [placed.sides[0], placed.message, placed.tiles[0], placed.start].map(Option::unwrap);
    assert!(order.windows(2).all(|pair| pair[0].bottom() < pair[1].top()), "{order:?}");
    let texts = painted(&harness);
    for want in ["New agent in web", "Blank", "PR", "Issue", "Branch", "More options", "Start"] {
        assert!(texts.iter().any(|text| text == want), "{want} in {texts:?}");
    }
    for level in Level::ALL {
        for want in [level.label(), crate::new_tab::level_hint(level)] {
            assert!(texts.iter().any(|text| text == want), "{want} in {texts:?}");
        }
    }
    harness.type_text("Make me a message 1");
    assert_eq!(harness.state.text(), "Make me a message 1");
    assert_eq!(harness.placed().model, None, "letters in the message are only letters");
}

#[test]
fn the_summary_says_the_agent_and_where_it_starts() {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    harness.facts = Some(dup_facts());
    harness.type_text("Add saved searches");
    harness.frame(Vec::new());
    let want = "Claude Code \u{b7} opus \u{b7} medium effort \u{b7} from main";
    let texts = painted(&harness);
    assert!(texts.iter().any(|text| text == want), "{texts:?}");
}

#[test]
fn a_long_summary_stops_before_the_buttons() {
    let mut harness = Harness::as_it_opens(Group::Repo, 600.0, 800.0);
    let branch = "a-branch-with-a-very-long-name-that-cannot-fit-beside-the-buttons";
    harness.facts = Some(RepoFacts { checked_out: Some(branch.into()), ..dup_facts() });
    harness.frame(Vec::new());
    let placed = harness.placed();
    assert!(placed.summary.unwrap().right() < placed.change.unwrap().left());
    assert!(placed.change.unwrap().right() < placed.start.unwrap().left());
}

#[test]
fn change_opens_every_other_field_in_place_and_less_folds_them() {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    let before = harness.placed();
    harness.click(before.change.unwrap().center());
    harness.frame(Vec::new());
    let open = harness.placed();
    for shown in [open.lane, open.model, open.effort, open.name, open.base] {
        assert!(shown.unwrap().top() > open.tiles[0].unwrap().bottom());
        assert!(shown.unwrap().bottom() < open.start.unwrap().top());
    }
    assert_eq!((before.message, before.tiles), (open.message, open.tiles), "nothing above moves");
    harness.click(open.change.unwrap().center());
    harness.frame(Vec::new());
    assert_eq!(harness.placed().lane, None);
}

#[test]
fn a_key_for_a_field_behind_more_options_opens_it_first() {
    for (pressed, menu) in
        [(Key::M, Some(model_menu_id())), (Key::E, Some(effort_menu_id())), (Key::Num4, None)]
    {
        let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
        harness.press(Key::Escape);
        assert_eq!(harness.placed().lane, None);
        harness.press(pressed);
        harness.frame(Vec::new());
        assert!(harness.placed().lane.is_some(), "{pressed:?}");
        if let Some(menu) = menu {
            assert!(egui::Popup::is_id_open(&harness.ctx, menu), "{pressed:?}");
        } else {
            assert_eq!(harness.state.selected(), 3);
        }
    }
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    harness.press(Key::Escape);
    harness.press(Key::ArrowRight);
    assert_eq!(harness.state.level(), Level::Auto);
    assert_eq!(harness.placed().lane, None, "the level shows already");
}

#[test]
fn a_field_with_an_error_opens_more_options_by_itself_and_cannot_be_folded_away() {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    harness.facts = Some(dup_facts());
    harness.type_text("dup");
    harness.frame(Vec::new());
    assert!(harness.placed().name.is_some());
    assert!(harness.typing(), "the keyboard stays in the message");
    assert!(painted(&harness).iter().any(|text| text == "agent/dup is taken."));
    harness.click(harness.placed().change.unwrap().center());
    harness.frame(Vec::new());
    assert!(harness.placed().name.is_some(), "the problem stays in sight");
    let at = text_center(&harness, "Use dup-2");
    harness.click(at);
    harness.frame(Vec::new());
    assert!(harness.placed().name.is_some(), "the fixed name stays in sight too");
    assert!(harness.state.name_check(harness.facts.as_ref()).is_fine());
}

#[test]
fn a_click_on_a_tile_picks_its_level() {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    let at = level_center(&harness, Level::Ask);
    harness.click(at);
    assert_eq!(harness.state.level(), Level::Ask);
}

#[test]
fn the_folded_form_fits_a_short_and_a_narrow_window_without_scrolling() {
    for (width, height) in [(980.0, 560.0), (742.0, 642.0), (638.0, 562.0), (900.0, 800.0)] {
        for group in [Group::Repo, Group::Other] {
            let harness = Harness::as_it_opens(group, width, height);
            let placed = harness.placed();
            let what = format!("{width}x{height} {group:?}");
            assert!(placed.tiles[0].unwrap().bottom() < placed.start.unwrap().top(), "{what}");
            nothing_meets(&harness, &what);
        }
    }
}

fn closed_row(id: &str, title: &str, busy: bool) -> ClosedRow {
    ClosedRow {
        session_id: id.to_owned(),
        cli_id: "claude".to_owned(),
        title: title.to_owned(),
        summary: Some(format!("What {title} was for")),
        place: format!("agent/{title}"),
        closed: "closed 2h ago".to_owned(),
        busy,
        avatar: None,
    }
}

fn painted(harness: &Harness) -> Vec<String> {
    let mut out = Vec::new();
    for clipped in &harness.shapes {
        crate::test_support::painted_strings(&clipped.shape, &mut out);
    }
    out
}

#[test]
fn r_opens_the_resume_list_in_a_repo_and_in_a_task_folder() {
    for group in [Group::Repo, Group::Other] {
        let mut harness = Harness::new(group);
        assert_eq!(harness.press(Key::R), None);
        assert_eq!(harness.state.kind(), Kind::Resume);
        assert!(painted(&harness).iter().any(|text| text == closed_view::EMPTY));
        assert_eq!(harness.placed().kinds.iter().flatten().count(), 3);
    }
}

#[test]
fn the_list_shows_each_label_and_summary_and_the_choice_counts_them() {
    let mut harness = Harness::new(Group::Repo);
    harness.resumable =
        vec![closed_row("a", "fix-login", false), closed_row("b", "retry-sync", false)];
    harness.press(Key::R);
    harness.frame(Vec::new());
    let texts = painted(&harness);
    for want in ["Resume 2", "fix-login", "What fix-login was for", "retry-sync"] {
        assert!(texts.iter().any(|text| text == want), "{want} in {texts:?}");
    }
}

#[test]
fn up_down_pick_a_session_and_enter_resumes_it_unless_it_is_already_opening() {
    let mut harness = Harness::new(Group::Repo);
    harness.resumable =
        vec![closed_row("a", "fix-login", false), closed_row("b", "retry-sync", false)];
    harness.press(Key::R);
    assert_eq!(harness.press(Key::ArrowDown), None);
    assert_eq!(harness.press(Key::ArrowDown), None, "the pick stops at the last row");
    assert_eq!(harness.press(Key::Enter), Some(Out::Resume("b".into())));
    assert_eq!(harness.press(Key::ArrowUp), None);
    assert_eq!(harness.press(Key::Enter), Some(Out::Resume("a".into())));
    harness.resumable[0].busy = true;
    assert_eq!(harness.press(Key::Enter), None);
    assert_eq!(harness.press(Key::Escape), Some(Out::Close));
}

#[test]
fn a_and_s_leave_the_resume_list() {
    let mut harness = Harness::new(Group::Repo);
    harness.press(Key::R);
    assert_eq!(harness.press(Key::A), None);
    assert_eq!(harness.state.kind(), Kind::Agent);
    harness.press(Key::R);
    assert_eq!(harness.press(Key::S), Some(Out::Start(Request::Shell)));
}

#[test]
fn enter_and_slash_move_into_the_message_box() {
    for key_name in [Key::Enter, Key::Slash] {
        let mut harness = Harness::new(Group::Repo);
        assert_eq!(harness.press(key_name), None);
        assert!(harness.typing(), "{key_name:?}");
        assert_eq!(harness.state.kind(), Kind::Agent);
    }
}

#[test]
fn the_slash_that_moved_into_the_box_is_not_typed_into_it() {
    let mut harness = Harness::new(Group::Repo);
    harness.frame(vec![key(Key::Slash), Event::Text("/".into())]);
    harness.type_text("hi");
    assert_eq!(harness.state.text(), "hi");
}

#[test]
fn enter_is_left_to_a_focused_button() {
    let mut harness = Harness::new(Group::Repo);
    harness.press(Key::Tab);
    assert!(harness.ctx.memory(|memory| memory.focused().is_some()) && !harness.typing());
    harness.press(Key::Enter);
    assert!(!harness.typing());
}

#[test]
fn keys_are_never_taken_from_a_focused_text_field() {
    let mut harness = Harness::in_the_box(Group::Repo);
    for letter in [Key::A, Key::M, Key::S, Key::Num2, Key::ArrowLeft, Key::ArrowRight] {
        assert_eq!(harness.frame(vec![key(letter)]), None);
    }
    harness.frame(vec![Event::Text("m".into()), key(Key::M)]);
    harness.frame(vec![Event::Text("2".into()), key(Key::Num2)]);
    assert_eq!(harness.state.kind(), Kind::Agent);
    assert_eq!(harness.state.text(), "m2");
    assert_eq!(harness.state.selected(), 0);
    assert_eq!(harness.state.level(), Level::Edits);
}

#[test]
fn esc_leaves_the_message_box_without_closing_and_the_next_one_closes_the_sheet() {
    let mut harness = Harness::in_the_box(Group::Repo);
    assert_eq!(harness.press(Key::Escape), None);
    assert!(!harness.typing());
    assert!(matches!(harness.press(Key::Escape), Some(Out::Close)));
}

#[test]
fn esc_leaves_the_name_field_too() {
    let mut harness = Harness::new(Group::Repo);
    harness.ctx.memory_mut(|memory| memory.request_focus(Id::new("new-tab-name")));
    harness.frame(Vec::new());
    assert!(harness.typing());
    assert_eq!(harness.press(Key::Escape), None);
    assert!(!harness.typing());
    assert!(matches!(harness.press(Key::Escape), Some(Out::Close)));
}

#[test]
fn esc_closes_the_branch_dropdown_and_lets_go_of_it_before_the_next_one_closes_the_sheet() {
    let mut harness = Harness::new(Group::Repo);
    let at = harness.placed().base.expect("the start branch field").center();
    harness.click(at);
    assert!(egui::Popup::is_any_open(&harness.ctx));
    assert_eq!(harness.press(Key::Escape), None);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert!(harness.ctx.memory(|memory| memory.focused().is_none()));
    assert!(matches!(harness.press(Key::Escape), Some(Out::Close)));
}

#[test]
fn esc_lets_go_of_a_focused_button_before_it_closes_the_sheet() {
    let mut harness = Harness::new(Group::Repo);
    harness.press(Key::Tab);
    assert!(harness.ctx.memory(|memory| memory.focused().is_some()) && !harness.typing());
    assert_eq!(harness.press(Key::Escape), None);
    assert!(matches!(harness.press(Key::Escape), Some(Out::Close)));
}

#[test]
fn a_and_s_pick_the_kind_or_open_a_plain_shell() {
    let mut harness = Harness::unfocused(Group::Repo);
    assert_eq!(harness.press(Key::A), None);
    assert_eq!(harness.state.kind(), Kind::Agent);
    assert_eq!(started(harness.press(Key::S)), Request::Shell);
}

#[test]
fn number_keys_pick_the_nth_card_and_take_its_level() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.press(Key::Num4);
    assert_eq!(harness.state.selected_id(&harness.catalog).as_deref(), Some("copilot"));
    assert_eq!(harness.state.level(), Level::Plan);
    harness.press(Key::Num1);
    assert_eq!(harness.state.selected_id(&harness.catalog).as_deref(), Some("claude"));
    harness.press(Key::Num9);
    assert_eq!(harness.state.selected(), 0, "no ninth card");
}

#[test]
fn left_and_right_change_the_level() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.press(Key::ArrowRight);
    assert_eq!(harness.state.level(), Level::Auto);
    harness.press(Key::ArrowLeft);
    harness.press(Key::ArrowLeft);
    assert_eq!(harness.state.level(), Level::Ask);
}

#[test]
fn clicking_a_lane_row_picks_it() {
    let mut harness = Harness::new(Group::Repo);
    assert_eq!(harness.click_row(3), None);
    assert_eq!(harness.state.selected(), 3);
    assert_eq!(harness.state.selected_id(&harness.catalog).as_deref(), Some("copilot"));
}

#[test]
fn cmd_enter_starts_from_the_message_box_with_the_message_and_a_name_from_it() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.type_text("Add retry to the stage gates");
    let out = harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]);
    let Request::Agent(request) = started(out) else { panic!("agent") };
    assert_eq!(request.task, "Add retry to the stage gates");
    assert_eq!(request.placement.name.as_deref(), Some("add-retry-stage-gates"));
    assert_eq!(request.agent.id, "claude");
}

#[test]
fn the_start_button_starts_too_and_a_blocked_one_does_nothing() {
    let mut harness = Harness::new(Group::Repo);
    assert!(matches!(started(harness.click_start()), Request::Agent(_)));
    harness.facts = Some(RepoFacts {
        checked_out: Some("main".into()),
        default_branch: None,
        remote_default: None,
        branches: vec!["main".into()],
        taken: HashSet::new(),
    });
    harness.state.type_name("has space");
    assert_eq!(harness.click_start(), None);
}

#[test]
fn a_taken_name_blocks_cmd_enter() {
    let mut harness = Harness::new(Group::Repo);
    harness.facts = Some(RepoFacts {
        checked_out: None,
        default_branch: None,
        remote_default: None,
        branches: Vec::new(),
        taken: ["dup".to_owned()].into_iter().collect(),
    });
    harness.state.type_name("dup");
    assert_eq!(harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]), None);
    assert_eq!(harness.state.error.as_deref(), Some("dup is taken. Try dup-2."));
}

#[test]
fn nothing_is_read_while_a_dialog_is_over_the_window() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.keys_free = false;
    assert_eq!(harness.press(Key::S), None);
    assert_eq!(harness.state.kind(), Kind::Agent);
    assert!(harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]).is_none());
    assert!(harness.press(Key::Escape).is_none());
}

#[test]
fn the_form_draws_with_no_providers_loaded() {
    let mut harness = Harness::new(Group::Repo);
    harness.catalog = Catalog::new(OsString::from("/usr/bin"));
    harness.frame(Vec::new());
    assert_eq!(harness.press(Key::A), None);
}

fn parts(placed: &Placed) -> Vec<(&'static str, Rect)> {
    let body = placed.body.expect("the form has a body");
    let scrolled = [
        ("lane", placed.lane),
        ("model", placed.model),
        ("effort", placed.effort),
        ("permission", placed.permission),
        ("level note", placed.level_note),
        ("name", placed.name),
        ("base", placed.base),
        ("message", placed.message),
        ("list", placed.list),
        ("hints", placed.hints),
    ];
    let pinned = [
        ("title sides", placed.sides[0]),
        ("summary", placed.summary),
        ("change", placed.change),
        ("start", placed.start),
    ];
    scrolled
        .into_iter()
        .filter_map(|(name, rect)| Some((name, rect?.intersect(body))))
        .filter(|(_, rect)| rect.is_positive())
        .chain(pinned.into_iter().filter_map(|(name, rect)| Some((name, rect?))))
        .collect()
}

fn nothing_meets(harness: &Harness, what: &str) {
    let parts = parts(&harness.placed());
    for (index, (a_name, a)) in parts.iter().enumerate() {
        assert!(harness.area.contains_rect(*a), "{what}: {a_name} {a:?} leaves the form");
        for (b_name, b) in &parts[index + 1..] {
            assert!(!a.intersects(*b), "{what}: {a_name} {a:?} meets {b_name} {b:?}");
        }
    }
}

fn dup_facts() -> RepoFacts {
    RepoFacts {
        checked_out: Some("main".into()),
        default_branch: None,
        remote_default: None,
        branches: vec!["main".into()],
        taken: ["dup".to_owned()].into_iter().collect(),
    }
}

#[test]
fn the_form_labels_are_sentence_case_semibold_soft_text() {
    let harness = Harness::new(Group::Repo);
    let labels: Vec<(String, egui::FontId, egui::Color32)> = harness
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => {
                let format = &text.galley.job.sections.first()?.format;
                Some((text.galley.text().to_owned(), format.font_id.clone(), format.color))
            }
            _ => None,
        })
        .collect();
    for name in ["Worktree name", "Start from", "Model", "Effort"] {
        let found = labels.iter().find(|(text, ..)| text == name);
        assert_eq!(
            found.map(|(_, font, ink)| (font.clone(), *ink)),
            Some((crate::screen_kit::heading(crate::screen_kit::TEXT_SECONDARY), brand::soft())),
            "{name}"
        );
    }
}

#[test]
fn no_part_of_the_form_meets_another_in_a_short_or_a_narrow_window() {
    let sizes = [(980.0, 560.0), (742.0, 642.0), (835.0, 822.0), (638.0, 562.0), (900.0, 800.0)];
    for (width, height) in sizes {
        for group in [Group::Repo, Group::Other] {
            let harness = Harness::sized(group, width, height);
            nothing_meets(&harness, &format!("{width}x{height} {group:?}"));
        }
    }
}

#[test]
fn nothing_meets_with_a_taken_name_a_warning_and_a_typed_message() {
    for (width, height) in [(980.0, 560.0), (638.0, 660.0)] {
        let mut harness = Harness::sized(Group::Repo, width, height);
        harness.facts = Some(dup_facts());
        harness.state.select(3, &harness.catalog);
        harness.state.type_name("dup");
        harness
            .type_text("A first message that is long enough to matter for the hint under the box");
        harness.frame(Vec::new());
        assert_ne!(harness.state.warnings(&harness.catalog), Vec::<String>::new());
        nothing_meets(&harness, &format!("{width}x{height} with problems"));
    }
}

#[test]
fn start_stands_right_under_the_last_block_at_the_right_edge() {
    let harness = Harness::sized(Group::Repo, 980.0, 800.0);
    let placed = harness.placed();
    let start = placed.start.unwrap();
    assert_eq!(start.height(), crate::screen_kit::Size::Regular.height());
    let sheet = placed.sheet.unwrap();
    assert_eq!(start.right(), sheet.right() - layout::PAD);
    assert_eq!(start.bottom(), sheet.bottom() - layout::PAD);
    let gap = start.top() - placed.hints.unwrap().bottom();
    assert!((0.0..24.0).contains(&gap), "{gap}");
}

#[test]
fn a_pane_too_short_for_the_message_scrolls_and_the_footer_stays_pinned() {
    let tall = Harness::sized(Group::Repo, 980.0, 560.0).placed().start.unwrap();
    let short = Harness::sized(Group::Repo, 980.0, 330.0);
    let start = short.placed().start.unwrap();
    assert_eq!(start.bottom(), short.placed().sheet.unwrap().bottom() - layout::PAD);
    assert!(short.area.contains_rect(short.placed().sheet.unwrap()));
    assert_eq!(start.size(), tall.size());
    assert!(
        short.placed().base.unwrap().bottom() > start.top(),
        "the body scrolls under the footer"
    );
}

#[test]
fn up_and_down_move_the_pick_and_stop_at_the_ends() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.press(Key::ArrowUp);
    assert_eq!(harness.state.selected(), 0);
    harness.press(Key::ArrowDown);
    harness.press(Key::ArrowDown);
    assert_eq!(harness.state.selected(), 2);
    assert_eq!(harness.state.selected_id(&harness.catalog).as_deref(), Some("gemini"));
    harness.press(Key::ArrowUp);
    assert_eq!(harness.state.selected(), 1);
    for _ in 0..12 {
        harness.press(Key::ArrowDown);
    }
    assert_eq!(harness.state.selected(), harness.state.visible(&harness.catalog).len() - 1);
}

#[test]
fn up_and_down_are_left_to_a_focused_text_field() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.press(Key::ArrowDown);
    assert_eq!(harness.state.selected(), 0);
}

#[test]
fn the_picked_row_stays_in_view_when_the_keys_move_it() {
    let mut harness = Harness::unfocused_sized(Group::Repo, 980.0, 420.0);
    let last = harness.state.visible(&harness.catalog).len() - 1;
    for _ in 0..last {
        harness.press(Key::ArrowDown);
        harness.frame(Vec::new());
    }
    harness.frame(Vec::new());
    let lane = harness.placed().lane.unwrap();
    let row = harness.placed().selected_row.unwrap();
    assert!(row.top() >= lane.top() && row.bottom() <= lane.bottom() + 0.5, "{row:?} in {lane:?}");
    for _ in 0..last {
        harness.press(Key::ArrowUp);
        harness.frame(Vec::new());
    }
    harness.frame(Vec::new());
    let row = harness.placed().selected_row.unwrap();
    assert!(row.top() >= lane.top() && row.bottom() <= lane.bottom() + 0.5, "{row:?} in {lane:?}");
}

#[test]
fn a_picks_the_agent_kind_and_the_control_lists_a_segment_for_each_kind() {
    let mut harness = Harness::unfocused(Group::Repo);
    assert_eq!(harness.press(Key::A), None);
    assert_eq!(harness.state.kind(), Kind::Agent);
    assert!(harness.placed().kinds.iter().all(Option::is_some));
}

fn level_center(harness: &Harness, level: Level) -> egui::Pos2 {
    let index = Level::ALL.iter().position(|l| *l == level).unwrap();
    harness.placed().tiles[index].expect("the tile").center()
}

#[test]
fn clicking_yolo_in_other_keeps_the_level_and_shows_the_reason_under_the_control() {
    let mut harness = Harness::new(Group::Other);
    assert_eq!(harness.placed().level_note, None);
    let at = level_center(&harness, Level::Yolo);
    let level = harness.state.level();
    harness.click(at);
    harness.frame(Vec::new());
    assert_eq!(harness.state.level(), level);
    let note = harness.placed().level_note.expect("the reason shows");
    let control = harness.placed().permission.unwrap();
    assert!(note.top() > control.bottom());
    assert!(harness.state.level_note().is_some_and(|text| text.contains("not in Other")));
    let at = level_center(&harness, Level::Edits);
    harness.click(at);
    harness.frame(Vec::new());
    assert_eq!(harness.state.level(), Level::Edits);
    assert_eq!(harness.placed().level_note, None);
}

#[test]
fn right_onto_a_refused_yolo_shows_the_reason_and_stays_put() {
    let mut harness = Harness::unfocused(Group::Other);
    harness.state.set_level(Level::Auto, &harness.catalog);
    harness.press(Key::ArrowRight);
    harness.frame(Vec::new());
    assert_eq!(harness.state.level(), Level::Auto);
    assert!(harness.placed().level_note.is_some());
    harness.press(Key::ArrowLeft);
    harness.frame(Vec::new());
    assert_eq!(harness.placed().level_note, None);
}

#[test]
fn a_yolo_default_in_other_opens_at_ask_with_nothing_refused() {
    let mut harness = Harness::new(Group::Other);
    let defaults = NewTabPrefs { permission: Some(Level::Yolo), ..NewTabPrefs::default() };
    harness.state =
        NewTab::open(Group::Other, "web".into(), PathBuf::from("/work/web"), Vec::new(), None, 3)
            .with_defaults(defaults);
    harness.state.settle(&harness.catalog);
    harness.frame(Vec::new());
    harness.frame(Vec::new());
    assert_eq!(harness.state.level(), Level::Ask);
    assert_eq!(harness.placed().level_note, None);
}

#[test]
fn a_repo_form_has_nothing_refused_so_no_note() {
    let repo = Harness::new(Group::Repo);
    assert_eq!(repo.placed().level_note, None);
}

#[test]
fn the_reason_appearing_moves_nothing_below_it() {
    let mut harness = Harness::new(Group::Other);
    let before = harness.placed();
    let at = level_center(&harness, Level::Yolo);
    harness.click(at);
    harness.frame(Vec::new());
    let after = harness.placed();
    assert!(after.level_note.is_some());
    assert_eq!((before.name, before.message), (after.name, after.message));
}

fn tooltip_shows(harness: &mut Harness, over: Level) -> bool {
    let at = level_center(harness, over);
    harness.frame(vec![Event::PointerMoved(at)]);
    for _ in 0..12 {
        harness.frame(Vec::new());
    }
    harness.ctx.memory(|memory| {
        memory.areas().visible_layer_ids().into_iter().any(|id| id.order == egui::Order::Tooltip)
    })
}

#[test]
fn hovering_the_greyed_yolo_segment_shows_its_reason_as_a_tooltip_and_an_open_one_shows_none() {
    assert!(tooltip_shows(&mut Harness::new(Group::Other), Level::Yolo));
    assert!(!tooltip_shows(&mut Harness::new(Group::Other), Level::Auto));
    assert!(!tooltip_shows(&mut Harness::new(Group::Repo), Level::Yolo));
    let mut picked = Harness::new(Group::Repo);
    picked.state.set_level(Level::Yolo, &picked.catalog);
    assert!(tooltip_shows(&mut picked, Level::Yolo), "the picked one says the flags it adds");
}

#[test]
fn an_empty_list_says_why() {
    assert_eq!(empty_text("zz", true), "No agent matches \"zz\".");
    assert!(empty_text("", true).starts_with("No agent CLI found on PATH."));
    assert_eq!(empty_text("", false), "The agents are still loading...");
}

#[test]
fn enter_in_the_message_box_is_a_new_line_and_cmd_enter_starts_with_both_lines() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.type_text("first line");
    assert_eq!(harness.press(Key::Enter), None);
    harness.type_text("second line");
    assert_eq!(harness.state.text(), "first line\nsecond line");
    assert!(harness.typing(), "the keyboard stays in the box");
    let out = harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]);
    let Request::Agent(request) = started(out) else { panic!("agent") };
    assert_eq!(request.task, "first line\nsecond line");
    assert_eq!(harness.state.text(), "first line\nsecond line", "Cmd+Enter adds no line");
}

#[test]
fn a_file_dropped_on_the_window_becomes_a_chip_after_the_words_before_the_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes.csv");
    std::fs::write(&notes, "a,b").unwrap();
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.type_text("read this");
    assert_eq!(harness.chips(), 0);
    harness.drop_files(vec![notes.clone()]);
    assert_eq!(harness.chips(), 1);
    assert!(harness.typing(), "the box takes the keyboard back");
    let out = harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]);
    let Request::Agent(request) = started(out) else { panic!("agent") };
    assert_eq!(request.task, format!("read this {}", notes.display()));
}

#[test]
fn a_dropped_file_goes_with_the_space_after_it_and_a_second_backspace() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.csv");
    std::fs::write(&file, "x").unwrap();
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.drop_files(vec![file]);
    assert_eq!(harness.chips(), 1);
    harness.press(Key::Backspace);
    assert_eq!(harness.chips(), 1, "the first press takes the space behind the chip");
    harness.press(Key::Backspace);
    harness.frame(Vec::new());
    assert_eq!(harness.chips(), 0);
    assert_eq!(harness.state.text(), "");
}

#[test]
fn the_box_keeps_the_edges_of_the_fields_under_it_and_the_height_the_layout_gives() {
    let harness = Harness::new(Group::Repo);
    let placed = harness.placed();
    let (message, lane, base) =
        (placed.message.unwrap(), placed.lane.unwrap(), placed.base.unwrap());
    assert_eq!(message.left(), lane.left());
    assert_eq!(message.right(), base.right());
    let boxed = harness
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Vec(inner) => inner.iter().find_map(|shape| match shape {
                egui::Shape::Rect(r)
                    if r.fill == brand::card()
                        && r.corner_radius.nw == 14
                        && r.rect.top() >= message.top() - 2.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            }),
            egui::Shape::Rect(r)
                if r.fill == brand::card()
                    && r.corner_radius.nw == 14
                    && r.rect.top() >= message.top() - 2.0 =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("the composer's card");
    assert_eq!(
        (boxed.left(), boxed.right(), boxed.bottom()),
        (message.left() - 1.0, message.right() + 1.0, message.bottom())
    );
    assert!(boxed.height() >= layout::MESSAGE_MIN_H);
}

#[test]
fn esc_in_a_box_with_the_command_list_open_closes_the_list_and_not_the_sheet() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.state.commands = std::sync::Arc::new(crate::slash::builtins());
    harness.type_text("/");
    harness.frame(Vec::new());
    assert_eq!(harness.press(Key::Escape), None, "the list takes it");
    assert!(harness.typing(), "the keyboard is still in the box");
    harness.frame(Vec::new());
    assert_eq!(harness.press(Key::Escape), None, "the next one only lets go of the box");
    assert_eq!(harness.press(Key::Escape), Some(Out::Close));
}

#[test]
fn text_dragged_over_in_the_message_box_stays_selected_while_no_file_arrives() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.type_text("I got this email ");
    harness.drop_files(vec![PathBuf::from("/x/notice.eml")]);
    harness.type_text(" how does this affect us");
    harness.frame(Vec::new());
    let (pos, galley) = harness
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) if t.galley.text() == harness.state.text() => {
                Some((t.pos, t.galley.clone()))
            }
            _ => None,
        })
        .expect("the message was painted");
    let at = |index: usize| {
        pos + galley.pos_from_cursor(egui::text::CCursor::new(index)).center().to_vec2()
    };
    let (from, to) = (at(2), at(harness.state.text().chars().count() - 3));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let selected = |harness: &Harness| {
        egui::TextEdit::load_state(&harness.ctx, crate::new_tab_fields::text_id())
            .and_then(|state| state.cursor.char_range())
            .is_some_and(|range| range.primary != range.secondary)
    };
    harness.frame(vec![Event::PointerMoved(from)]);
    harness.frame(vec![button(from, true)]);
    for step in 1..=6 {
        harness.state.insert_files(&harness.ctx, Vec::new());
        harness.frame(vec![Event::PointerMoved(from + (to - from) * (step as f32 / 6.0))]);
    }
    harness.frame(vec![button(to, false)]);
    assert!(selected(&harness), "the drag selected the text");
    harness.state.insert_files(&harness.ctx, Vec::new());
    harness.frame(Vec::new());
    assert!(selected(&harness), "an empty insert keeps the selection");
}

fn text_center(harness: &Harness, text: &str) -> egui::Pos2 {
    harness
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => {
                Some(shape.visual_bounding_rect().center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("nothing painted {text:?}"))
}

fn open_model(harness: &mut Harness) {
    let at = harness.placed().model.expect("the model field").center();
    harness.click(at);
    harness.frame(Vec::new());
    assert!(egui::Popup::is_id_open(&harness.ctx, model_menu_id()));
}

fn open_effort(harness: &mut Harness) {
    let at = harness.placed().effort.expect("the effort field").center();
    harness.click(at);
    harness.frame(Vec::new());
    assert!(egui::Popup::is_id_open(&harness.ctx, effort_menu_id()));
}

fn with_custom_models(harness: &mut Harness) {
    let mut providers = harness.catalog.defaults().unwrap().clone();
    providers.provider.get_mut("claude").unwrap().custom_models = vec![
        CustomModel { name: "claude-next-beta".into(), beta: true, effort: Some("high".into()) },
        CustomModel { name: "claude-plain".into(), beta: false, effort: None },
    ];
    harness.catalog.set_providers(providers);
    harness.frame(Vec::new());
}

#[test]
fn model_and_effort_sit_side_by_side_under_permission_and_stack_in_a_narrow_pane() {
    let wide = Harness::new(Group::Repo).placed();
    let (model, effort, permission) =
        (wide.model.unwrap(), wide.effort.unwrap(), wide.permission.unwrap());
    assert!(model.right() < effort.left() && model.top() == effort.top());
    assert!(permission.bottom() < model.top());
    let narrow = Harness::sized(Group::Repo, 500.0, 900.0).placed();
    let (model, effort) = (narrow.model.unwrap(), narrow.effort.unwrap());
    assert!(model.bottom() < effort.top() && model.left() == effort.left());
}

#[test]
fn m_opens_the_model_dropdown_and_e_the_effort_one_while_no_text_field_has_the_keyboard() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.press(Key::M);
    assert!(egui::Popup::is_id_open(&harness.ctx, model_menu_id()));
    assert_eq!(harness.press(Key::Escape), None);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    harness.press(Key::E);
    assert!(egui::Popup::is_id_open(&harness.ctx, effort_menu_id()));
}

#[test]
fn m_and_e_are_left_to_a_focused_text_field() {
    let mut harness = Harness::in_the_box(Group::Repo);
    harness.frame(vec![Event::Text("me".into()), key(Key::M), key(Key::E)]);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert!(harness.state.text().contains("me"));
}

#[test]
fn e_does_nothing_for_a_cli_with_no_effort_flag() {
    let mut harness = Harness::unfocused(Group::Repo);
    harness.state.select_id("gemini", &harness.catalog);
    harness.frame(Vec::new());
    harness.press(Key::E);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert!(painted(&harness).iter().any(|text| text == "not supported by this CLI"));
    let at = harness.placed().effort.unwrap().center();
    harness.click(at);
    harness.frame(Vec::new());
    assert!(!egui::Popup::is_any_open(&harness.ctx));
}

#[test]
fn picking_a_model_row_changes_the_launch_and_default_goes_back() {
    let mut harness = Harness::new(Group::Repo);
    open_model(&mut harness);
    let rows = painted(&harness);
    assert!(
        ["Default", "opus", "sonnet", "haiku"]
            .iter()
            .all(|name| rows.contains(&(*name).to_owned()))
    );
    let at = text_center(&harness, "sonnet");
    harness.click(at);
    harness.frame(Vec::new());
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert_eq!(harness.state.model(&harness.catalog), "sonnet");
    let Request::Agent(request) =
        started(harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]))
    else {
        panic!("agent request")
    };
    assert_eq!(request.spec.model.as_deref(), Some("sonnet"));
    assert_eq!(request.spec.effective_effort(), Some("high"), "untouched effort follows the model");

    open_model(&mut harness);
    let at = text_center(&harness, "Default");
    harness.click(at);
    harness.frame(Vec::new());
    assert_eq!(harness.state.model(&harness.catalog), "opus");
}

#[test]
fn a_name_typed_in_the_model_dropdown_is_used_as_typed_and_the_menu_closes() {
    let mut harness = Harness::new(Group::Repo);
    open_model(&mut harness);
    assert!(harness.typing(), "the typing line takes the keyboard when the menu opens");
    harness.type_text("my-beta-model");
    harness.press(Key::Enter);
    harness.frame(Vec::new());
    assert_eq!(harness.state.model(&harness.catalog), "my-beta-model");
    assert!(!egui::Popup::is_any_open(&harness.ctx));
}

#[test]
fn an_empty_typed_name_picks_nothing() {
    let mut harness = Harness::new(Group::Repo);
    open_model(&mut harness);
    harness.press(Key::Enter);
    assert_eq!(harness.state.model(&harness.catalog), "opus");
}

#[test]
fn custom_models_are_listed_under_custom_with_a_beta_chip_and_bring_their_effort() {
    let mut harness = Harness::new(Group::Repo);
    with_custom_models(&mut harness);
    open_model(&mut harness);
    let rows = painted(&harness);
    for want in ["CUSTOM", "claude-next-beta", "claude-plain", "Beta"] {
        assert!(rows.contains(&want.to_owned()), "{want} in {rows:?}");
    }
    assert_eq!(
        rows.iter().filter(|text| *text == "Beta").count(),
        1,
        "only the beta one is tagged"
    );
    let at = text_center(&harness, "claude-next-beta");
    harness.click(at);
    harness.frame(Vec::new());
    let Request::Agent(request) =
        started(harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]))
    else {
        panic!("agent request")
    };
    assert_eq!(request.spec.model.as_deref(), Some("claude-next-beta"));
    assert_eq!(request.spec.effort.as_deref(), Some("high"));
    assert!(painted(&harness).iter().any(|text| text == "Default (high)"));
}

#[test]
fn the_effort_dropdown_lists_the_six_with_the_real_default_and_a_pick_goes_into_the_launch() {
    let mut harness = Harness::new(Group::Repo);
    open_effort(&mut harness);
    let rows = painted(&harness);
    for want in ["Default (medium)", "Low", "Medium", "High", "Extra high", "Max"] {
        assert!(rows.contains(&want.to_owned()), "{want} in {rows:?}");
    }
    let at = text_center(&harness, "Max");
    harness.click(at);
    harness.frame(Vec::new());
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    let Request::Agent(request) =
        started(harness.frame(vec![key_with(Key::Enter, Modifiers::COMMAND)]))
    else {
        panic!("agent request")
    };
    assert_eq!(request.spec.effort.as_deref(), Some("max"));
}

fn listed(number: u64, title: &str, branch: Option<&str>) -> tidewatch_core::start_from::Listed {
    tidewatch_core::start_from::Listed {
        number,
        title: title.to_owned(),
        url: format!("https://github.com/acme/web/pull/{number}"),
        branch: branch.map(str::to_owned),
    }
}

fn with_pulls() -> Harness {
    let mut harness = Harness::as_it_opens(Group::Repo, 900.0, 800.0);
    harness.press(Key::Escape);
    harness.press(Key::P);
    harness.state.source.listing =
        std::sync::Arc::new(crate::new_tab::source::Listing::Ready(vec![
            listed(9, "Totals", Some("totals")),
            listed(8, "Typo", None),
        ]));
    harness.frame(Vec::new());
    harness.frame(Vec::new());
    harness
}

#[test]
fn p_lists_the_pull_requests_and_enter_fills_the_message_from_the_picked_one() {
    let mut harness = with_pulls();
    assert!(harness.typing(), "the find field has the keyboard");
    nothing_meets(&harness, "with the list open");
    harness.press(Key::ArrowDown);
    assert_eq!(harness.press(Key::Enter), None);
    harness.frame(Vec::new());
    assert!(harness.state.text().starts_with("Work on PR #8: Typo"), "{}", harness.state.text());
    assert_eq!(harness.placed().list, None);
    harness.type_text("Only the tests.");
    let sent = crate::tokens::sendable(harness.state.text());
    assert!(sent.ends_with("pull/8\nOnly the tests."), "{sent}");
    harness.press(Key::Escape);
    harness.press(Key::A);
    assert_eq!(harness.state.text(), "Only the tests.", "Blank takes back only the filled line");
}

#[test]
fn a_click_on_a_row_picks_it_and_a_click_on_its_side_opens_the_list_again() {
    let mut harness = with_pulls();
    let at = text_center(&harness, "Totals");
    harness.click(at);
    harness.frame(Vec::new());
    assert_eq!(harness.state.base(None).as_deref(), Some("origin/totals"));
    assert_eq!(harness.placed().list, None);
    harness.click(harness.placed().sides[1].unwrap().center());
    harness.frame(Vec::new());
    assert!(harness.placed().list.is_some());
}

#[test]
fn esc_folds_the_list_before_it_closes_the_sheet() {
    let mut harness = with_pulls();
    assert_eq!(harness.press(Key::Escape), None);
    harness.frame(Vec::new());
    assert_eq!(harness.placed().list, None);
    assert_eq!(harness.press(Key::Escape), None, "this one leaves the message box");
    assert_eq!(harness.press(Key::Escape), Some(Out::Close));
}

#[test]
fn letters_typed_in_the_find_field_search_and_start_nothing() {
    let mut harness = with_pulls();
    harness.frame(vec![Event::Text("ty".into()), key(Key::S), key(Key::R)]);
    harness.frame(Vec::new());
    assert_eq!(harness.state.kind(), Kind::Agent);
    let texts = painted(&harness);
    assert!(texts.iter().any(|text| text == "Typo") && !texts.iter().any(|text| text == "Totals"));
}

#[test]
fn a_folder_outside_git_shows_no_pull_requests_and_the_kinds_wait_behind_more_options() {
    let mut harness = Harness::as_it_opens(Group::Other, 900.0, 800.0);
    assert_eq!(harness.placed().sides, [None; 4]);
    assert_eq!(harness.placed().kinds, [None; 3]);
    harness.press(Key::Escape);
    harness.press(Key::P);
    harness.frame(Vec::new());
    assert_eq!(harness.placed().list, None);
}

#[test]
fn the_sheet_is_as_tall_as_its_content_and_never_taller_than_the_window() {
    let folded = Harness::as_it_opens(Group::Repo, 1200.0, 900.0).placed().sheet.unwrap();
    let open = Harness::sized(Group::Repo, 1200.0, 900.0).placed().sheet.unwrap();
    assert_eq!(folded.min, open.min, "it grows downward only");
    assert!(folded.height() < open.height() && open.bottom() < 900.0);
    let short = Harness::sized(Group::Repo, 640.0, 420.0);
    assert!(short.area.contains_rect(short.placed().sheet.unwrap()));
}
