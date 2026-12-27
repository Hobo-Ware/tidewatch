use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{RawInput, Rect, pos2};

use super::*;

const AREA: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 500.0));

fn host() -> Host {
    Host {
        open: HashMap::new(),
        seen: HashMap::new(),
        jobs: Jobs::new(),
        generation: 0,
        drawn: None,
        child: None,
        dev_open: None,
        dev_hide: None,
        dev_snapshot: None,
        platform: Platform { web: true, quick_look: true },
    }
}

fn draw(host: &mut Host, ctx: &Context, tab: u64) -> bool {
    let raw = RawInput { screen_rect: Some(AREA), focused: true, ..RawInput::default() };
    let mut drawn = false;
    let _ = ctx.run_ui(raw, |ui| drawn = host.show(ui, AREA, tab, true));
    drawn
}

fn settle(host: &mut Host, ctx: &Context, tab: u64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while matches!(host.open.get(&tab).map(|o| &o.state), Some(State::Loading))
        && Instant::now() < deadline
    {
        host.drain(ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn png(dir: &Path) -> PathBuf {
    let path = dir.join("shot.png");
    image::RgbaImage::from_pixel(6, 4, image::Rgba([1, 2, 3, 255])).save(&path).unwrap();
    path
}

#[test]
fn a_request_reaches_the_window_once() {
    let ctx = Context::default();
    assert_eq!(take_request(&ctx), None);
    request(&ctx, Source::Url("http://localhost:3000/".into()));
    assert_eq!(take_request(&ctx), Some(Source::Url("http://localhost:3000/".into())));
    assert_eq!(take_request(&ctx), None);
}

#[test]
fn a_closed_preview_is_remembered_until_its_tab_goes() {
    let ctx = Context::default();
    let mut host = host();
    let page = |n: usize| Source::Url(format!("http://localhost:{}/", 3000 + n));
    for n in 0..MAX_SEEN + 2 {
        host.open(7, page(n), &ctx);
    }
    host.close(7);
    assert!(!host.showing(7));
    assert_eq!(host.seen(7).len(), MAX_SEEN);
    assert_eq!(host.seen(7).last().map(|seen| &seen.what), Some(&page(MAX_SEEN + 1)));
    assert_eq!(host.seen(8), []);
    host.retain_tabs(|_| false);
    assert_eq!(host.seen(7), []);
}

#[test]
fn a_picture_is_read_off_the_ui_thread_and_becomes_one_texture() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::fonts::test_context();
    let mut host = host();
    host.open(7, Source::File(png(dir.path())), &ctx);
    assert!(host.showing(7));
    assert!(matches!(host.open[&7].state, State::Loading), "nothing is read on the frame");
    settle(&mut host, &ctx, 7);
    let State::Picture(_, natural) = &host.open[&7].state else { panic!("not a picture") };
    assert_eq!(*natural, [6, 4]);
    assert!(draw(&mut host, &ctx, 7));
    assert!(host.drawn.is_none(), "a picture needs no system view");
    assert!(!draw(&mut host, &ctx, 8), "another tab has no preview");
}

#[test]
fn a_page_or_document_asks_for_a_system_view_where_its_body_is() {
    let ctx = crate::fonts::test_context();
    let mut host = host();
    host.open(1, Source::Url("http://localhost:5173/".into()), &ctx);
    assert!(draw(&mut host, &ctx, 1));
    let drawn = host.drawn.as_ref().expect("a place for the page");
    assert_eq!(drawn.content, Content::Page("http://localhost:5173/".into()));
    assert!(drawn.bounds.y >= f64::from(crate::layout::CHROME_H));
    assert!(host.jobs.drain().is_empty(), "nothing to read for a page");
}

#[test]
fn a_page_file_loads_by_its_address_and_a_document_by_its_path() {
    let page = Source::File("/tmp/My Site/index.html".into());
    assert_eq!(
        content_of(&page, Renderer::Web),
        Content::Page("file:///tmp/My%20Site/index.html".into())
    );
    let pdf = Source::File("/tmp/report.pdf".into());
    assert_eq!(content_of(&pdf, Renderer::QuickLook), Content::Document("/tmp/report.pdf".into()));
}

#[test]
fn a_read_that_finishes_after_another_file_was_opened_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::fonts::test_context();
    let mut host = host();
    let first = dir.path().join("a.md");
    std::fs::write(&first, "# A").unwrap();
    let second = dir.path().join("b.md");
    std::fs::write(&second, "# B").unwrap();
    host.open(3, Source::File(first), &ctx);
    host.open(3, Source::File(second), &ctx);
    settle(&mut host, &ctx, 3);
    host.jobs.spawn(&ctx, || Done {
        tab: 3,
        generation: 1,
        loaded: Loaded::Markdown("# A".into()),
    });
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        host.drain(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(&host.open[&3].state, State::Ready(Loaded::Markdown(text)) if text == "# B"));
}

#[test]
fn back_closes_the_preview_and_gone_tabs_are_forgotten() {
    let ctx = crate::fonts::test_context();
    let mut host = host();
    host.open(1, Source::Url("http://localhost:1/".into()), &ctx);
    host.open(2, Source::Url("http://localhost:2/".into()), &ctx);
    host.retain_tabs(|tab| tab == 2);
    assert!(!host.showing(1) && host.showing(2));
    host.close(2);
    assert!(!host.showing(2));
}

#[test]
fn the_dev_hide_waits_for_an_open_preview_then_fires_once() {
    let ctx = crate::fonts::test_context();
    let mut host = host();
    host.dev_hide = Some(DevHide { after_s: 2.0, opened_at: None });
    assert!(!host.dev_hide_due(1, 0.0), "nothing open yet");
    host.open(1, Source::Url("http://localhost:1/".into()), &ctx);
    assert!(!host.dev_hide_due(1, 10.0));
    assert!(!host.dev_hide_due(1, 11.0));
    assert!(host.dev_hide_due(1, 12.0));
    assert!(!host.dev_hide_due(1, 20.0));
}

#[test]
fn the_dev_switch_takes_a_path_a_file_address_or_a_web_address() {
    let home = Path::new("/Users/me");
    let cases = [
        ("/tmp/a.png", Some(Source::File("/tmp/a.png".into()))),
        ("~/x.md", Some(Source::File("/Users/me/x.md".into()))),
        ("file:///tmp/a.html", Some(Source::File("/tmp/a.html".into()))),
        ("http://localhost:3000", Some(Source::Url("http://localhost:3000".into()))),
        ("https://example.com/", Some(Source::Url("https://example.com/".into()))),
        ("docs/a.md", Some(Source::File("docs/a.md".into()))),
        ("  ", None),
    ];
    for (value, want) in cases {
        assert_eq!(dev_source(value, Some(home)), want, "{value}");
    }
}

#[test]
fn a_clicked_local_address_opens_in_the_preview_and_every_other_one_in_the_browser() {
    let ctx = Context::default();
    let output = ctx.run_ui(RawInput::default(), |ui| {
        for url in ["https://github.com/a/b/pull/1", "http://localhost:5173/", "https://x.dev"] {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        claim_local_links(ui.ctx());
    });
    let opened: Vec<String> = output
        .platform_output
        .commands
        .into_iter()
        .filter_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(open.url),
            _ => None,
        })
        .collect();
    assert_eq!(opened, ["https://github.com/a/b/pull/1", "https://x.dev"]);
    assert_eq!(take_request(&ctx), Some(Source::Url("http://localhost:5173/".into())));
}

#[test]
fn the_same_page_opened_again_is_a_new_view_so_it_is_read_again() {
    let ctx = Context::default();
    let mut host = host();
    let page = || Source::Url("http://localhost:3000/".into());
    let mut shown = || {
        host.open(1, page(), &ctx);
        draw(&mut host, &ctx, 1);
        let first = host.drawn.take().map(|drawn| drawn.generation);
        draw(&mut host, &ctx, 1);
        assert_eq!(host.drawn.take().map(|drawn| drawn.generation), first, "it stays while open");
        first
    };
    let first = shown();
    assert!(first.is_some());
    assert_ne!(shown(), first);
}
