use std::fs;
use std::time::{Duration, Instant};

use super::*;
use crate::agent_run::AgentRun;
use crate::pane::AgentTab;

fn settle(undo: &mut Undo, until: impl Fn(&Undo) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !until(undo) && Instant::now() < deadline {
        undo.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    undo.drain();
}

fn folder_and_store() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Lisbon trip");
    fs::create_dir(&folder).unwrap();
    let store = dir.path().join("state").join(STORE);
    (dir, folder, store)
}

#[test]
fn a_turn_takes_a_copy_and_undo_puts_the_files_back_and_sets_aside_what_the_turn_added() {
    let (_dir, folder, store) = folder_and_store();
    fs::write(folder.join("notes.md"), "before").unwrap();
    let ctx = egui::Context::default();
    let mut undo = Undo::new();
    assert_eq!(undo.view(1, false).refusal, Some(Refusal::Nothing));

    undo.turn_started(&ctx, 1, (folder.clone(), store.clone()));
    settle(&mut undo, |undo| undo.view(1, false).refusal.is_none());
    assert_eq!(undo.view(1, false).refusal, None);
    assert_eq!(undo.view(1, true).refusal, Some(Refusal::Working));

    fs::write(folder.join("notes.md"), "after").unwrap();
    fs::write(folder.join("hotels.md"), "new").unwrap();
    undo.undo(&ctx, 1, (folder.clone(), store.clone()));
    assert_eq!(undo.view(1, false).refusal, Some(Refusal::Busy));
    settle(&mut undo, |undo| undo.view(1, false).said.is_some());

    assert_eq!(fs::read_to_string(folder.join("notes.md")).unwrap(), "before");
    assert!(!folder.join("hotels.md").exists());
    let view = undo.view(1, false);
    assert_eq!(
        view.said.as_deref(),
        Some("Put back 1 file and set aside 1 file the agent added. Nothing was deleted.")
    );
    assert_eq!(view.refusal, Some(Refusal::Nothing), "the copy was used up");
}

#[test]
fn a_second_turn_start_while_a_copy_is_under_way_takes_no_second_copy() {
    let (_dir, folder, store) = folder_and_store();
    fs::write(folder.join("a.txt"), "x").unwrap();
    let ctx = egui::Context::default();
    let mut undo = Undo::new();
    undo.turn_started(&ctx, 1, (folder.clone(), store.clone()));
    undo.turn_started(&ctx, 1, (folder.clone(), store.clone()));
    settle(&mut undo, |undo| undo.view(1, false).refusal.is_none());
    assert_eq!(checkpoint::ids(&store).unwrap().len(), 1);
}

#[test]
fn a_folder_past_the_limit_says_so_and_offers_no_undo() {
    let (_dir, folder, store) = folder_and_store();
    for n in 0..=LIMITS.max_files {
        fs::write(folder.join(format!("f{n}")), "").unwrap();
    }
    let ctx = egui::Context::default();
    let mut undo = Undo::new();
    undo.turn_started(&ctx, 1, (folder, store));
    settle(&mut undo, |undo| undo.view(1, false).refusal == Some(Refusal::TooBig));
    assert_eq!(undo.view(1, false).refusal, Some(Refusal::TooBig));
}

#[test]
fn a_restored_tab_counts_the_copies_it_already_has() {
    let (_dir, folder, store) = folder_and_store();
    fs::write(folder.join("a.txt"), "x").unwrap();
    checkpoint::take(&folder, &store, LIMITS).unwrap();
    let ctx = egui::Context::default();
    let mut undo = Undo::new();
    undo.look(&ctx, 7, &store);
    settle(&mut undo, |undo| undo.view(7, false).refusal.is_none());
    assert_eq!(undo.view(7, false).refusal, None);
}

#[test]
fn what_an_undo_did_reads_in_plain_words() {
    let restored = |back: usize, aside: usize| Restored {
        put_back: (0..back).map(|n| PathBuf::from(format!("b{n}"))).collect(),
        set_aside: (0..aside).map(|n| PathBuf::from(format!("a{n}"))).collect(),
    };
    let cases = [
        (restored(0, 0), "Nothing had changed, the folder is as it was."),
        (restored(3, 0), "Put back 3 files."),
        (restored(0, 1), "Set aside 1 file the agent added."),
        (
            restored(2, 2),
            "Put back 2 files and set aside 2 files the agent added. Nothing was deleted.",
        ),
    ];
    for (got, want) in cases {
        assert_eq!(said(&got), want);
    }
}

fn agent_tab(notes: Option<&str>) -> Tab<Pane<u8>> {
    let mut agent = AgentTab::new("Builder".into(), AgentRun::setting_up("claude".into(), 0.0));
    agent.run.notes_file = notes.map(PathBuf::from);
    Tab {
        id: 3,
        group: 0,
        title: "t".into(),
        pinned: false,
        pane: Pane { body: Body::Shell(0), worktree: None, agent: Some(agent) },
    }
}

#[test]
fn only_an_agent_in_a_task_folder_gets_a_checkpoint_beside_its_notes() {
    let task = Workspace::Other { dir: "/tasks/trip".into(), label: "trip".into() };
    let repo = Workspace::Repo(crate::repo::Repo { root: "/work/web".into(), label: "web".into() });
    let tab = agent_tab(Some("/state/tab-1/notes.json"));
    assert_eq!(
        task_of(&task, &tab),
        Some((PathBuf::from("/tasks/trip"), PathBuf::from("/state/tab-1/checkpoints")))
    );
    assert_eq!(task_of(&repo, &tab), None, "a git repo has git for this");
    assert_eq!(task_of(&task, &agent_tab(None)), None, "an agent that has not started");
}
