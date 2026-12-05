use std::collections::HashSet;
use std::ffi::OsString;

use tidewatch_core::agents::{AgentOverride, ArgList, LevelOverrides};
use tidewatch_core::profiles::Profiles;

use tidewatch_core::prefs::{NewTabPrefs, StartFrom};

use super::*;
use crate::new_tab_meeseeks::Tick;

fn catalog_with(profiles: Profiles) -> Catalog {
    let mut catalog = Catalog::new(OsString::from("/usr/bin"));
    catalog.set_profiles(profiles);
    catalog
}

fn catalog() -> Catalog {
    catalog_with(Profiles::seeded(&["claude".to_owned(), "copilot".to_owned()]))
}

fn open(group: Group, last: Option<&str>) -> NewTab {
    NewTab::open(group, "web".into(), PathBuf::from("/work/web"), Vec::new(), last, 7)
}

fn in_agent_form(group: Group, catalog: &Catalog, last: Option<&str>) -> NewTab {
    let mut state = open(group, last);
    state.settle(catalog);
    state
}

fn facts(checked_out: Option<&str>, branches: &[&str], taken: &[&str]) -> RepoFacts {
    RepoFacts {
        checked_out: checked_out.map(str::to_owned),
        default_branch: None,
        remote_default: None,
        branches: branches.iter().map(|b| (*b).to_owned()).collect(),
        taken: taken.iter().map(|t| (*t).to_owned()).collect::<HashSet<_>>(),
        test_command: None,
        test_why: None,
    }
}

#[test]
fn the_form_opens_on_an_agent_and_a_shell_is_a_request_at_once() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.kind(), Kind::Agent);
    assert_eq!(state.title(), "New agent");
    assert!(!state.focus_message);
    assert_eq!(state.choose(Kind::Shell), Some(Request::Shell));
    assert_eq!(state.kind(), Kind::Agent, "a shell never becomes the form's kind");
}

#[test]
fn each_kind_labels_its_tab() {
    let titles = [Kind::Agent, Kind::Meeseeks, Kind::Shell].map(Kind::title);
    assert_eq!(titles, ["New agent", "New Meeseeks", "New shell"]);
}

#[test]
fn a_meeseeks_is_offered_in_a_repo_only() {
    assert!(open(Group::Repo, None).offers(Kind::Meeseeks));
    let mut other = open(Group::Other, None);
    assert!(!other.offers(Kind::Meeseeks));
    assert!(other.offers(Kind::Agent) && other.offers(Kind::Shell));
    assert_eq!(other.choose(Kind::Meeseeks), None);
    assert_eq!(other.kind(), Kind::Agent);
    assert!(!other.makes_a_worktree());
}

#[test]
fn the_profiles_are_grouped_by_cli_in_table_order() {
    let catalog = catalog();
    let state = in_agent_form(Group::Repo, &catalog, None);
    let groups = state.agent_groups(&catalog);
    let names: Vec<&str> = groups.iter().map(|(agent, _)| agent.as_str()).collect();
    assert_eq!(names, ["claude", "copilot"]);
    assert_eq!(groups[0].1, ["builder", "reviewer"]);
    assert_eq!(groups[1].1, ["copilot-builder", "copilot-reviewer"]);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("builder"));
    assert_eq!(state.level(), Level::Edits);
}

#[test]
fn the_form_starts_on_the_last_used_profile_when_it_still_exists() {
    let catalog = catalog();
    let state = in_agent_form(Group::Repo, &catalog, Some("reviewer"));
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("reviewer"));
    assert_eq!(state.level(), Level::Plan);
    let state = in_agent_form(Group::Repo, &catalog, Some("deleted"));
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("builder"));
}

#[test]
fn a_form_opened_before_the_profiles_load_settles_when_they_do() {
    let empty = Catalog::new(OsString::from("/usr/bin"));
    let mut state = open(Group::Repo, Some("reviewer"));
    state.settle(&empty);
    assert_eq!(state.selected_id(&empty), None);
    let loaded = catalog();
    state.settle(&loaded);
    assert_eq!(state.selected_id(&loaded).as_deref(), Some("reviewer"));
    state.select_id("builder", &loaded);
    state.settle(&loaded);
    assert_eq!(state.selected_id(&loaded).as_deref(), Some("builder"), "settles once");
}

#[test]
fn the_filter_narrows_by_name_cli_model_or_level_and_resets_the_pick() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select(1, &catalog);
    state.set_filter("copilot", &catalog);
    assert_eq!(state.visible(&catalog).len(), 2);
    assert_eq!(state.selected(), 0);
    state.set_filter("read only", &catalog);
    assert_eq!(state.visible(&catalog), ["reviewer", "copilot-reviewer"]);
    state.set_filter("copilot read", &catalog);
    assert_eq!(
        state.visible(&catalog),
        Vec::<String>::new(),
        "each word is not matched on its own"
    );
    state.set_filter("opus", &catalog);
    assert_eq!(state.visible(&catalog), ["builder"]);
    state.set_filter("nothing like this", &catalog);
    assert_eq!(state.visible(&catalog), Vec::<String>::new());
    assert!(state.request(&catalog, None).is_err());
    state.set_filter("", &catalog);
    assert_eq!(state.visible(&catalog).len(), 4);
}

