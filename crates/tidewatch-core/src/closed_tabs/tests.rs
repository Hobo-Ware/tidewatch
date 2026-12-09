use super::*;

const DAY: u64 = 24 * 60 * 60;
const NOW: u64 = 100 * DAY;

fn closed(session: Option<&str>, age_secs: u64) -> Closed {
    Closed {
        at: NOW - age_secs,
        repo: "/work/web".into(),
        path: "/root/web/heron".into(),
        branch: Some("agent/heron".into()),
        sha: Some("abc123".into()),
        head: Some("abc123".into()),
        profile: None,
        model: Some("opus".into()),
        effort: Some("high".into()),
        level: Level::Edits,
        agent: "claude".into(),
        session_id: session.map(str::to_owned),
        title: "heron".into(),
        branch_kept: false,
        label: String::new(),
        chosen_name: None,
        summary: None,
        avatar: None,
    }
}

fn face() -> Avatar {
    Avatar {
        svg: "<svg viewBox='0 0 64 64'><circle cx='32' cy='32' r='20' fill='teal'/></svg>".into(),
        reason: "a teal dot".into(),
    }
}

fn ids(rows: &[&Closed]) -> Vec<(Option<String>, u64)> {
    rows.iter().map(|row| (row.session_id.clone(), NOW - row.at)).collect()
}

#[test]
fn the_listing_keeps_fourteen_days_newest_first() {
    let all = [
        closed(Some("old"), 14 * DAY + 1),
        closed(Some("edge"), 14 * DAY),
        closed(Some("recent"), 60),
        closed(Some("week"), 7 * DAY),
    ];
    let rows = listing(&all, NOW, &|_| false);
    assert_eq!(
        ids(&rows),
        [
            (Some("recent".into()), 60),
            (Some("week".into()), 7 * DAY),
            (Some("edge".into()), 14 * DAY),
        ]
    );
}

#[test]
fn a_tab_without_a_session_id_is_not_listed() {
    let all = [closed(None, 10), closed(Some(""), 20), closed(Some("kept"), 30)];
    let rows = listing(&all, NOW, &|_| false);
    assert_eq!(ids(&rows), [(Some("kept".into()), 30)]);
}

#[test]
fn a_session_open_in_a_tab_again_is_hidden() {
    let all = [closed(Some("a"), 10), closed(Some("b"), 20)];
    let rows = listing(&all, NOW, &|id| id == "a");
    assert_eq!(ids(&rows), [(Some("b".into()), 20)]);
}

#[test]
fn a_session_closed_twice_is_one_row_and_an_open_one_hides_both_lines() {
    let all = [closed(Some("a"), 5 * DAY), closed(Some("a"), 60), closed(Some("b"), 30)];
    let rows = listing(&all, NOW, &|_| false);
    assert_eq!(ids(&rows), [(Some("b".into()), 30), (Some("a".into()), 60)]);
    let hidden = listing(&all, NOW, &|id| id == "a");
    assert_eq!(ids(&hidden), [(Some("b".into()), 30)]);
}

#[test]
fn lines_are_appended_and_only_the_newest_hundred_stay() {
    let home = tempfile::tempdir().unwrap();
    let paths = TidewatchPaths::new(home.path());
    for n in 0..KEEP + 5 {
        append(&paths, &closed(Some(&format!("s{n}")), 0)).unwrap();
    }
    let all = load(&paths);
    assert_eq!(all.len(), KEEP);
    assert_eq!(all[0].session_id.as_deref(), Some("s5"));
    assert_eq!(all[KEEP - 1].session_id.as_deref(), Some(format!("s{}", KEEP + 4).as_str()));
    let text = std::fs::read_to_string(paths.closed_tabs_log()).unwrap();
    assert_eq!(text.lines().count(), KEEP);
    assert!(text.ends_with('\n'));
}

