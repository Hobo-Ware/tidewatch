use super::*;

#[test]
fn a_pull_request_address_becomes_its_number_and_other_links_do_not() {
    let pr = PrLink::of("https://github.com/acme/demo/pull/419");
    assert_eq!(pr.map(|pr| pr.label).as_deref(), Some("#419"));
    assert_eq!(
        PrLink::of("https://github.com/acme/demo/pull/7/files").map(|pr| pr.label).as_deref(),
        Some("#7")
    );
    for other in [
        "https://github.com/acme/demo/issues/3",
        "https://claude.ai/artifact/x",
        "github.com/a/b/pull/2",
    ] {
        assert_eq!(PrLink::of(other), None, "{other}");
    }
}

#[test]
fn a_question_says_what_became_of_it_in_a_few_words() {
    let one = vec![("Retry or skip?".to_owned(), "Retry".to_owned())];
    let two = vec![("a".to_owned(), "x".to_owned()), ("b".to_owned(), "y".to_owned())];
    let cases = [
        (Asked::Answered(one.clone()), "you picked Retry"),
        (Asked::Sent(one), "sending Retry"),
        (Asked::Answered(two), "you answered 2"),
        (Asked::Declined, "skipped"),
        (Asked::Ended, "no answer in time"),
        (Asked::Closed, "closed in the terminal"),
        (Asked::Pending, "waiting for your answer"),
    ];
    for (asked, want) in cases {
        assert_eq!(outcome(&asked), want, "{asked:?}");
    }
}

#[test]
fn file_chips_that_do_not_fit_move_to_the_next_line_whole() {
    let ctx = crate::fonts::test_context();
    let files: Vec<FileStat> =
        ["agent-channels.md", "LEDGER.md", "README.md", "events.rs", "house_style.rs", "lib.rs"]
            .iter()
            .map(|path| FileStat { path: (*path).to_owned(), lines: Some((3, 2)) })
            .collect();
    let pr = PrLink { label: "#430".into(), url: "https://github.com/acme/app/pull/430".into() };
    let prs = [Seen { what: pr, at_ms: 0 }];
    let width = 420.0;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(width, 600.0))),
        ..egui::RawInput::default()
    };
    let out = ctx.run_ui(input, |ui| footer_row(ui, Some(237), &files, &prs));
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        crate::test_support::painted_text_rects(&clipped.shape, &mut texts);
    }
    let line_h =
        texts.iter().find(|(text, _)| text.starts_with("LEDGER")).expect("a chip").1.height();
    for name in ["house_style.rs", "lib.rs", "#430"] {
        let (_, rect) = texts.iter().find(|(text, _)| text.starts_with(name)).expect(name);
        assert!(rect.height() <= line_h + 0.5, "{name} wraps: {rect:?}");
        assert!(rect.right() <= width, "{name} runs off: {rect:?}");
    }
}