#[test]
fn an_agent_request_carries_the_level_the_message_and_where_the_worktree_goes() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert!(state.set_level(Level::Auto, &catalog));
    state.set_text("  fix the login bug  ");
    let repo = facts(Some("main"), &["main"], &[]);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, Some(&repo)) else {
        panic!("agent request")
    };
    assert_eq!(request.profile_id, "builder");
    assert_eq!(request.profile.level, Level::Auto);
    assert_eq!(request.agent.id, "claude");
    assert_eq!(request.task, "fix the login bug", "the message is the agent's first prompt");
    assert_eq!(
        request.placement,
        Placement { name: Some("fix-login-bug".into()), base: Some("main".into()) }
    );
}

#[test]
fn an_empty_message_starts_the_agent_idle() {
    let catalog = catalog();
    let state = in_agent_form(Group::Repo, &catalog, None);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else {
        panic!("agent request")
    };
    assert_eq!(request.task, "");
}

#[test]
fn the_account_row_offers_the_agents_accounts_and_the_request_carries_the_pick() {
    use tidewatch_core::accounts::Account;
    let plain = catalog();
    let state = in_agent_form(Group::Repo, &plain, None);
    assert_eq!(
        state.account_choices(&plain),
        Vec::<(String, String)>::new(),
        "no accounts, no row"
    );

    let mut profiles = Profiles::seeded(&["claude".to_owned(), "copilot".to_owned()]);
    let work = Account { name: "Work".into(), agent: "claude".into() };
    let side = Account { name: "Side".into(), agent: "codex".into() };
    profiles.account = [("work".to_owned(), work), ("side".to_owned(), side)].into();
    profiles.profile.get_mut("reviewer").unwrap().account = Some("work".into());
    let catalog = catalog_with(profiles);
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select_id("builder", &catalog);
    let names: Vec<String> = state.account_choices(&catalog).into_iter().map(|c| c.1).collect();
    assert_eq!(names, ["Own sign-in", "Work"], "only the claude account");
    assert_eq!(state.account(&catalog), "");
    state.set_account("work".into(), &catalog);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.profile.account.as_deref(), Some("work"));

    state.select_id("reviewer", &catalog);
    assert_eq!(state.account(&catalog), "work", "the reviewer's own account");
    state.set_account(String::new(), &catalog);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.profile.account, None, "picked the own sign-in for this tab");
}

#[test]
fn picking_a_profile_takes_its_level_and_clears_the_error() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.error = Some("old".into());
    state.select_id("reviewer", &catalog);
    assert_eq!((state.level(), state.error.clone()), (Level::Plan, None));
    state.select_id("builder", &catalog);
    assert_eq!(state.level(), Level::Edits);
}

#[test]
fn left_and_right_walk_the_open_levels_and_stop_at_the_ends() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.level(), Level::Edits);
    assert!(state.step_level(true, &catalog));
    assert_eq!(state.level(), Level::Auto);
    assert!(state.step_level(true, &catalog));
    assert_eq!(state.level(), Level::Yolo);
    assert!(!state.step_level(true, &catalog));
    for _ in 0..5 {
        state.step_level(false, &catalog);
    }
    assert_eq!(state.level(), Level::Plan);
    assert!(!state.step_level(false, &catalog));
}

#[test]
fn yolo_is_open_in_a_repo_worktree_and_refused_in_other_with_a_reason() {
    let catalog = catalog();
    let agent = catalog.table().get("claude").unwrap();
    assert_eq!(level_refusal(Group::Repo, agent, Level::Yolo), None);
    let reason = level_refusal(Group::Other, agent, Level::Yolo).unwrap();
    assert!(reason.contains("not in Other"), "{reason}");
    for level in [Level::Plan, Level::Ask, Level::Edits, Level::Auto] {
        assert_eq!(level_refusal(Group::Other, agent, level), None, "{level:?}");
    }
}

#[test]
fn in_other_a_yolo_profile_opens_on_auto_and_the_arrows_never_reach_yolo() {
    let mut profiles = Profiles::seeded(&["claude".to_owned()]);
    profiles.profile.get_mut("builder").unwrap().level = Level::Yolo;
    let catalog = catalog_with(profiles);
    let mut state = in_agent_form(Group::Other, &catalog, Some("builder"));
    assert_eq!(state.level(), Level::Auto);
    assert!(!state.set_level(Level::Yolo, &catalog));
    assert!(!state.step_level(true, &catalog));
    assert_eq!(state.level(), Level::Auto);
    assert!(state.set_level(Level::Ask, &catalog));
}

#[test]
fn a_yolo_request_in_other_is_refused_even_if_the_level_was_forced() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Other, &catalog, Some("builder"));
    state.level = Level::Yolo;
    let error = state.start_request(&catalog, None).unwrap_err();
    assert!(error.starts_with("YOLO only runs"), "{error}");
}

#[test]
fn other_has_no_worktree_to_name_so_its_request_has_no_placement() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Other, &catalog, None);
    state.type_name("not a valid name");
    assert_eq!(state.name_check(None), NameCheck::Fine);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else {
        panic!("agent request")
    };
    assert_eq!(request.placement, Placement::default());
}

