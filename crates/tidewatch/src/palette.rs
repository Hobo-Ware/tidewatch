//! The command palette's data: the command table plus every tab of every repo of the window
//! (the repo on show first, a row of another repo named after its repo), the repos and the
//! profiles, a fuzzy filter over each label and its detail (a tab's branch and status word), and
//! the selection. The matcher follows Kelp's palette. `palette_view` draws it.

use tidewatch_core::panel_view::Tone;

use crate::commands::{Chord, Command, Group, Platform, TABLE};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Match {
    pub(crate) score: i32,
    pub(crate) positions: Vec<usize>,
}

pub(crate) fn fuzzy(query: &str, text: &str) -> Option<Match> {
    let query: Vec<char> = query.trim().to_lowercase().chars().collect();
    if query.is_empty() {
        return Some(Match { score: 0, positions: Vec::new() });
    }
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    if lower.len() != chars.len() {
        return None;
    }
    let word_start = |i: usize| {
        i == 0
            || matches!(chars[i - 1], ' ' | '/' | '-' | '_' | '.' | ':' | '(')
            || (chars[i].is_uppercase() && chars[i - 1].is_lowercase())
    };
    let mut positions = Vec::with_capacity(query.len());
    let mut score = 0;
    let mut from = 0;
    for &wanted in &query {
        let contiguous = !positions.is_empty() && lower.get(from) == Some(&wanted);
        let found = if contiguous {
            from
        } else {
            (from..lower.len())
                .find(|&i| lower[i] == wanted && word_start(i))
                .or_else(|| (from..lower.len()).find(|&i| lower[i] == wanted))?
        };
        score += if found == 0 {
            15
        } else if word_start(found) {
            10
        } else {
            1
        };
        if positions.last().is_some_and(|&last| found == last + 1) {
            score += 6;
        }
        score -= (found - from).min(10) as i32;
        positions.push(found);
        from = found + 1;
    }
    let joined: String = query.iter().collect();
    let haystack: String = lower.iter().collect();
    if haystack.starts_with(&joined) {
        score += 25;
    } else if haystack.contains(&joined) {
        score += 10;
    }
    score -= (chars.len() as i32 / 8).min(10);
    if let Some(start) = run_start(&lower, &query, word_start) {
        positions = (start..start + query.len()).collect();
    }
    Some(Match { score, positions })
}

/// Where the query sits whole in the text, a word start first, so the marks never scatter
/// over the label's opening words while the query is also there in one piece.
fn run_start(lower: &[char], query: &[char], word_start: impl Fn(usize) -> bool) -> Option<usize> {
    let fits = |i: usize| lower.get(i..i + query.len()) == Some(query);
    let mut starts = (0..lower.len()).filter(|&i| fits(i));
    let first = starts.next()?;
    Some(std::iter::once(first).chain(starts).find(|&i| word_start(i)).unwrap_or(first))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Command(Command),
    Tab(usize),
    Repo(usize),
    OpenRepo,
    CloseRepo,
    Profile(String),
    ChangeTab,
    MessageAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) label: String,
    /// Muted words after the label that a query also finds: a tab's branch and status word.
    pub(crate) detail: String,
    pub(crate) keys: String,
    pub(crate) kind: &'static str,
    pub(crate) target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabRow {
    pub(crate) title: String,
    pub(crate) parked: bool,
    /// The index of its repo in `Sources::repos`.
    pub(crate) repo: usize,
    pub(crate) branch: String,
    pub(crate) status: Option<&'static str>,
}

impl TabRow {
    pub(crate) fn new(title: impl Into<String>, parked: bool) -> Self {
        Self { title: title.into(), parked, repo: 0, branch: String::new(), status: None }
    }

    pub(crate) fn placed(self, repo: usize, branch: &str, tone: Option<Tone>) -> Self {
        Self { repo, branch: branch.to_owned(), status: tone.and_then(status_word), ..self }
    }

    fn detail(&self) -> String {
        let branch = (self.branch != self.title).then_some(self.branch.as_str());
        [branch, self.status]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" \u{b7} ")
    }
}

/// The word a tab's status is found by; a plain shell has none.
pub(crate) fn status_word(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Setup | Tone::Working => Some("working"),
        Tone::Needs | Tone::Blocked => Some("needs you"),
        Tone::Waiting => Some("waiting"),
        Tone::Done => Some("done"),
        Tone::Failed => Some("failed"),
        Tone::Stopped => Some("stopped"),
        Tone::Shell => None,
    }
}

