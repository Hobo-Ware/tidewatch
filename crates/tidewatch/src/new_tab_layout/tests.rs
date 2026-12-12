use super::*;

fn sized(width: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))
}

fn areas() -> [(&'static str, Rect); 4] {
    [
        ("1280x720", sized(1280.0, 720.0)),
        ("1440x900", sized(1440.0, 900.0)),
        ("1100x640", sized(1100.0, 640.0)),
        ("short 980x600", sized(980.0, 600.0)),
    ]
}

fn disjoint(rects: &[(&str, Rect)]) {
    for (index, (a_name, a)) in rects.iter().enumerate() {
        for (b_name, b) in &rects[index + 1..] {
            assert!(!a.intersects(*b), "{a_name} {a:?} meets {b_name} {b:?}");
        }
    }
}

#[test]
fn the_title_the_sides_and_the_body_share_the_sheet_without_meeting() {
    for (name, window) in areas() {
        let sheet = sheet_room(window);
        let (title, sides, body) = header_and_body(sheet, true);
        let sides = sides.unwrap();
        disjoint(&[("title", title), ("sides", sides), ("body", body)]);
        for part in [title, sides, body] {
            assert!(sheet.shrink(PAD).expand(0.01).contains_rect(part), "{name}: {part:?}");
        }
        assert_eq!(sides.bottom() + HEADER_GAP, body.top(), "{name}");
        let (_, none, body) = header_and_body(sheet, false);
        assert_eq!((none, body.top()), (None, title.bottom() + HEADER_GAP), "{name}");
    }
}

#[test]
fn behind_more_options_the_agents_and_the_fields_stand_side_by_side() {
    for width in [400.0, 586.0, 783.0, 1100.0] {
        let area = Rect::from_min_size(pos2(5.0, 7.0), vec2(width, 200.0));
        let (lane, fields) = details_rects(area);
        disjoint(&[("lane", lane), ("fields", fields)]);
        assert_eq!(fields.left() - lane.right(), COLUMN_GAP, "{width}");
        assert_eq!((lane.left(), fields.right()), (area.left(), area.right()), "{width}");
        assert_eq!((lane.height(), fields.height()), (200.0, 200.0), "{width}");
        assert_eq!(details_fields_width(width), fields.width(), "{width}");
    }
}

#[test]
fn the_fields_behind_more_options_keep_room_for_two_agents_and_at_most_for_all() {
    let (least, most) = details_heights(124.0, 9);
    let around = LABEL_H + LABEL_GAP + FILTER_H + LANE_LIST_GAP;
    assert_eq!(least, around + 2.0 * (ROW_H + ROW_GAP));
    assert_eq!(most, around + lane_slots(9).1);
    assert_eq!(details_heights(400.0, 2), (400.0, 400.0), "the fields need more than the list");
}

#[test]
fn the_lane_is_tight_and_never_more_than_38_percent_of_the_form() {
    let cases = [
        (400.0, 152.0),
        (600.0, 228.0),
        (690.0, 240.0),
        (800.0, 240.0),
        (900.0, 270.0),
        (1100.0, 280.0),
    ];
    for (width, want) in cases {
        let got = lane_width(width);
        assert!((got - want).abs() < 0.01, "form {width} wide: {got}");
        assert!(got <= width * 0.38 + 0.01, "form {width} wide");
    }
}

#[test]
fn the_sheet_is_centered_near_the_top_and_stays_inside_the_window() {
    let wide = sheet_room(sized(3000.0, 1000.0));
    assert_eq!((wide.width(), wide.center().x, wide.top()), (WIDTH, 1500.0, 110.0));
    for (width, height) in [(3000.0, 1000.0), (600.0, 600.0), (300.0, 200.0), (20.0, 8.0)] {
        let window = sized(width, height);
        let sheet = sheet_room(window);
        assert!(sheet.width() >= 0.0 && sheet.height() >= 0.0, "{width}x{height}");
        assert!(sheet.right() <= width.max(sheet.left()), "{width}x{height}");
        let (title, sides, body) = header_and_body(sheet, true);
        assert!(title.width() >= 0.0 && sides.unwrap().width() >= 0.0 && body.height() >= 0.0);
    }
    assert_eq!(sheet_room(sized(600.0, 600.0)).width(), 600.0 - 2.0 * EDGE);
}

#[test]
fn the_lane_gives_its_top_to_the_filter_and_the_rest_to_the_list() {
    let lane = sized(260.0, 500.0);
    let (top, list) = lane_parts(lane);
    assert_eq!(top.height(), FILTER_H);
    assert_eq!(list.top(), top.bottom() + LANE_LIST_GAP);
    assert_eq!(list.bottom(), lane.bottom());
    let (top, list) = lane_parts(sized(260.0, 10.0));
    assert_eq!((top.height(), list.height()), (10.0, 0.0));
}

#[test]
fn lane_slots_stack_rows_with_their_gap() {
    let (placed, total) = lane_slots(3);
    let want = [(0.0, ROW_H), (ROW_H + ROW_GAP, ROW_H), (2.0 * (ROW_H + ROW_GAP), ROW_H)];
    assert_eq!(placed, want);
    assert_eq!(total, 3.0 * ROW_H + 2.0 * ROW_GAP);
    assert_eq!(lane_slots(0), (Vec::new(), 0.0));
    assert_eq!(lane_slots(1), (vec![(0.0, ROW_H)], ROW_H));
}

#[test]
fn name_and_branch_sit_side_by_side_until_the_pane_is_narrow() {
    let cases = [(500.0, false), (380.0, false), (379.0, true), (200.0, true)];
    for (width, stacked) in cases {
        assert_eq!(fields_stacked(width), stacked, "{width}");
        for problem in [false, true] {
            let area =
                Rect::from_min_size(pos2(5.0, 7.0), vec2(width, fields_height(width, problem)));
            let (name, base) = field_rects(area, problem);
            disjoint(&[("name", name), ("base", base)]);
            assert!(area.contains_rect(name) && area.contains_rect(base), "{width} {problem}");
            assert_eq!(base.top() > name.top(), stacked, "{width}");
            let lowest = name.bottom().max(base.bottom());
            assert_eq!(lowest, area.bottom(), "{width} {problem}: the height is the blocks'");
        }
    }
}

#[test]
fn model_and_effort_share_a_row_until_the_pane_is_very_narrow() {
    for (width, stacked) in
        [(500.0, false), (326.0, false), (300.0, false), (299.0, true), (200.0, true)]
    {
        assert_eq!(pair_stacked(width), stacked, "{width}");
        let area = Rect::from_min_size(pos2(5.0, 7.0), vec2(width, pair_height(width)));
        let (model, effort) = pair_rects(area);
        disjoint(&[("model", model), ("effort", effort)]);
        assert!(area.contains_rect(model) && area.contains_rect(effort), "{width}");
        assert_eq!(effort.top() > model.top(), stacked, "{width}");
        assert_eq!(model.bottom().max(effort.bottom()), area.bottom(), "{width}");
    }
}

#[test]
fn a_taken_name_makes_its_block_taller_by_the_problem_line() {
    for width in [300.0, 500.0] {
        assert_eq!(fields_height(width, true) - fields_height(width, false), 2.0 + PROBLEM_H);
    }
}

#[test]
fn what_stands_around_the_message_is_a_gap_and_each_block_present() {
    assert_eq!(Blocks::default().without_the_box(), 0.0);
    let some = Blocks { permission: 70.0, list: 28.0, ..Blocks::default() };
    assert_eq!(some.without_the_box(), 70.0 + 28.0 + 2.0 * SECTION_GAP);
    let all = Blocks { warnings: 3.0, details: (100.0, 300.0), hints: 16.0, ..some };
    assert_eq!(all.without_the_box(), 217.0 + 5.0 * SECTION_GAP);
}

const FOLDED: Blocks = Blocks {
    list: 0.0,
    message: 0.0,
    permission: 91.0,
    warnings: 0.0,
    hints: 0.0,
    details: (0.0, 0.0),
};

fn body_of(area: Rect) -> Rect {
    header_and_body(sheet_room(area), true).2
}

#[test]
fn the_footer_stands_right_under_the_last_block_while_everything_fits() {
    for (name, area) in areas() {
        for blocks in [FOLDED, Blocks { details: (130.0, 340.0), ..FOLDED }] {
            let rect = body_of(area);
            let plan = pane(rect, |_| blocks);
            assert!(!plan.scrolls, "{name}");
            assert!(plan.message_h >= MESSAGE_MIN_H, "{name}");
            let extra = plan.details_h - blocks.details.0;
            let content = blocks.without_the_box() + plan.message_h + extra;
            assert!((content - plan.body.height()).abs() < 0.01, "{name}");
            assert_eq!(plan.footer.top(), plan.body.bottom() + FOOTER_GAP, "{name}");
            assert_eq!(plan.footer.height(), FOOTER_H, "{name}");
            assert!(plan.footer.bottom() <= rect.bottom() + 0.01, "{name}");
        }
    }
}

#[test]
fn the_message_box_grows_with_its_text_up_to_the_room_there_is() {
    let rect = body_of(sized(900.0, 800.0));
    let height = |message: f32| pane(rect, |_| Blocks { message, ..FOLDED }).message_h;
    assert_eq!(height(40.0), MESSAGE_H);
    assert_eq!(height(200.0), 200.0);
    let full = pane(rect, |_| Blocks { message: 5000.0, ..FOLDED });
    assert!(!full.scrolls && full.message_h > 300.0);
    assert!((full.footer.bottom() - (rect.bottom())).abs() < 0.01);
}

#[test]
fn the_fields_behind_more_options_never_move_what_stands_above_them_while_there_is_room() {
    let rect = body_of(sized(900.0, 800.0));
    let folded = pane(rect, |_| FOLDED);
    let open = pane(rect, |_| Blocks { details: (150.0, 340.0), ..FOLDED });
    assert_eq!(folded.message_h, open.message_h);
    assert!(open.details_h > 150.0, "the list of agents takes the room that is left");
}

#[test]
fn a_pane_too_short_for_the_minimum_box_scrolls_as_a_whole_and_keeps_its_footer() {
    let rect = body_of(sized(900.0, 330.0));
    let plan = pane(rect, |_| FOLDED);
    assert!(plan.scrolls);
    assert_eq!(plan.message_h, MESSAGE_MIN_H);
    assert_eq!(plan.content_w, rect.width() - SCROLL_GUTTER);
    assert!(plan.body.bottom() <= plan.footer.top());
    assert_eq!(plan.footer.bottom(), rect.bottom());
    assert!(FOLDED.without_the_box() + MESSAGE_MIN_H > plan.body.height());
}

#[test]
fn the_content_is_measured_again_at_the_width_a_scrollbar_leaves() {
    let measured = std::cell::RefCell::new(Vec::new());
    let rect = body_of(sized(900.0, 300.0));
    let plan = pane(rect, |width| {
        measured.borrow_mut().push(width);
        Blocks { permission: 200.0, ..FOLDED }
    });
    assert!(plan.scrolls);
    assert_eq!(*measured.borrow(), [rect.width(), rect.width() - SCROLL_GUTTER]);
}

#[test]
fn the_footer_never_leaves_the_pane_however_short_it_is() {
    for height in [0.0, 20.0, 60.0, 120.0, 200.0, 400.0] {
        let rect = Rect::from_min_size(pos2(10.0, 30.0), vec2(400.0, height));
        let plan = pane(rect, |_| FOLDED);
        assert!(rect.contains_rect(plan.footer), "pane {height} tall: {:?}", plan.footer);
        assert!(plan.body.bottom() <= plan.footer.top() + 0.001, "pane {height} tall");
    }
}
