use egui::{Event, PointerButton, Pos2, RawInput, Shape};

use super::*;
use crate::test_support::painted_text_rects_nonblank;

const AREA: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(900.0, 600.0));

struct Run {
    out: Option<Out>,
    child: Option<Rect>,
    texts: Vec<(String, Rect)>,
    images: usize,
}

fn count_images(shape: &Shape) -> usize {
    match shape {
        Shape::Mesh(mesh) => usize::from(mesh.texture_id != egui::TextureId::default()),
        Shape::Vec(shapes) => shapes.iter().map(count_images).sum(),
        _ => 0,
    }
}

fn frame(ctx: &egui::Context, events: Vec<Event>, facts: &Facts<'_>) -> Run {
    let raw = RawInput { screen_rect: Some(AREA), events, focused: true, ..RawInput::default() };
    let mut shown = Shown::default();
    let output = ctx.run_ui(raw, |ui| shown = show(ui, AREA, facts));
    let mut texts = Vec::new();
    let mut images = 0;
    for clipped in &output.shapes {
        painted_text_rects_nonblank(&clipped.shape, &mut texts);
        images += count_images(&clipped.shape);
    }
    Run { out: shown.out, child: shown.child, texts, images }
}

fn frames(facts: &Facts<'_>) -> (egui::Context, Run) {
    let ctx = crate::fonts::test_context();
    frame(&ctx, Vec::new(), facts);
    let run = frame(&ctx, Vec::new(), facts);
    (ctx, run)
}

fn facts(renderer: Renderer, body: Body<'_>) -> Facts<'_> {
    Facts {
        id: egui::Id::new("t"),
        title: ("~/repo/docs/", "guide.md"),
        renderer,
        is_file: true,
        body,
        keys_free: true,
    }
}

fn at(run: &Run, text: &str) -> Option<Rect> {
    run.texts.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| *rect)
}

fn click(ctx: &egui::Context, at: Pos2, facts: &Facts<'_>) -> Option<Out> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, vec![Event::PointerMoved(at)], facts);
    frame(ctx, vec![button(true)], facts);
    frame(ctx, vec![button(false)], facts).out
}

#[test]
fn the_header_holds_back_the_title_the_tag_and_the_buttons_in_one_row() {
    let loaded = Loaded::Markdown("# Guide".into());
    let facts = facts(Renderer::Markdown, Body::Ready(&loaded));
    let (_, run) = frames(&facts);
    let back = at(&run, Icon::Back.glyph()).expect("back");
    let dir = at(&run, "~/repo/docs/").expect("folder");
    let name = at(&run, "guide.md").expect("name");
    let tag = at(&run, "Markdown").expect("tag");
    let open = at(&run, Icon::OpenOut.glyph()).expect("open");
    let reveal = at(&run, Icon::Folder.glyph()).expect("reveal");
    assert!(back.right() < dir.left() && dir.right() <= name.left() + 0.5);
    assert!(name.right() < tag.left() && tag.right() < open.left() && open.right() < reveal.left());
    for rect in [back, dir, name, tag, open, reveal] {
        assert!(rect.bottom() < CARD_MARGIN + CHROME_H, "{rect:?} below the header");
    }
    assert!(at(&run, Icon::Refresh.glyph()).is_none(), "only a system view reloads");
}

