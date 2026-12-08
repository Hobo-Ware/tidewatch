use super::*;
use crate::process_table::{ProcessTable, parse_ps};

const ID_A: &str = "7d198e16-6157-439f-a389-34a4951f5dd8";
const ID_B: &str = "79fdd8f6-5176-4a47-a46f-8db10ec660b5";
const ID_C: &str = "0f5e4aa6-cdf3-464c-8123-4ddb654ee653";

fn env(home: &Path) -> ScanEnv {
    ScanEnv {
        home: home.to_path_buf(),
        claude_dir: home.join(".claude"),
        codex_home: None,
        copilot_home: None,
        own_pid: 1,
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn age(path: &Path, seconds: u64) {
    let when = SystemTime::now() - Duration::from_secs(seconds);
    fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
}

fn claude_file(home: &Path, folder: &Path, id: &str) -> PathBuf {
    home.join(".claude/projects").join(claude_project_dir_name(folder)).join(format!("{id}.jsonl"))
}

fn written_ms(time: Option<SystemTime>) -> i64 {
    unix_ms(time.expect("a session file was written"))
}

#[test]
fn the_real_ps_lists_this_test_with_a_start_time_that_matches_the_alive_check() {
    let system = RealSystem::new();
    let table = ProcessTable::new(parse_ps(&system.ps().expect("ps runs")));
    let me = table.get(std::process::id()).expect("this process is in the table");
    assert_eq!(system.alive(std::process::id()).as_deref(), Some(me.started.as_str()));
}

#[test]
fn lsof_output_gives_every_process_whose_cwd_is_in_the_folder_once() {
    let out = "p100\nn/work/web\np200\nn/work/web/src\np300\nn/work/webby\np400\nn/\np500\nn/private/work/web\n";
    let forms = [PathBuf::from("/work/web"), PathBuf::from("/private/work/web")];
    assert_eq!(parse_lsof_holders(out, &forms), [100, 200, 500]);
    assert_eq!(parse_lsof_holders("", &forms), Vec::<u32>::new());
    assert_eq!(parse_lsof_holders("n/work/web\n", &forms), Vec::<u32>::new());
}

#[test]
fn a_folder_nobody_wrote_a_session_for_has_no_newest_write() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(newest_session_write(&env(home.path()), Path::new("/work/acme")), None);
}

#[test]
fn the_newest_write_is_the_latest_session_file_of_the_folder_across_clis() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("acme");
    fs::create_dir_all(&folder).unwrap();

    let older = claude_file(home.path(), &folder, ID_A);
    write(&older, "{}\n");
    age(&older, 3_600);

    let codex = home
        .path()
        .join(format!(".codex/sessions/2026/10/16/rollout-2026-10-16T15-09-00-{ID_C}.jsonl"));
    write(
        &codex,
        &format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{ID_C}\",\"cwd\":\"{}\"}}}}\n",
            folder.display()
        ),
    );
    age(&codex, 600);

    let other = home.path().join(".codex/sessions/2026/10/16/rollout-2026-10-16T16-00-00-1c2cbc96-1111-4222-8333-444455556666.jsonl");
    write(
        &other,
        &format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":\"{}/other\"}}}}\n",
            home.path().display()
        ),
    );

    let got = written_ms(newest_session_write(&env(home.path()), &folder));
    assert_eq!(got, modified_ms(&codex).unwrap(), "the codex file of this folder is the newest");
    assert!(got > modified_ms(&older).unwrap());
}

#[test]
fn gemini_and_copilot_session_files_of_the_folder_count() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("acme");
    fs::create_dir_all(&folder).unwrap();

    let chat = home.path().join(".gemini/tmp/acme/chats/session-2026-10-16T12-00-bbbbbbbb.jsonl");
    write(&chat, &format!("{{\"sessionId\":\"{ID_B}\"}}\n"));
    age(&chat, 1_000);
    assert_eq!(
        written_ms(newest_session_write(&env(home.path()), &folder)),
        modified_ms(&chat).unwrap()
    );

    let state = home.path().join(".copilot/session-state");
    write(
        &state.join(format!("{ID_A}/workspace.yaml")),
        &format!("id: {ID_A}\ncwd: {}\n", folder.display()),
    );
    write(
        &state.join("1c2cbc96-1111-4222-8333-444455556666/workspace.yaml"),
        "cwd: /somewhere/else\n",
    );
    let got = written_ms(newest_session_write(&env(home.path()), &folder));
    assert!(got >= modified_ms(&chat).unwrap());
    assert_ne!(got, modified_ms(&chat).unwrap(), "the copilot folder of this repo is newer");
}
