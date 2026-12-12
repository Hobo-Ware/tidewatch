use std::collections::HashSet;
use std::ffi::OsString;

use tidewatch_core::agents::{AgentOverride, ArgList, LevelOverrides};
use tidewatch_core::providers::{CustomModel, ProviderDefaults, Providers};

use tidewatch_core::prefs::{NewTabPrefs, StartFrom};

use super::*;
use crate::catalog::Availability;

fn catalog_with(providers: Providers) -> Catalog {
    let mut catalog = Catalog::new(OsString::from("/usr/bin"));
    catalog.set_providers(providers);
    catalog
}

fn catalog() -> Catalog {
    catalog_with(Providers::seeded(&["claude".to_owned(), "copilot".to_owned()]))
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
    }
}

#[test]
fn the_form_opens_on_an_agent_and_a_shell_is_a_request_at_once() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.kind(), Kind::Agent);
    assert_eq!(state.title(), "New agent");
    assert!(state.focus_message);
    assert_eq!(state.choose(Kind::Shell), Some(Request::Shell));
    assert_eq!(state.kind(), Kind::Agent, "a shell never becomes the form's kind");
}

#[test]
fn each_kind_labels_its_tab() {
    let titles = [Kind::Agent, Kind::Shell].map(Kind::title);
    assert_eq!(titles, ["New agent", "New shell"]);
}

fn with_defaults_for(change: impl FnOnce(&mut Providers)) -> Catalog {
    let mut providers = Providers::seeded(&["claude".to_owned(), "copilot".to_owned()]);
    change(&mut providers);
    catalog_with(providers)
}

#[test]
fn the_agents_are_listed_in_table_order_and_the_first_opens_on_its_defaults() {
    let catalog = catalog();
    let state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.visible(&catalog), ["claude", "codex", "gemini", "copilot"]);
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("claude"));
    assert_eq!(state.level(), Level::Edits);
    assert_eq!(state.model(&catalog), "opus");
}

#[test]
fn the_form_starts_on_the_last_used_agent_when_it_still_exists() {
    let catalog = with_defaults_for(|p| p.provider.get_mut("copilot").unwrap().level = Level::Plan);
    let state = in_agent_form(Group::Repo, &catalog, Some("copilot"));
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("copilot"));
    assert_eq!(state.level(), Level::Plan);
    let state = in_agent_form(Group::Repo, &catalog, Some("deleted"));
    assert_eq!(state.selected_id(&catalog).as_deref(), Some("claude"));
}

#[test]
fn a_form_opened_before_the_providers_load_settles_when_they_do() {
    let empty = Catalog::new(OsString::from("/usr/bin"));
    let mut state = open(Group::Repo, Some("codex"));
    state.settle(&empty);
    assert_eq!(state.selected_id(&empty), None);
    let loaded = catalog();
    state.settle(&loaded);
    assert_eq!(state.selected_id(&loaded).as_deref(), Some("codex"));
    state.select_id("claude", &loaded);
    state.settle(&loaded);
    assert_eq!(state.selected_id(&loaded).as_deref(), Some("claude"), "settles once");
}

#[test]
fn the_filter_narrows_by_name_cli_model_or_level_and_resets_the_pick() {
    let catalog = with_defaults_for(|p| p.provider.get_mut("copilot").unwrap().level = Level::Plan);
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select(2, &catalog);
    state.set_filter("copilot", &catalog);
    assert_eq!(state.visible(&catalog), ["copilot"]);
    assert_eq!(state.selected(), 0);
    state.set_filter("read only", &catalog);
    assert_eq!(state.visible(&catalog), ["copilot"]);
    state.set_filter("opus", &catalog);
    assert_eq!(state.visible(&catalog), ["claude"]);
    state.set_filter("nothing like this", &catalog);
    assert_eq!(state.visible(&catalog), Vec::<String>::new());
    assert!(state.request(&catalog, None).is_err());
    state.set_filter("", &catalog);
    assert_eq!(state.visible(&catalog).len(), 4);
}

