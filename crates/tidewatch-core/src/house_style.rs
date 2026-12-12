//! The house-style file (D13): one Tidewatch-owned markdown file added to every agent session.
//!
//! `ensure` creates it with the default text and never touches it again, so edits survive. Each agent
//! gets that text with Tidewatch's own short launch text (`compose`) appended. The launch text names a
//! method (rebase, fixup, draft) only through the repo's workflow profile. Copilot only reads
//! `*.instructions.md` files with `applyTo` front matter, so a derived copy is rendered for it.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::agents::Level;
use crate::autonomy::autonomous;
use crate::fsutil::write_atomic;
use crate::paths::TidewatchPaths;
use crate::progress_prompt::{self, TurnEnd};
use crate::workflow_profile::Workflow;

pub const DEFAULT_HOUSE_STYLE: &str = "\
# Tidewatch house style

Tidewatch shows your replies as markdown.

## Answers

- Answer first, in one or two sentences; add detail only when it helps. Headings only for long write-ups.
- Use lists for several items and fenced code blocks, with a language, for code, commands and output.
- Refer to code as `path:line` (for example `src/main.rs:42`) so Tidewatch can link it.
- Keep it short. No filler openers and no closing recap.

## Review notes

Answer a review note with `notes` (action `reply`), not only in chat.
";

const INTRO: &str = "\
# Working in Tidewatch

Your replies show as a chat next to a Plan pane drawn from your progress report. Chat is the conversation, the Plan pane the status: never write the same thing in both, so no Done, Needs you or Next sections in chat. `show_preview` shows the user a file or page in your tab. This repo's rules (CLAUDE.md, AGENTS.md) win on any conflict.
";

const ASKING: &str = "\
## Asking the user

Ask each question once, with your question tool (`ask_user` if you have none): two or three options, your pick marked. It shows as a card and in the Plan pane, so don't repeat it in chat or in `needs_you`. When the user answers in their own words, reply in plain text and don't ask with buttons again until they want options. Write a `you` step as what I should do, verb first (`Review and approve PR #3516`).
";

const JOBS: &str = "\
## Long jobs

Background work writes JSON lines to `$TIDEWATCH_PROGRESS`: `{\"name\",\"done\",\"total\",\"unit\"}`. Call `report_job` only for work you drive turn by turn.
";

const PR_HEAD: &str = "\
## Your pull request

Once you open a pull request, it's yours to watch: fix failed checks, answer every review thread and resolve conflicts the way this repo's workflow says.";

const PR_FEED: &str = "`$TIDEWATCH_EVENTS` gets a JSON line when your pull request, or a pull request or issue you linked, changes on GitHub.";
const PR_WATCH_CLAUDE: &str =
    "Start a Monitor on `tail -n 0 -F \"$TIDEWATCH_EVENTS\"`, then read details with `gh`.";
const PR_WATCH_OTHER: &str = "Read its new lines before you end your turn.";

fn pr_section(turn_end: TurnEnd) -> String {
    let watch = match turn_end {
        TurnEnd::SentBack => PR_WATCH_CLAUDE,
        TurnEnd::Unchecked => PR_WATCH_OTHER,
    };
    format!("\n{PR_HEAD} {PR_FEED} {watch}\n")
}

fn workflow_section(workflow: Workflow) -> String {
    format!("## This repo's workflow\n\n- {}\n", workflow.launch_lines().join("\n- "))
}

pub const AUTONOMOUS_GUIDANCE: &str = "\
## You run without supervision

Don't ask to commit, push, open or update a pull request, or fix CI. Decide product and architecture choices yourself too: take the option you would recommend, write it under `decisions` in your progress report with the reason, and keep going. The user reads the report and changes a decision there if they want to.
Ask with your question tool only before something that loses data, spends money or cannot be undone outside this repo, or when this repo's rules tell you to stop, and keep working on whatever does not depend on the answer.
";

pub const AWAY_GUIDANCE: &str = "\
## I'm away

I'm away. Make your own decisions: don't ask me and don't call the question tool. Write each decision with its reason under decisions in your progress report. Keep going through the open steps.
";

