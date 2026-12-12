//! The one "what changed" line an agent reads when Tidewatch resumes, moves or compacts its
//! session: why it is reading it, where it is (folder, branch), its pull request as last checked,
//! its open review notes, its saved report and, when its launch text lacks them, the repo's workflow
//! rules. An agent that ran through an update of Tidewatch reads one line on what changed instead.
//! [`line`] is pure; [`gather`] reads the tab's files and asks git for the branch. The listener sends the line as hook context, never as typed text.

use std::path::{Path, PathBuf};

use crate::link_board::{Checks, Kind, Link, LinkState, Review};
use crate::notes::Notes;
use crate::paths::{house_style_file_beside, links_file_beside, progress_file_beside};
use crate::progress_mcp::GET_TOOL;
use crate::progress_report::ProgressReport;
use crate::text::squash;
use crate::tools::Tools;
use crate::workflow_profile::Workflow;
use crate::{dead_tools, link_store, progress_store};

const NOW_CHARS: usize = 120;

/// Why the agent's context needs refreshing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Tidewatch resumed the conversation: after a restart, or in a tab it reopened.
    Resumed,
    /// Claude compacted the conversation, so earlier turns are now a summary.
    Compacted,
    /// Tidewatch was updated while the agent ran, and the agent still works by the older version's
    /// launch text. Holds what changed in its tools, see [`dead_tools::changes_for`].
    Updated { tools: Option<String> },
}

impl Why {
    /// The reason for an agent an older version launched, from the launch text it was given. One
    /// whose launch text is gone is told every change.
    #[must_use]
    pub fn updated(notes_file: &Path) -> Self {
        let text = std::fs::read_to_string(house_style_file_beside(notes_file))
            .unwrap_or_else(|_| dead_tools::REMOVED.map(|tool| tool.name).join("\n"));
        Self::Updated { tools: dead_tools::changes_for(&text) }
    }
}

/// What the agent's tab looks like right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub folder: PathBuf,
    /// `None` on a detached HEAD or outside git.
    pub branch: Option<String>,
    pub pr: Option<Link>,
    pub open_notes: usize,
    pub report: Option<ProgressReport>,
    /// The repo's workflow when the agent's launch text does not hold it: the owner changed it
    /// since, or the tab was never given it. The rest of the launch text survives a compaction.
    pub workflow: Option<Workflow>,
}

/// The tab's facts from its state files beside `notes_file`, for an agent working in `folder` of a
/// repo with the profile `workflow`.
#[must_use]
pub fn gather(notes_file: &Path, folder: &Path, workflow: Workflow) -> Facts {
    let checked_out = Tools::system().git_stdout(folder, &["branch", "--show-current"]).ok();
    let launch_text =
        std::fs::read_to_string(house_style_file_beside(notes_file)).unwrap_or_default();
    let told = workflow.launch_lines().iter().all(|rule| launch_text.contains(rule));
    let workflow = (checked_out.is_some() && !told).then_some(workflow);
    let branch = checked_out.map(|out| out.trim().to_owned()).filter(|name| !name.is_empty());
    let pr = link_store::load(&links_file_beside(notes_file))
        .and_then(|board| pull_request(&board.links).cloned());
    let open_notes = Notes::load(notes_file).threads.iter().filter(|t| !t.resolved).count();
    let report = progress_store::load_report(&progress_file_beside(notes_file));
    Facts { folder: folder.to_path_buf(), branch, pr, open_notes, report, workflow }
}

/// The pull request the tab is about: the newest one still open, else the newest one.
fn pull_request(links: &[Link]) -> Option<&Link> {
    let prs = || links.iter().filter(|link| link.kind() == Kind::Pr);
    prs()
        .filter(|link| !link.is_done())
        .max_by_key(|link| link.changed_ms())
        .or_else(|| prs().max_by_key(|link| link.changed_ms()))
}

/// The line, as plain sentences of facts and one ask: read the report before going on. An update
/// leaves the agent's context whole, so its line says only what changed.
#[must_use]
pub fn line(why: &Why, facts: &Facts) -> String {
    if let Why::Updated { tools } = why {
        return updated_line(tools.as_deref());
    }
    let mut parts = vec![opening(why).to_owned()];
    let branch = facts
        .branch
        .as_deref()
        .map_or_else(|| "no branch checked out".to_owned(), |branch| format!("branch {branch}"));
    parts.push(format!("You are in {} on {branch}.", facts.folder.display()));
    if let Some(pr) = &facts.pr {
        parts.push(pr_sentence(pr));
    }
    if facts.open_notes > 0 {
        let notes = if facts.open_notes == 1 { "note" } else { "notes" };
        parts.push(format!(
            "{} open review {notes} from the owner: call notes with action list.",
            facts.open_notes
        ));
    }
    parts.push(match &facts.report {
        Some(report) => format!(
            "Your saved report says {}: \"{}\". Call {GET_TOOL} and carry on from it.",
            report.state.word(),
            clip(&report.now)
        ),
        None => format!("No progress report is saved for this tab yet ({GET_TOOL} returns none)."),
    });
    if let Some(workflow) = &facts.workflow {
        parts.push(format!("This repo's workflow: {}", workflow.launch_lines().join(" ")));
    }
    parts.join(" ")
}

