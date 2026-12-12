use super::*;
use crate::reader_turns::Work;
use crate::test_support::painted_text_rects;
use egui::{Event, Modifiers, PointerButton, RawInput, Rect};

const START: i64 = 1_000_000;
const END: i64 = START + 252_000;

fn turn(edits: usize) -> Group {
    Group {
        anchor: 0,
        key: 1,
        texts: vec![0],
        beats: Vec::new(),
        trailing: Work { steps: edits, edits, files_edited: edits, ..Work::default() },
        calls: Vec::new(),
        current: None,
        chips: Vec::new(),
        started_ms: Some(START),
        ended_ms: Some(END),
        closed: false,
        live: false,
    }
}

fn page(url: &str, at_ms: i64) -> Seen<Source> {
    Seen { what: Source::Url(url.into()), at_ms }
}

fn pr(number: u32, at_ms: i64) -> Seen<PrLink> {
    let url = format!("https://github.com/acme/web/pull/{number}");
    Seen { what: PrLink::of(&url).unwrap(), at_ms }
}

fn files(count: usize) -> Arc<Vec<FileStat>> {
    let file = |n| FileStat { path: format!("src/{n}.rs"), lines: Some((3, 1)) };
    Arc::new((0..count).map(file).collect())
}

fn labels(ready: &Ready) -> Vec<String> {
    std::iter::once(&ready.main).chain(&ready.others).map(Open::label).collect()
}

#[test]
fn the_main_button_is_the_preview_then_the_changes_then_the_pull_request() {
    let web = WebService { name: "web".into(), port: 5173 };
    let cases = [
        (
            Finds {
                files: files(4),
                prs: vec![pr(421, START + 5)],
                previews: vec![page("http://localhost:5173/settings", START + 9)],
                service: Some(web.clone()),
            },
            vec!["Open preview", "See changes", "PR #421"],
            "localhost:5173/settings \u{b7} 4 files changed \u{b7} 4m 12s",
        ),
        (
            Finds { files: files(1), service: Some(web), ..Finds::default() },
            vec!["Open preview", "See changes"],
            "web on localhost:5173 \u{b7} 1 file changed \u{b7} 4m 12s",
        ),
        (
            Finds { files: files(2), prs: vec![pr(421, 5), pr(400, 4)], ..Finds::default() },
            vec!["See changes", "PR #421", "PR #400"],
            "2 files changed \u{b7} 4m 12s",
        ),
        (Finds { prs: vec![pr(421, 5)], ..Finds::default() }, vec!["PR #421"], "4m 12s"),
    ];
    for (finds, want, line) in cases {
        let ready = ready(&finds, &turn(2)).unwrap();
        assert_eq!(
            (labels(&ready), ready.line.as_str()),
            (want.iter().map(|s| (*s).to_owned()).collect(), line)
        );
    }
}

#[test]
fn a_turn_that_left_nothing_to_open_has_no_card() {
    let old = Finds {
        files: files(3),
        prs: vec![pr(421, START - 60_000)],
        previews: vec![page("http://localhost:5173/", START - 60_000)],
        service: Some(WebService { name: "web".into(), port: 5173 }),
    };
    let only_files = Finds { files: files(3), ..Finds::default() };
    let opened_later =
        Finds { previews: vec![page("http://localhost:1/", END + 60_000)], ..Finds::default() };
    let cases = [
        ("a talk with no edits beside an old page and pull request", &old, 0, false),
        ("the same tab after an edit", &old, 1, true),
        ("changed files alone keep the footer", &only_files, 2, false),
        ("a page the owner opened after the turn", &opened_later, 2, false),
        ("nothing at all", &Finds::default(), 2, false),
    ];
    for (name, finds, edits, card) in cases {
        assert_eq!(ready(finds, &turn(edits)).is_some(), card, "{name}");
    }
}

#[test]
fn opening_the_preview_again_after_the_turn_keeps_the_card() {
    let again = Finds {
        previews: vec![
            page("http://localhost:5173/", START + 1),
            page("http://localhost:5173/", END + 90_000),
        ],
        ..Finds::default()
    };
    assert!(ready(&again, &turn(0)).is_some());
}

fn run(
    ready: &Ready,
    width: f32,
    click: Option<&str>,
) -> (Vec<(String, Rect)>, bool, Option<Source>) {
    let ctx = crate::fonts::test_context();
    let mut texts = Vec::new();
    let mut changes = false;
    let mut frame = |events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 500.0))),
            events,
            ..RawInput::default()
        };
        let out = ctx.run_ui(raw, |ui| changes |= show(ui, ready, &files(4), width));
        texts.clear();
        for clipped in &out.shapes {
            painted_text_rects(&clipped.shape, &mut texts);
        }
        texts.clone()
    };
    let drawn = frame(vec![]);
    if let Some(label) = click {
        let pos = drawn.iter().find(|(text, _)| text == label).unwrap().1.center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos)]);
        frame(vec![press(true)]);
        frame(vec![press(false)]);
    }
    (drawn, changes, crate::preview_glue::take_request(&ctx))
}

#[test]
fn the_buttons_open_what_they_say_and_stay_in_the_column() {
    let finds = Finds {
        files: files(4),
        prs: vec![pr(421, 1), pr(422, 2), pr(423, 3)],
        previews: vec![page("http://localhost:5173/a/very/long/settings/address/of/a/page", 4)],
        service: None,
    };
    let ready = ready(&finds, &turn(1)).unwrap();
    let (_, changes, opened) = run(&ready, 600.0, Some("Open preview"));
    assert!(!changes);
    assert_eq!(opened.as_ref(), Some(&finds.previews[0].what));
    let (_, changes, opened) = run(&ready, 600.0, Some("See changes"));
    assert!(changes && opened.is_none());
    for width in [240.0, 420.0, 900.0] {
        let (drawn, ..) = run(&ready, width, None);
        for label in ["Ready to try", "Open preview", "See changes", "PR #423"] {
            let (_, rect) = drawn.iter().find(|(text, _)| text == label).expect(label);
            assert!(rect.right() <= width, "{label} at {width}: {rect:?}");
        }
    }
}