/// What the app has open right now: every tab of the window in its list order (`active` is the
/// selected one's index there, `TabRow::repo` its repo), the repos of the window (and which one
/// is on show). Profile entries are `(id, name)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sources {
    pub(crate) tabs: Vec<TabRow>,
    pub(crate) active: usize,
    pub(crate) repos: Vec<String>,
    pub(crate) repo: usize,
    pub(crate) profiles: Vec<(String, String)>,
}

fn group_kind(group: Group) -> &'static str {
    match group {
        Group::Tabs => "tabs",
        Group::View => "view",
        Group::App => "app",
        Group::Dialogs => "dialogs",
    }
}

pub(crate) fn items(sources: &Sources, platform: Platform) -> Vec<Item> {
    let several = sources.repos.len() > 1;
    let commands = TABLE
        .iter()
        .filter(|entry| entry.command.in_palette())
        .filter(|entry| several || !entry.command.needs_several_repos())
        .map(|entry| Item {
            label: entry.title.to_owned(),
            detail: String::new(),
            keys: entry.chord(platform).map_or_else(String::new, Chord::label),
            kind: group_kind(entry.group),
            target: Target::Command(entry.command),
        });
    let mut shown = 0;
    let mut tabs = Vec::new();
    for (i, tab) in sources.tabs.iter().enumerate().filter(|(_, tab)| tab.repo == sources.repo) {
        shown += usize::from(!tab.parked);
        if i == sources.active {
            continue;
        }
        let (label, keys) = if tab.parked {
            (format!("Open parked tab: {}", tab.title), String::new())
        } else {
            (
                format!("Switch to tab {shown}: {}", tab.title),
                Command::SelectTab(shown - 1).keys_on(platform),
            )
        };
        tabs.push(Item { label, detail: tab.detail(), keys, kind: "tab", target: Target::Tab(i) });
    }
    let mut elsewhere: Vec<(usize, &TabRow)> =
        sources.tabs.iter().enumerate().filter(|(_, tab)| tab.repo != sources.repo).collect();
    elsewhere.sort_by_key(|(_, tab)| tab.repo);
    for (i, tab) in elsewhere {
        let repo = sources.repos.get(tab.repo).map_or("", String::as_str);
        let label = if tab.parked {
            format!("Open parked tab in {repo}: {}", tab.title)
        } else {
            format!("Switch to {repo}: {}", tab.title)
        };
        tabs.push(Item {
            label,
            detail: tab.detail(),
            keys: String::new(),
            kind: "tab",
            target: Target::Tab(i),
        });
    }
    let repos =
        sources.repos.iter().enumerate().filter(|(i, _)| *i != sources.repo).map(|(i, label)| {
            Item {
                label: format!("Switch to repo: {label}"),
                detail: String::new(),
                keys: String::new(),
                kind: "repo",
                target: Target::Repo(i),
            }
        });
    let repo_menu = [
        Some(("Open repo...", Target::OpenRepo, Command::OpenRepo.keys_on(platform))),
        several.then_some(("Close repo", Target::CloseRepo, String::new())),
    ]
    .into_iter()
    .flatten()
    .map(|(label, target, keys)| Item {
        label: label.to_owned(),
        detail: String::new(),
        keys,
        kind: "repo",
        target,
    });
    let profiles = sources.profiles.iter().map(|(id, name)| Item {
        label: format!("New tab: {name}"),
        detail: String::new(),
        keys: String::new(),
        kind: "profile",
        target: Target::Profile(id.clone()),
    });
    let change = Item {
        label: "Change this tab...".to_owned(),
        detail: String::new(),
        keys: String::new(),
        kind: "tabs",
        target: Target::ChangeTab,
    };
    let message_all = Item {
        label: "Message all agents".to_owned(),
        detail: String::new(),
        keys: String::new(),
        kind: "tabs",
        target: Target::MessageAll,
    };
    commands
        .chain(tabs)
        .chain(repos)
        .chain(repo_menu)
        .chain([change, message_all])
        .chain(profiles)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) item: usize,
    /// The matched letters of `searched`, or of `alias` when that is what matched.
    pub(crate) positions: Vec<usize>,
    pub(crate) alias: Option<&'static str>,
}