fn updated_line(tools: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let head = format!("Tidewatch was updated to {version} while you were running.");
    tools.map_or_else(|| head.clone(), |tools| format!("{head} {tools}"))
}

fn opening(why: &Why) -> &'static str {
    match why {
        Why::Resumed => {
            "Tidewatch resumed this conversation, so time has passed and the PR or \
                         notes may have changed."
        }
        Why::Compacted => "Your context was just compacted.",
        Why::Updated { .. } => "",
    }
}

fn pr_sentence(pr: &Link) -> String {
    let number = pr.number().map_or_else(|| pr.url.clone(), |n| format!("#{n}"));
    let state = match pr.state {
        LinkState::Open => "open",
        LinkState::Merged => "merged",
        LinkState::Closed => "closed",
        LinkState::Unknown => "not checked yet",
    };
    let mut words = vec![state];
    if pr.status.draft {
        words.push("draft");
    }
    words.extend(pr.status.checks.map(|checks| match checks {
        Checks::Pass => "checks passing",
        Checks::Fail => "checks failing",
        Checks::Running => "checks running",
    }));
    words.extend(pr.status.review.map(|review| match review {
        Review::Approved => "approved",
        Review::ChangesRequested => "changes requested",
    }));
    if pr.status.conflicts {
        words.push("conflicts with its base");
    }
    format!("PR {number}: {} (as Tidewatch last checked it).", words.join(", "))
}