#[test]
fn every_level_has_a_hint() {
    for level in Level::ALL {
        assert!(level_hint(level).ends_with('.'), "{level:?}");
    }
}

#[test]
fn each_kind_keeps_its_own_pick() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select(1, &catalog);
    state.choose(Kind::Meeseeks);
    state.select(2, &catalog);
    state.choose(Kind::Agent);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("reviewer"));
    state.choose(Kind::Meeseeks);
    assert_eq!(state.selected(), 2);
}

#[test]
fn with_no_profiles_the_form_is_empty_and_says_where_to_add_one() {
    let catalog = catalog_with(Profiles::default());
    let state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.visible(&catalog), Vec::<String>::new());
    assert_eq!(
        state.start_request(&catalog, None),
        Err("No profile to start. Add one in Settings.".to_owned())
    );
}

#[test]
fn before_the_profiles_load_start_says_so() {
    let empty = Catalog::new(OsString::from("/usr/bin"));
    let state = open(Group::Repo, None);
    assert_eq!(state.start_request(&empty, None), Err("Profiles are still loading.".to_owned()));
}

#[test]
fn a_jump_picks_a_profile_by_id() {
    let catalog = catalog();
    let mut jumped = open(Group::Repo, None);
    jumped.settle(&catalog);
    jumped.jump("reviewer", &catalog);
    assert_eq!(jumped.kind(), Kind::Agent);
    assert_eq!(jumped.selected_id(&catalog).as_deref(), Some("reviewer"));
    assert!(!jumped.focus_message);
}

#[test]
fn selecting_outside_the_list_changes_nothing() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select(99, &catalog);
    assert_eq!(state.selected(), 0);
    state.select(3, &catalog);
    assert_eq!(state.selected(), 3);
}

#[test]
fn the_name_follows_the_message_until_the_user_types_one() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert!(!state.name_follows_text());
    state.set_text("Add retry to the stage gates");
    assert_eq!(state.name(None), "add-retry-stage-gates");
    assert!(state.name_follows_text());
    state.set_text("Fix the login bug");
    assert_eq!(state.name(None), "fix-login-bug");
    state.type_name("mine");
    state.set_text("something else entirely");
    assert_eq!(state.name(None), "mine");
    assert!(!state.name_follows_text());
}

#[test]
fn with_no_words_the_name_is_an_adjective_noun_nobody_has() {
    let catalog = catalog();
    let state = in_agent_form(Group::Repo, &catalog, None);
    let first = state.name(None);
    assert_eq!(first, names::pick(7, |_| false));
    assert_eq!(state.name(None), first, "stable from frame to frame");
    let taken = facts(None, &[], &[first.as_str()]);
    let next = state.name(Some(&taken));
    assert_ne!(next, first);
    assert_eq!(state.name_check(Some(&taken)), NameCheck::Fine);
}

#[test]
fn the_worktree_name_is_checked_by_git_s_rules_and_against_what_is_taken() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    let repo = facts(Some("main"), &[], &["retry", "retry-2"]);
    let cases = [
        ("fine-name", NameCheck::Fine),
        ("", NameCheck::Invalid(Problem::Empty)),
        ("two words", NameCheck::Invalid(Problem::Space)),
        ("a..b", NameCheck::Invalid(Problem::DoubleDot)),
        ("-lead", NameCheck::Invalid(Problem::LeadingDash)),
        ("x.lock", NameCheck::Invalid(Problem::EndsWithLock)),
        ("tab\tchar", NameCheck::Invalid(Problem::Control)),
        ("a/b", NameCheck::Invalid(Problem::Forbidden('/'))),
        ("retry", NameCheck::Taken { suggestion: "retry-3".into() }),
    ];
    for (name, want) in cases {
        state.type_name(name);
        assert_eq!(state.name_check(Some(&repo)), want, "{name:?}");
    }
}

#[test]
fn a_bad_or_taken_name_blocks_start_with_its_reason() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    let repo = facts(Some("main"), &[], &["taken"]);
    state.type_name("taken");
    assert_eq!(
        state.start_request(&catalog, Some(&repo)),
        Err("taken is taken. Try taken-2.".to_owned())
    );
    state.type_name("has space");
    assert_eq!(
        state.start_request(&catalog, Some(&repo)),
        Err("A branch name cannot have spaces.".to_owned())
    );
    state.type_name("free");
    assert!(state.start_request(&catalog, Some(&repo)).is_ok());
}

#[test]
fn a_slug_that_is_taken_is_a_problem_until_the_suggestion_is_taken_up() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.set_text("fix the login bug");
    let repo = facts(None, &[], &["fix-login-bug"]);
    assert_eq!(
        state.name_check(Some(&repo)),
        NameCheck::Taken { suggestion: "fix-login-bug-2".into() }
    );
    state.type_name("fix-login-bug-2");
    assert_eq!(state.name_check(Some(&repo)), NameCheck::Fine);
}

#[test]
fn the_base_is_the_checked_out_branch_unless_one_is_picked() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.base(None), None);
    let repo = facts(Some("feat/x"), &["main", "feat/x", "release"], &[]);
    assert_eq!(state.base(Some(&repo)).as_deref(), Some("feat/x"));
    state.pick_base("release");
    assert_eq!(state.base(Some(&repo)).as_deref(), Some("release"));
    state.pick_base("HEAD");
    assert_eq!(state.base(Some(&repo)).as_deref(), Some("feat/x"));
    let detached = facts(None, &["main"], &[]);
    assert_eq!(state.base(Some(&detached)), None, "HEAD");
}

