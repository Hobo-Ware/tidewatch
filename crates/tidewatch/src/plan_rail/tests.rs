use super::*;

fn today() -> Date {
    Date::parse("2026-12-11").unwrap()
}

fn row<'a>(text: &'a str, mark: Mark, when: Option<&'a When>, done_at: Option<u64>) -> ItemRow<'a> {
    ItemRow { mark, text, why: None, when, done_at }
}

fn stage<'a>(title: &str, over: bool, current: bool, rows: Vec<ItemRow<'a>>) -> StageRows<'a> {
    StageRows { title: title.to_owned(), over, current, rows }
}

fn plain(row: &ItemRow<'_>) -> (Mark, bool) {
    (row.mark, false)
}

fn day(days_ago: u64) -> u64 {
    u64::try_from(today().day_number()).unwrap() * 86_400 - days_ago * 86_400 + 43_200
}

#[test]
fn a_finished_stage_is_one_node_with_its_last_finished_step_and_its_latest_day() {
    let stages = [stage(
        "Build",
        true,
        false,
        vec![
            row("First", Mark::Done, None, Some(day(2))),
            row("Second", Mark::Done, None, Some(day(1))),
            row("Dropped", Mark::Skipped, None, None),
        ],
    )];
    let built = rail(&stages, today(), plain, |_| false);
    let [Node::Compact(done)] = built.nodes.as_slice() else { panic!("{:?}", built.nodes) };
    assert_eq!(done.title, "Build");
    assert_eq!(done.last, Some("Second"));
    assert_eq!(
        done.date,
        Some(day_text(Date::from_unix_secs(i64::try_from(day(1)).unwrap()), today()))
    );
    assert_eq!(done.every, ["First", "Second", "Dropped"]);
    assert_eq!(built.lit, None);
}

#[test]
fn a_finished_stage_with_no_stamp_has_no_date_and_one_with_no_done_step_falls_back_to_its_last() {
    let stages = [stage("Build", true, false, vec![row("Only", Mark::Skipped, None, None)])];
    let built = rail(&stages, today(), plain, |_| false);
    let [Node::Compact(done)] = built.nodes.as_slice() else { panic!() };
    assert_eq!((done.date.as_deref(), done.last), (None, Some("Only")));
}

#[test]
fn the_current_stage_and_the_ones_after_it_list_every_step_and_the_first_open_one_is_lit() {
    let you = When::You;
    let stages = [
        stage("Build", true, false, vec![row("Done one", Mark::Done, None, None)]),
        stage(
            "Ship",
            false,
            true,
            vec![
                row("Done two", Mark::Done, None, None),
                row("Approve", Mark::Todo, Some(&you), None),
                row("Merge", Mark::Doing, None, None),
                row("Deploy", Mark::Todo, None, None),
            ],
        ),
        stage("Verify", false, false, vec![row("Check", Mark::Todo, None, None)]),
    ];
    let built = rail(&stages, today(), plain, |_| false);
    assert_eq!(built.lit, Some((1, 2)));
    let shapes: Vec<(bool, usize)> = built
        .nodes
        .iter()
        .map(|node| match node {
            Node::Compact(done) => (true, done.every.len()),
            Node::Full(full) => (false, full.steps.len()),
        })
        .collect();
    assert_eq!(shapes, [(true, 1), (false, 4), (false, 1)]);
    let Node::Full(ship) = &built.nodes[1] else { panic!() };
    assert_eq!(
        ship.steps.iter().map(|step| step.lit).collect::<Vec<_>>(),
        [false, false, true, false]
    );
    let Node::Full(verify) = &built.nodes[2] else { panic!() };
    assert!(verify.steps.iter().all(|step| !step.lit), "only the current stage lights a step");
}

#[test]
fn a_you_step_is_never_the_lit_one_and_with_only_you_steps_open_nothing_is_lit() {
    let you = When::You;
    let stages = [stage(
        "Ship",
        false,
        true,
        vec![row("Done", Mark::Done, None, None), row("Approve", Mark::Todo, Some(&you), None)],
    )];
    assert_eq!(rail(&stages, today(), plain, |_| false).lit, None);
}

#[test]
fn a_step_tidewatch_ticked_is_not_open_so_the_next_one_is_lit() {
    let stages = [stage(
        "Ship",
        false,
        true,
        vec![row("Merge", Mark::Doing, None, None), row("Deploy", Mark::Todo, None, None)],
    )];
    let ticked = |row: &ItemRow<'_>| {
        if row.text == "Merge" { (Mark::Done, true) } else { (row.mark, false) }
    };
    let built = rail(&stages, today(), ticked, |_| false);
    assert_eq!(built.lit, Some((0, 1)));
    let Node::Full(ship) = &built.nodes[0] else { panic!() };
    assert_eq!((ship.steps[0].mark, ship.steps[0].by_tidewatch), (Mark::Done, true));
}

#[test]
fn with_no_current_stage_nothing_is_lit_and_the_open_stages_still_list_their_steps() {
    let stages = [stage("Ship", false, false, vec![row("Merge", Mark::Todo, None, None)])];
    let built = rail(&stages, today(), plain, |_| false);
    assert_eq!(built.lit, None);
    assert!(matches!(built.nodes[0], Node::Full(_)));
}

#[test]
fn a_step_for_the_owner_reads_replied_only_while_it_is_open() {
    let you = When::You;
    let stages = [stage(
        "Ship",
        false,
        true,
        vec![
            row("Approve", Mark::Todo, Some(&you), None),
            row("Pick", Mark::Todo, Some(&you), None),
            row("Merge", Mark::Todo, None, None),
        ],
    )];
    let replied = |step: &str| step != "Pick";
    let built = rail(&stages, today(), plain, replied);
    let Node::Full(ship) = &built.nodes[0] else { panic!("an open stage lists its steps") };
    assert_eq!(ship.steps.iter().map(|s| s.replied).collect::<Vec<_>>(), [true, false, false]);
}