#[test]
fn back_and_escape_both_go_back_and_escape_waits_while_the_keys_are_taken() {
    let loaded = Loaded::Binary;
    let mut facts = facts(Renderer::Text, Body::Ready(&loaded));
    let (ctx, run) = frames(&facts);
    let back = at(&run, Icon::Back.glyph()).expect("back");
    assert_eq!(click(&ctx, back.center(), &facts), Some(Out::Back));
    let escape = |pressed| Event::Key {
        key: Key::Escape,
        physical_key: Some(Key::Escape),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    facts.keys_free = false;
    assert_eq!(frame(&ctx, vec![escape(true), escape(false)], &facts).out, None);
    facts.keys_free = true;
    assert_eq!(frame(&ctx, vec![escape(true), escape(false)], &facts).out, Some(Out::Back));
}

#[test]
fn a_page_leaves_its_body_to_the_system_view_under_the_header_and_inside_the_card() {
    let mut facts = facts(Renderer::Web, Body::Child(None));
    facts.is_file = false;
    facts.title = ("", "localhost:5173");
    let (ctx, run) = frames(&facts);
    let child = run.child.expect("a place for the web view");
    let card = AREA.shrink(CARD_MARGIN);
    assert!(child.top() >= card.top() + CHROME_H, "{child:?}");
    assert!(card.contains_rect(child), "{child:?} leaves the card");
    assert!(child.bottom() <= card.bottom() - CHILD_INSET);
    assert!(at(&run, Icon::Folder.glyph()).is_none(), "an address has no folder");
    let reload = at(&run, Icon::Refresh.glyph()).expect("reload");
    assert_eq!(click(&ctx, reload.center(), &facts), Some(Out::Reload));
    let open = at(&run, Icon::OpenOut.glyph()).expect("open");
    assert_eq!(click(&ctx, open.center(), &facts), Some(Out::Open));
}

#[test]
fn a_system_view_that_did_not_start_shows_why_and_asks_for_no_place() {
    let facts = facts(Renderer::Web, Body::Child(Some("The web view did not start: x")));
    let (_, run) = frames(&facts);
    assert!(run.child.is_none());
    assert!(at(&run, "The web view did not start: x").is_some());
}

#[test]
fn text_lines_show_numbers_and_the_cut_note_and_a_diff_colours_its_lines() {
    let loaded = Loaded::Lines {
        lines: vec!["@@ -1 +1 @@".into(), "-old".into(), "+new".into(), " same".into()],
        cut: true,
    };
    let facts = facts(Renderer::Diff, Body::Ready(&loaded));
    let (_, run) = frames(&facts);
    for text in ["1", "4", "-old", "+new", "Showing the first 1 MB"] {
        assert!(at(&run, text).is_some(), "{text} not drawn in {:?}", run.texts);
    }
    let one = at(&run, "1").unwrap();
    let hunk = at(&run, "@@ -1 +1 @@").unwrap();
    assert!(one.right() < hunk.left() && (one.center().y - hunk.center().y).abs() < 2.0);
    let cases = [
        ("+new", brand::green()),
        ("-old", brand::red()),
        ("@@ -1 +1 @@", brand::teal_text()),
        ("+++ b/x", brand::soft()),
        ("--- a/x", brand::soft()),
        (" same", brand::text()),
    ];
    for (line, ink) in cases {
        assert_eq!(diff_ink(line), ink, "{line}");
    }
}

#[test]
fn markdown_is_drawn_as_markdown() {
    let loaded = Loaded::Markdown("# Release notes\n\nSome **bold** text".into());
    let facts = facts(Renderer::Markdown, Body::Ready(&loaded));
    let (_, run) = frames(&facts);
    assert!(at(&run, "Release notes").is_some(), "{:?}", run.texts);
    assert!(run.texts.iter().all(|(text, _)| !text.contains('#')));
}

#[test]
fn a_picture_is_painted_with_its_size_under_it() {
    let ctx = crate::fonts::test_context();
    let texture = ctx.load_texture(
        "t",
        egui::ColorImage::filled([4, 2], Color32::RED),
        egui::TextureOptions::LINEAR,
    );
    let facts = facts(Renderer::Image, Body::Picture(&texture, [1200, 600]));
    frame(&ctx, Vec::new(), &facts);
    let run = frame(&ctx, Vec::new(), &facts);
    assert_eq!(run.images, 1);
    assert!(at(&run, "1200 \u{d7} 600").is_some(), "{:?}", run.texts);
}

#[test]
fn a_picture_fits_its_area_and_is_never_drawn_larger_than_its_own_size() {
    let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(432.0, 332.0));
    let cases = [
        ([200, 100], 1.0, vec2(200.0, 100.0)),
        ([200, 100], 2.0, vec2(100.0, 50.0)),
        ([800, 400], 1.0, vec2(400.0, 200.0)),
        ([100, 600], 1.0, vec2(50.0, 300.0)),
    ];
    for (natural, ppp, want) in cases {
        let rect = picture_rect(area, natural, ppp);
        assert_eq!(rect.size(), want, "{natural:?} at {ppp}");
        assert_eq!(rect.center(), area.center());
    }
}