#[test]
fn the_branch_list_starts_with_the_remote_default_then_the_checked_out_branch_or_head() {
    let mut repo = facts(Some("feat/x"), &["main", "feat/x", "release"], &[]);
    assert_eq!(NewTab::base_options(Some(&repo)), ["feat/x", "main", "release"]);
    repo.remote_default = Some("main".into());
    assert_eq!(NewTab::base_options(Some(&repo)), ["origin/main", "feat/x", "main", "release"]);
    let detached = facts(None, &["main"], &[]);
    assert_eq!(NewTab::base_options(Some(&detached)), ["HEAD", "main"]);
    assert_eq!(NewTab::base_options(None), Vec::<String>::new());
}

fn custom_catalog() -> Catalog {
    let mut profiles = Profiles::default();
    profiles.agent.insert(
        "aider".into(),
        AgentOverride {
            bin: Some("aider".into()),
            permissions: LevelOverrides {
                ask: Some(ArgList(vec!["--no-auto-commits".into()])),
                ..LevelOverrides::default()
            },
            ..AgentOverride::default()
        },
    );
    profiles.profile.insert(
        "aider".into(),
        Profile {
            name: "Aider".into(),
            agent: "aider".into(),
            model: None,
            effort: None,
            level: Level::Ask,
            setup: String::new(),
            extra_args: ArgList::default(),
            house_style: false,
            account: None,
        },
    );
    catalog_with(profiles)
}

#[test]
fn a_custom_agent_can_only_pick_levels_it_has_flags_for() {
    let catalog = custom_catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    assert_eq!(state.level(), Level::Ask);
    assert!(!state.set_level(Level::Yolo, &catalog));
    assert!(!state.step_level(true, &catalog), "no flags for the levels above Ask");
    let agent = catalog.table().get("aider").unwrap();
    assert_eq!(
        level_refusal(Group::Repo, agent, Level::Yolo),
        Some(
            "aider has no flags for YOLO. Add yolo = \"...\" under [agent.aider.permissions] in profiles.toml."
                .to_owned()
        )
    );
}

#[test]
fn a_profile_whose_level_has_no_flags_opens_on_a_level_that_does() {
    let mut catalog = custom_catalog();
    let mut profiles = catalog.profiles().unwrap().clone();
    profiles.profile.get_mut("aider").unwrap().level = Level::Yolo;
    catalog.set_profiles(profiles);
    let state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    assert_eq!(state.level(), Level::Ask);
}

#[test]
fn warnings_cover_a_missing_cli_an_unverified_one_copilot_and_a_shared_folder() {
    let mut catalog = custom_catalog();
    catalog.set_availability("aider", Availability::Missing);
    let state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    let warnings = state.warnings(&catalog);
    assert!(warnings[0].starts_with("aider was not found on PATH"), "{warnings:?}");
    assert_eq!(warnings[1], "aider support is experimental.");

    let catalog = catalog_with(Profiles::seeded(&["copilot".to_owned()]));
    let repo = in_agent_form(Group::Repo, &catalog, None);
    assert!(repo.warnings(&catalog).iter().any(|w| w.starts_with("Copilot asks to trust")));
    let mut other = NewTab::open(
        Group::Other,
        "Other: notes".into(),
        PathBuf::from("/Users/dev/notes"),
        vec!["Builder".into()],
        None,
        7,
    );
    other.settle(&catalog);
    assert_eq!(
        other.warnings(&catalog),
        [
            "The Builder tab already has an agent in this folder. They can overwrite each other's files."
        ]
    );
}

#[test]
fn the_same_folder_warning_names_every_agent_tab() {
    let two = same_folder_warning(&["a".into(), "b".into()]);
    assert!(two.starts_with("The a, b tabs already have an agent in this folder."), "{two}");
}

fn all_clis() -> Catalog {
    catalog_with(Profiles::seeded(&[
        "claude".to_owned(),
        "codex".to_owned(),
        "gemini".to_owned(),
        "copilot".to_owned(),
    ]))
}

fn agent_request_of(state: &NewTab, catalog: &Catalog) -> AgentRequest {
    match state.request(catalog, None).unwrap() {
        Request::Agent(request) => *request,
        other => panic!("not an agent request: {other:?}"),
    }
}

#[test]
fn the_remote_row_offers_each_cli_what_it_has() {
    let catalog = all_clis();
    let cases = [
        ("builder", true, "Drive it from the Claude app"),
        ("copilot-builder", true, "Drive it from GitHub mobile"),
        ("codex-builder", false, "Experimental in Codex, not yet"),
        ("gemini-builder", false, "Not available for Gemini CLI"),
    ];
    for (id, available, line) in cases {
        let mut state = in_agent_form(Group::Repo, &catalog, None);
        state.select_id(id, &catalog);
        let (_, agent) = state.selected_entry(&catalog).unwrap();
        let offer = RemoteOffer::of(agent);
        assert_eq!((offer.is_available(), offer.line()), (available, line), "{id}");
    }
}

