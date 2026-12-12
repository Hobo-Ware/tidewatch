//! Providers page: rendering, selecting, editing, the save bar and the helpers.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Vec2, pos2};
use tidewatch_core::providers::{CustomModel, Providers};

use super::*;

fn agents() -> Vec<(String, String)> {
    vec![
        ("claude".into(), "Claude Code".into()),
        ("codex".into(), "Codex".into()),
        ("gemini".into(), "Gemini CLI".into()),
    ]
}

fn editor() -> Editor {
    Editor::new(&Providers::seeded(&["claude".to_owned(), "codex".to_owned()]), &agents())
}

fn probes() -> Probes {
    Probes::from([
        ("claude".to_owned(), Availability::Found(Some("2.1.299".into()))),
        ("codex".to_owned(), Availability::Probing),
        ("gemini".to_owned(), Availability::Missing),
    ])
}

const AREA: Vec2 = Vec2::new(1048.0, 752.0);
const SMALL_WINDOWS: [Vec2; 6] = [
    Vec2::new(690.0, 578.0),
    Vec2::new(716.0, 578.0),
    Vec2::new(740.0, 578.0),
    Vec2::new(690.0, 700.0),
    Vec2::new(716.0, 700.0),
    Vec2::new(740.0, 700.0),
];

fn input(area: Vec2, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), area)),
        focused: true,
        events,
        ..RawInput::default()
    }
}

fn press(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

struct Painted {
    text: String,
    rect: Rect,
    full: Rect,
    color: Color32,
}

fn painted(out: &egui::FullOutput) -> Vec<Painted> {
    out.shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => {
                let rect = text.visual_bounding_rect().intersect(clipped.clip_rect);
                let color = text.galley.job.sections.first()?.format.color;
                (rect.width() > 0.0 && rect.height() > 0.0).then(|| Painted {
                    text: text.galley.text().to_owned(),
                    rect,
                    full: text.visual_bounding_rect(),
                    color,
                })
            }
            _ => None,
        })
        .collect()
}

struct Harness {
    ctx: egui::Context,
    editor: Editor,
    area: Vec2,
    seen: Vec<Painted>,
}

impl Harness {
    fn new(editor: Editor) -> Self {
        Self::sized(editor, AREA)
    }

    fn sized(editor: Editor, area: Vec2) -> Self {
        let ctx = crate::fonts::test_context();
        crate::brand::tint_visuals(&ctx);
        Self { ctx, editor, area, seen: Vec::new() }
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Action> {
        let mut answer = None;
        let editor = &mut self.editor;
        let out = self.ctx.run_ui(input(self.area, events), |ui| {
            let area = ui.max_rect();
            answer = page(ui, area, editor, &probes(), "profiles.toml");
        });
        self.seen = painted(&out);
        answer
    }

    fn card(&self) -> Rect {
        let inner = page_area(Rect::from_min_size(pos2(0.0, 0.0), self.area));
        columns(inner, inner.top() + crate::settings_ui::HEADER_H).1
    }

    fn on_card(&self, text: &str) -> Option<&Painted> {
        let card = self.card();
        self.seen.iter().find(|painted| painted.text == text && card.contains_rect(painted.rect))
    }

    fn click_text(&mut self, text: &str) {
        self.frame(vec![]);
        let rect = self.on_card(text).unwrap_or_else(|| panic!("{text:?} is on the card")).rect;
        self.click(rect.center());
    }

    fn click(&mut self, at: Pos2) -> Option<Action> {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![press(at, true)]);
        self.frame(vec![press(at, false)])
    }

    fn scan(
        &mut self,
        xs: std::ops::Range<i32>,
        ys: std::ops::Range<i32>,
        until: impl Fn(&Self) -> bool,
    ) -> bool {
        self.frame(vec![]);
        for y in ys.step_by(6) {
            for x in xs.clone().step_by(6) {
                self.click(pos2(x as f32, y as f32));
                if until(self) {
                    return true;
                }
            }
        }
        false
    }
}