#[test]
fn a_cut_or_broken_line_is_skipped_on_load() {
    let home = tempfile::tempdir().unwrap();
    let paths = TidewatchPaths::new(home.path());
    append(&paths, &closed(Some("a"), 0)).unwrap();
    let mut text = std::fs::read_to_string(paths.closed_tabs_log()).unwrap();
    text.push_str("{\"at\":1,\"repo\":\n");
    std::fs::write(paths.closed_tabs_log(), text).unwrap();
    append(&paths, &closed(Some("b"), 0)).unwrap();
    let all = load(&paths);
    assert_eq!(all.iter().map(|c| c.session_id.clone().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn a_removal_entry_and_a_kept_worktree_both_become_a_line() {
    let tab = Tab {
        title: "Fix login".into(),
        agent: "claude".into(),
        model: Some("opus".into()),
        effort: None,
        level: Level::Auto,
        session_id: Some("s1".into()),
        label: "fix-login".into(),
        chosen_name: Some("fix-login".into()),
        summary: Some("Fix the login redirect".into()),
        avatar: Some(face()),
    };
    let entry = Entry {
        at: 77,
        why: "closed tab".into(),
        path: "/root/web/heron".into(),
        repo: "/work/web".into(),
        branch: "agent/heron".into(),
        sha: Some("abc".into()),
        head: Some("def".into()),
        mode: "discard".into(),
        branch_kept: false,
        lost: Vec::new(),
    };
    let removed = Closed::removed(&tab, &entry);
    assert_eq!(
        (removed.at, removed.sha.as_deref(), removed.head.as_deref()),
        (77, Some("abc"), Some("def"))
    );
    assert_eq!(
        (removed.title.as_str(), removed.level, removed.branch_kept),
        ("Fix login", Level::Auto, false)
    );
    assert_eq!(removed.avatar, Some(face()));
    let worktree = removed.worktree().unwrap();
    let kept = Closed::kept(&tab, &worktree, Some("abc".into()), None);
    assert!(kept.branch_kept);
    assert_eq!(kept.avatar, Some(face()));
    assert_eq!(kept.worktree(), removed.worktree());
    assert_eq!((kept.model.as_deref(), kept.effort.as_deref()), (Some("opus"), None));
}

#[test]
fn the_saved_window_is_one_agent_tab_in_the_old_folder_with_its_session() {
    let window = closed(Some("s1"), 0).saved_window();
    assert_eq!(window.dir, std::path::Path::new("/work/web"));
    let [SavedTab::Agent(tab)] = window.tabs.as_slice() else { panic!("{window:?}") };
    assert_eq!(tab.dir, std::path::Path::new("/root/web/heron"));
    assert_eq!(tab.branch.as_deref(), Some("agent/heron"));
    assert_eq!((tab.agent.as_str(), tab.level), ("claude", Level::Edits));
    assert_eq!((tab.model.as_deref(), tab.effort.as_deref()), (Some("opus"), Some("high")));
    assert_eq!(tab.session_id.as_deref(), Some("s1"));
    assert!(!window.other);
}

#[test]
fn a_tab_closed_in_a_folder_comes_back_in_that_folder_with_no_worktree() {
    let tab = Tab {
        title: "notes".into(),
        agent: "claude".into(),
        model: None,
        effort: None,
        level: Level::Ask,
        session_id: Some("s9".into()),
        label: "notes".into(),
        chosen_name: None,
        summary: None,
        avatar: None,
    };
    let line = Closed::in_folder(&tab, "/work/notes".into(), "/work/notes".into());
    assert_eq!(line.worktree(), None);
    let window = line.saved_window();
    assert!(window.other);
    assert_eq!(window.dir, std::path::Path::new("/work/notes"));
    let [SavedTab::Agent(tab)] = window.tabs.as_slice() else { panic!("{window:?}") };
    assert_eq!((tab.branch.as_deref(), tab.level), (None, Level::Ask));
    let text = serde_json::to_string(&line).unwrap();
    assert!(!text.contains("\"branch\":\""), "{text}");
    assert_eq!(serde_json::from_str::<Closed>(&text).unwrap(), line);
}

#[test]
fn a_line_written_with_a_profile_still_loads_and_the_profile_is_never_written_back() {
    let old = r#"{"at":50,"repo":"/work/web","path":"/root/web/heron","branch":"agent/heron","sha":"abc","head":"abc","profile":"builder","level":"edits","agent":"claude","session_id":"s1","title":"heron","branch_kept":false}"#;
    let line: Closed = serde_json::from_str(old).unwrap();
    assert_eq!(line.profile.as_deref(), Some("builder"));
    assert_eq!(line.branch.as_deref(), Some("agent/heron"));
    assert_eq!((line.model.clone(), line.effort.clone()), (None, None));
    let window = line.saved_window();
    let [SavedTab::Agent(tab)] = window.tabs.as_slice() else { panic!("{window:?}") };
    assert_eq!(tab.profile.as_deref(), Some("builder"));
    assert!(!serde_json::to_string(&line).unwrap().contains("profile"));
}

#[test]
fn a_line_keeps_the_label_the_name_and_the_summary_and_an_older_line_shows_its_title() {
    let mut named = closed(Some("s1"), 0);
    named.label = "fix-login".into();
    named.chosen_name = Some("fix-login".into());
    named.summary = Some("Fix the login redirect".into());
    let text = serde_json::to_string(&named).unwrap();
    let back: Closed = serde_json::from_str(&text).unwrap();
    assert_eq!(back, named);
    assert_eq!(back.shown(), "fix-login");
    let window = back.saved_window();
    let [SavedTab::Agent(tab)] = window.tabs.as_slice() else { panic!("{window:?}") };
    assert_eq!(tab.chosen_name.as_deref(), Some("fix-login"));
    let old = closed(Some("s2"), 0);
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("label") && !text.contains("summary"), "{text}");
    let back: Closed = serde_json::from_str(&text).unwrap();
    assert_eq!(back.shown(), "heron");
}

#[test]
fn a_line_keeps_the_avatar_and_an_older_line_without_one_still_loads() {
    let mut worn = closed(Some("s1"), 0);
    worn.avatar = Some(face());
    let text = serde_json::to_string(&worn).unwrap();
    let back: Closed = serde_json::from_str(&text).unwrap();
    assert_eq!(back.avatar, Some(face()));
    let old = closed(Some("s2"), 0);
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("avatar"), "{text}");
    let back: Closed = serde_json::from_str(&text).unwrap();
    assert_eq!(back.avatar, None);
}
