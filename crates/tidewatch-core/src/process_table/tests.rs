use super::*;

const PS: &str = "  PID  PPID STARTED                      ARGS
    1     0 Wed Oct  7 09:29:17 2026     /sbin/launchd
90775     1 Wed Oct  7 09:29:20 2026     /Applications/stdusk.app/Contents/MacOS/stdusk
11662 90775 Fri Oct 16 13:20:00 2026     /bin/zsh
19821 11662 Fri Oct 16 13:23:31 2026     claude --permission-mode bypassPermissions
25004     1 Wed Oct 14 09:50:00 2026     /bin/zsh
25746 25004 Wed Oct 14 09:59:03 2026     claude --permission-mode acceptEdits --model opus
";

const START_A: &str = "Fri Oct 16 13:23:31 2026";

fn row(pid: u32, ppid: u32, started: &str, command: &str) -> ProcessRow {
    ProcessRow {
        pid,
        ppid,
        started: started.to_owned(),
        argv: command.split_whitespace().map(str::to_owned).collect(),
    }
}

#[test]
fn ps_output_is_parsed_into_rows_and_the_header_is_skipped() {
    let rows = parse_ps(PS);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0], row(1, 0, "Wed Oct 7 09:29:17 2026", "/sbin/launchd"));
    assert_eq!(rows[3].started, START_A);
    assert_eq!(rows[3].argv, ["claude", "--permission-mode", "bypassPermissions"]);
    assert_eq!(rows[5].command(), "claude --permission-mode acceptEdits --model opus");
}

#[test]
fn lines_that_are_not_rows_are_skipped() {
    let junk =
        "garbage\n12 x Wed Oct 7 09:29:17 2026 cmd\n12 1 short\n\n12 1 Wed Oct 7 nine 2026 cmd\n";
    assert_eq!(parse_ps(junk), []);
}

#[test]
fn a_start_time_has_one_spelling_whatever_the_spaces() {
    assert_eq!(normalize_start("Thu Oct  8 21:57:15 2026"), "Thu Oct 8 21:57:15 2026");
    assert_eq!(normalize_start(" Thu Oct 8 21:57:15 2026 "), "Thu Oct 8 21:57:15 2026");
}

#[test]
fn ancestors_walk_up_to_the_top_and_stop_on_a_loop() {
    let table = ProcessTable::new(parse_ps(PS));
    let chain: Vec<u32> = table.ancestors(19821).iter().map(|r| r.pid).collect();
    assert_eq!(chain, [11662, 90775, 1]);
    assert!(table.descends_from(19821, 90775));
    assert!(!table.descends_from(25746, 90775));
    let looped = ProcessTable::new(vec![
        row(2, 3, "a b c 1:00:00 d", "x"),
        row(3, 2, "a b c 1:00:00 d", "y"),
    ]);
    assert_eq!(looped.ancestors(2).len(), 1);
}