#[test]
fn remote_control_starts_off_and_only_reaches_the_request_for_a_cli_that_has_it() {
    let catalog = all_clis();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert!(!state.remote());
    assert!(!agent_request_of(&state, &catalog).remote);
    state.set_remote(true);
    for (id, want) in [
        ("builder", true),
        ("copilot-builder", true),
        ("codex-builder", false),
        ("gemini-builder", false),
        ("reviewer", true),
    ] {
        state.select_id(id, &catalog);
        assert!(state.remote(), "{id}: the form keeps what was switched");
        assert_eq!(agent_request_of(&state, &catalog).remote, want, "{id}");
    }
}

#[test]
fn a_custom_agent_has_no_remote_row_to_switch() {
    let catalog = custom_catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select_id("aider", &catalog);
    state.set_remote(true);
    let (_, agent) = state.selected_entry(&catalog).unwrap();
    assert!(!RemoteOffer::of(agent).is_available());
    assert!(!state.remote_for(agent));
}

fn defaults(change: impl FnOnce(&mut NewTabPrefs)) -> NewTabPrefs {
    let mut prefs = NewTabPrefs::default();
    change(&mut prefs);
    prefs
}

fn opened_with(prefs: NewTabPrefs, last: Option<&str>, catalog: &Catalog) -> NewTab {
    let mut state = open(Group::Repo, last).with_defaults(prefs);
    state.settle(catalog);
    state
}

#[test]
fn the_form_opens_on_the_default_profile_else_the_last_used_one_else_the_first() {
    let catalog = all_clis();
    let cases = [
        (None, None, "builder"),
        (None, Some("codex-builder"), "codex-builder"),
        (Some("gemini-builder"), Some("codex-builder"), "gemini-builder"),
        (Some("gemini-builder"), None, "gemini-builder"),
        (Some("deleted"), Some("codex-builder"), "codex-builder"),
        (Some("deleted"), None, "builder"),
    ];
    for (agent, last, want) in cases {
        let state = opened_with(defaults(|p| p.agent = agent.map(str::to_owned)), last, &catalog);
        assert_eq!(state.selected_id(&catalog).as_deref(), Some(want), "{agent:?} {last:?}");
    }
}

#[test]
fn the_default_permission_replaces_the_profiles_level_when_the_agent_allows_it() {
    let catalog = all_clis();
    let cases = [
        (None, "builder", Level::Edits),
        (None, "reviewer", Level::Plan),
        (Some(Level::Auto), "builder", Level::Auto),
        (Some(Level::Auto), "reviewer", Level::Auto),
        (Some(Level::Plan), "builder", Level::Plan),
        (Some(Level::Ask), "gemini-builder", Level::Ask),
    ];
    for (permission, agent, want) in cases {
        let prefs = defaults(|p| {
            p.agent = Some(agent.to_owned());
            p.permission = permission;
        });
        let state = opened_with(prefs, None, &catalog);
        assert_eq!(state.level(), want, "{permission:?} {agent}");
    }
}

#[test]
fn a_default_permission_the_agent_lacks_leaves_the_profiles_level() {
    let catalog = custom_catalog();
    let prefs = defaults(|p| {
        p.agent = Some("aider".to_owned());
        p.permission = Some(Level::Auto);
    });
    let state = opened_with(prefs, None, &catalog);
    assert_eq!(state.level(), Level::Ask, "Aider has flags for Ask alone");
}

#[test]
fn the_default_remote_setting_opens_the_switch() {
    let catalog = all_clis();
    for on in [false, true] {
        let state = opened_with(defaults(|p| p.remote = on), None, &catalog);
        assert_eq!(state.remote(), on);
        assert_eq!(agent_request_of(&state, &catalog).remote, on, "builder is a Claude profile");
    }
}

#[test]
fn start_from_follows_the_default_until_a_branch_is_picked() {
    let catalog = catalog();
    let mut repo = facts(Some("feat/x"), &["main", "feat/x", "release"], &[]);
    repo.default_branch = Some("main".into());
    repo.remote_default = Some("main".into());
    let mut renamed = facts(Some("feat/x"), &["trunk", "feat/x"], &[]);
    renamed.remote_default = Some("trunk".into());
    let mut local_only = facts(Some("feat/x"), &["main", "feat/x"], &[]);
    local_only.default_branch = Some("main".into());
    let no_default = facts(Some("feat/x"), &["feat/x"], &[]);
    let detached = facts(None, &["main"], &[]);
    let cases = [
        (StartFrom::Current, &repo, Some("feat/x")),
        (StartFrom::DefaultBranch, &repo, Some("origin/main")),
        (StartFrom::DefaultBranch, &renamed, Some("origin/trunk")),
        (StartFrom::DefaultBranch, &local_only, Some("main")),
        (StartFrom::DefaultBranch, &no_default, Some("feat/x")),
        (StartFrom::DefaultBranch, &detached, None),
    ];
    for (start_from, facts, want) in cases {
        let mut state = opened_with(defaults(|p| p.start = Some(start_from)), None, &catalog);
        assert_eq!(state.base(Some(facts)).as_deref(), want, "{start_from:?}");
        state.pick_base("release");
        assert_eq!(state.base(Some(facts)).as_deref(), Some("release"));
        state.pick_base("HEAD");
        assert_eq!(state.base(Some(facts)).as_deref(), want, "{start_from:?} back to the default");
    }
    let state = opened_with(defaults(|p| p.start = Some(StartFrom::DefaultBranch)), None, &catalog);
    assert_eq!(state.base(None), None);
}

