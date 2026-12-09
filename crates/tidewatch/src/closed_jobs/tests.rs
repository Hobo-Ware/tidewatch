use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tidewatch_core::agents::Level;
use tidewatch_core::restore::TabAction;
use tidewatch_core::setup_recipe::{Recipe, Store};
use tidewatch_core::transcript_locate::claude_project_dir_name;
use tidewatch_core::worktree::{BranchChoice, RemoveMode, Terms, Why};
use tidewatch_core::worktree_safety::Owner;

use super::*;
use crate::test_support::git;

const SESSION: &str = "0c2cbc96-1111-4222-8333-444455556666";

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
    paths: TidewatchPaths,
    path_var: OsString,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let repo = home.join("web");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\necho fake claude\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path_var = OsString::from(format!("{}:/usr/bin:/bin", bin.display()));
    Fixture { paths: TidewatchPaths::new(&home), _dir: dir, home, repo, path_var }
}

fn tab() -> Tab {
    Tab {
        title: "heron".into(),
        agent: "claude".into(),
        model: None,
        effort: None,
        level: Level::Edits,
        session_id: Some(SESSION.into()),
        label: String::new(),
        chosen_name: None,
        summary: None,
        avatar: None,
    }
}

fn close_with_discard(f: &Fixture) -> Closed {
    let made = worktree::add_named(&f.paths, &f.repo, "heron", None).unwrap();
    let dir = f.home.join(".claude/projects").join(claude_project_dir_name(&made.path));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{SESSION}.jsonl")), "{}\n").unwrap();
    let terms = Terms::new(BranchChoice::Delete, RemoveMode::Discard)
        .why(Why::ClosedTab)
        .owner(Owner::ThisWindow)
        .closed(Some(tab()));
    worktree::remove_with(&f.paths, &made, &terms).unwrap();
    closed_tabs::load(&f.paths).remove(0)
}

fn spec(f: &Fixture, closed: Closed) -> ReviveSpec {
    ReviveSpec {
        paths: f.paths.clone(),
        closed,
        providers: Providers::default(),
        path_var: f.path_var.clone(),
        disk: RealDisk::new(&f.home),
    }
}

fn next(jobs: &Jobs<Done>) -> Done {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(done) = jobs.drain().into_iter().next() {
            return done;
        }
        assert!(Instant::now() < deadline, "the job never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_list_drops_a_tab_whose_session_file_is_gone() {
    let f = fixture();
    let closed = close_with_discard(&f);
    let disk = RealDisk::new(&f.home);
    assert_eq!(run_load(&f.paths, &disk).len(), 1);
    let transcripts = f.home.join(".claude/projects").join(claude_project_dir_name(&closed.path));
    std::fs::remove_dir_all(transcripts).unwrap();
    assert_eq!(run_load(&f.paths, &disk), []);
}

#[test]
fn a_reopen_makes_the_worktree_runs_the_recipe_and_plans_the_resume() {
    let f = fixture();
    std::fs::write(f.repo.join(".env"), "TOKEN=1\n").unwrap();
    Store::update(&f.paths, |store| {
        store.set(&f.repo, &Recipe { copy: vec![".env".into()], ..Recipe::default() });
    })
    .unwrap();
    let closed = close_with_discard(&f);
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), spec(&f, closed.clone()));
    let Done::Revived(landed) = next(&jobs) else { panic!("expected Revived") };
    assert_eq!(std::fs::read_to_string(closed.path.join(".env")).unwrap(), "TOKEN=1\n");
    assert_eq!(landed.notes, Vec::<String>::new());
    assert_eq!(landed.workspace.dir(), f.repo);
    let [tab] = landed.plan.tabs.as_slice() else { panic!("{:?}", landed.plan.tabs) };
    assert_eq!(tab.dir, closed.path);
    assert!(
        matches!(&tab.action, TabAction::ResumeAgent { session_id, .. } if session_id == SESSION),
        "{:?}",
        tab.action
    );
}

#[test]
fn a_worktree_that_is_already_there_gets_no_second_recipe_run() {
    let f = fixture();
    let closed = close_with_discard(&f);
    worktree::revive(&f.paths, &closed).unwrap();
    std::fs::write(f.repo.join(".env"), "NEW\n").unwrap();
    Store::update(&f.paths, |store| {
        store.set(&f.repo, &Recipe { copy: vec![".env".into()], ..Recipe::default() });
    })
    .unwrap();
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), spec(&f, closed.clone()));
    let Done::Revived(_) = next(&jobs) else { panic!("expected Revived") };
    assert!(!closed.path.join(".env").exists());
}

#[test]
fn a_missing_commit_is_refused_with_its_id_in_the_toast_text() {
    let f = fixture();
    let mut closed = close_with_discard(&f);
    let gone = "1234567890abcdef1234567890abcdef12345678".to_owned();
    closed.sha = Some(gone.clone());
    closed.head = None;
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), spec(&f, closed.clone()));
    let Done::Refused { session_id, text } = next(&jobs) else { panic!("expected Refused") };
    assert_eq!(session_id, SESSION);
    assert!(text.contains(&gone) && text.starts_with("Could not reopen heron"), "{text}");
    assert!(!closed.path.exists());
}

