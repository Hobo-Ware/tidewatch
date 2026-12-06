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
fn the_summary_is_the_first_paragraph_of_plain_prose_before_the_block() {
    let cases = [
        ("Step 8 is merged as #418.\n\n", (Some("Step 8 is merged as #418."), "")),
        (
            "Fixed it.\n\nThe cause was the cookie.\n",
            (Some("Fixed it."), "The cause was the cookie."),
        ),
        ("## Summary\nFixed it.\n", (None, "## Summary\nFixed it.")),
        ("- one\n- two\n", (None, "- one\n- two")),
        ("1. first\n2. second", (None, "1. first\n2. second")),
        ("", (None, "")),
    ];
    for (before, want) in cases {
        assert_eq!(summary_split(before), want, "{before:?}");
    }
}

#[test]
fn the_live_line_is_the_first_line_without_its_markdown_marks() {
    let cases = [
        ("**Status:** preparing the `docs` PR\n\nmore", "Status: preparing the docs PR"),
        ("\n\n## Building the release", "Building the release"),
        ("- Running the tests", "Running the tests"),
    ];
    for (text, want) in cases {
        assert_eq!(plain_line(text), want, "{text:?}");
    }
}

#[test]
fn a_running_report_names_its_summary_or_its_first_done_item_in_the_pill() {
    let cases = [
        (
            "Checked it.\n\n**Done**\n- green\n\n**Needs you**\n- nothing\n\n**Next**\n- wait",
            "Checked it.",
        ),
        ("**Done**\n- Nothing new\n\n**Needs you**\n- nothing\n\n**Next**\n- wait", "Nothing new"),
        ("Running the tests.", "Running the tests."),
    ];
    for (text, want) in cases {
        assert_eq!(live_line(text), want, "{text:?}");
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
    let prs = [PrLink { label: "#430".into(), url: "https://github.com/acme/app/pull/430".into() }];
    let width = 420.0;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(width, 600.0))),
        ..egui::RawInput::default()
    };
    let out = ctx.run_ui(input, |ui| card_footer(ui, Some(237), &files, &prs));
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