fn in_meeseeks_form(catalog: &Catalog) -> NewTab {
    let mut state = in_agent_form(Group::Repo, catalog, None);
    assert_eq!(state.choose(Kind::Meeseeks), None);
    state
}

fn with_tests(command: Option<&str>) -> RepoFacts {
    RepoFacts { test_command: command.map(str::to_owned), ..facts(Some("main"), &["main"], &[]) }
}

fn summoned(state: &NewTab, catalog: &Catalog, facts: &RepoFacts) -> MeeseeksRequest {
    match state.start_request(catalog, Some(facts)) {
        Ok(Request::Meeseeks(request)) => *request,
        other => panic!("a Meeseeks request, got {other:?}"),
    }
}

#[test]
fn a_meeseeks_form_is_offered_in_a_repo_only_and_titles_its_tab() {
    let catalog = catalog();
    assert_eq!(in_meeseeks_form(&catalog).title(), "New Meeseeks");
    let mut other = open(Group::Other, None);
    assert!(!other.offers(Kind::Meeseeks));
    assert_eq!(other.choose(Kind::Meeseeks), None);
    assert_eq!(other.kind(), Kind::Agent);
    other.jump("meeseeks", &catalog);
    assert_eq!(other.kind(), Kind::Agent);
    let mut repo = in_agent_form(Group::Repo, &catalog, None);
    repo.jump("meeseeks", &catalog);
    assert_eq!(repo.kind(), Kind::Meeseeks);
}

#[test]
fn the_meeseeks_lane_lists_the_clis_and_keeps_the_agent_pick_apart() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("reviewer"));
    state.choose(Kind::Meeseeks);
    assert_eq!(state.visible(&catalog), ["claude", "codex", "gemini", "copilot"]);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("claude"));
    assert!(!state.focus_message);
    assert!(!state.shows_name_fields());
    assert_eq!(state.name_check(None), NameCheck::Fine);
    state.select(2, &catalog);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("gemini"));
    state.set_text("one\ntwo");
    state.choose(Kind::Agent);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("reviewer"), "the agent pick stays");
    assert_eq!(state.text(), "one\ntwo", "the box is shared with the agent form");
    state.choose(Kind::Meeseeks);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("gemini"), "so does the CLI pick");
}

#[test]
fn the_number_keys_reach_four_clis_and_no_further() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    for (index, want) in ["claude", "codex", "gemini", "copilot"].into_iter().enumerate() {
        state.select(index, &catalog);
        assert_eq!(state.selected_id(&catalog).as_deref(), Some(want));
    }
    state.select(4, &catalog);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("copilot"));
}

#[test]
fn the_last_meeseeks_cli_opens_the_form_on_it_without_touching_the_agent_default() {
    let catalog = catalog();
    let prefs = defaults(|p| {
        p.meeseeks_agent = Some("gemini".into());
        p.agent = Some("reviewer".into());
    });
    let mut state = opened_with(prefs, None, &catalog);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("reviewer"));
    state.choose(Kind::Meeseeks);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("gemini"));
    let unknown = defaults(|p| p.meeseeks_agent = Some("vanished".into()));
    let mut state = opened_with(unknown, None, &catalog);
    state.choose(Kind::Meeseeks);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("claude"));
}

#[test]
fn each_line_of_the_box_becomes_one_request_with_its_own_name_and_the_same_profile_and_level() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    state.set_text("  Bump vite to 6.3 and fix the build \n\nAdd a test for expired promo codes\nBump vite to 6.3 and fix the build\n");
    let request = summoned(&state, &catalog, &with_tests(Some("npm test")));
    let tasks: Vec<&str> = request.tabs.iter().map(|tab| tab.task.as_str()).collect();
    assert_eq!(
        tasks,
        [
            "Bump vite to 6.3 and fix the build",
            "Add a test for expired promo codes",
            "Bump vite to 6.3 and fix the build",
        ]
    );
    let names: Vec<_> =
        request.tabs.iter().map(|tab| tab.placement.name.clone().unwrap()).collect();
    assert_eq!(names, ["bump-vite-fix-build", "add-test-expired-promo", "bump-vite-fix-build-2"]);
    for tab in &request.tabs {
        assert_eq!(tab.profile_id, "builder");
        assert_eq!(tab.profile.level, Level::Yolo);
        assert_eq!(tab.agent.id, "claude");
        assert!(!tab.remote);
        assert_eq!(tab.placement.base.as_deref(), Some("main"));
        assert_eq!(tab.meeseeks, Some(Criteria::default()));
    }
}

#[test]
fn a_name_the_repo_has_taken_moves_a_line_to_the_next_free_one() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    state.set_text("Rename getUserData to loadProfile");
    let taken = RepoFacts {
        taken: ["rename-getuserdata-loadprofile".to_owned()].into(),
        ..with_tests(None)
    };
    let request = summoned(&state, &catalog, &taken);
    assert_eq!(request.tabs[0].placement.name.as_deref(), Some("rename-getuserdata-loadprofile-2"));
}