/// Everything for an empty query, in list order. Otherwise the matches, best first; ties keep list order.
pub(crate) fn filter(items: &[Item], query: &str) -> Vec<Hit> {
    let mut hits: Vec<(i32, Hit)> = items
        .iter()
        .enumerate()
        .filter_map(|(item, entry)| {
            if let Some(m) = fuzzy(query, &searched(entry)) {
                return Some((m.score, Hit { item, positions: m.positions, alias: None }));
            }
            let alias = match entry.target {
                Target::Command(command) => command.alias()?,
                _ => return None,
            };
            let m = fuzzy(query, alias)?;
            Some((m.score, Hit { item, positions: m.positions, alias: Some(alias) }))
        })
        .collect();
    if !query.trim().is_empty() {
        hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    }
    hits.into_iter().map(|(_, hit)| hit).collect()
}

/// The text a query is matched against: the label, then the detail after one space, so a mark
/// past the label's last letter falls on the detail.
pub(crate) fn searched(item: &Item) -> std::borrow::Cow<'_, str> {
    if item.detail.is_empty() {
        std::borrow::Cow::Borrowed(&item.label)
    } else {
        std::borrow::Cow::Owned(format!("{} {}", item.label, item.detail))
    }
}

/// The label over a group of rows: what `Item::kind` stands for.
pub(crate) fn group_title(kind: &str) -> &'static str {
    match kind {
        "tabs" => "Tabs",
        "view" => "View",
        "app" => "App",
        "dialogs" => "Dialogs",
        "tab" => "Open tabs",
        "repo" => "Repos",
        "profile" => "New tab",
        _ => "Other",
    }
}