#[test]
fn an_agent_missing_from_the_path_is_not_offered() {
    let mut catalog = catalog();
    catalog.set_availability("codex", Availability::Missing);
    let state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.visible(&catalog), ["claude", "gemini", "copilot"]);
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
    assert_eq!(request.spec.level, Level::Auto);
    assert_eq!(request.spec.model.as_deref(), Some("opus"));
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
fn the_model_typed_for_a_tab_goes_into_its_launch_and_follows_the_agent() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.model(&catalog), "opus");
    state.set_model("haiku", &catalog);
    let launch = state.launch(&catalog).unwrap();
    assert_eq!((launch.model.as_deref(), launch.effort.as_deref()), (Some("haiku"), None));
    assert_eq!(launch.effective_effort(), Some("xhigh"));
    state.set_model("", &catalog);
    assert_eq!(state.launch(&catalog).unwrap().model, None);
    state.select_id("codex", &catalog);
    assert_eq!(state.model(&catalog), "", "another agent follows its own default");
    state.select_id("claude", &catalog);
    assert_eq!(state.model(&catalog), "", "the pick was for this agent");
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

    let catalog = with_defaults_for(|providers| {
        let work = Account { name: "Work".into(), agent: "claude".into() };
        let side = Account { name: "Side".into(), agent: "codex".into() };
        providers.account = [("work".to_owned(), work), ("side".to_owned(), side)].into();
        providers.provider.get_mut("claude").unwrap().account = Some("work".into());
    });
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    let names: Vec<String> = state.account_choices(&catalog).into_iter().map(|c| c.1).collect();
    assert_eq!(names, ["Own sign-in", "Work"], "only the claude account");
    assert_eq!(state.account(&catalog), "work", "the default account");
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.spec.account.as_deref(), Some("work"));

    state.set_account(String::new(), &catalog);
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.spec.account, None, "picked the own sign-in for this tab");
}

#[test]
fn picking_an_agent_takes_its_level_and_clears_the_error() {
    let catalog = with_defaults_for(|p| p.provider.get_mut("copilot").unwrap().level = Level::Plan);
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.error = Some("old".into());
    state.select_id("copilot", &catalog);
    assert_eq!((state.level(), state.error.clone()), (Level::Plan, None));
    state.select_id("claude", &catalog);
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
fn in_other_a_yolo_default_opens_on_ask_and_the_arrows_never_reach_yolo() {
    let catalog = with_defaults_for(|p| p.provider.get_mut("claude").unwrap().level = Level::Yolo);
    let mut state = in_agent_form(Group::Other, &catalog, Some("claude"));
    assert_eq!(state.level(), Level::Ask);
    assert!(!state.set_level(Level::Yolo, &catalog));
    assert!(state.set_level(Level::Auto, &catalog));
    assert!(!state.step_level(true, &catalog));
    assert_eq!(state.level(), Level::Auto);
}

#[test]
fn a_yolo_request_in_other_is_refused_even_if_the_level_was_forced() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Other, &catalog, Some("claude"));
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
fn the_summary_names_the_agent_model_effort_account_branch_and_start() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("claude"));
    state.set_text("Add saved searches");
    let line = state.summary(&catalog, None);
    assert_eq!(line.agent, "Claude Code \u{b7} opus \u{b7} medium effort");
    assert_eq!(line.branch, Some(("add-saved-searches".into(), "HEAD".into())));
    state.set_model("sonnet", &catalog);
    state.set_effort("max", &catalog);
    assert_eq!(state.summary(&catalog, None).agent, "Claude Code \u{b7} sonnet \u{b7} max effort");
    let other = in_agent_form(Group::Other, &catalog, Some("claude"));
    assert_eq!(other.summary(&catalog, None).branch, None);
    let loading = open(Group::Repo, None).summary(&Catalog::new(OsString::from("/usr/bin")), None);
    assert_eq!(loading.agent, "The agents are loading");
}

