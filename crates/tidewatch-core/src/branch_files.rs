//! The files a checkout's branch changed against its base, with the lines added and removed in
//! each: what the footer of an agent's report lists. Committed and uncommitted changes count,
//! measured from where the branch left the base. Blocks on git: call it off the UI thread.

use std::path::Path;

use crate::delivery::{compare_ref, detect_base};
use crate::tools::Tools;

/// One changed file. A binary file has no line counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub path: String,
    pub lines: Option<(u64, u64)>,
}

/// The files of `git diff --numstat`, in its order.
#[must_use]
pub fn parse(text: &str) -> Vec<FileStat> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.splitn(3, '\t');
            let (added, removed, path) = (columns.next()?, columns.next()?, columns.next()?);
            let lines = added.parse::<u64>().ok().zip(removed.parse::<u64>().ok());
            (!path.is_empty()).then(|| FileStat { path: path.to_owned(), lines })
        })
        .collect()
}

/// The files the branch checked out in `dir` changed since it left the repository's base branch.
pub fn read(tools: &Tools, dir: &Path) -> Result<Vec<FileStat>, String> {
    let base = detect_base(tools, dir).ok_or("no base branch to compare against")?;
    let start = compare_ref(tools, dir, &base);
    let fork = tools.git_stdout(dir, &["merge-base", &start, "HEAD"])?;
    let numstat = tools.git_stdout(
        dir,
        &["-c", "core.quotepath=off", "diff", "--numstat", "--no-renames", fork.trim(), "--"],
    )?;
    Ok(parse(&numstat))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn numstat_lines_become_files_with_their_counts_and_a_binary_file_has_none() {
        let text = "1\t1\tCargo.toml\n42\t0\tsrc/chat list.rs\n-\t-\tassets/icon.png\nbad line\n";
        assert_eq!(
            parse(text),
            [
                FileStat { path: "Cargo.toml".into(), lines: Some((1, 1)) },
                FileStat { path: "src/chat list.rs".into(), lines: Some((42, 0)) },
                FileStat { path: "assets/icon.png".into(), lines: None },
            ]
        );
        assert_eq!(parse(""), []);
    }

    #[test]
    fn a_branch_lists_its_committed_and_uncommitted_changes_against_main() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let status = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert!(status.success(), "{args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        git(&["switch", "-q", "-c", "work"]);
        std::fs::write(dir.path().join("b.txt"), "x\ny\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "second"]);
        std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        let files = read(&Tools::system(), dir.path()).unwrap();
        assert_eq!(
            files,
            [
                FileStat { path: "a.txt".into(), lines: Some((1, 1)) },
                FileStat { path: "b.txt".into(), lines: Some((2, 0)) },
            ]
        );
    }
}