/// `hits` with the rows of one kind together: groups in the order their first row shows, each
/// keeping its rows' order.
pub(crate) fn grouped(hits: Vec<Hit>, items: &[Item]) -> Vec<Hit> {
    let mut kinds: Vec<&str> = Vec::new();
    for hit in &hits {
        let kind = items[hit.item].kind;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let mut by_kind: Vec<Vec<Hit>> = kinds.iter().map(|_| Vec::new()).collect();
    for hit in hits {
        let at = kinds.iter().position(|kind| *kind == items[hit.item].kind).unwrap_or_default();
        by_kind[at].push(hit);
    }
    by_kind.into_iter().flatten().collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Palette {
    pub(crate) query: String,
    selected: usize,
    pub(crate) focus: bool,
}

impl Palette {
    pub(crate) fn open(query: &str) -> Self {
        Self { query: query.to_owned(), selected: 0, focus: true }
    }

    pub(crate) fn selected(&self, len: usize) -> usize {
        self.selected.min(len.saturating_sub(1))
    }

    pub(crate) fn select(&mut self, index: usize) {
        self.selected = index;
    }

    pub(crate) fn step(&mut self, down: bool, len: usize) {
        if len == 0 {
            return;
        }
        let now = self.selected(len);
        self.selected = if down { (now + 1) % len } else { (now + len - 1) % len };
    }

    pub(crate) fn typed(&mut self) {
        self.selected = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, text: &str) -> i32 {
        fuzzy(query, text).map_or(i32::MIN, |m| m.score)
    }

    fn sources() -> Sources {
        Sources {
            tabs: vec![
                TabRow::new("main", false),
                TabRow::new("calm-comet", false),
                TabRow::new("brave-otter", false),
            ],
            active: 0,
            repos: vec!["web".into()],
            repo: 0,
            profiles: vec![("builder".into(), "Builder".into())],
        }
    }

    fn labels(items: &[Item], hits: &[Hit]) -> Vec<String> {
        hits.iter().map(|hit| items[hit.item].label.clone()).collect()
    }

    #[test]
    fn a_prefix_beats_the_middle() {
        assert!(score("ne", "New tab") > score("ne", "Close tab and never"));
        assert!(score("set", "Settings") > score("set", "Reset focus"));
    }

    #[test]
    fn word_starts_beat_mid_word() {
        assert!(score("nt", "New tab") > score("nt", "Unmount"));
    }

    #[test]
    fn a_query_found_whole_marks_that_run_not_scattered_letters() {
        let cases = [
            ("trakt", "Switch to repo: trakt-web", vec![16, 17, 18, 19, 20]),
            ("trakt", "Open parked tab: trakt-media-sync", vec![17, 18, 19, 20, 21]),
            ("web", "Switch to repo: trakt-web", vec![22, 23, 24]),
            ("rack", "Open parked tab: Soundtrack backfill", vec![23, 24, 25, 26]),
        ];
        for (query, text, want) in cases {
            assert_eq!(fuzzy(query, text).unwrap().positions, want, "{query} in {text}");
        }
    }

    #[test]
    fn subsequences_match_case_insensitively_and_report_their_positions() {
        let m = fuzzy("NWT", "New worktree").unwrap();
        assert_eq!(m.positions, [0, 4, 8]);
        assert_eq!(fuzzy("xyz", "Settings"), None);
        assert_eq!(fuzzy("  ", "Settings").unwrap().positions, Vec::<usize>::new());
    }

    #[test]
    fn the_list_is_the_table_then_other_tabs_and_profiles() {
        let all = items(&sources(), Platform::Mac);
        let names: Vec<_> = all.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(
            names,
            [
                "New tab",
                "Close tab",
                "Move tab left",
                "Move tab right",
                "Park tab",
                "Split pane right",
                "Split pane down",
                "Overview",
                "Focus mode",
                "Interface bigger",
                "Interface smaller",
                "Interface size 100%",
                "Reader or raw terminal",
                "Terminal or last file",
                "Find a commit",
                "Settings",
                "Keyboard shortcuts",
                "Move sessions to Tidewatch",
                "Amphetamine",
                "Toggle away",
                "Switch to tab 2: calm-comet",
                "Switch to tab 3: brave-otter",
                "Open repo...",
                "Change this tab...",
                "Message all agents",
                "New tab: Builder",
            ]
        );
    }

    #[test]
    fn message_all_agents_is_always_listed_and_found_by_its_words() {
        let items = items(&sources(), Platform::Mac);
        let at = items.iter().position(|item| item.target == Target::MessageAll);
        assert!(at.is_some());
        let hits = filter(&items, "message all");
        assert_eq!(hits.first().map(|hit| Some(hit.item) == at), Some(true));
    }

    #[test]
    fn change_this_tab_is_always_listed() {
        let listed =
            items(&sources(), Platform::Mac).iter().any(|item| item.target == Target::ChangeTab);
        assert!(listed);
    }

    #[test]
    fn typing_cocaine_finds_amphetamine_and_names_the_alias_while_amph_does_not() {
        let all = items(&sources(), Platform::Mac);
        let row = all.iter().position(|item| item.label == "Amphetamine").unwrap();
        let by_alias = filter(&all, "cocaine");
        assert_eq!(by_alias.len(), 1);
        assert_eq!(by_alias[0].item, row);
        assert_eq!(by_alias[0].alias, Some("cocaine"));
        assert_eq!(by_alias[0].positions, [0, 1, 2, 3, 4, 5, 6]);
        let by_name = filter(&all, "amph");
        assert_eq!(by_name[0].item, row);
        assert_eq!(by_name[0].alias, None);
        assert_eq!(filter(&all, "").iter().filter(|hit| hit.alias.is_some()).count(), 0);
        assert!(filter(&all, "coca").iter().any(|hit| hit.item == row));
    }

    #[test]
    fn several_repos_add_the_repo_commands_and_a_row_for_each_other_repo() {
        let two = Sources { repos: vec!["web".into(), "api".into()], ..sources() };
        let all = items(&two, Platform::Mac);
        let names: Vec<_> = all.iter().map(|item| item.label.as_str()).collect();
        assert!(names.contains(&"Next repo") && names.contains(&"Previous repo"));
        assert!(names.contains(&"Switch to repo: api"));
        assert!(names.contains(&"Open repo...") && names.contains(&"Close repo"));
        assert!(!names.contains(&"Switch to repo: web"), "that one is on show");
        let row = all.iter().find(|item| item.label == "Next repo").unwrap();
        assert_eq!(row.keys, "Cmd+Ctrl+]");
        let one = items(&sources(), Platform::Mac);
        let kept: Vec<_> = one.iter().filter(|item| item.label.contains("repo")).collect();
        assert_eq!(kept.len(), 1, "only Open repo is left in a window with one repo");
        assert_eq!(kept[0].target, Target::OpenRepo);
    }

    #[test]
    fn rows_show_the_chord_of_the_platform() {
        let mac = items(&sources(), Platform::Mac);
        let linux = items(&sources(), Platform::Linux);
        assert_eq!(mac[0].keys, "Cmd+T");
        assert_eq!(linux[0].keys, "Ctrl+Shift+T");
        assert_eq!(mac[20].keys, "Cmd+2");
        assert_eq!(linux[20].keys, "Alt+2");
        assert_eq!((mac[22].label.as_str(), mac[22].keys.as_str()), ("Open repo...", "Cmd+O"));
        assert_eq!(linux[22].keys, "Ctrl+Shift+O");
    }

    #[test]
    fn parked_tabs_are_listed_without_a_number_and_the_chords_count_the_shown_ones() {
        let tabs = ["main", "a", "b", "c", "d"];
        let parked = [false, false, true, false, true];
        let sources = Sources {
            tabs: tabs
                .iter()
                .zip(parked)
                .map(|(title, parked)| TabRow::new(*title, parked))
                .collect(),
            ..sources()
        };
        let rows: Vec<_> = items(&sources, Platform::Mac)
            .into_iter()
            .filter(|item| item.kind == "tab")
            .map(|item| (item.label, item.keys, item.target))
            .collect();
        assert_eq!(
            rows,
            [
                ("Switch to tab 2: a".to_owned(), "Cmd+2".to_owned(), Target::Tab(1)),
                ("Open parked tab: b".to_owned(), String::new(), Target::Tab(2)),
                ("Switch to tab 3: c".to_owned(), "Cmd+3".to_owned(), Target::Tab(3)),
                ("Open parked tab: d".to_owned(), String::new(), Target::Tab(4)),
            ]
        );
    }

    #[test]
    fn a_tab_past_the_ninth_has_no_chord() {
        let many = Sources {
            tabs: (0..12).map(|n| TabRow::new(format!("t{n}"), false)).collect(),
            ..sources()
        };
        let all = items(&many, Platform::Mac);
        let twelfth = all.iter().find(|item| item.target == Target::Tab(11)).unwrap();
        assert_eq!(twelfth.keys, "");
    }

    fn window() -> Sources {
        let rows = [
            ("main", 0, "main", None, false),
            ("calm-comet", 0, "feat/comet", Some(Tone::Working), false),
            ("main", 1, "trunk", None, false),
            ("login-fix", 1, "fix/oauth", Some(Tone::Needs), false),
            ("old-docs", 1, "docs/old", Some(Tone::Done), true),
            ("main", 2, "main", None, false),
            ("brave-otter", 0, "feat/otter", Some(Tone::Failed), true),
        ];
        Sources {
            tabs: rows
                .into_iter()
                .map(|(title, repo, branch, tone, parked)| {
                    TabRow::new(title, parked).placed(repo, branch, tone)
                })
                .collect(),
            active: 1,
            repos: vec!["web".into(), "api".into(), "cli".into()],
            repo: 0,
            profiles: Vec::new(),
        }
    }

    fn tab_rows(sources: &Sources) -> Vec<(String, String, Target)> {
        items(sources, Platform::Mac)
            .into_iter()
            .filter(|item| item.kind == "tab")
            .map(|item| (item.label, item.detail, item.target))
            .collect()
    }

    #[test]
    fn every_repos_tabs_are_listed_the_repo_on_show_first_and_the_others_by_repo_name() {
        let rows = tab_rows(&window());
        let want = [
            ("Switch to tab 1: main", "", 0),
            ("Open parked tab: brave-otter", "feat/otter \u{b7} failed", 6),
            ("Switch to api: main", "trunk", 2),
            ("Switch to api: login-fix", "fix/oauth \u{b7} needs you", 3),
            ("Open parked tab in api: old-docs", "docs/old \u{b7} done", 4),
            ("Switch to cli: main", "", 5),
        ];
        let want: Vec<_> = want
            .into_iter()
            .map(|(label, detail, i)| (label.to_owned(), detail.to_owned(), Target::Tab(i)))
            .collect();
        assert_eq!(rows, want);
        let keys: Vec<String> = items(&window(), Platform::Mac)
            .into_iter()
            .filter(|item| matches!(item.target, Target::Tab(2..=5)))
            .map(|item| item.keys)
            .collect();
        assert!(keys.iter().all(String::is_empty), "no chord reaches another repo: {keys:?}");
    }

    #[test]
    fn a_tab_of_any_repo_is_found_by_its_title_branch_repo_or_status_word() {
        let all = items(&window(), Platform::Mac);
        let first =
            |query: &str| filter(&all, query).first().map(|hit| all[hit.item].target.clone());
        let cases = [
            ("login", Target::Tab(3)),
            ("fix/oauth", Target::Tab(3)),
            ("needs you", Target::Tab(3)),
            ("api: login", Target::Tab(3)),
            ("docs/old", Target::Tab(4)),
            ("trunk", Target::Tab(2)),
            ("failed", Target::Tab(6)),
            ("cli: main", Target::Tab(5)),
        ];
        for (query, want) in cases {
            assert_eq!(first(query), Some(want), "{query}");
        }
    }

    #[test]
    fn a_match_in_the_detail_marks_letters_past_the_label() {
        let all = items(&window(), Platform::Mac);
        let hit = filter(&all, "oauth").into_iter().next().unwrap();
        let item = &all[hit.item];
        let label_len = item.label.chars().count();
        assert!(hit.positions.iter().all(|&at| at > label_len), "{:?}", hit.positions);
        let marked: String =
            hit.positions.iter().map(|&at| searched(item).chars().nth(at).unwrap()).collect();
        assert_eq!(marked, "oauth");
    }

    #[test]
    fn status_words_name_what_the_owner_searches_for() {
        let cases = [
            (Tone::Setup, Some("working")),
            (Tone::Working, Some("working")),
            (Tone::Needs, Some("needs you")),
            (Tone::Blocked, Some("needs you")),
            (Tone::Waiting, Some("waiting")),
            (Tone::Done, Some("done")),
            (Tone::Failed, Some("failed")),
            (Tone::Stopped, Some("stopped")),
            (Tone::Shell, None),
        ];
        for (tone, want) in cases {
            assert_eq!(status_word(tone), want, "{tone:?}");
        }
    }

    #[test]
    fn an_empty_query_keeps_list_order() {
        let all = items(&sources(), Platform::Mac);
        let hits = filter(&all, "");
        assert_eq!(hits.len(), all.len());
        assert!(hits.iter().enumerate().all(|(i, hit)| hit.item == i));
    }

    #[test]
    fn typing_narrows_and_ranks() {
        let all = items(&sources(), Platform::Mac);
        assert_eq!(labels(&all, &filter(&all, "set"))[0], "Settings");
        assert_eq!(labels(&all, &filter(&all, "otter")), ["Switch to tab 3: brave-otter"]);
        assert_eq!(labels(&all, &filter(&all, "builder")), ["New tab: Builder"]);
        assert_eq!(filter(&all, "zzzz"), Vec::<Hit>::new());
    }

    #[test]
    fn the_selection_wraps_and_stays_inside_a_shorter_list() {
        let mut palette = Palette::open("");
        palette.step(false, 3);
        assert_eq!(palette.selected(3), 2);
        palette.step(true, 3);
        assert_eq!(palette.selected(3), 0);
        palette.select(8);
        assert_eq!(palette.selected(2), 1);
        palette.typed();
        assert_eq!(palette.selected(5), 0);
        palette.step(true, 0);
        assert_eq!(palette.selected(0), 0);
    }

    #[test]
    fn opening_prefills_the_query_and_asks_for_focus_once() {
        let palette = Palette::open("tab");
        assert_eq!(palette.query, "tab");
        assert!(palette.focus);
    }

    fn hit(item: usize) -> Hit {
        Hit { item, positions: Vec::new(), alias: None }
    }

    fn item(kind: &'static str) -> Item {
        Item {
            label: kind.to_owned(),
            detail: String::new(),
            keys: String::new(),
            kind,
            target: Target::OpenRepo,
        }
    }

    #[test]
    fn rows_of_one_kind_come_together_groups_in_first_seen_order_and_rows_in_their_order() {
        let items = [item("app"), item("tabs"), item("app"), item("repo"), item("tabs")];
        let hits = (0..5).map(hit).collect::<Vec<_>>();
        let order: Vec<usize> = grouped(hits, &items).iter().map(|hit| hit.item).collect();
        assert_eq!(order, [0, 2, 1, 4, 3]);
    }

    #[test]
    fn grouping_nothing_or_one_group_changes_nothing() {
        let items = [item("app"), item("app")];
        assert_eq!(grouped(Vec::new(), &items), Vec::<Hit>::new());
        assert_eq!(grouped(vec![hit(1), hit(0)], &items), vec![hit(1), hit(0)]);
    }

    #[test]
    fn every_kind_the_palette_makes_has_its_own_title() {
        let made = items(&sources(), Platform::CURRENT);
        let mut titles: Vec<&str> = made.iter().map(|item| group_title(item.kind)).collect();
        titles.sort_unstable();
        titles.dedup();
        assert!(!titles.contains(&"Other"), "{titles:?}");
        assert_eq!(group_title("tab"), "Open tabs");
        assert_eq!(group_title("tabs"), "Tabs");
    }
}