pub const WAKE_YOURSELF: &str = "When you have to wait (CI, a review, a background job, a time), don't end your turn hoping I'll ping you: wake yourself up. Use CronCreate with recurring false for a one-off check-in, Monitor to stream events from a script, or a background Bash or Agent call that notifies you when it ends. Save your report as waiting with waiting_on while you wait.";

pub const WAIT_IN_REPORT: &str = "When you have to wait (CI, a review, a job, a time), save your report as waiting with waiting_on and end your turn; I'll check back.";

#[must_use]
pub fn wake_line(wakes_itself: bool) -> &'static str {
    if wakes_itself { WAKE_YOURSELF } else { WAIT_IN_REPORT }
}

pub const KEPT_AWAKE_NOTE: &str = "\
Tidewatch keeps this Mac awake, also with the lid closed. Never ask the user to keep the lid open.
";

/// What the owner's presence adds to the launch text: Away, and a Mac Tidewatch keeps awake.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    pub away: bool,
    pub kept_awake: bool,
}

/// Which extra block an agent's house style gets after the launch text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Agent,
    Autonomous,
}

impl Role {
    #[must_use]
    pub fn of(level: Level) -> Self {
        if autonomous(level) { Self::Autonomous } else { Self::Agent }
    }
}

/// Writes the default text over `house-style.md`, edits included. Returns its path.
pub fn reset(paths: &TidewatchPaths) -> std::io::Result<PathBuf> {
    let file = paths.house_style_file();
    std::fs::create_dir_all(paths.config_dir())?;
    write_atomic(&file, DEFAULT_HOUSE_STYLE)?;
    Ok(file)
}

const COPILOT_FILE_NAME: &str = "tidewatch.instructions.md";

/// Creates `house-style.md` with the default text when it is missing. An existing file, edited or
/// empty, is never overwritten. Returns its path.
pub fn ensure(paths: &TidewatchPaths) -> std::io::Result<PathBuf> {
    let file = paths.house_style_file();
    std::fs::create_dir_all(paths.config_dir())?;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
        Ok(mut created) => created.write_all(DEFAULT_HOUSE_STYLE.as_bytes())?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let text = std::fs::read_to_string(&file)?;
            let kept = without_retired_sections(&text).unwrap_or_else(|| text.clone());
            let kept = with_todays_lines(&kept);
            if kept != text {
                write_atomic(&file, &kept)?;
            }
        }
        Err(e) => return Err(e),
    }
    Ok(file)
}

/// Lines older defaults wrote and the ones that replace them: headings made every chat reply look
/// like a report, and the two note tools became one.
const RETIRED_LINES: [(&str, &str); 2] = [
    (
        "- Start with a one or two line summary, then details under short headings.",
        "- Answer first, in one or two sentences; add detail only when it helps. Headings only for long write-ups.",
    ),
    (
        "Answer a review note with `reply_to_note` (`list_notes` shows them), not only in chat.",
        "Answer a review note with `notes` (action `reply`), not only in chat.",
    ),
];

/// The text with each whole line of [`RETIRED_LINES`] replaced. A line the owner changed stays.
fn with_todays_lines(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let words = line.trim_end_matches(['\n', '\r']);
            RETIRED_LINES
                .iter()
                .find(|(old, _)| *old == words)
                .map_or_else(|| line.to_owned(), |(old, new)| line.replace(old, new))
        })
        .collect()
}

/// Sections older defaults wrote into the owner's file: the forced end-of-turn block and the list of
/// tools that no longer exist. They belong to Tidewatch, not the owner, so they are dropped.
const RETIRED_SECTIONS: [&str; 2] = ["## End of every turn", "## Tidewatch tools"];

/// The text without [`RETIRED_SECTIONS`], or `None` when it has none.
fn without_retired_sections(text: &str) -> Option<String> {
    let mut kept = Vec::new();
    let mut skipping = false;
    let mut dropped = false;
    for line in text.lines() {
        if line.starts_with("## ") {
            skipping = RETIRED_SECTIONS.contains(&line.trim_end());
            dropped |= skipping;
        }
        if !skipping {
            kept.push(line);
        }
    }
    if !dropped {
        return None;
    }
    while kept.last().is_some_and(|line| line.trim().is_empty()) {
        kept.pop();
    }
    Some(format!("{}\n", kept.join("\n")))
}