#[test]
fn the_page_renders_every_state_and_asks_for_nothing_until_clicked() {
    let mut harness = Harness::new(editor());
    for index in 0..harness.editor.drafts.len() {
        harness.editor.select(index);
        for _ in 0..2 {
            assert!(harness.frame(vec![]).is_none());
        }
    }
    harness.editor.drafts[0].level = Level::Yolo;
    harness.editor.drafts[0].effort = "ultra".into();
    harness.editor.touched();
    harness.editor.error = Some("Could not save: disk full".into());
    for _ in 0..2 {
        assert!(harness.frame(vec![]).is_none());
    }
    harness.editor.drafts.clear();
    assert!(harness.frame(vec![]).is_none());
}

#[test]
fn an_agent_that_is_not_installed_is_not_listed_and_the_selection_moves_off_it() {
    let mut harness = Harness::new(editor());
    harness.editor.select(2);
    harness.frame(vec![]);
    harness.frame(vec![]);
    assert_ne!(harness.editor.selected, 2, "gemini is missing");
    assert!(harness.on_card("Gemini CLI").is_none());
    let listed = harness.seen.iter().any(|painted| painted.text == "Gemini CLI");
    assert!(!listed, "the list skips a missing CLI");
}

#[test]
fn clicking_a_row_of_the_list_selects_that_agent() {
    let mut harness = Harness::new(editor());
    let found = harness.scan(114..394, 100..700, |h| h.editor.selected == 1);
    assert!(found, "a row of the list selects its agent");
    assert!(!harness.editor.dirty, "choosing an agent is not an edit");
}

fn claude_draft() -> Editor {
    let mut editor = editor();
    editor.drafts[0].model = "opus".into();
    editor.drafts[0].effort = "medium".into();
    editor.drafts[0].level = Level::Edits;
    editor
}

#[test]
fn effort_and_permission_are_segmented_controls_with_every_option() {
    let mut harness = Harness::new(claude_draft());
    harness.frame(vec![]);
    let efforts = ["Default (medium)", "Low", "Medium", "High", "Extra high", "Max"];
    let levels = Level::ALL.map(Level::label);
    for label in efforts.into_iter().chain(levels) {
        assert!(harness.on_card(label).is_some(), "{label} is a segment on the card");
    }
    let label = harness.on_card("Effort").unwrap().rect;
    let segment = harness.on_card("Default (medium)").unwrap().rect;
    let edge = segment.left() - label.left();
    assert!((12.0..=14.0).contains(&edge), "Effort: Default starts {edge} px in");
    let label = harness.on_card("Permission level").unwrap().rect;
    let segment = harness.on_card("Read only").unwrap().rect;
    assert!((12.0..=14.0).contains(&(segment.left() - label.left())));
}

type Holds = fn(&Draft) -> bool;

#[test]
fn clicking_a_segment_sets_the_effort_or_the_level_and_marks_the_page_unsaved() {
    let cases: [(&str, Holds); 4] = [
        ("High", |d| d.effort == "high"),
        ("Extra high", |d| d.effort == "xhigh"),
        ("Default (medium)", |d| d.effort.is_empty()),
        ("Read only", |d| d.level == Level::Plan),
    ];
    for (label, holds) in cases {
        let mut harness = Harness::new(claude_draft());
        harness.click_text(label);
        assert!(holds(&harness.editor.drafts[0]), "{label}");
        assert!(harness.editor.dirty, "{label} is an edit");
    }
    let mut harness = Harness::new(claude_draft());
    harness.click_text("YOLO");
    assert_eq!(harness.editor.drafts[0].level, Level::Yolo);
}

#[test]
fn yolo_keeps_its_red_ink_in_the_segment() {
    let mut harness = Harness::new(claude_draft());
    harness.frame(vec![]);
    assert_eq!(harness.on_card("YOLO").unwrap().color, crate::brand::red());
    assert_ne!(harness.on_card("Auto").unwrap().color, crate::brand::red());
    harness.editor.drafts[0].level = Level::Yolo;
    harness.frame(vec![]);
    assert_eq!(harness.on_card("YOLO").unwrap().color, crate::brand::red());
}