#[test]
fn an_empty_box_cannot_summon_and_says_what_to_write() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    assert_eq!(
        state.start_request(&catalog, Some(&with_tests(None))),
        Err("Write one task per line.".to_owned())
    );
    state.set_text(" \n  \n");
    assert_eq!(state.tasks().len(), 0);
    assert_eq!(state.start_request(&catalog, None), Err("Write one task per line.".to_owned()));
}

#[test]
fn the_ticks_start_from_settings_flip_on_a_click_and_ride_along_in_the_request() {
    let catalog = catalog();
    let remembered = Criteria { tests: true, committed: false, pr: true };
    let mut state = in_agent_form(Group::Repo, &catalog, None)
        .with_defaults(defaults(|prefs| prefs.meeseeks = remembered));
    state.choose(Kind::Meeseeks);
    assert_eq!(state.ticks(), remembered);
    let facts = with_tests(Some("npm test"));
    state.toggle_tick(Tick::Pr, Some(&facts));
    state.toggle_tick(Tick::Committed, Some(&facts));
    state.set_text("one task");
    let request = summoned(&state, &catalog, &facts);
    let want = Criteria { tests: true, committed: true, pr: false };
    assert_eq!(request.ticks, want);
    assert_eq!(request.tabs[0].meeseeks, Some(want));
}

#[test]
fn without_a_test_command_the_tests_tick_is_off_for_the_tabs_but_stays_as_the_user_left_it() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    state.set_text("one task");
    let none = with_tests(None);
    state.toggle_tick(Tick::Tests, Some(&none));
    assert!(state.ticks().tests, "a disabled row cannot be toggled");
    let request = summoned(&state, &catalog, &none);
    assert!(request.ticks.tests, "what the form remembers");
    assert_eq!(request.tabs[0].meeseeks, Some(Criteria { tests: false, ..Criteria::default() }));
    let found = summoned(&state, &catalog, &with_tests(Some("make test")));
    assert_eq!(found.tabs[0].meeseeks, Some(Criteria::default()));
    let unknown = state.start_request(&catalog, None);
    let Ok(Request::Meeseeks(unknown)) = unknown else { panic!("{unknown:?}") };
    assert_eq!(unknown.tabs[0].meeseeks, Some(Criteria::default()), "not looked at yet");
}

#[test]
fn a_meeseeks_is_always_yolo_whatever_the_agent_form_was_set_to() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("reviewer"));
    assert_eq!(state.level(), Level::Plan);
    state.choose(Kind::Meeseeks);
    assert_eq!(state.level(), Level::Yolo);
    assert!(!state.set_level(Level::Auto, &catalog), "there is no level to pick");
    assert!(!state.step_level(false, &catalog));
    assert_eq!(state.level(), Level::Yolo);
    state.set_text("one task");
    let request = summoned(&state, &catalog, &with_tests(None));
    assert_eq!(request.tabs[0].profile.level, Level::Yolo);
    state.choose(Kind::Agent);
    assert_eq!(state.level(), Level::Plan, "the agent form keeps its own level");
}

#[test]
fn a_meeseeks_never_reaches_the_other_group_where_yolo_is_refused() {
    let catalog = catalog();
    let other = open(Group::Other, None);
    assert!(!other.offers(Kind::Meeseeks));
    assert!(
        level_refusal(Group::Other, &catalog.agent("claude").unwrap().clone(), Level::Yolo)
            .is_some()
    );
}

#[test]
fn a_meeseeks_takes_the_builder_of_the_picked_cli_and_the_cli_defaults_when_it_has_no_profile() {
    let catalog = catalog_with(Profiles::seeded(&["claude".to_owned()]));
    let mut state = in_meeseeks_form(&catalog);
    state.set_text("one task");
    let facts = with_tests(None);
    let claude = summoned(&state, &catalog, &facts);
    assert_eq!(claude.tabs[0].profile_id, "builder");
    assert_eq!(claude.tabs[0].profile.model.as_deref(), Some("opus"));
    state.select(1, &catalog);
    let codex = summoned(&state, &catalog, &facts);
    let tab = &codex.tabs[0];
    assert_eq!((tab.profile_id.as_str(), tab.agent.id.as_str()), (Profile::DEFAULTS_ID, "codex"));
    assert_eq!((tab.profile.model.clone(), tab.profile.level), (None, Level::Yolo));
}

#[test]
fn a_meeseeks_on_a_cli_that_is_not_installed_still_warns_like_an_agent() {
    let mut catalog = catalog();
    catalog.set_availability("codex", Availability::Missing);
    let mut state = in_meeseeks_form(&catalog);
    state.select(1, &catalog);
    assert!(state.warnings(&catalog).iter().any(|w| w.contains("not found on PATH")));
}