/// The house style as a Copilot instructions file: `applyTo: "**"` front matter, then the text.
#[must_use]
pub fn copilot_instructions_md(house_style: &str) -> String {
    format!("---\napplyTo: \"**\"\n---\n\n{house_style}")
}

#[must_use]
pub fn compose(house_style: &str, must_dos: Option<&str>) -> String {
    compose_for(house_style, must_dos, Role::Agent)
}

#[must_use]
pub fn compose_for(house_style: &str, must_dos: Option<&str>, role: Role) -> String {
    compose_for_cli(house_style, must_dos, role, TurnEnd::SentBack, None, Presence::default())
}

/// `workflow` is the repo's profile; `None` (no repo: a plain folder) leaves out "This repo's
/// workflow", so the text then names no method at all.
#[must_use]
pub fn compose_for_cli(
    house_style: &str,
    must_dos: Option<&str>,
    role: Role,
    turn_end: TurnEnd,
    workflow: Option<Workflow>,
    presence: Presence,
) -> String {
    let workflow = workflow.map(|workflow| format!("\n{}", workflow_section(workflow)));
    let one_task = match role {
        Role::Agent => String::new(),
        Role::Autonomous => format!("\n{AUTONOMOUS_GUIDANCE}"),
    };
    let away = if presence.away {
        format!("\n{AWAY_GUIDANCE}\n{}\n", wake_line(turn_end == TurnEnd::SentBack))
    } else {
        String::new()
    };
    let awake = if presence.kept_awake { format!("\n{KEPT_AWAKE_NOTE}") } else { String::new() };
    format!(
        "{}\n\n{INTRO}\n{}\n{ASKING}\n{JOBS}{}{}{one_task}{away}{awake}",
        house_style.trim_end(),
        progress_prompt::section(must_dos, turn_end),
        pr_section(turn_end),
        workflow.unwrap_or_default(),
    )
}