#[test]
fn a_description_line_sits_directly_under_effort_and_under_permission() {
    let mut harness = Harness::new(claude_draft());
    harness.frame(vec![]);
    let pairs = [
        ("Medium", effort_line("medium", Some("medium"))),
        ("Auto edit", level_note(Level::Edits).to_owned()),
    ];
    for (segment, line) in pairs {
        let control = harness.on_card(segment).unwrap().rect;
        let line = harness.on_card(&line).unwrap_or_else(|| panic!("{line:?} is on the card")).rect;
        let gap = line.top() - control.bottom();
        assert!((0.0..=24.0).contains(&gap), "{segment}: the line is {gap} px under the control");
        assert!(line.height() < 20.0, "{segment}: one line, not {}", line.height());
        assert_eq!(line.left(), harness.on_card("Effort").unwrap().rect.left());
    }
}

#[test]
fn spare_height_goes_below_the_last_field_and_never_between_fields() {
    let places = |height: f32| {
        let mut harness = Harness::sized(claude_draft(), vec2(AREA.x, height));
        harness.frame(vec![]);
        ["Model", "Effort", "Permission level", "Advanced: extra arguments"]
            .map(|text| harness.on_card(text).unwrap_or_else(|| panic!("{text}")).rect.top())
    };
    assert_eq!(places(752.0), places(1000.0));
}

#[test]
fn the_save_bar_saves_and_reverts_only_once_there_are_edits() {
    let mut harness = Harness::new(editor());
    harness.frame(vec![]);
    let mut saves = None;
    for x in (786..936).step_by(6) {
        saves = saves.or(harness.click(pos2(x as f32, 698.0)));
    }
    assert!(saves.is_none(), "no bar, no Save");

    harness.editor.drafts[0].model = "changed".into();
    harness.editor.touched();
    harness.frame(vec![]);
    let mut saves = None;
    for x in (878..936).step_by(6) {
        saves = saves.or(harness.click(pos2(x as f32, 698.0)));
    }
    assert!(matches!(saves, Some(Action::Save)));
    assert!(
        harness.editor.dirty,
        "saving is the app's job, the editor stays dirty until it answers"
    );

    for x in (786..866).step_by(6) {
        harness.click(pos2(x as f32, 698.0));
        if !harness.editor.dirty {
            break;
        }
    }
    assert!(!harness.editor.dirty, "Revert throws the edit away");
    assert_eq!(harness.editor.drafts[0].model, "opus");
}

#[test]
fn group_headers_say_what_the_probe_found() {
    let found = Availability::Found(Some("2.1.299".into()));
    assert_eq!(probe_label(Some(&found)).0, "2.1.299 found");
    assert_eq!(probe_label(Some(&Availability::Found(None))).0, "found");
    assert_eq!(
        probe_label(Some(&Availability::Missing)),
        ("not installed".to_owned(), brand::orange())
    );
    assert_eq!(probe_label(Some(&Availability::Probing)).0, "checking...");
    assert_eq!(probe_label(None).0, "checking...");
}

#[test]
fn the_summary_lists_model_effort_and_level_and_skips_what_is_empty() {
    let mut draft = editor().drafts[0].clone();
    draft.model = " opus ".into();
    draft.effort = "medium".into();
    draft.level = Level::Edits;
    assert_eq!(summary(&draft), "opus \u{b7} medium \u{b7} Auto edit");
    draft.model.clear();
    draft.effort = "  ".into();
    assert_eq!(summary(&draft), "Auto edit");
}

#[test]
fn every_level_has_its_note_and_effort_keeps_a_custom_value_visible() {
    for level in Level::ALL {
        let note = level_note(level);
        assert!(note.len() > 8, "{level:?}");
        assert!(note.starts_with(char::is_uppercase), "{note}");
    }
    let usual: Vec<String> =
        effort_choices("high", None).into_iter().map(|(value, _)| value).collect();
    assert_eq!(usual, ["", "low", "medium", "high", "xhigh", "max"]);
    let custom = effort_choices(" ultra ", None);
    assert_eq!(custom.last(), Some(&("ultra".to_owned(), "ultra".to_owned())));
    assert_eq!(custom.len(), 7);
    assert_eq!(effort_choices("", None).len(), 6);
    let labelled = effort_choices("", Some("high"));
    assert_eq!(labelled[0], (String::new(), "Default (high)".to_owned()));
    assert_eq!(effort_choices("", None)[0].1, "Default");
}