#[test]
fn the_fields_behind_change_show_once_opened_or_while_one_has_a_problem() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, Some("claude"));
    assert!(!state.shows_details(&catalog, None));
    state.open_details();
    assert!(state.take_just_opened() && !state.take_just_opened());
    assert!(state.shows_details(&catalog, None));
    state.close_details();
    assert!(!state.shows_details(&catalog, None));
    state.type_name("has space");
    state.close_details();
    assert!(state.shows_details(&catalog, None), "a bad name stays in sight");

    let mut empty = catalog;
    for id in ["claude", "codex", "gemini", "copilot"] {
        empty.set_availability(id, Availability::Missing);
    }
    let none = in_agent_form(Group::Repo, &empty, None);
    assert!(none.shows_details(&empty, None), "the list says that no agent was found");
}

#[test]
fn every_level_has_a_hint() {
    for level in Level::ALL {
        assert!(level_hint(level).ends_with('.'), "{level:?}");
    }
}

#[test]
fn with_no_agent_on_the_path_the_form_is_empty_and_says_so() {
    let mut catalog = catalog();
    for id in ["claude", "codex", "gemini", "copilot"] {
        catalog.set_availability(id, Availability::Missing);
    }
    let state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.visible(&catalog), Vec::<String>::new());
    assert_eq!(state.start_request(&catalog, None), Err("No agent CLI found on PATH.".to_owned()));
}

#[test]
fn before_the_providers_load_start_says_so() {
    let empty = Catalog::new(OsString::from("/usr/bin"));
    let state = open(Group::Repo, None);
    assert_eq!(state.start_request(&empty, None), Err("Agents are still loading.".to_owned()));
}