/// Rewrites the derived Copilot copy of `house_style` in `dir` and returns `dir`, the value for
/// `COPILOT_CUSTOM_INSTRUCTIONS_DIRS`. Safe to call on every launch.
pub fn sync_copilot_instructions(dir: &Path, house_style: &str) -> std::io::Result<PathBuf> {
    write_atomic(&dir.join(COPILOT_FILE_NAME), &copilot_instructions_md(house_style))?;
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, TidewatchPaths) {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        (home, paths)
    }

    #[test]
    fn default_text_asks_for_the_d13_contract() {
        for needle in ["markdown", "path:line", "`notes`"] {
            assert!(DEFAULT_HOUSE_STYLE.contains(needle), "missing {needle}");
        }
        for needle in ["**Done**", "**Needs you**", "**Next**", "End of every turn"] {
            assert!(!DEFAULT_HOUSE_STYLE.contains(needle), "still asks for {needle}");
        }
    }

    #[test]
    fn ensure_creates_the_file_with_the_default_text() {
        let (_home, paths) = paths();
        let file = ensure(&paths).unwrap();
        assert_eq!(file, paths.house_style_file());
        assert_eq!(std::fs::read_to_string(file).unwrap(), DEFAULT_HOUSE_STYLE);
    }

    #[test]
    fn ensure_keeps_an_edited_file() {
        let (_home, paths) = paths();
        ensure(&paths).unwrap();
        std::fs::write(paths.house_style_file(), "my own style\n").unwrap();
        ensure(&paths).unwrap();
        assert_eq!(std::fs::read_to_string(paths.house_style_file()).unwrap(), "my own style\n");
    }

    #[test]
    fn reset_puts_the_default_text_back_over_edits_and_creates_a_missing_file() {
        let (_home, paths) = paths();
        assert_eq!(reset(&paths).unwrap(), paths.house_style_file());
        assert_eq!(std::fs::read_to_string(paths.house_style_file()).unwrap(), DEFAULT_HOUSE_STYLE);
        std::fs::write(paths.house_style_file(), "my own style\n").unwrap();
        reset(&paths).unwrap();
        assert_eq!(std::fs::read_to_string(paths.house_style_file()).unwrap(), DEFAULT_HOUSE_STYLE);
    }

    #[test]
    fn ensure_keeps_an_emptied_file() {
        let (_home, paths) = paths();
        ensure(&paths).unwrap();
        std::fs::write(paths.house_style_file(), "").unwrap();
        ensure(&paths).unwrap();
        assert_eq!(std::fs::read_to_string(paths.house_style_file()).unwrap(), "");
    }

    #[test]
    fn ensure_drops_the_retired_end_block_and_tools_sections_and_keeps_the_rest() {
        let (_home, paths) = paths();
        let old = "# Style\n\n## Answers\n\n- Be brief.\n\n## End of every turn\n\nFinish with:\n\n**Done**\n- x\n\n## Tidewatch tools\n\n- Call `stage_done`.\n\n## Mine\n\n- Keep this.\n";
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.house_style_file(), old).unwrap();
        ensure(&paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.house_style_file()).unwrap(),
            "# Style\n\n## Answers\n\n- Be brief.\n\n## Mine\n\n- Keep this.\n"
        );
    }

    #[test]
    fn ensure_leaves_a_file_without_retired_sections_byte_for_byte() {
        let (_home, paths) = paths();
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.house_style_file(), "## Answers\n\n- Be brief.\n\n\n").unwrap();
        ensure(&paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.house_style_file()).unwrap(),
            "## Answers\n\n- Be brief.\n\n\n"
        );
    }

    #[test]
    fn ensure_swaps_each_retired_line_and_keeps_the_owners_other_lines() {
        for (old, new) in RETIRED_LINES {
            let (_home, paths) = paths();
            std::fs::create_dir_all(paths.config_dir()).unwrap();
            let edited = format!("{old} And sign it.");
            let file = paths.house_style_file();
            std::fs::write(&file, format!("## Answers\n\n{old}\r\n- Mine.\n{edited}\n")).unwrap();
            ensure(&paths).unwrap();
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                format!("## Answers\n\n{new}\r\n- Mine.\n{edited}\n")
            );
            assert!(DEFAULT_HOUSE_STYLE.contains(new) && !DEFAULT_HOUSE_STYLE.contains(old));
        }
    }

    #[test]
    fn the_launch_text_keeps_status_out_of_chat_and_asks_each_question_once() {
        let text = compose(DEFAULT_HOUSE_STYLE, None);
        assert!(text.contains("never write the same thing in both"), "{text}");
        assert!(text.contains("no Done, Needs you or Next sections in chat"), "{text}");
        assert!(text.contains("Ask each question once"), "{text}");
        assert!(text.contains("don't repeat it in chat or in `needs_you`"), "{text}");
        assert!(text.contains("Write a `you` step as what I should do, verb first"), "{text}");
    }

    #[test]
    fn ensure_recreates_a_deleted_file() {
        let (_home, paths) = paths();
        ensure(&paths).unwrap();
        std::fs::remove_file(paths.house_style_file()).unwrap();
        ensure(&paths).unwrap();
        assert_eq!(std::fs::read_to_string(paths.house_style_file()).unwrap(), DEFAULT_HOUSE_STYLE);
    }

    #[test]
    fn copilot_copy_has_apply_to_front_matter_and_holds_the_text_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let written = sync_copilot_instructions(dir.path(), "be brief\n").unwrap();
        assert_eq!(written, dir.path());
        let text = std::fs::read_to_string(dir.path().join("tidewatch.instructions.md")).unwrap();
        assert_eq!(text, "---\napplyTo: \"**\"\n---\n\nbe brief\n");
    }

    const METHOD_WORDS: [&str; 10] = [
        "rebase",
        "merge",
        "fixup",
        "autosquash",
        "--draft",
        "draft",
        "force-with-lease",
        "force-push",
        "squash",
        "conventional commits",
    ];

    const ROLES: [Role; 2] = [Role::Agent, Role::Autonomous];

    fn words(text: &str) -> usize {
        text.split_whitespace().count()
    }

    #[test]
    fn compose_appends_the_launch_text_after_whatever_the_user_wrote() {
        let checklist = Some("- [ ] only this\n");
        for mine in ["be brief\n", "be brief", "be brief\n\n\n", ""] {
            let text = compose(mine, checklist);
            assert!(text.starts_with(mine.trim_end()), "{mine:?}");
            assert!(text.contains("# Working in Tidewatch\n"), "{mine:?}");
            assert!(text.contains("## Report\n"), "{mine:?}");
            assert!(text.contains("Must-do steps from the user or this repo"), "{mine:?}");
            assert!(text.contains("- [ ] only this\n"), "{mine:?}");
            assert!(text.ends_with('\n'));
        }
        assert!(compose(DEFAULT_HOUSE_STYLE, checklist).contains("`get_progress` first"));
    }

    #[test]
    fn the_launch_text_reaches_agents_whatever_the_users_file_says() {
        let old_style =
            "# Tidewatch house style\n\nOld rules, written before the job lines existed.\n";
        let checklist = Some("- [ ] only this\n");
        for mine in [old_style, "", DEFAULT_HOUSE_STYLE] {
            let text = compose(mine, checklist);
            assert_eq!(text.matches("report_job").count(), 1, "{mine:?}");
            assert_eq!(text.matches(crate::preview_mcp::SHOW_TOOL).count(), 1, "{mine:?}");
            assert!(text.contains("`$TIDEWATCH_PROGRESS`"));
            let launch = text.find("# Working in Tidewatch").unwrap();
            assert!(text.starts_with(mine.trim_end()));
            assert!(launch >= mine.trim_end().len());
            let order = ["## Report", "## Asking the user", "## Long jobs"].map(|h| text.find(h));
            assert!(order.iter().all(Option::is_some), "{order:?}");
            assert!(launch < order[0].unwrap() && order.is_sorted(), "{order:?}");
        }
    }

    #[test]
    fn away_adds_the_decide_yourself_block_and_not_away_leaves_it_out() {
        for role in ROLES {
            let with = |presence| {
                compose_for_cli("be brief", None, role, TurnEnd::SentBack, None, presence)
            };
            let here = with(Presence::default());
            let away = with(Presence { away: true, kept_awake: false });
            assert!(!here.contains("## I'm away"), "{role:?}");
            assert!(away.contains(AWAY_GUIDANCE), "{role:?}");
            assert!(away.contains("don't call the question tool"), "{role:?}");
            assert!(away.contains("under decisions in your progress report"), "{role:?}");
            assert!(!away.contains(KEPT_AWAKE_NOTE), "{role:?}");
        }
    }

    #[test]
    fn only_a_claude_agent_is_told_the_tools_to_wake_itself_with() {
        let away = Presence { away: true, kept_awake: false };
        let with = |turn_end| compose_for_cli("be brief", None, Role::Agent, turn_end, None, away);
        let claude = with(TurnEnd::SentBack);
        for tool in ["CronCreate", "Monitor", "recurring false"] {
            assert_eq!(WAKE_YOURSELF.matches(tool).count(), 1, "{tool}");
        }
        assert!(claude.contains(WAKE_YOURSELF) && !claude.contains(WAIT_IN_REPORT));
        let other = with(TurnEnd::Unchecked);
        for tool in ["CronCreate", "Monitor", "wake yourself up"] {
            assert!(!other.contains(tool), "{tool}");
        }
        assert!(other.contains(WAIT_IN_REPORT) && other.contains("waiting_on"));
    }

    #[test]
    fn the_cli_that_wakes_itself_is_the_one_whose_turn_end_is_sent_back() {
        use crate::agents::AgentTable;
        let table = AgentTable::builtin();
        for id in ["claude", "codex", "gemini", "copilot"] {
            let agent = table.get(id).unwrap();
            let sent_back = TurnEnd::of(agent.wiring) == TurnEnd::SentBack;
            assert_eq!(crate::support::of(id).wakes_itself.yes(), sent_back, "{id}");
        }
    }

    #[test]
    fn a_kept_awake_mac_is_said_to_stay_awake_with_the_lid_closed_only_while_it_is() {
        let with = |presence| {
            compose_for_cli("be brief", None, Role::Agent, TurnEnd::SentBack, None, presence)
        };
        let awake = with(Presence { away: false, kept_awake: true });
        assert!(awake.contains("Never ask the user to keep the lid open."));
        assert!(!awake.contains("## I'm away"));
        assert!(!with(Presence::default()).contains("lid"));
    }

    #[test]
    fn the_away_text_never_names_an_option_and_has_no_dashes() {
        for text in [AWAY_GUIDANCE, WAKE_YOURSELF, WAIT_IN_REPORT, KEPT_AWAKE_NOTE] {
            assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'), "{text}");
        }
        assert!(!AWAY_GUIDANCE.to_lowercase().contains("recommend"));
    }

    #[test]
    fn the_launch_text_of_a_claude_agent_tab_stays_within_465_words() {
        let text = compose_for_cli(
            DEFAULT_HOUSE_STYLE,
            None,
            Role::Agent,
            TurnEnd::SentBack,
            Some(Workflow::default()),
            Presence::default(),
        );
        assert!(words(&text) <= 465, "{} words:\n{text}", words(&text));
    }

    #[test]
    fn no_built_in_text_names_a_method_unless_the_profile_filled_it() {
        for role in ROLES {
            for turn_end in [TurnEnd::SentBack, TurnEnd::Unchecked] {
                let text = compose_for_cli(
                    DEFAULT_HOUSE_STYLE,
                    None,
                    role,
                    turn_end,
                    None,
                    Presence::default(),
                )
                .to_lowercase();
                for word in METHOD_WORDS {
                    assert!(!text.contains(word), "{role:?} names {word:?}");
                }
            }
        }
    }

    #[test]
    fn the_profile_fills_this_repos_workflow_and_nothing_else_names_a_method() {
        let rebase = Workflow::default();
        let merge = Workflow {
            catch_up: crate::workflow_profile::CatchUp::Merge,
            fixes: crate::workflow_profile::Fixes::NewCommits,
            pull_requests: crate::workflow_profile::PullRequests::Ready,
            ..Workflow::default()
        };
        for role in ROLES {
            let with = |workflow| {
                compose_for_cli(
                    DEFAULT_HOUSE_STYLE,
                    None,
                    role,
                    TurnEnd::SentBack,
                    Some(workflow),
                    Presence::default(),
                )
            };
            let rebased = with(rebase);
            assert_eq!(rebased.matches("## This repo's workflow").count(), 1, "{role:?}");
            for line in rebase.launch_lines() {
                assert!(rebased.contains(&format!("- {line}\n")), "{role:?} {line}");
            }
            let merged = with(merge).to_lowercase();
            assert!(merged.contains("merging the default branch"), "{role:?}");
            for word in ["rebase", "fixup", "autosquash", "draft", "force-with-lease"] {
                assert!(
                    !merged.replace("no `--draft`", "").contains(word),
                    "{role:?} still names {word:?}"
                );
            }
            let before = rebased.split("## This repo's workflow").next().unwrap().to_lowercase();
            for word in METHOD_WORDS {
                assert!(!before.contains(word), "{role:?} names {word:?} before the profile");
            }
        }
    }

    #[test]
    fn every_role_picks_its_face_and_a_reply_has_no_set_place() {
        for role in ROLES {
            let text = compose_for("be brief", Some("- [ ] only this\n"), role);
            assert!(!text.contains("one message at the end of the turn"), "{role:?}");
            assert!(!text.contains("Never put the answer before tool calls"), "{role:?}");
            let told = text.contains("Give the first report a `name` and an `icon` for your tab.");
            assert!(told, "{role:?}");
            assert_eq!(text.matches("`icon`").count(), 1, "{role:?}: it is asked for once");
            assert_eq!(crate::dead_tools::scan(&text), [], "{role:?}");
        }
    }

    #[test]
    fn an_agent_is_told_to_watch_its_pull_request_and_how_depends_on_the_cli() {
        for role in ROLES {
            for (turn_end, monitors) in [(TurnEnd::SentBack, true), (TurnEnd::Unchecked, false)] {
                let text = compose_for_cli(
                    "be brief",
                    None,
                    role,
                    turn_end,
                    Some(Workflow::default()),
                    Presence::default(),
                );
                assert!(text.contains("## Your pull request"), "{role:?}");
                for needle in [
                    "it's yours to watch",
                    "fix failed checks, answer every review thread",
                    PR_FEED,
                ] {
                    assert!(text.contains(needle), "{role:?} {turn_end:?}: {needle}");
                }
                assert_eq!(text.contains(PR_WATCH_CLAUDE), monitors, "{role:?} {turn_end:?}");
                assert_eq!(text.contains(PR_WATCH_OTHER), !monitors, "{role:?} {turn_end:?}");
                let at = text.find("## Your pull request").unwrap();
                assert!(text.find("## Long jobs").unwrap() < at);
                assert!(at < text.find("## This repo's workflow").unwrap());
            }
        }
    }

    #[test]
    fn every_role_can_recover_when_the_reporting_tools_are_missing() {
        for role in ROLES {
            let text = compose_for("be brief", None, role);
            assert!(
                text.contains("`mcp__tidewatch__update_progress` with tool search once"),
                "{role:?}"
            );
            assert!(text.contains("Tidewatch reporting is down"), "{role:?}");
        }
    }

    #[test]
    fn only_yolo_agents_are_told_to_keep_working_on_what_the_answer_does_not_block() {
        let checklist = Some("- [ ] only this\n");
        let cases = [
            (Level::Plan, Role::Agent),
            (Level::Ask, Role::Agent),
            (Level::Edits, Role::Agent),
            (Level::Auto, Role::Agent),
            (Level::Yolo, Role::Autonomous),
        ];
        for (level, role) in cases {
            assert_eq!(Role::of(level), role, "{level:?}");
            let text = compose_for("be brief", checklist, role);
            let told = text.contains("architecture choices");
            assert_eq!(told, role != Role::Agent, "{role:?}");
            assert_eq!(text.contains("## You run without supervision"), role == Role::Autonomous);
        }
    }

    #[test]
    fn the_autonomous_block_is_short_and_settles_the_fight_with_stop_when_confused() {
        assert!(AUTONOMOUS_GUIDANCE.lines().count() <= 5, "{AUTONOMOUS_GUIDANCE}");
        for needle in [
            "Don't ask to commit, push, open or update a pull request, or fix CI.",
            "question tool",
            "Decide product and architecture choices yourself",
            "under `decisions` in your progress report",
            "loses data, spends money or cannot be undone outside this repo",
            "or when this repo's rules tell you to stop",
            "keep working on whatever does not depend on the answer",
        ] {
            assert!(AUTONOMOUS_GUIDANCE.contains(needle), "missing {needle}");
        }
        assert!(!AUTONOMOUS_GUIDANCE.contains("Decide and proceed on everything"));
        let text = compose_for("be brief", Some("- [ ] only this\n"), Role::Autonomous);
        let launch = text.find("# Working in Tidewatch").unwrap();
        let block = text.find("## You run without supervision").unwrap();
        assert!(launch < block);
    }

    #[test]
    fn the_job_lines_keep_report_job_for_turn_by_turn_work_and_name_the_progress_file() {
        let text = compose("be brief", None);
        assert!(text.contains("Call `report_job` only for work you drive turn by turn."));
        assert!(text.contains("JSON lines to `$TIDEWATCH_PROGRESS`"));
        assert!(text.contains("`{\"name\",\"done\",\"total\",\"unit\"}`"));
        assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
    }

    #[test]
    fn questions_go_through_the_question_tool_and_never_plain_chat() {
        let text = compose("be brief", None);
        assert!(text.contains("with your question tool (`ask_user` if you have none)"));
        assert!(text.contains("don't repeat it in chat"));
    }

    #[test]
    fn an_answer_in_the_owners_own_words_tells_the_agent_to_stop_asking_until_options_are_wanted() {
        let text = compose("be brief", None);
        assert_eq!(text.matches("Let's chat about this").count(), 0, "the button sends no phrase");
        assert!(text.contains("When the user answers in their own words, reply in plain text"));
        assert!(text.contains("don't ask with buttons again until they want options"));
    }

    #[test]
    fn the_editable_default_does_not_carry_the_launch_text() {
        for needle in [
            "report_job",
            "TIDEWATCH_PROGRESS",
            "`icon`",
            "update_progress",
            "get_progress",
            "ask_user",
            "AskUserQuestion",
        ] {
            assert!(!DEFAULT_HOUSE_STYLE.contains(needle), "{needle}");
        }
    }
}