#[test]
fn every_effort_has_its_own_one_line_description_and_a_custom_one_is_passed_through() {
    let lines: Vec<String> =
        ["", "low", "medium", "high", "xhigh", "max", "ultra"].map(|e| effort_line(e, None)).into();
    let mut distinct = lines.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), lines.len(), "{lines:?}");
    assert!(lines.iter().all(|line| line.len() < 60 && !line.contains('\n')), "{lines:?}");
    assert_eq!(effort_line(" high ", None), effort_line("high", None));
    assert!(effort_line("", Some("high")).contains("high"));
    assert!(!effort_line("", None).contains('('));
}

#[test]
fn each_known_agent_has_its_own_badge_and_an_unknown_one_a_neutral_letter() {
    let letters: Vec<String> =
        ["claude", "codex", "gemini", "copilot"].iter().map(|id| tint(id).0).collect();
    assert_eq!(letters, ["C", "X", "G", "P"]);
    let (letter, colors) = tint("aider");
    assert_eq!(letter, "A");
    assert_ne!(colors, tint("claude").1);
    assert_eq!(tint("").0, "");
}

fn draw_in(width: f32, add: impl FnMut(&mut Ui)) -> Vec<(String, Rect)> {
    let ctx = crate::fonts::test_context();
    let mut add = add;
    let raw = || RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(width, 600.0))),
        ..RawInput::default()
    };
    let _ = ctx.run_ui(raw(), |ui| add(ui));
    let out = ctx.run_ui(raw(), |ui| add(ui));
    crate::screen_kit::painted_texts(&out)
}

#[test]
fn the_card_header_cuts_a_long_subtitle_short_inside_the_card() {
    let line = "opus \u{b7} medium \u{b7} Auto edit and a long tail that has to be cut short";
    let texts = draw_in(320.0, |ui| {
        let header = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(315.0, 96.0));
        crate::settings_ui::editor::card_header(ui, header, None, "Claude Code", line);
    });
    let subtitle = texts.iter().find(|(text, _)| text.starts_with("opus")).unwrap().1;
    assert!(subtitle.right() <= 315.0 - 20.0 + 0.5, "{subtitle:?}");
}

#[test]
fn the_header_names_the_agent_and_summarizes_its_defaults() {
    let mut harness = Harness::new(claude_draft());
    harness.frame(vec![]);
    assert!(harness.on_card("Claude Code").is_some());
    assert!(harness.on_card("opus \u{b7} medium \u{b7} Auto edit").is_some());
    assert!(harness.on_card("Delete").is_none(), "a provider is never deleted");
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.shrink(0.5).intersects(b.shrink(0.5))
}

#[test]
fn the_editor_keeps_every_text_apart_and_inside_the_card_at_900x640_and_the_default_size() {
    for area in SMALL_WINDOWS.into_iter().chain([AREA]) {
        for state in 0..4 {
            let mut harness = Harness::sized(claude_draft(), area);
            match state {
                1 => harness.editor.drafts[0].level = Level::Yolo,
                2 => {
                    harness.editor.drafts[0].effort = "ultra".into();
                    harness.editor.drafts[0].model = "a-model-named-with-many-words-in-it".into();
                }
                3 => {
                    harness.editor.drafts[0].model = "changed".into();
                    harness.editor.touched();
                    harness.editor.error = Some("Could not save: disk full".into());
                }
                _ => {}
            }
            harness.frame(vec![]);
            harness.frame(vec![]);
            let card = harness.card();
            let inside: Vec<&Painted> =
                harness.seen.iter().filter(|p| card.contains(p.full.left_center())).collect();
            assert!(inside.len() > 12, "{area:?} {state}: the card has its texts");
            let typed = {
                let draft = &harness.editor.drafts[0];
                [draft.extra_args.clone(), draft.model.clone()]
            };
            for painted in inside.iter().filter(|painted| !typed.contains(&painted.text)) {
                assert!(
                    painted.full.left() >= card.left() && painted.full.right() <= card.right(),
                    "{area:?} {state}: {:?} leaves the card {card:?}",
                    painted.text
                );
            }
            for (index, a) in inside.iter().enumerate() {
                for b in &inside[index + 1..] {
                    assert!(
                        !overlaps(a.rect, b.rect),
                        "{area:?} {state}: {:?} {:?} and {:?} {:?} overlap",
                        a.text,
                        a.rect,
                        b.text,
                        b.rect
                    );
                }
            }
        }
    }
}