#[test]
fn an_agent_that_is_not_installed_is_refused_before_anything_is_made() {
    let f = fixture();
    let closed = close_with_discard(&f);
    let jobs = Jobs::new();
    let mut gone = spec(&f, closed.clone());
    gone.path_var = OsString::from("/usr/bin:/bin");
    revive(&jobs, &egui::Context::default(), gone);
    let Done::Refused { text, .. } = next(&jobs) else { panic!("expected Refused") };
    assert!(text.contains("claude is not installed"), "{text}");
    assert!(!closed.path.exists());
    assert_eq!(git(&f.repo, &["branch", "--list", "agent/*"]).trim(), "");
}

#[test]
fn a_session_closed_in_a_folder_reopens_in_that_folder_with_no_worktree() {
    let f = fixture();
    let folder = f.home.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let transcripts = f.home.join(".claude/projects").join(claude_project_dir_name(&folder));
    std::fs::create_dir_all(&transcripts).unwrap();
    std::fs::write(transcripts.join(format!("{SESSION}.jsonl")), "{}\n").unwrap();
    let jobs = Jobs::new();
    note_in_folder(
        &jobs,
        &egui::Context::default(),
        f.paths.clone(),
        folder.clone(),
        folder.clone(),
        tab(),
    );
    assert!(matches!(next(&jobs), Done::Noted));
    let disk = RealDisk::new(&f.home);
    let mut lines = run_load(&f.paths, &disk);
    assert_eq!(lines.len(), 1);
    let closed = lines.remove(0);
    revive(&jobs, &egui::Context::default(), spec(&f, closed));
    let Done::Revived(landed) = next(&jobs) else { panic!("expected Revived") };
    assert!(matches!(landed.workspace, Workspace::Other { .. }));
    assert_eq!(landed.workspace.dir(), folder);
    let [tab] = landed.plan.tabs.as_slice() else { panic!("{:?}", landed.plan.tabs) };
    assert_eq!((tab.dir.as_path(), tab.worktree.is_none()), (folder.as_path(), true));
    assert!(
        matches!(&tab.action, TabAction::ResumeAgent { session_id, .. } if session_id == SESSION)
    );
}

#[test]
fn a_session_whose_folder_is_gone_is_refused() {
    let f = fixture();
    let folder = f.home.join("vanished");
    let line = Closed::in_folder(&tab(), folder.clone(), folder);
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), spec(&f, line));
    let Done::Refused { text, .. } = next(&jobs) else { panic!("expected Refused") };
    assert!(text.contains("is gone"), "{text}");
}

#[test]
fn a_closed_agent_tab_is_listed_on_the_resume_side_and_resume_reopens_it_with_its_session() {
    let f = fixture();
    let closed = close_with_discard(&f);
    let mut state = crate::closed_state::State::default();
    assert!(state.begin_load(true));
    state.finish_load(run_load(&f.paths, &RealDisk::new(&f.home)));
    let now = closed.at + 120;
    let rows = state.rows(&f.repo, now, &|_| false);
    let [row] = rows.as_slice() else { panic!("{rows:?}") };
    assert_eq!((row.session_id.as_str(), row.cli_id.as_str()), (SESSION, "claude"));
    assert_eq!((row.place.as_str(), row.closed.as_str()), ("agent/heron", "closed 2 min ago"));

    let pressed = state.press(&row.session_id, now).expect("the row can be resumed");
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), spec(&f, pressed));
    let Done::Revived(landed) = next(&jobs) else { panic!("expected Revived") };
    let [tab] = landed.plan.tabs.as_slice() else { panic!("{:?}", landed.plan.tabs) };
    assert!(
        matches!(&tab.action, TabAction::ResumeAgent { session_id, .. } if session_id == SESSION),
        "{:?}",
        tab.action
    );
    assert!(state.rows(&f.repo, now, &|_| false)[0].busy);
}

#[test]
fn a_line_written_before_providers_reopens_with_the_profile_model_and_effort() {
    let f = fixture();
    let mut line = close_with_discard(&f);
    line.profile = Some("builder".into());
    let toml = "[profile.builder]\nagent = \"claude\"\nmodel = \"opus\"\neffort = \"high\"\npermissions = \"edits\"\n";
    let providers = Providers::parse(toml).unwrap();
    let mut reopen = spec(&f, line);
    reopen.providers = providers;
    let jobs = Jobs::new();
    revive(&jobs, &egui::Context::default(), reopen);
    let Done::Revived(landed) = next(&jobs) else { panic!("expected Revived") };
    let [tab] = landed.plan.tabs.as_slice() else { panic!("{:?}", landed.plan.tabs) };
    let TabAction::ResumeAgent { spec, .. } = &tab.action else { panic!("{:?}", tab.action) };
    assert_eq!((spec.model.as_deref(), spec.effort.as_deref()), (Some("opus"), Some("high")));
}