#[test]
fn level_refusal_table() {
    let catalog = custom_catalog();
    let claude = catalog.table().get("claude").unwrap();
    let aider = catalog.table().get("aider").unwrap();
    let cases = [
        (Group::Repo, claude, Level::Yolo, None),
        (Group::Repo, claude, Level::Plan, None),
        (Group::Other, claude, Level::Auto, None),
        (
            Group::Other,
            claude,
            Level::Yolo,
            Some("YOLO only runs in an agent worktree tab, not in Other."),
        ),
        (Group::Repo, aider, Level::Ask, None),
        (
            Group::Repo,
            aider,
            Level::Edits,
            Some(
                "aider has no flags for Auto edit. Add edits = \"...\" under [agent.aider.permissions] in profiles.toml.",
            ),
        ),
        (
            Group::Other,
            aider,
            Level::Yolo,
            Some(
                "aider has no flags for YOLO. Add yolo = \"...\" under [agent.aider.permissions] in profiles.toml.",
            ),
        ),
    ];
    for (group, agent, level, want) in cases {
        assert_eq!(
            level_refusal(group, agent, level).as_deref(),
            want,
            "{group:?} {} {level:?}",
            agent.id
        );
    }
}

#[test]
fn a_yolo_default_opens_a_repo_form_at_yolo_with_no_note() {
    let catalog = catalog();
    let state = opened_with(defaults(|p| p.permission = Some(Level::Yolo)), None, &catalog);
    assert_eq!((state.level(), state.level_note()), (Level::Yolo, None));
}

#[test]
fn a_yolo_default_opens_the_other_form_at_auto_and_says_why() {
    let catalog = catalog();
    let mut state =
        open(Group::Other, None).with_defaults(defaults(|p| p.permission = Some(Level::Yolo)));
    state.settle(&catalog);
    assert_eq!(state.level(), Level::Auto);
    assert_eq!(
        state.level_note(),
        Some("YOLO only runs in an agent worktree tab, not in Other. Opened at Auto instead.")
    );
    state.select_id("reviewer", &catalog);
    assert_eq!(state.level_note(), None, "picking another profile drops the note");
}

#[test]
fn trying_a_refused_level_leaves_its_reason_and_a_taken_level_clears_it() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Other, &catalog, None);
    assert_eq!(state.level_note(), None);
    assert!(!state.set_level(Level::Yolo, &catalog));
    assert!(state.level_note().is_some_and(|note| note.contains("not in Other")));
    assert!(state.set_level(Level::Ask, &catalog));
    assert_eq!(state.level_note(), None);
}

#[test]
fn stepping_onto_a_refused_level_stays_put_and_says_why() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Other, &catalog, None);
    assert!(state.set_level(Level::Auto, &catalog));
    assert!(!state.step_level(true, &catalog));
    assert_eq!(state.level(), Level::Auto);
    assert!(state.level_note().is_some_and(|note| note.contains("not in Other")));
    assert!(state.step_level(false, &catalog));
    assert_eq!(state.level_note(), None);
}

#[test]
fn a_custom_agent_without_yolo_flags_says_which_agent_and_where_to_add_them() {
    let catalog = custom_catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    assert!(!state.set_level(Level::Yolo, &catalog));
    let note = state.level_note().unwrap();
    assert!(note.contains("[agent.aider.permissions]") && note.contains("yolo = "), "{note}");
}

#[test]
fn the_files_in_the_box_follow_the_text_in_the_first_message() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.set_text("  look at these  ");
    let ctx = egui::Context::default();
    state.insert_files(&ctx, vec![PathBuf::from("/tmp/a b.png"), PathBuf::from("/tmp/notes.csv")]);
    assert!(state.focus_message, "the box takes the keyboard");
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else {
        panic!("agent request")
    };
    assert_eq!(
        request.task, "look at these  '/tmp/a b.png' /tmp/notes.csv",
        "the same paths a reply sends, in the order they were put in"
    );
    assert_eq!(tokens::plain(state.text()), "  look at these    ", "the words are untouched");
}

#[test]
fn files_alone_start_the_agent_with_them_and_none_changes_nothing() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.insert_files(&egui::Context::default(), vec![PathBuf::from("/tmp/shot.png")]);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else {
        panic!("agent request")
    };
    assert_eq!(request.task, "/tmp/shot.png");
    state.set_text("");
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else {
        panic!("agent request")
    };
    assert_eq!(request.task, "");
}

#[test]
fn a_meeseeks_task_gets_the_file_put_in_its_line_and_the_names_still_follow_the_words() {
    let catalog = catalog();
    let mut state = in_meeseeks_form(&catalog);
    state.set_text("Bump vite\nAdd a test");
    state.insert_files(&egui::Context::default(), vec![PathBuf::from("/tmp/shot.png")]);
    let request = summoned(&state, &catalog, &with_tests(None));
    let tasks: Vec<&str> = request.tabs.iter().map(|tab| tab.task.as_str()).collect();
    assert_eq!(tasks, ["Bump vite", "Add a test /tmp/shot.png"]);
    let names: Vec<_> = request.tabs.iter().map(|tab| tab.placement.name.clone()).collect();
    assert_eq!(names, [Some("bump-vite".to_owned()), Some("add-test".to_owned())]);
    assert_eq!(state.tasks().len(), 2, "the count counts lines, not files");
}

#[test]
fn a_draft_names_its_staging_folder_by_its_own_seed() {
    let one = NewTab::open(Group::Repo, "web".into(), PathBuf::from("/w"), Vec::new(), None, 7);
    let two = NewTab::open(Group::Repo, "web".into(), PathBuf::from("/w"), Vec::new(), None, 8);
    assert_eq!((one.draft_key(), two.draft_key()), (7, 8));
}