fn two_custom_models() -> Editor {
    let mut editor = claude_draft();
    editor.drafts[0].custom_models = vec![
        CustomModel { name: "claude-next-beta".into(), beta: true, effort: Some("high".into()) },
        CustomModel { name: "claude-plain".into(), beta: false, effort: None },
    ];
    editor
}

#[test]
fn the_custom_models_list_sits_under_model_with_a_row_per_model_and_an_add_button() {
    let mut harness = Harness::new(two_custom_models());
    harness.frame(vec![]);
    let top = |text: &str| harness.on_card(text).unwrap_or_else(|| panic!("{text}")).rect.top();
    assert!(top("Model") < top("Custom models") && top("Custom models") < top("Effort"));
    assert!(
        top("claude-next-beta") < top("claude-plain") && top("claude-plain") < top("Add model")
    );
    assert!(top("Add model") < top("Effort"));
}

#[test]
fn a_draft_without_custom_models_shows_only_the_add_button() {
    let mut harness = Harness::new(claude_draft());
    harness.frame(vec![]);
    assert!(harness.on_card("Add model").is_some());
    assert!(harness.on_card("Beta").is_none());
}

#[test]
fn add_appends_a_blank_row_and_marks_the_page_unsaved() {
    let mut harness = Harness::new(two_custom_models());
    harness.click_text("Add model");
    assert_eq!(harness.editor.drafts[0].custom_models.len(), 3);
    assert_eq!(harness.editor.drafts[0].custom_models[2], CustomModel::default());
    assert!(harness.editor.dirty);
    assert_eq!(harness.editor.build().unwrap().provider["claude"].custom_models.len(), 2);
}

#[test]
fn the_beta_flag_toggles_per_row_and_ink_follows_it() {
    let mut harness = Harness::new(two_custom_models());
    harness.frame(vec![]);
    let tags: Vec<Color32> = harness
        .seen
        .iter()
        .filter(|painted| painted.text == "Beta")
        .map(|painted| painted.color)
        .collect();
    assert_eq!(tags, [brand::amber(), brand::muted()]);
    let second = harness.seen.iter().filter(|painted| painted.text == "Beta").nth(1).unwrap().rect;
    harness.click(second.center());
    let flags: Vec<bool> = harness.editor.drafts[0].custom_models.iter().map(|m| m.beta).collect();
    assert_eq!(flags, [true, true]);
    assert!(harness.editor.dirty);
}

#[test]
fn the_remove_button_drops_only_its_row() {
    let mut harness = Harness::new(two_custom_models());
    harness.frame(vec![]);
    let crosses: Vec<Rect> = harness
        .seen
        .iter()
        .filter(|painted| painted.text == crate::icons::Icon::Close.glyph())
        .map(|painted| painted.rect)
        .collect();
    assert_eq!(crosses.len(), 2);
    harness.click(crosses[0].center());
    let names: Vec<&str> =
        harness.editor.drafts[0].custom_models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["claude-plain"]);
    assert!(harness.editor.dirty);
}

#[test]
fn a_rows_effort_button_shows_its_effort_and_picks_from_the_six() {
    let mut harness = Harness::new(two_custom_models());
    harness.frame(vec![]);
    let plain = harness
        .seen
        .iter()
        .find(|painted| painted.text == "Default")
        .expect("the second row's effort button says Default")
        .rect;
    harness.click(plain.center());
    harness.frame(vec![]);
    let row = harness.seen.iter().rev().find(|painted| painted.text == "Extra high").unwrap().rect;
    harness.click(row.center());
    let efforts: Vec<Option<&str>> =
        harness.editor.drafts[0].custom_models.iter().map(|m| m.effort.as_deref()).collect();
    assert_eq!(efforts, [Some("high"), Some("xhigh")]);
    assert!(harness.editor.dirty);
}