fn clip(text: &str) -> String {
    let one_line = squash(text);
    if one_line.chars().count() <= NOW_CHARS {
        return one_line;
    }
    let head: String = one_line.chars().take(NOW_CHARS - 3).collect();
    format!("{}...", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link_board::{LinkBoard, Status};
    use crate::progress::State;

    fn pr(number: u64, state: LinkState, status: Status, changed: i64) -> Link {
        Link {
            url: format!("https://github.com/hobo/web/pull/{number}"),
            title: String::new(),
            note: None,
            first_seen_ms: changed,
            title_from: crate::link_board::TitleFrom::Guess,
            state,
            status,
        }
    }

    fn report(state: State, now: &str) -> ProgressReport {
        ProgressReport {
            goal: "Ship".into(),
            title: String::new(),
            state,
            now: now.into(),
            kind: None,
            stages: Vec::new(),
            steps: Vec::new(),
            needs_you: None,
            waiting_on: None,
            verified: Vec::new(),
            not_verified: Vec::new(),
            decisions: Vec::new(),
        }
    }

    fn facts() -> Facts {
        Facts { folder: PathBuf::from("/w/brave-otter"), ..Facts::default() }
    }

    #[test]
    fn the_line_says_why_where_and_what_to_read_next() {
        let failing = Status {
            draft: true,
            checks: Some(Checks::Fail),
            review: Some(Review::ChangesRequested),
            ..Status::default()
        };
        let full = Facts {
            branch: Some("agent/brave-otter".into()),
            pr: Some(pr(12, LinkState::Open, failing, 1)),
            open_notes: 2,
            report: Some(report(State::Working, "Fixing the parser")),
            ..facts()
        };
        let cases = [
            (
                "a resume with everything known",
                Why::Resumed,
                full.clone(),
                "Tidewatch resumed this conversation, so time has passed and the PR or notes may have changed. You are in /w/brave-otter on branch agent/brave-otter. PR #12: open, draft, checks failing, changes requested (as Tidewatch last checked it). 2 open review notes from the owner: call notes with action list. Your saved report says working: \"Fixing the parser\". Call get_progress and carry on from it.",
            ),
            (
                "a compaction with nothing saved",
                Why::Compacted,
                facts(),
                "Your context was just compacted. You are in /w/brave-otter on no branch checked out. No progress report is saved for this tab yet (get_progress returns none).",
            ),
            (
                "one note, a merged PR",
                Why::Compacted,
                Facts {
                    open_notes: 1,
                    pr: Some(pr(3, LinkState::Merged, Status::default(), 1)),
                    ..facts()
                },
                "Your context was just compacted. You are in /w/brave-otter on no branch checked out. PR #3: merged (as Tidewatch last checked it). 1 open review note from the owner: call notes with action list. No progress report is saved for this tab yet (get_progress returns none).",
            ),
        ];
        for (what, why, facts, want) in cases {
            assert_eq!(line(&why, &facts), want, "{what}");
        }
    }

    #[test]
    fn the_open_pr_wins_over_a_newer_merged_one() {
        let links = [
            pr(1, LinkState::Open, Status::default(), 10),
            pr(2, LinkState::Merged, Status::default(), 20),
            pr(3, LinkState::Open, Status::default(), 5),
        ];
        assert_eq!(pull_request(&links).and_then(Link::number), Some(1));
        assert_eq!(pull_request(&links[1..2]).and_then(Link::number), Some(2));
        assert_eq!(pull_request(&[]), None);
    }

    #[test]
    fn a_long_now_is_cut_to_one_short_line() {
        let long = format!("{}\nsecond line", "x".repeat(200));
        let said =
            line(&Why::Resumed, &Facts { report: Some(report(State::Done, &long)), ..facts() });
        assert_eq!(said.lines().count(), 1);
        assert!(said.contains(&format!("\"{}...\"", "x".repeat(NOW_CHARS - 3))), "{said}");
    }

    #[test]
    fn gather_reads_the_tabs_files_and_the_branch() {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            &["init", "-q", "-b", "agent/otter"][..],
            &["commit", "-q", "--allow-empty", "-m", "x"],
        ] {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .status()
                .unwrap()
                .success();
            assert!(ok);
        }
        let notes_file = home.path().join("state/notes.json");
        std::fs::create_dir_all(notes_file.parent().unwrap()).unwrap();
        let board = LinkBoard { links: vec![pr(7, LinkState::Open, Status::default(), 1)] };
        link_store::save(&links_file_beside(&notes_file), &board).unwrap();
        progress_store::save_report(
            &progress_file_beside(&notes_file),
            &report(State::Working, "On it"),
        )
        .unwrap();
        let found = gather(&notes_file, &repo, Workflow::default());
        assert_eq!(found.branch.as_deref(), Some("agent/otter"));
        assert_eq!(found.pr.as_ref().and_then(Link::number), Some(7));
        assert_eq!(found.open_notes, 0);
        assert_eq!(found.report.map(|r| r.now), Some("On it".to_owned()));
        let bare = gather(&home.path().join("none/notes.json"), home.path(), Workflow::default());
        assert_eq!((bare.branch, bare.pr, bare.open_notes, bare.report), (None, None, 0, None));
    }

    fn repo_with_launch_text(text: Option<&str>) -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        Tools::system().git_stdout(home.path(), &["init", "-q", "-b", "main"]).unwrap();
        let notes_file = home.path().join("notes.json");
        if let Some(text) = text {
            std::fs::write(house_style_file_beside(&notes_file), text).unwrap();
        }
        (home, notes_file)
    }

    #[test]
    fn the_workflow_rules_are_told_again_only_when_the_launch_text_does_not_hold_them() {
        use crate::workflow_profile::CatchUp;
        let rebase = Workflow::default();
        let merge = Workflow { catch_up: CatchUp::Merge, ..rebase };
        let launched = format!("# Style\n\n- {}\n", rebase.launch_lines().join("\n- "));
        let cases = [
            ("the launch text holds them", Some(launched.as_str()), rebase, false),
            ("the owner changed them since", Some(launched.as_str()), merge, true),
            ("the tab was never given them", Some("# Style\n"), rebase, true),
            ("no launch text", None, rebase, true),
        ];
        for (what, text, now, want) in cases {
            let (home, notes_file) = repo_with_launch_text(text);
            let said = line(&Why::Compacted, &gather(&notes_file, home.path(), now));
            assert_eq!(said.contains("This repo's workflow: "), want, "{what}: {said}");
            for rule in now.launch_lines().iter().filter(|_| want) {
                assert!(said.contains(rule), "{what}: {said}");
            }
            assert_eq!(said.lines().count(), 1, "{what}");
        }
        let plain = tempfile::tempdir().unwrap();
        let outside = gather(&plain.path().join("notes.json"), plain.path(), rebase);
        assert_eq!(outside.workflow, None, "a plain folder has no git workflow");
    }

    #[test]
    fn an_update_says_what_changed_and_nothing_the_agent_still_knows() {
        let updated = |text| {
            let (_home, notes_file) = repo_with_launch_text(text);
            line(&Why::updated(&notes_file), &facts())
        };
        let head = format!(
            "Tidewatch was updated to {} while you were running.",
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(updated(Some("Send name and icon once.\n")), head);
        for text in [Some("Call `set_name` and `set_avatar` once.\n"), None] {
            let said = updated(text);
            assert!(said.starts_with(&head), "{said}");
            assert!(said.contains("`list_notes` is now `notes`"), "{said}");
            assert_eq!(said.lines().count(), 1);
        }
    }
}