#[test]
fn a_jump_picks_an_agent_by_id() {
    let catalog = catalog();
    let mut jumped = open(Group::Repo, None);
    jumped.settle(&catalog);
    jumped.jump("gemini", &catalog);
    assert_eq!(jumped.kind(), Kind::Agent);
    assert_eq!(jumped.selected_id(&catalog).as_deref(), Some("gemini"));
    assert!(jumped.focus_message);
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
    let mut providers = Providers::default();
    providers.agent.insert(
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
    providers.provider.insert(
        "aider".into(),
        ProviderDefaults { level: Level::Ask, ..ProviderDefaults::default() },
    );
    catalog_with(providers)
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
fn a_default_level_without_flags_opens_on_a_level_that_does() {
    let mut catalog = custom_catalog();
    let mut providers = catalog.defaults().unwrap().clone();
    providers.provider.get_mut("aider").unwrap().level = Level::Yolo;
    catalog.set_providers(providers);
    let state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    assert_eq!(state.level(), Level::Ask);
}

#[test]
fn warnings_cover_an_unverified_cli_copilot_and_a_shared_folder() {
    let catalog = custom_catalog();
    let state = in_agent_form(Group::Repo, &catalog, Some("aider"));
    assert_eq!(state.warnings(&catalog), ["aider support is experimental."]);

    let catalog = catalog_with(Providers::seeded(&["copilot".to_owned()]));
    let repo = in_agent_form(Group::Repo, &catalog, Some("copilot"));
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
    catalog_with(Providers::seeded(&[
        "claude".to_owned(),
        "codex".to_owned(),
        "gemini".to_owned(),
        "copilot".to_owned(),
    ]))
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
fn the_form_opens_on_the_default_agent_else_the_last_used_one_else_the_first() {
    let catalog = all_clis();
    let cases = [
        (None, None, "claude"),
        (None, Some("codex"), "codex"),
        (Some("gemini"), Some("codex"), "gemini"),
        (Some("gemini"), None, "gemini"),
        (Some("deleted"), Some("codex"), "codex"),
        (Some("deleted"), None, "claude"),
    ];
    for (agent, last, want) in cases {
        let state = opened_with(defaults(|p| p.agent = agent.map(str::to_owned)), last, &catalog);
        assert_eq!(state.selected_id(&catalog).as_deref(), Some(want), "{agent:?} {last:?}");
    }
}

#[test]
fn a_default_permission_replaces_the_providers_level_when_the_agent_allows_it() {
    let catalog = with_defaults_for(|p| p.provider.get_mut("copilot").unwrap().level = Level::Plan);
    let cases = [
        (None, "claude", Level::Edits),
        (None, "copilot", Level::Plan),
        (Some(Level::Auto), "claude", Level::Auto),
        (Some(Level::Auto), "copilot", Level::Auto),
        (Some(Level::Plan), "claude", Level::Plan),
        (Some(Level::Ask), "gemini", Level::Ask),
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
fn a_default_agent_saved_as_an_old_profile_key_opens_that_profiles_agent() {
    let providers = Providers::parse(
        "[profile.codex-reviewer]\nagent = \"codex\"\npermissions = \"plan\"\n\
         [profile.gone]\nagent = \"vanished\"\npermissions = \"plan\"\n",
    )
    .unwrap();
    let catalog = catalog_with(providers);
    for (saved, want) in [("codex-reviewer", "codex"), ("gone", "claude"), ("codex", "codex")] {
        let prefs = defaults(|p| p.agent = Some(saved.to_owned()));
        let state = opened_with(prefs, None, &catalog);
        assert_eq!(state.selected_id(&catalog).as_deref(), Some(want), "{saved}");
    }
}

#[test]
fn a_default_permission_the_agent_lacks_leaves_the_providers_level() {
    let catalog = custom_catalog();
    let prefs = defaults(|p| {
        p.agent = Some("aider".to_owned());
        p.permission = Some(Level::Auto);
    });
    let state = opened_with(prefs, None, &catalog);
    assert_eq!(state.level(), Level::Ask, "Aider has flags for Ask alone");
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
fn a_task_folder_form_opens_at_ask_whatever_the_default_permission_is() {
    let catalog = catalog();
    for wanted in [Level::Yolo, Level::Auto, Level::Plan] {
        let mut state =
            open(Group::Other, None).with_defaults(defaults(|p| p.permission = Some(wanted)));
        state.settle(&catalog);
        assert_eq!((state.level(), state.level_note()), (Level::Ask, None), "{wanted:?}");
        state.select_id("copilot", &catalog);
        assert_eq!(state.level(), Level::Ask, "{wanted:?} after picking another agent");
    }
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
fn a_draft_names_its_staging_folder_by_its_own_seed() {
    let one = NewTab::open(Group::Repo, "web".into(), PathBuf::from("/w"), Vec::new(), None, 7);
    let two = NewTab::open(Group::Repo, "web".into(), PathBuf::from("/w"), Vec::new(), None, 8);
    assert_eq!((one.draft_key(), two.draft_key()), (7, 8));
}

fn with_custom_models() -> Catalog {
    with_defaults_for(|providers| {
        providers.provider.get_mut("claude").unwrap().custom_models = vec![
            CustomModel {
                name: "claude-next-beta".into(),
                beta: true,
                effort: Some("high".into()),
            },
            CustomModel { name: "claude-plain".into(), beta: false, effort: None },
        ];
    })
}

#[test]
fn the_model_menu_lists_default_first_then_the_known_names_then_the_custom_ones() {
    let catalog = with_custom_models();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    let menu = state.model_menu(&catalog);
    assert_eq!(menu.pick, ModelPick::Default);
    assert_eq!(menu.default_name, "opus");
    assert_eq!(menu.known, ["opus", "sonnet", "haiku"]);
    let custom: Vec<(&str, bool)> =
        menu.custom.iter().map(|model| (model.name.as_str(), model.beta)).collect();
    assert_eq!(custom, [("claude-next-beta", true), ("claude-plain", false)]);

    state.set_model("sonnet", &catalog);
    assert_eq!(state.model_menu(&catalog).pick, ModelPick::Named("sonnet".into()));
    state.reset_model();
    assert_eq!(state.model_menu(&catalog).pick, ModelPick::Default);
    assert_eq!(state.model(&catalog), "opus", "Default is the provider's model again");
}

#[test]
fn an_agent_with_no_known_names_and_no_custom_ones_has_only_default() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.select_id("codex", &catalog);
    let menu = state.model_menu(&catalog);
    assert_eq!((menu.known, menu.custom), (Vec::<String>::new(), Vec::new()));
    assert_eq!(menu.default_name, "");
}

#[test]
fn a_typed_model_name_still_launches_as_typed() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.set_model("  my-private-model ", &catalog);
    assert_eq!(state.model_menu(&catalog).pick, ModelPick::Named("  my-private-model ".into()));
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.spec.model.as_deref(), Some("my-private-model"));
}

#[test]
fn an_effort_nobody_picked_follows_the_model_and_a_picked_one_stays() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert_eq!(state.effort(&catalog), "", "the model's own default is not a pick");
    assert_eq!(state.effort_default(&catalog).as_deref(), Some("medium"));
    state.set_model("sonnet", &catalog);
    assert_eq!(state.effort(&catalog), "");
    assert_eq!(state.effort_default(&catalog).as_deref(), Some("high"));
    assert_eq!(state.launch(&catalog).unwrap().effective_effort(), Some("high"));

    state.set_effort("max", &catalog);
    state.set_model("haiku", &catalog);
    assert_eq!(state.effort(&catalog), "max", "picked on purpose, so the model change keeps it");
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.spec.effort.as_deref(), Some("max"));

    state.set_effort("", &catalog);
    assert_eq!(state.effort(&catalog), "");
    assert_eq!(state.launch(&catalog).unwrap().effective_effort(), Some("xhigh"));
}

#[test]
fn the_effort_picked_for_one_agent_does_not_follow_to_another() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.set_effort("low", &catalog);
    state.select_id("copilot", &catalog);
    assert_eq!(state.effort(&catalog), "");
    state.select_id("claude", &catalog);
    assert_eq!(state.effort(&catalog), "low", "the pick was for this agent");
}

#[test]
fn a_custom_models_effort_is_its_default_until_one_is_picked() {
    let catalog = with_custom_models();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    state.set_model("claude-next-beta", &catalog);
    assert_eq!(state.effort(&catalog), "", "the listed effort is the model's default, not a pick");
    assert_eq!(state.effort_default(&catalog).as_deref(), Some("high"));
    let Ok(Request::Agent(request)) = state.start_request(&catalog, None) else { panic!() };
    assert_eq!(request.spec.effort.as_deref(), Some("high"));

    state.set_effort("low", &catalog);
    assert_eq!(state.effort(&catalog), "low");
    state.set_effort("", &catalog);
    assert_eq!(state.effort(&catalog), "");
    let launch = state.launch(&catalog).unwrap();
    assert_eq!(
        launch.effort.as_deref(),
        Some("high"),
        "Default on a custom model is its listed effort"
    );

    state.set_model("claude-plain", &catalog);
    assert_eq!(state.effort(&catalog), "");
    assert_eq!(state.effort_default(&catalog), None);
}

#[test]
fn an_agent_whose_cli_takes_no_effort_never_launches_one() {
    let catalog = catalog();
    let mut state = in_agent_form(Group::Repo, &catalog, None);
    assert!(state.supports_effort(&catalog));
    state.select_id("gemini", &catalog);
    assert!(!state.supports_effort(&catalog));
    state.set_effort("max", &catalog);
    assert_eq!(state.launch(&catalog).unwrap().effort, None);
    state.select_id("codex", &catalog);
    assert!(state.supports_effort(&catalog));
}
