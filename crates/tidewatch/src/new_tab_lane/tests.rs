use std::ffi::OsString;
use std::path::PathBuf;

use tidewatch_core::agents::Level;
use tidewatch_core::providers::Providers;

use super::*;
use crate::catalog::Availability;
use crate::new_tab::Group;

fn catalog() -> Catalog {
    let mut catalog = Catalog::new(OsString::from("/usr/bin"));
    catalog.set_providers(Providers::seeded(&[
        "claude".to_owned(),
        "codex".to_owned(),
        "gemini".to_owned(),
    ]));
    catalog.set_availability("claude", Availability::Found(Some("1.0.0".to_owned())));
    catalog.set_availability("codex", Availability::Missing);
    catalog
}

fn form() -> NewTab {
    NewTab::open(Group::Repo, "web".into(), PathBuf::from("/work/web"), Vec::new(), None, 3)
}

fn spec(model: Option<&str>, effort: Option<&str>) -> LaunchSpec {
    LaunchSpec {
        name: "Claude Code".into(),
        agent: "claude".into(),
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        level: Level::Edits,
        extra_args: tidewatch_core::agents::ArgList::default(),
        account: None,
    }
}

#[test]
fn the_subtitle_is_the_model_and_effort_or_says_default_model() {
    let cases = [
        (spec(Some("sonnet"), None), "sonnet \u{b7} default (high)"),
        (spec(Some("opus"), Some("medium")), "opus \u{b7} medium"),
        (spec(Some("sonnet"), Some("high")), "sonnet \u{b7} high"),
        (spec(None, None), "default model"),
        (spec(Some("gpt-5"), None), "gpt-5"),
    ];
    for (spec, want) in cases {
        assert_eq!(subtitle(&spec), want);
    }
}

#[test]
fn each_agent_is_one_row_in_table_order_with_keys_that_count_the_rows() {
    let catalog = catalog();
    let state = form();
    let rows = entries(&state, &catalog);
    let indexes: Vec<usize> = rows.iter().map(|row| row.index).collect();
    assert_eq!(indexes, (0..rows.len()).collect::<Vec<_>>());
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, state.visible(&catalog));
    assert_eq!(ids[0], "claude");
    assert_eq!(rows[0].title, "Claude Code");
    assert_eq!(rows[0].subtitle, "opus \u{b7} medium");
    assert_eq!(rows[0].cli, "claude");
}

#[test]
fn a_cli_that_is_not_installed_has_no_row() {
    let catalog = catalog();
    let rows = entries(&form(), &catalog);
    assert!(rows.iter().all(|row| row.id != "codex"));
    assert!(rows.iter().any(|row| row.id == "gemini"));
}

#[test]
fn the_filter_leaves_only_the_agents_that_match() {
    let catalog = catalog();
    let mut state = form();
    state.set_filter("gemini", &catalog);
    let rows = entries(&state, &catalog);
    assert_eq!(rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["gemini"]);
    state.set_filter("zzz", &catalog);
    assert_eq!(entries(&state, &catalog), Vec::new());
}

#[test]
fn no_providers_loaded_means_no_rows() {
    let catalog = Catalog::new(OsString::from("/usr/bin"));
    assert_eq!(entries(&form(), &catalog), Vec::new());
}
