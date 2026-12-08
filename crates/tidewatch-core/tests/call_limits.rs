//! A `gh` that never answers ends as a failure that names the limit, for the caller whose stuck
//! state the owner sees: the PR look. The tools are scripts that sleep; the limit is short so no test waits a minute.

mod common;

use std::ffi::OsString;
use std::time::{Duration, Instant};

use common::write_executable_from_a_child;
use tidewatch_core::pr_gh::poll;
use tidewatch_core::tools::{GhError, Tools};

const LIMIT: Duration = Duration::from_millis(300);

struct Hung {
    dir: tempfile::TempDir,
}

impl Hung {
    fn new(programs: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for program in programs {
            write_executable_from_a_child(&dir.path().join(program), "#!/bin/sh\nexec sleep 30\n");
        }
        Self { dir }
    }

    fn tools(&self) -> Tools {
        let mut dirs = vec![self.dir.path().to_path_buf()];
        dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let path: OsString = std::env::join_paths(dirs).unwrap();
        Tools::with_path(path).with_limit(LIMIT)
    }
}

fn quickly<T>(work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let done = work();
    assert!(started.elapsed() < Duration::from_secs(15), "took {:?}", started.elapsed());
    done
}

#[test]
fn a_gh_that_never_answers_ends_a_pr_look_as_stopped_with_the_limit_named() {
    let gh = Hung::new(&["gh"]);
    let dir = tempfile::tempdir().unwrap();
    let result = quickly(|| poll(&gh.tools(), dir.path(), 42, None, 0));
    assert_eq!(
        result,
        Err(GhError::Stopped("gh took longer than 300 ms and was stopped".to_owned()))
    );
}
