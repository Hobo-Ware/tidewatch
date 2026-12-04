# Tidewatch UI inventory (before the redesign)

Source: worktree `goal-analyze-tidewatch-propose`, HEAD a5f4c11 (release 0.3.5), 2026-12-04. Read-only analysis.
Module facts come from `docs/layout.md`, `docs/dev-switches.md`, `docs/shortcuts.md`, the Rust sources and `README.md`.
Paths are relative to the worktree root. `crates/tidewatch/src` is abbreviated `app:` and `crates/tidewatch-core/src` is `core:`.
All dev switches are env vars and need a background run (`TIDEWATCH_BACKGROUND=1` or `TIDEWATCH_SCREENSHOT=<png>`), a short throwaway `TIDEWATCH_HOME` and, for screenshots, `TIDEWATCH_SCREENSHOT_WAIT=<s>` (profiles load in the background, 4-7 s).

Agent status vocabulary used by every screen (`core:status.rs:64`): `AgentStatus` = SettingUp, Working, NeedsYou(Reason: Permission, Question, Input, Attention, Quiet), Done, Failed(msg), Stopped, Shell. `NeedsYou(Quiet)` is shown as idle/Done (a quiet terminal never counts as needs-you). The panel tone set (`core:panel_view.rs:11`): Setup, Working, Needs, Waiting, Blocked, Done, Failed, Stopped, Shell. Colors come from `app:brand.rs` (TEAL accent, WORKING, NEEDS, DONE, FAILED, RED, ORANGE).

---

## 1. Screens, views, panels, cards, popovers, dialogs, pills, toasts, banners

### 1.1 Window chrome and tab strip (`app:app/strip.rs`, 48 px)

Left to right:

| Element | What it shows / states | File | Dev switch |
| --- | --- | --- | --- |
| Native or drawn window frame | `Chrome`: Native (macOS), Drawn (Linux: strip is the title bar, min/max/close at right, 5 px resize edges), Borderless (quake drop-down) | `app:window_chrome.rs` | `TIDEWATCH_DEV_WINDOW=<w>x<h>` |
| Overview button (leftmost ghost 36 px) | Teal outline while Overview shows; orange badge = number of tabs needing you | `app:app/strip.rs`, `app:overview_view.rs` | `TIDEWATCH_DEV_OVERVIEW=1` |
| Repo chip (repo picker, name + chevron) | Menu 380 px: `REPOS` label, one row per repo (letter square in repo color, name, amber dot if an agent there needs you, tab count, teal check on the current), divider, `Open repo...` (chord), `Add service...`, `Close <repo>` + `closes N tabs` (disabled with one repo) | `app:app/strip/repo_chip.rs`, `app:app/repos.rs` | `TIDEWATCH_DEV_REPO_MENU=1` |
| `/` separator, then Parked pill | Up to three stacked faces, `Parked N`, chevron; hidden when nothing parked; a `Drop to park` target floats while a tab is dragged. Popover 400 px: `PARKED · N`, 48 px rows (face, name, status dot teal/blue/faint, reason line); click row brings the tab back | `app:app/strip/pill.rs` | `TIDEWATCH_FAKE_PARKED=1\|visible`, `TIDEWATCH_DEV_PARKED_POPOVER=1` |
| `main` entry (36 px round) | Terminal prompt glyph + `main`; teal when selected; teal dot while its shell runs a command; tooltip `main · <repo> · <branch> · Cmd+1`; no needs-you, no menu, never closed/parked/dragged | `app:app/strip/main_icon.rs` | default |
| Leftovers chip | Appears when abandoned worktrees exist (see 1.17) | `app:leftover_view.rs` | `TIDEWATCH_DEV_LEFTOVERS=open\|clean` |
| Agent tabs (min 140 px, overflow auto-parks) | Round outline 18 px corners, face (avatar or CLI badge or letter tile) + title + status dot; states: working, needs you (amber), done, failed, stopped (grey dot), setting up, draft (italic title), shell (number), Meeseeks (orange outline when struggling), poofed Meeseeks (face dimmed, no dot). Tooltip carries ledger, leading job, tokens/cost, running sub-agent count, Cmd+N chord. No ring, percent or bar on the tab itself. Right-click: Park, Never park this tab, Redraw avatar, Use letter. Drag to reorder or onto Parked. | `app:app/strip.rs`, `app:tab_title.rs`, `app:agent_avatar.rs` | `TIDEWATCH_FAKE_AVATARS=1`, `TIDEWATCH_FAKE_TAB_NAMES`, `TIDEWATCH_FAKE_MEESEEKS=named` |
| New tab button (36 px ghost) | Opens a draft tab (1.5) | `app:new_tab*.rs` | `TIDEWATCH_DEV_DIALOG=...` |
| Amphetamine button / pill | See section 2 | `app:amphetamine_view.rs` | `TIDEWATCH_FAKE_AMPHETAMINE=...` |
| Services pill | Only when the repo on show has a service: up to five 8 px dots (green running, teal starting, orange crashed, grey stopped) + `N services`; outline teal when all run, orange when one crashed. List popover 400 px (see 1.14) | `app:services_view.rs` | `TIDEWATCH_FAKE_SERVICES=1`, `TIDEWATCH_DEV_SERVICES_POPOVER=1` |
| Update chip | `<version> available` + Update (or View when notify-only); `Installing <version>`; `<version> ready` + Restart; orange `Update failed`; `Update stuck · Fix` (opens Fix dialog); confirm state | `app:update_chip.rs`, `app:fix_dialog.rs`, `app:updates.rs` | `TIDEWATCH_FAKE_UPDATE=<ver>`, `TIDEWATCH_FAKE_UPDATE_STATE=failed\|stuck\|confirm` (never click it in a cask install) |
| Settings button (gear, 36 px ghost) | Opens Settings (1.11) | `app:settings_view.rs` | `TIDEWATCH_DEV_SETTINGS=...` |
| Menu-bar item (macOS) | Show / Hide, Overview, Settings, Quit | `app:tray.rs` | not live-testable (takes focus) |
| Quake drop-down mode | Borderless window on a global hotkey, height setting, hide on blur | `app:quake.rs`, `app:hotkey.rs` | never live-test from an agent run |

Tab context popovers: Change this tab (1.6), avatar menu (right-click on a picture).

### 1.2 Main tab (pinned shell of each repo)

- Terminal grid (stdusk `TerminalView`), splits up to 16 panes (Cmd+D / Cmd+Shift+D, Cmd+Alt+arrows, Cmd+W closes the pane); focused pane teal outline. `app:app/terminal.rs`, `app:app/terminal_split.rs`.
- History card on the right (side layout, default) or below; Focus mode (Cmd+.) hides History and Diff. Layout: `app:layout.rs`, `app:app/central.rs`.
- Notices inside the terminal area: exit notice and resume note as small pill cards (`app:app/terminal.rs`), multiline paste confirmation (stdusk modal).
- States: empty repo, shell running a command (teal dot on main entry), shell exited (pane closes).
- A folder tab (agent tab without worktree, or the Other group of a non-git folder): History card replaced by `app:folder_view.rs`: repo picker chip (every repo found under the folder, picked one teal), `No git repo in this folder`, files changed in the last hour with age, `Nothing changed in the last hour`.

### 1.3 Agent tab: status line, banners and docked cards (`app:agent_status_line.rs`, CHROME_H tall)

- Status line: `Ready` or status, profile, CLI, level, `Reader | Terminal` segmented control; the who-runs-this chip opens Change this tab. Remote pill (`app:remote_pill.rs`: name, Copy link / Copy name, Turn off; `TIDEWATCH_DEV_REMOTE_POPOVER=1`).
- PR strip (`app:pr_strip.rs`): `#N`, title, pills (checks, review, conflicts, comments; outlined Merged / Closed for an ended PR, shown 1 h after merge/close), mode chip with popover (Ask me / Auto / Off, `AUTO MAY` + three ticks), Open on GitHub. Hover tip `Live from GitHub` / `Checking every 2 min`. `TIDEWATCH_DEV_PR_POPOVER=1`.
- Comment guard strip (`app:comment_strip.rs`): amber outline chip `Comment guard · 3`, newest flagged path, `Turn off for this tab`, popover (460 px). `TIDEWATCH_FAKE_COMMENTS=1`, `TIDEWATCH_DEV_COMMENT_POPOVER=1`.
- Workflow card under the tab strip (`app:workflow_view.rs`): what was found, Accept / Change / Not now. `TIDEWATCH_DEV_WORKFLOW_CARD=1`.
- Delivery card above the panes (`app:delivery_view.rs`, `app:delivery_card.rs`, 40 px band): Hidden, Probing, Ready (`N commits ready` + `Ask <Profile> to open a PR`), Asked (`Asked <Profile> to open the pull request`, no button; waits Queued, Typed, Working, Idle), Missing (`No pull request yet` + `Ask again`). `TIDEWATCH_DEV_DELIVER=ask\|asked\|missing`.
- Done check card (`app:done_check_view.rs`, `app:last_turn_view.rs`): lines per kind (Committed, Pushed, Pull request, Tests, Fix test, Verified, Scope, Not verified) with status Pass / Fail / Unknown / Skipped / Waiting / Noted; outcome Done / Blocked / NotVerified / Waiting; buttons `Ask agent to fix`, `Check again`, `Checking…`, `Checked 23:01`, blue `Waiting until <date>: <item>`. `TIDEWATCH_FAKE_DONE_CHECK=done|blocked|unverified|waiting|rechecked|rechecking|checking|proof|tests-failed`.
- Due today card above the reply box (`app:due_view.rs`): teal pill, title, up to five steps then `+N more steps`, `Ask <Profile> to start` (disabled with reason while busy), Snooze.
- Stopped bar (`app:stopped_view.rs`): `Agent is not running` + Resume (types the resume line into the shell). Reply-box reasons (`app:reply_reason.rs`): `Agent is not running`, `The agent failed`, `The agent is starting up`, `No agent is running here`.
- Ready empty state (`app:agent_ready.rs`): `<Profile> is ready`, first-message composer `What should <Profile> do?`.
- Slow-call line and `Switching <tab> when its turn ends` line with Cancel, in the status bar. `TIDEWATCH_DEV_SLOW_CALL=<s>[x<n>]`.

### 1.4 Agent tab: Reader (chat view, default) (`app:reader*.rs`, `app:reader_view.rs`)

- Timeline rows (`app:reader_turns.rs`, `app:reader_rows.rs`, `app:reader_chat_view.rs`): owner bubble at the right (face, `You · 16:02`, markdown, queued bubble dimmed, toolbar Edit and send / Copy / Send again), agent turn groups with chips per tool kind (command, edit, read, search, agent, other, with failed counts, start/end time), agent markdown (`app:md_view.rs`, code blocks with Copy `app:code_block.rs`), Tidewatch-sent messages drawn as the owner's bubble with a Tidewatch badge and a Reason caption (`app:tidewatch_view.rs`), notice cards, sent-review cards (`app:review_row_view.rs`: `Review · N notes`, `K of N answered`), question summary cards, slash-command and local-command output, `Quiet` runs of reminders folded into one line (`app:quiet_notes.rs`), end-of-turn Done / Next / Needs you block.
- Jump-to-latest pill when scrolled up (`app:reader_scroll.rs`, `TIDEWATCH_DEV_READER_SCROLL=<px>@<s>`).
- Permission strip / card (`app:question_view.rs`, `app:reader_keys.rs`): tool permission with Allow once / Deny. `TIDEWATCH_DEV_ANSWER=allow|deny`.
- Sub-agents card above the reply box (`app:subagents_view.rs`): `4 agents running` header, `1 finished · Hide/Show`, 24 px rows (teal dot running, green finished, model·effort tag, `4m 13s · 281k`); click a row opens that sub-agent's chat in place of the Reader (`app:subagent_chat_view.rs`, `‹ Chat` header, Esc back). `TIDEWATCH_FAKE_SUBAGENTS=1|folded`, `TIDEWATCH_DEV_SUBAGENT_OPEN=<i>`.
- Your review card above the reply box (`app:review_view.rs`): `N notes · M files`, Discard (two clicks), notes by file.
- Held messages card (`app:held_view.rs`): why they wait, row per message with Edit, Delete, Send now, up/down. `TIDEWATCH_DEV_HELD=a|b`, `_QUEUED`, `_HELD_EDIT=1`, `_NOT_SEEN`.
- Reply box = shared composer (`app:composer.rs`): live markdown, picture/file/folder chips (tokens), `@` file list (`app:at_files_view.rs`), `:` emoji list (`app:emoji_view.rs`), `/` slash list (`app:slash_view.rs`), link chips (`app:link_chip.rs`), prompt ghost (Claude's suggested next prompt, `app:prompt_ghost.rs`), Up/Down recall, file-drop highlight (`TIDEWATCH_DEV_HOVER_FILES=1`), shut state with reason.
- Links card lives in the Progress panel (1.9).
- Subviews: Reader vs raw terminal toggle, see 1.5b.

### 1.5 Question card states (`app:question_view.rs`, `app:question_card.rs`, `app:question_compact.rs`, `app:question_bulk.rs`, `app:choice.rs`)

- Folded (default when a new question arrives): one 44 px line, orange dot, `<agent> asks:` + question, `3 options`, `Answer`; takes no keys.
- Open: decision sentence, question, radio rows (single) or checkbox tiles (multi) with muted tradeoff, Recommended pill, `Something else` dashed row that grows into a composer; Next, Back, Send answers, Skip, `Go with your picks` (G) when a waiting question has a pick, `Fold` chevron; keys 1-9, Space, Up/Down, Enter, Cmd+Enter.
- Answer routes (`app:choice.rs`): ClaudeMenu (keys typed into Claude's menu), HeldCall (held `ask_user` MCP call), Chat (`Let's chat about this first...` message).
- Summary card after answering; Overview inbox inline answer buttons (options, `More`, `Chat`); Progress panel `Waiting on you` amber text line (no buttons).
- Switches: `TIDEWATCH_DEV_ASK=1`, `TIDEWATCH_DEV_QUESTION=open,pick2,next,all,type:text,send,skip,fold`, `TIDEWATCH_DEV_PICK=<digit>[@s]`.

### 1.5b Raw terminal (agent tab)

The agent's own pty via stdusk `TerminalView`, flipped with Cmd+Shift+T; a Stopped bar at the bottom when the agent is not running; Claude's own menus, folder-trust prompt and `/login` style dialogs show here. Used automatically when no transcript exists (non-persisted sessions; copilot/other CLIs without transcript). `TIDEWATCH_DEV_READER=raw`, `TIDEWATCH_DEV_READER_KEY=<s>`, `TIDEWATCH_DEV_KEYS='\e[B\r'`, `TIDEWATCH_DEV_PASTE`.

### 1.6 New-tab form (draft tab) (`app:new_tab*.rs`)

Left column of a draft tab; nothing exists until Start. Header segmented control `Agent | Meeseeks | Shell | Resume` (keys A, M, S, R; Shell is a request at once).
- Agent: lane of profiles grouped by CLI (filter, 1-9, uninstalled CLIs dimmed) + pane: permission level (Left/Right; YOLO gating), Remote control row (switch, disabled with reason), worktree name (follows a slug of the message until typed over; problem text and suggestion button), start branch dropdown, first-message composer (chips, slash, emoji), hint, footer (key hints, Start + key cap). Messages: `New tab · nothing starts until you press Start` in the status bar.
- Meeseeks: lane lists the four CLIs (`Builder · opus · medium`), one muted line `Meeseeks always run in YOLO, in their own worktree.`, task box one task per line, Done means rows (Tests pass off with reason when the repo has no test command, Work committed, Open a PR), `Summon N` button; refused with a toast while save mode is on.
- Shell: opens a shell tab immediately.
- Resume: list of the repo's closed sessions (`app:closed_view.rs`: avatar/CLI badge, label, `closed 2h ago`, goal line or branch, busy mark, Resume button; Up/Down/Enter). Empty: one line saying nothing closed.
- Problem/empty states: no repo (Meeseeks and Resume hidden), name taken (next free variant), CLI missing (Set up CLI link), form too short (body scrolls, footer stays).
- Switches: `TIDEWATCH_DEV_DIALOG=choose|agent|resume|meeseeks|<profile id>|1`, `TIDEWATCH_DEV_FORM_MESSAGE=<text>`, `TIDEWATCH_DEV_START=1`, `TIDEWATCH_DEV_AGENT=<profile>`, `TIDEWATCH_DEV_TASK`, `TIDEWATCH_DEV_LEVEL`, `TIDEWATCH_FAKE_CLOSED=1`.
- Change this tab popover (`app:change_tab_view.rs`, 460 px, under the strip): Kind segmented (agent/shell), profile rows, Level segmented, sunken sentence ("what happens": stays, follows a folder, new branch with uncommitted files left behind), footer Esc / `Stop turn and switch now` / Change / `Set up <CLI>`. Detects agents running in shell tabs (`app:shell_agents.rs`). `TIDEWATCH_DEV_CHANGE_TAB=agent|shell|elsewhere|elsewhere:change|home|home:change`, `TIDEWATCH_FAKE_SHELL_AGENT=1|working`.

### 1.7 Meeseeks states (`app:meeseeks_view.rs`, `app:meeseeks_model.rs`, `app:meeseeks_summary_view.rs`)

- Phases (`core:meeseeks.rs:95`): Working, Checking(Change | Tests | Proof | HandOff), Poofing; stage marks Done, Active, Pending, Skipped.
- Progress panel stage card: task title, elapsed, four 6 px bars (teal done, blue active, grey pending, dim skipped), sunken status box naming the running check.
- Struggling (`Struggle`: FailedChecks, Turns, Time): orange tab outline + orange card with `Take over` and `Give up`.
- Read-only Meeseeks (a few minutes in) and promoted Meeseeks (take over).
- Poofed: summary tab replacing terminal and panels (`app:meeseeks_summary_view.rs`): face + `Poofed` + time, Close (Cmd+W), prompt card, answer hero card, checks card (`n of m`), PR link, branch, ledger, What was done, Decisions / Verified / Not verified. Overview `Poofed today` section.
- Switches: `TIDEWATCH_FAKE_MEESEEKS=named|on|struggling|poofed|readonly|promoted`, `TIDEWATCH_FAKE_POOFED_PR`, `TIDEWATCH_FAKE_POOFED_READONLY`, `TIDEWATCH_DEV_PROGRESS=<ledger file>`.

### 1.8 History card (right side or below) (`app:history_pane.rs`, 48 px header)

Header: branch in mono, `N ahead of <base>` / `N behind` pills, segmented `Progress | Changes | History` (Progress only on a tab with a ledger; Changes has a count pill; orange dot on Progress while it has something unseen).
- History: search row (`app:search_bar.rs`: field, count, Enter/Shift+Enter, `This branch / Whole repo`) over kelp-ui graph (inline ref chips, teal lanes, note speech bubble + count per commit and on `Uncommitted changes`). A commit click opens its files in a tree under its row; a file click opens the diff in the terminal's place. Switches: `TIDEWATCH_DEV_PANEL=progress|changes|history`, `_SCOPE=whole`, `_SEARCH`, `_PICK`, `_OPEN`, `_PRESS`.
- Changes (`app:changes_view.rs`): group headers with count pills, 30 px file rows with letter (M orange, A green, D red, R teal, ? blue), footer `N files changed since the last commit` + totals, `Nothing else changed since the last commit.`
- Below layout: Diff pane (`app:diff_pane.rs`): header (title, id, author, counts, Unified/Split, change arrows, note buttons), file list, notes caption, notes strip, kelp-ui diff.
- File view (side layout, `app:file_view.rs`): in the terminal's place, header `‹ Terminal`, path, +a -d, `in <sha>`, Send review (N), `Review: N notes` chip, PR chip, Pull PR comments, `N of M` arrows, Unified/Split; notes strip; note composer (`TIDEWATCH_DEV_COMPOSER`), `Hover a line and press + to leave a note` hint in status bar.
- Review notes (`app:review.rs`, `app:notes_strip.rs`, `app:note_actions.rs`, `app:post_confirm.rs`): draft notes by file, Send review / Send one, Post to PR confirm dialog (PR number, place, exact text; Enter posts, Esc cancels), pulled PR comments marked with reviewer. Switches `TIDEWATCH_DEV_NOTE`, `_NOTES`, `_NOTE_SPAN`, `_SEND=one|all`, `_AUTO=1`, `_PR=pull|ask|post`.

### 1.9 Progress panel (History card, Progress side) (`app:progress_view.rs`, `app:progress_blocks.rs`, `app:panel_blocks.rs`, `app:job_view.rs`)

Top to bottom (the "board"): title/goal; `Step 2 of 4 · Build` with stage name teal; state line (tone: working, needs you, waiting, blocked, done, failed); `Waiting on you` amber card (open question text only, "Answer in the question card"); Now block (state word, note, `3 of 9 steps · updated 6m ago · 3 answers since`, lead job bar); Waiting for; job cards (1.9b); one row of stage bars; steps in lanes (`Doing now`, `Needs you`, `Up next`, `Done`, `Parked`; Done and Parked fold behind `Show`; folded Done = tick blocks + `Last: <step> · <day>`); each step has an evidence line (`checked` / `claimed`), blocked reason in amber, day tag at right (clipped 28 chars), small stage tag; Coming up; Decisions; Not verified; Verified (folded `Show N verified`); done check (1.3); Links card (`app:link_view.rs`: type chips and state chips with counts, search box when 4+ links, rows with kind tag, title, meta, pills, copy button, `Show all N`); Meeseeks card first on a Meeseeks tab.
- Staleness notes (`core:panel_view.rs` `Why`): NeedsYouNoQuestion, WorkingButTurnEnded, WaitingOnNothing, DoneButTurnRunning, QuestionAnswered, OlderThanTurn; ages (`now`, `2m ago`, `no word since 14:35`, `3 things happened since`).
- States: no ledger (History shown instead), fresh, outdated, quiet, since-N-events; unseen orange dot.
- Switches: `TIDEWATCH_FAKE_PANEL=fresh|outdated|quiet|since`, `TIDEWATCH_FAKE_ONTIME=<pct>`, `TIDEWATCH_FAKE_LINKS`, `TIDEWATCH_DEV_LINKS=<type>,<state>,<search>,all`, `TIDEWATCH_DEV_PROGRESS=<file>`, `TIDEWATCH_DEV_NOT_SEEN`, `TIDEWATCH_FAKE_JOBS=1|done|idle`.

### 1.9b Job cards (Progress panel top; also tab tooltip, Overview card line)

Card for a job with a total (name, mono percent, 6 px bar, counts line, rate / time left / elapsed line); segments card (small whole total e.g. checks 3 of 5); time bar (only `eta_s`); quiet line (neither: name + elapsed); orange `stuck at 97% for 6m` row with `Ask agent`; muted `name · no report for 6h 30m` when the agent is not working; finished lines (green check, name, result, duration), ended jobs (muted dash, `ended, no final report` / `no report since 14:02`); `overdue by 2m` for a timed job. See section 5.

### 1.10 Overview (Cmd+0) (`app:overview_view.rs` + helpers)

- Header: `Overview`, summary line (`12 agents · 3 need you · 5 working · 4 idle`), repo filter chips `All N` + one per repo (session only).
- Needs you inbox (only when entries): 60 pt rows by Kind (Failure, DoThis, Decision), ask text, faces, `waiting 12m`, answer buttons or Open/Review/Answer; same ask from several agents merges; `oldest waits 2h 10m · holds up 2 agents`. (`app:overview_inbox*.rs`)
- Agents panel: groups Needs you, Working (6 before `Show all`), Waiting (soonest first), Idle; full-width row: face, name, meta line (`needs_line`, `idle_line`: `Idle 3h · Next: today, <item>`, `nothing scheduled`), up to four step lines, progress with segmented bar, `1.2M tokens`, time of last word. Density switches to compact when it does not fit. (`app:overview_agents*.rs`, `app:overview.rs`)
- Finished today (`HH:MM`, step, agent, `N more`).
- Right rail (340 pt from 1300 pt wide, 290 below; under 1000 pt it moves under the column): Coming up (days `TODAY · MON 26`, `NO DATE`, `6 d late`, `about` tag, month headers), `Waiting on events · N` (folded), `Parked · N` (folded), `Poofed today` (last three, `Show all N`), Running elsewhere card (1.15).
- Empty: sleeping mascot when no agent runs and no ask waits.
- Switches: `TIDEWATCH_DEV_OVERVIEW=1`, `TIDEWATCH_FAKE_OVERVIEW=<n>|triage`, `TIDEWATCH_FAKE_OVERVIEW_REPO=<name>`, `TIDEWATCH_FAKE_TOKENS=1`, `TIDEWATCH_DEV_OPEN_SCHEDULED`.

### 1.11 Settings (Cmd+, / gear; Esc closes) (`app:settings_view.rs`, `app:settings.rs:16`)

248 px sidebar with six pages (code; `docs/layout.md` still says seven): General, Agents and profiles, Folder trust, Shortcuts, House style, Worktree setup. 48 px page header, 820 px centered column.
- General cards, in order (`app:general_view.rs`): Startup (restore, resume agents Resume / Type only / Off, Open at login), Window (quake, menu-bar, hotkey recorder, height slider, Panels Side/Below, Appearance System/Dark/Light), Git (background fetch + interval 1-30 min or off), Terminal (font picker), New tabs (default agent, permission, Remote control, start from `origin/<default>` or current branch, right panel default), Tabs (close-dialog Enter default delete/keep), Done check switch, Chat (animated emoji), Keep awake (switch + Touch ID row), Token budget (save mode switch), Checklist (must-do steps, Edit), Workflow (+ `Checks Tidewatch runs itself`), GitHub (default PR mode + three switches), Guards (rules, private repo list, scope), Sync (private repo sync, Sync now, Create private repo), Updates (status, Check now, repair script, switches), About (credits, `Panel on time` row).
- Agents and profiles (`app:profiles_view.rs`, `app:profile_editor.rs`): profiles grouped by CLI (version found / not installed), editor card (Agent, Effort, Permission as segmented controls), unsaved-edit save bar.
- Folder trust (`app:trust_view.rs`): per-CLI lines, `Show the exact lines added`, undo.
- Shortcuts (`app:shortcuts_view.rs`): key-cap table.
- House style (`app:house_style_view.rs`): file path, Open in editor, Reset to default (two clicks), warning for removed tools + two-click Remove line.
- Worktree setup (`app:worktree_setup_view.rs`): repo picker, Copy, Link, Build, Generator cards.
- Switches: `TIDEWATCH_DEV_SETTINGS=1|trust|general|shortcuts|house|dirty`, `TIDEWATCH_DEV_SCROLL_KEEP_AWAKE|CHECKLIST|BUDGET|SYNC|UPDATES|WORKFLOW=1`.

### 1.12 Command palette (Cmd+Shift+P) (`app:palette.rs`, `app:palette_view.rs`, `app:app/palette.rs`)

600 px card, 52 px header (query, `N results`). Groups `TABS`, `VIEW`, `APP`, `OPEN TABS` (`Switch to tab N: <title>`, `Open parked tab: <title>`), `REPOS` (`Switch to repo: <name>`, `Open repo...`, `Close repo`), `NEW TAB` (`New tab: <profile>`), `Change this tab`, `Message all agents`. Fuzzy match with highlighted letters. Switch: `TIDEWATCH_DEV_PALETTE=<query>|1` (wait 7 s).

### 1.12b Message all agents sheet (`app:broadcast_view.rs`, `app:broadcast.rs`)

In the palette's card: `N of M agents`, shared composer (Enter / Cmd+Enter send, Shift+Enter newline, Cmd+Shift+Enter from anywhere), tick row per agent (avatar, name, state word: working, idle, needs you, parked, starting, failed, stopped; parked ones unticked by default; only plain agents listed, no Meeseeks), footer `Send to N agents`; draft survives Esc; `sent_toast`. `TIDEWATCH_DEV_BROADCAST=<text>` + `TIDEWATCH_FAKE_PARKED=1`.

### 1.13 Pull request cards (`app:pr_cards_view.rs`, `app:pr_card_model.rs`, `core:pr_cards.rs`)

Timeline cards in the Reader (ITEM fill, 8 px): failed checks (lists only failing jobs, `N passed` folded into sub line, log in mono box, Re-run), review/comment cards (markdown, comments in one sunken list), conflicts, merged card (Remove worktree and branch after a safety check, `Close tab and clean up`; `Busy` wait line; ignored-files list capped at 8), `Draft opened` card, push-fix offer (`Ask <Profile> to push`), sent-message bubble (`You, via Tidewatch` / `Tidewatch, auto` + tag), waiting row (dashed, `Will tell <profile> about the failed check if it hasn't picked it up in 5 min`, Send now, Cancel), `Sent to <profile>` / `Queued for <profile>` records, `Auto paused after 10 sends` row, first-of-kind confirm row (Send / Cancel). Auto vs Ask me vs Off modes. Switches `TIDEWATCH_DEV_PR_EVENTS=<json>`, `TIDEWATCH_DEV_GH_DIR=<dir>` (fake gh), `TIDEWATCH_DEV_PR=pull|ask|post`, `TIDEWATCH_FAKE_POOFED_PR`.

### 1.14 Services (`app:services_view.rs`, `app:services_glue.rs`, `app:app/services.rs`)

Pill (1.1); list popover 400 px (`SERVICES · <repo>`, `SHARED` rows then `TAB · <tab>` rows, 48 px rows: dot, name, `· up 2h 14m · :3309`, command in mono, play/stop, Restart, `...` menu: Logs, Edit, Share with every tab, Remove; crashed row tinted; `Add service` row); Add/Edit dialog (name, command, Start with the repo); Remove confirm; Logs view in the terminal's place (`‹ Terminal`, state, Restart/Stop/Play). `TIDEWATCH_FAKE_SERVICES=1`, `TIDEWATCH_DEV_SERVICES_POPOVER|SELECT|MENU|DIALOG|LOGS`.

### 1.15 Running elsewhere / take-over and Move sessions (`app:takeover*.rs`, `app:from_stdusk.rs`)

Compact card at the end of the Overview rail and on the welcome screen (count + `Move here`); full card (summary, `Move all idle here`, per-session rows: CLI badge, name, folder, host, level pill, status pill, button Move here / Move live in stdusk / Move when idle / Resume here / blocked reason; Recent sessions list); confirm dialog (three numbered lines, command, worktree switch, Cancel, Move). Palette command `Move sessions to Tidewatch` (stdusk hand-over, `move-sessions`). `TIDEWATCH_DEV_TAKEOVER=<pid>|move:<pid>|confirm:<pid>[:worktree]`, `TIDEWATCH_DEV_RECENT=open`, `TIDEWATCH_DEV_ELSEWHERE=open`.

### 1.16 Welcome screen (window with no repo) (`app:welcome_view.rs`, `app:welcome.rs`)

Peeking mascot, `Open repo` (Cmd+O), line + button when agent sessions run in other terminals, Recent list (last window's repos, then the session's, each with open tabs), command-line hint, pasted GitHub link opens the Open dialog filled; status bar hints Open repo and Settings. No dedicated dev switch (start from `/` in a throwaway home with `last-workspace.toml` seeded).

### 1.17 Dialogs, sheets, notices (all use `screen_kit::dialog_frame` unless noted)

| Dialog | What it is | File | Switch |
| --- | --- | --- | --- |
| Open a repo | GitHub link field, Clone into field, card for an existing checkout, git progress line + bar, Cancel, Browse folders... (native folder picker on a job thread); toast `Cloned owner/repo` | `app:open_link_view.rs`, `app:app/open_link.rs`, `app:app/repos.rs` | `TIDEWATCH_DEV_LINK*`, `TIDEWATCH_DEV_FOLDER_PICKER` |
| Close tab (keep / delete branch) | Always opens for a worktree tab; Enter presses the Settings default | `app:close_dialog.rs` | `TIDEWATCH_DEV_WORKTREE=ask\|delete\|checking` |
| Leftover worktrees | Chip in strip + dialog: Clean up (proven-safe), per-row `Discard, delete branch` / `Discard, keep branch`, orange `unrecorded`, unreadable row moves to Trash, "What counts as safe" | `app:leftover_view.rs` | `TIDEWATCH_DEV_LEFTOVERS=open\|clean` |
| Fix a stuck update | `Cancel` / `Quit and fix` | `app:fix_dialog.rs` | `TIDEWATCH_FAKE_UPDATE_STATE=stuck` |
| Folder trust consent (first launch) | one line per CLI + `Show the exact lines added` | `app:trust_view.rs`, `app:trust_glue.rs` | `TIDEWATCH_DEV_TRUST=no` dismisses |
| Post note to GitHub | confirm with PR, place, text | `app:post_confirm.rs` | `TIDEWATCH_DEV_PR=post` |
| Service Add/Edit/Remove | see 1.14 | `app:services_view.rs` | `TIDEWATCH_DEV_SERVICES_DIALOG=add\|remove` |
| Take-over confirm | see 1.15 | `app:takeover_view.rs` | `TIDEWATCH_DEV_TAKEOVER=confirm:<pid>` |
| Multiline paste confirm | stdusk modal | stdusk `paste_confirm` | n/a |
| Restore notice | message that stays until dismissed: what a restore could not bring back | `app:notice.rs` | n/a |
| Keyboard shortcuts | `Cmd+/` opens Settings, Shortcuts | `app:shortcuts_view.rs` | `TIDEWATCH_DEV_SETTINGS=shortcuts` |

### 1.18 Status bar (30 px, bottom) (`app:status_bar.rs`, `app:app/bar.rs`)

Left: agents working / needing you; agent tab `branch from base`; `Review: N notes` chip; `Switching <tab> when its turn ends` + Cancel; slow-call line + Cancel; keep-awake ring (`Keeping the Mac awake: 2 agents working`); PR item; `budget` mark (`1.2M tokens · 38% context`, hidden when crowded). Plan-limit meters (`5h` countdown and `week`: 56x5 px track, whole percent, orange from 80 percent, tooltips `5-hour limit 31%, resets in 2h 10m`). Right: 2-4 key hints per screen from the command table (welcome: Open repo, Settings; composer: Enter, Shift+Enter, Reader chord; task box: Cmd+Enter; new-tab form: Cmd+Enter, Esc, `New tab · nothing starts until you press Start`; file open: `Hover a line and press + to leave a note`). Quiet `Fetch failed` note for background fetch. Switches: `TIDEWATCH_FAKE_LIMITS=31@2h,84@3d`, `TIDEWATCH_FAKE_TOKENS=1`.

### 1.19 Toasts, notifications, notices

- Toasts (`app:toast.rs`): timed, fade, optional tab face. Sources include Amphetamine omen lines, `Cloned owner/repo`, Go with your picks result, message-all result, save-mode refusal, merge/close cleanups, avatar results, link-open on a no-gh run.
- Desktop notifications (`app:notify.rs`): osascript / notify-send, per tab per kind rate limit, only when the window is away; due-today items once a day.
- Sticky notices: Amphetamine safety notice card (see 2), restore notice, workflow card, update chip.

### 1.20 Other tab kinds and surfaces

- Draft tab (form), Shell tab (number title), Folder tab, Poofed Meeseeks summary tab, agent tab Reader/raw.
- Avatar surface: round faces everywhere (tab, Overview card, History header, palette, toasts); letter tile fallback; `TIDEWATCH_FAKE_AVATARS=1`.
- Mascot: peeking on welcome, sleeping on empty Overview, animates only when drawn in a focused window (`app:mascot_motion.rs`).
- Light and dark themes (`app:appearance.rs`).
- Interface zoom Cmd+= / Cmd+- (`ui_zoom`, saved).

---

## 2. Amphetamine (keep-awake) features, complete list

Two distinct layers: automatic **Keep awake while agents work** (Settings switch) and the manual **Amphetamine** button (timer, lid mode, Away).

### 2.1 Automatic keep-awake (agents working)
- Rule (`core:keep_awake.rs`): a tab counts when `Working`, `NeedsYou(Quiet)` or with a running job on its board; a real wait, done or failed never. Hold is taken at once, released 120 s (`RELEASE_AFTER_SECS`) after nobody works; switch off releases at once.
- OS hold (`app:keep_awake_hold.rs`): macOS IOKit `PreventUserIdleSystemSleep` assertion; Linux `systemd-inhibit --what=idle:sleep` around `cat`. Screen can still turn off and lock.
- Host (`app:keep_awake_glue.rs`, `app:app/keep_awake.rs`): each frame working count -> `step`; a failed take or an OS-ended hold is not retried; never holds in a background run unless `TIDEWATCH_DEV_KEEP_AWAKE=1`.
- Status bar ring tooltip `Keeping the Mac awake: N agents working` (`app:status_bar.rs`).
- Settings, General, Keep awake: switch `Keep the computer awake while agents work` (`app:general_view.rs:334`).

### 2.2 Amphetamine button (right end of the strip)
- State machine (`core:amphetamine.rs`): `State` off, starting (start command or its prompt open), on (wall-clock deadline, hour last told), stopping; `Event`/`Effect` (StartLid, take/release hold, WriteDeadline, ConfirmOn/ConfirmOff via background `pmset` check, Abandon, StopLid, Say); on as soon as start returns, an unconfirmed start flips back with a toast; `Choice::Minutes(n)` 15 min to 12 h or `Open` (no timer); `Retime` gives a running session a new length counted from now; `hours_left`.
- Tablet icon (`app:amphetamine_icon.rs`, `app:amphetamine_motion.rs`): off = dark tablet with teal outline and shut eyes (asleep, hover wakes it), pending, on (glow breathes, wink, rock, eye pop), stopping; violet moon badge while Away; animates only in a focused visible window, at most every 33 ms.
- Time pill (`app:amphetamine_pill.rs`, `app:amphetamine_view.rs`): glow capsule grows left of the icon (spring 260 ms open, 200 ms close), clock text `1h 12m` / short `1h` / hidden by `fit` against the gap before the new tab button, hour pips (one per hour to 8, one per quarter hour under 2 h), 2 px time line when pips hidden, violet `Away` word while away. Tooltip says what the next start asks for (Touch ID, password, none) and adds `away_model::TIP` while away.
- Menu 340 px (`app:amphetamine_menu.rs`): label (`KEEP AWAKE WITH THE LID CLOSED`, `KEEP AWAKE` without lid mode, `AMPHETAMINE IS ON`), length in mono + `until 17:30`, twelve-hour track (click = end on that hour, drag snaps 15 min, infinity cap = no timer, marks every 3 h), `Start` with the length / `Turn off` (on: track retimes the session when click or drag ends), Away band at the bottom (moon, `Away` / `You are away`, switch; violet when on; a click on it leaves the menu open). `TIDEWATCH_DEV_AMPHETAMINE_MENU=1`.
- Palette row (`app:app/amphetamine.rs`): command `amphetamine` ("Amphetamine"), starts 1 h or ends the running session; no chord.
- Toasts (`core:amphetamine.rs:119` `Omen`, Lovecraftian voice): THE STARS ARE RIGHT, SHOGGOTH, NON-EUCLIDEAN HOURS (hourly, `1 h remains`), ELDER SIGN, R'LYEH SLEEPS, plain failures (`Amphetamine did not start: <why>`, `Sleep may still be off. Run: sudo pmset -a disablesleep 0`, Touch ID change failures).
- Safety notice card (`app:amphetamine_glue.rs:113-150`): launch check; only a marker this app wrote counts (never sleep turned off by hand). Kinds Restored, Restoring, AskingPassword, Failed; foot line `Amphetamine was still on when Tidewatch last closed, so this Mac could not sleep on battery. Nothing else changed.` Dismissable.
- Dev: `TIDEWATCH_FAKE_AMPHETAMINE=off|on|forever|activating|short|notice|toast|hour|end|touchid|start|setup|pending` (fake system, no hold, nothing written).

### 2.3 Lid-closed mode (macOS only; Linux has no prompt or stopping state)
- `pmset -a disablesleep 1` through one `with administrator privileges` osascript prompt (`core:amphetamine_lid.rs`: `admin_command`, `osascript_args`, `shell_quote`).
- Root helper script run detached (token path + Tidewatch pid): restores `pmset -a disablesleep 0` when the token file is gone, its deadline passed, its text is not a number, the Tidewatch pid is gone, or it is told to stop. Token = deadline in unix seconds (`0` none) at `.state/amphetamine.token`; marker `.state/amphetamine.json` written before the prompt; `recovery` decides what a launch does with a marker; `parse_sleep_disabled`.
- Launch check and recovery (`app:amphetamine_glue.rs`).
- Machine seam (`core:amphetamine_system.rs`): `System` trait, `Route` (`Fingerprint` installed helper, `SetUp` fingerprint reader without helper, `Password`), `RealSystem` (osascript, sudo, pmset), `FakeSystem` for all tests/dev runs.
- Not verified in a live run (LEDGER.md:350): real password prompt, real pmset, helper under root, real lid closed on battery, Linux, crash restore.

### 2.4 Touch ID helper
- Installed once at `/Library/PrivilegedHelperTools/tidewatch-amphetamine` (root:wheel 0755) with a sudoers entry for one account (`core:amphetamine_helper.rs`: `helper_script`, `sudoers_text`, `valid_user`, `install_command` with `visudo -cf` check, `install_and_start_command`, `remove_command`, `sudo -n` args). Verbs `serve <token> <pid> <pipe>`, `start`, `stop`, `uninstall`; accepts `on <deadline>` / `off` lines from a pipe; validates token path and pid.
- Fingerprint prompt (`app:touch_id.rs`): LocalAuthentication `LAContext`, device owner policy (Touch ID, login password fallback); `biometrics_available`; Denied vs Unavailable mapping; blocks, so only on a `Jobs` thread.
- Settings row (`app:touch_id_view.rs`): `Set up` (missing), `Set up again` (installed helper out of date), `Remove` (installed), disabled `Working` while macOS answers; hidden without lid mode / fingerprint reader. State: `TouchId` in `app:general_view.rs`.
- Fallbacks: a refused fingerprint or cancelled prompt stops the start; anything else falls back to the plain password prompt. Outdated helper routes to the password.
- Window holding: `prompt_open` keeps the quake window from hiding while a prompt shows (`app:quake.rs` `Prompt`).

### 2.5 Away mode (`core`/`app:away_model.rs`, `app:app/away.rs`)
- Switch in the Amphetamine menu band; palette command `away` ("Toggle away"); saved as `keep_awake.away`.
- `flip` saves the choice, tells the listener (`tell_listener_awake`), starts keep-awake if off, sends the flip message to each running agent (never shells; not stopped/failed ones).
- Effects: `ask_user` answers at once (`AWAY_TEXT`); agents are told to make decisions with reasons in the progress report and wake themselves (Claude: CronCreate, Monitor, background command; others: report as `waiting`).
- Keep-going nudge (`keep_going`): after `GRACE_SECS` 180 idle with report working/no state, steps left, no `waiting_on`, no wake; for CLIs that cannot wake themselves (`agents::wakes_itself`) also for a `waiting` report after `WAITING_GRACE_SECS` 600; once per stop; Reason `keep going`; `away` Reason for the flip message. `Wake` kinds None / Once / Recurring / Background.
- Visuals: violet moon on the tablet, `Away` word in pill, band `You are away`.

### 2.6 Not present
No battery-level rule, no AC/power-source detection, no scheduled start, no per-repo keep-awake. Only battery mentions are in copy (menu text and the safety notice). Timers: 15 min to 12 h in 15-min steps, or none.

### 2.7 Related
- Save mode / token budget (`app:budget_glue.rs`, `app:token_budget.rs`): Settings switch `Token budget`; Outbox stops automatic sends while saving; Meeseeks refused with toast.
- `app:login_item.rs`: Open at login (macOS).

---

## 3. Repo switching: every way

| Way | Where | Command id / handler |
| --- | --- | --- |
| Next repo | key `Cmd+Ctrl+]` (Linux `Alt+]`); palette `Next repo`; hidden from the palette in a one-repo window (`needs_several_repos`) | `next-repo` -> `Command::NextRepo` -> `Action::NextGroup` (`app:commands.rs:443`, `app:tabs.rs:245`) |
| Previous repo | `Cmd+Ctrl+[` (Linux `Alt+[`); palette `Previous repo` | `prev-repo` -> `Action::PrevGroup` (`app:commands.rs:450`) |
| Repo chip menu (strip) | Click chip, pick a repo row (`Pick::Show(i)`); `Open repo...`; `Add service...`; `Close <repo>` | `Pick::{Show, Open, AddService, Close}` (`app:app/strip/repo_chip.rs:100`) |
| Palette: switch | `Switch to repo: <name>` (every repo but the one on show) | `Target::Repo(i)` (`app:palette.rs:164`) |
| Palette: open | `Open repo...` | `Target::OpenRepo` -> `RepoCommand::Open` (`app:app/palette.rs:97`) |
| Palette: close | `Close repo` (only with several) | `Target::CloseRepo` -> `RepoCommand::Close` |
| Open repo key | `Cmd+O` (Linux `Ctrl+Shift+O`) | `open-repo` -> `Command::OpenRepo` (`app:commands.rs:556`); not available while a modal shows (`:724`) |
| Open dialog | pasted GitHub link (clone), or Browse folders... (native picker), existing checkout detected | `app:app/open_link.rs`, `app:open_link.rs` |
| Welcome screen | `Open repo` button; Recent list of repos with open tabs; pasted link | `app:welcome_view.rs` |
| Status bar hint on welcome | `Open repo` hint | `app:status_bar.rs:158` |
| Socket hand-off | `tidewatch <path>` from a terminal: if a window runs, the path goes over the Unix socket `.state/instances/tidewatch.sock` (`open <path>`), the launcher exits; the window adds the folder as a repo group (own main shell + saved tabs) or brings forward a held one; answers `ok` or `closing` | `core:instance.rs`, `app:single_instance.rs`, `app:cli.rs` |
| Stdusk hand-over | `adopt-stdusk <socket>` / `--from-stdusk`; palette `Move sessions to Tidewatch`; tabs land in the group of their repo (`Workspace::open_in_main_repo`) | `move-sessions` -> `Command::MoveSessions` (`app:commands.rs:576`), `app:from_stdusk.rs` |
| Launch with no path | reopens the last window's repos (`dir` + `also`) from `.state/last-workspace.toml`; from `/` (Finder, update Restart) opens last-used folder | `core:last_workspace.rs` `pick` |
| Session restore | saved `session.toml` windows (one per repo, `other` = plain folder group) | `core:session.rs` |
| Tab selection across repos | Overview card click, Needs-you inbox row/Open, Coming up item (opens even a closed tab: `Go::Scheduled`), Parked pill row, `Open parked tab`, toasts and notifications that name a tab, take-over landing tab, Resume of a closed tab (adds the repo to the window when not open) | `app:overview_view.rs`, `app:app/closed.rs`, `app:app/takeover.rs` |
| Retarget | Change this tab with a session in another folder: "follows a folder" and may add the repo to the window | `app:app/retarget.rs` |
| Folder-tab repo picker | In a folder tab the History card chip picks which of the folder's repos the panel shows (not a window repo) | `app:folder_view.rs` |
| Related, not a switch | Cmd+1..9 and Cmd+Shift+Left/Right act inside the repo on show; the `main` entry follows the picker; Overview chips filter, they do not switch; the Overview badge is one total for all repos | `app:app/strip.rs` |
| Restart hand-over | `--handoff <socket>` update/restart keeps every pty; not a repo switch | `app:handoff.rs` |

Other tab-selection commands (`app:commands.rs:362-378`): `tab-1` ... `tab-9` (`Cmd+1..9`, Linux `Alt+1..9`), `new-tab`, `close-tab`, `move-tab-left`, `move-tab-right`, `park-tab`.

---

## 4. Collapse / expand and whether the state is saved

Verdict: almost every fold is in memory only and resets on restart or tab change. Saved: window state in `.state/session.toml` (`active` tab, `focus_mode`, parked tabs with reason, main-tab splits, tabs and sessions), `settings.toml` (Panels side/below, `ui_zoom`, New tabs right-panel default, close default, etc.), `keep_awake.away`, review notes and replies/drafts on disk per tab (`reply_store.rs`, `notes.json`).

| Fold | Where | Default | Saved? |
| --- | --- | --- | --- |
| Overview `Fold::Working` (`Show all` past 6) | `app:overview_view.rs:128` | folded | no (State, "nothing is saved") |
| Overview `Fold::Poofed` (`Show all N`, cap 3) | same | folded | no |
| Overview `Fold::Finished` (`N more`) | same | folded | no |
| Overview `Fold::Events` (`Waiting on events · N`) | same | folded | no |
| Overview `Fold::Parked` (`Parked · N`) | same | folded | no |
| Overview repo chip filter | same | All | no (session only) |
| Overview row density (compact vs up to 4 step lines) | `app:overview_agents.rs:66` `density` | auto per frame | computed, not a user fold |
| Running elsewhere card: `Fold::{Folded, Open, Held}` and Recent sessions list `Shut/Open` | `app:takeover.rs:158` | folded | no |
| Progress lanes Done and Parked (`Show` / `Show less`) | `app:progress_view.rs:113` `open_lanes`, `app:progress_model.rs:285` | folded; auto re-fold when empty | no (per tab, memory) |
| Progress lists Decisions / Not verified / Coming up (`Show N more`, first 4) | `all_entries[3]`, `LIST_LIMIT` | first 4 | no; reset when the list is short |
| Progress `Show N verified` | `verified_open` | folded | no |
| Progress `Show all` current-phase rows | `all_rows` | limited | no |
| Links card `Show all N`, type/state/search filters | `app:link_view.rs`, `LinkView` | folded | no |
| Which side of History card shows (Progress/Changes/History) | `progress_view::Memory`, `side_shown` | History until a ledger, then Progress (right-panel default pref) | choice no; default is a saved pref |
| History commit tree under a row (`Tree::Open`) | `app:tab_view.rs:363` | closed | no |
| Focus mode (hides History and Diff) | Cmd+. | off | yes (`session.rs` `focus_mode`) |
| Question card folded vs open (`Fold::Folded/Open`, per question, per tab `ViewState`) | `app:question_view.rs:61` | folded when a new question arrives | no |
| Sub-agents card `Hide/Show` (`agents_folded`) and list `opened` | `app:reader_view.rs:89`, `app:subagents_view.rs` | open list | no |
| Reader turn groups (`expanded: HashSet<u64>`, tool chips, `Updates`; `open_turns`) | `app:reader_view.rs:107,213`, `app:reader_turns.rs` | collapsed; the running turn auto-open | no |
| Quiet reminder runs folded into one line, open per run key | `app:quiet_notes.rs:19` | folded | no |
| Done check card lines / `Waiting until` | `app:done_check_view.rs` | shown | n/a |
| Parked pill list | `app:app/strip/pill.rs` | closed | tabs parked are saved |
| Services list: row select/fold, `...` menu | `app:services_view.rs` | folded rows | no |
| Settings disclosures: `Show the exact lines added`, `What counts as safe`, two-click Reset/Discard | `app:trust_view.rs`, `app:leftover_view.rs` | folded | no |
| Merged-card ignored-files list cap 8 + count | `app:merge_cleanup.rs` | capped | n/a |
| Palette groups | `app:palette.rs` | all open | n/a |
| Message-all ticks | `app:broadcast.rs` `Sheet` (draft survives Esc) | all listed ticked, parked unticked | no |

---

## 5. Progress and ETA today

Paths below are under `crates/` (`core` = `tidewatch-core/src`, `app` = `tidewatch/src`). Verified by reading source, not by running. Constants checked: `core/job.rs:7-19`.

### 5.1 Sources
- Two ways in, merged by lower-cased job name (`core/job.rs:359-362`), at most 24 jobs (`:12`; a 25th evicts the first finished job, else the oldest running one, `:378-381`):
  1. `report_job` MCP tool (`core/job_mcp.rs:20-28`): fields name (required), done, total, unit, phase, state, `eta_s`; numbers may arrive as strings (`:38-39`); negative `eta_s` dropped (`:81`). Emits `TabEvent::Job` -> `job_live.report(.., wall_ms())` (`app/app/agents.rs:119-120`). The house style tells agents to use it only for work they drive turn by turn (`core/house_style.rs:51`).
  2. `$TIDEWATCH_PROGRESS` JSONL feed = `<tab state>/progress-feed.jsonl` (`core/paths.rs:65`, `core/job_feed.rs:17-39`): `{"name"|"job","done","total","unit","phase","state","eta_s"}` per line; bad lines skipped; a script timestamp is not read. Polled at most once per wall-clock second and stamped with the poll time (`app/job_glue.rs:153-160`), so a burst between polls collapses into one sample. House style tells background scripts to write the feed.
- Background command notice (separate, Claude only): see 5.3.
- Persistence: board incl. samples saved to `<tab state>/jobs.json` (`core/job_store.rs:14`), saves throttled to 3 s (`app/job_glue.rs:17,176-190`).

### 5.2 The math
- Percent (`core/job.rs:177-180`): done / total * 100 clamped 0..100; none without a total (a total <= 0 is dropped, `:111-115`). Shown: card to a tenth, never 100 early, `<0.1%` (`app/job_model.rs:170-193`); `percent_text` whole, max 99, `<1%`, nothing at 0.
- Samples (`core/job.rs:483-503`): one per change of `done` (and the first), same-moment replaces last, 128 kept.
- Rate (`core/job.rs:309-329`): least-squares slope over the last 60 s of samples, or the last 6 points if fewer fall in the window; needs >= 2 samples spanning >= 1 s and a positive slope. Printed per second from 2/s else per minute (`app/job_model.rs:121`).
- ETA (`core/job.rs:334-342`, stored in `eta_s` at `:291`): (total - done) / rate; needs >= 2 samples (`MIN_SAMPLES_FOR_ETA`), done < total, <= 100 days. `eta_left()` (`:197-207`) counts it down in wall seconds from the last sample's time and is `None` at 0 or when not Running. The reporter's own `eta_s` is stored as `eta_hint` (`:504-505`) and is used only when there is no rate-based ETA (`:201-204`, match order) even though the tool text says "when you know better than the rate does" (`job_mcp.rs:26`).
- Card kinds (`app/job_model.rs`, drawn by `app/job_view.rs`): bar card (total: name, percent to a tenth, `12,431 of 58,650 rows`, `7.76 rows/s · 1h 39m left · 30m 00s elapsed`); segments card (whole total 2 to 12, `SEGMENT_MAX_TOTAL`, `N of M unit`); time bar (no total, only `eta_s`: elapsed over elapsed + hint, `overdue by 2m` past it); quiet line (neither: name + elapsed; dropped 5 min after the last report, `core/job.rs:8,245`); finished lines kept 10 min (`:10`).
- Where it shows: Progress panel cards (`app/job_view.rs`), Overview agent card line `21% · 1h 39m` via `lane_line` from `board.lead()` (`app/job_model.rs:416-431`), tab tooltip only (`app/app/strip.rs:587`; no ring, percent or bar on the tab itself), parking line `Running 21% · ETA ..` (`app/park.rs:274-305`), status bar keep-awake ring, Now block bar in the Progress panel.
- Lead job: `JobBoard::lead()` = running job whose percent moved last (`core/job.rs:446-451`), used by the tab tooltip, Overview line and parking, so these can flip between jobs.
- Steady lead bar: `TabState.lead` (`app/progress_view.rs:118,346-349`) remembers the job the Now block led with; `lead_bar` (`app/progress_model.rs:367-381`) keeps it while it still runs, else the job the report `waiting_on`, else the first; only bar cards lead (a segments job never does). Memory only.
- States: Running, Done, Failed, Stalled (`core/job.rs:39-45`, aliases in `JobState::parse :50-59`).

### 5.3 Stall detection and the 90 s nudge
- Stalled job: Running with a total and `done` unchanged for 5 min (`STALL_AFTER_MS`, `core/job.rs:7,403-407`); the clock moves only on a change of `done` (`:497-498`), a repeated identical `done` does not count; a job with no total never stalls; recovers when `done` moves (`:499-501`).
- Display (`app/job_model.rs:207-217,310-316,364-367`): while the agent is Working: orange `<name> stuck at 97% for 6m` with `Ask agent` (whole percent; dev-switches doc says 97.4%); agent not working: muted `name · no report for 6h 30m`; `stuck 6m` / `no report 9m` in the Overview lane line. A pending segments card never leads.
- `Ask agent` sends `<name> has not moved for 6m. Check on it.` as a by-hand send, Reason `stuck job` (`app/app/panes.rs:133`); not counted in the auto budget (`app/outbox.rs:117-119`).
- 90 s background nudge (`core/background.rs`, Claude only, hook fed): a PreToolUse Bash with `run_in_background` starts a launch; a `<task-notification>` with completed/failed/killed ends it (`:23-47`). A launch is "quiet" when >= 90 s old (`QUIET_MS`, `:6`) and the tab has had no job report at all since it began (tab-wide, so any job's report silences every launch, `:106-108`). Sent only when the agent status is exactly Done (`app/app/progress.rs:238`, `background.rs:118-125`), once per launch (`:127-133`), text `Your background command <cmd> hasn't reported progress in 90 s.` (`:66-72`), `Send::auto(.., Said::BackgroundJob)` (`progress.rs:245`), tag `background job` (`core/sent.rs:110`). Counts against the one send budget (5 supervised, 10 autonomous, `app/outbox.rs:21-26,199`; save mode holds it, `:755-775`). Unreported launches also show as a quiet panel line (`app/job_model.rs:386-396`). At most 16 launches, not persisted.

### 5.4 Lifecycle
- Close rules (`core/job.rs:389-416,521-527`): done reaches total -> Done. Agent tone Done + 5 min quiet -> `ended, no final report`. Any other non-Working tone + 30 min quiet -> `no report since HH:MM` (Ended::Silent). Tone map `app/job_model.rs:80-92`.
- Agent dies / stopped: tone Stopped counts as idle; jobs close Silent after 30 min. No faster close read.
- Resume: no job code reacts to a resume; the board stays and the feed keeps being read (not traced beyond that).
- Parked tab: boards keep ticking (parked tabs stay in `tabs.items()`); a long job or dated item is a reason to park and to unpark when the job finishes or stalls (`app/park.rs:227-238`).
- Tab closed: in-memory board dropped by `tabs.retain` (`app/job_glue.rs:135`) without a final save, up to 3 s of changes can be lost; `jobs.json` is not deleted (what a reopened tab does with it is not verified).
- App restart: board and samples reload (`app/job_glue.rs:207-212`); the feed resumes from the file end only when a board was loaded (`:209-210`), so lines written while the app was closed are lost; with no saved board the whole old feed is replayed. A persisted total job quiet > 5 min becomes Stalled on the first tick. Exit-time flush not verified.

### 5.5 Where the ETA is missing or wrong
1. No total: no percent and no rate ETA; only a reporter `eta_s` gives a time bar (`core/job.rs:177-180,334-337`). Name-only job is a quiet line.
2. Now block ETA probably never shows: `eta_of` (`app/progress_model.rs:382-384`) looks for a detail part starting with `about `, but production text is `N left` (`app/job_model.rs:203-205,219-235`). `about ...` appears only in a test fixture (`progress_model.rs:1144`). Read from code, not run.
3. Reporter `eta_s` ignored whenever a rate-based ETA exists (`core/job.rs:201-204`).
4. Few samples: 2 samples 1 s apart already yield an ETA; the 60 s / 6 point window follows bursts, so non-linear work or a long pause misleads. Unchanged `done` adds no sample, so the ETA counts down to 0 (then vanishes) until the job turns Stalled at 5 min.
5. Total grows or shrinks: percent recomputed with no smoothing (`core/job.rs:474-476`); reaching an under-estimated total finishes the job, and a later report restarts it with samples cleared (`:459-472,512`).
6. Counter reset (`done` lower) restarts the job and clears samples (`:459`); two scripts with one name interleave and trigger this.
7. Over 100%: percent clamped, but the `x of y` text shows raw numbers.
8. Final line missing: closes as `ended, no final report` (5 min) or `no report since` (30 min).
9. Multiple jobs: `lead()` follows the last mover, the Now block uses the sticky lead; surfaces disagree.
10. Wall clock everywhere (`app/app/agents.rs:114,120`, `app/app/progress.rs:229`): a Mac sleep or clock step jumps elapsed and can flip jobs to Stalled on wake. Untested.
11. Feed polled once per second and stamped with poll time; wakeups are only scheduled while a job runs (`app/job_glue.rs:167-169`), so a first feed line with no running job depends on another repaint (not verified).
12. Stall rule ignores jobs with no total, and the 90 s nudge is tab-wide and Claude-only (other CLIs: no background-task signal).
13. `TabJob.fraction/label/stalled` look unused beyond `tip` (no bar on the tab strip); `closed_jobs.rs` is Recently-closed tabs, not job progress.
- Dev: `TIDEWATCH_FAKE_JOBS=1|done|idle` (six fake jobs, nothing saved: orders backfill 21.2% with samples, checks 3 of 5, import stuck at 97.4% for six minutes, finished test run, name-only worktree setup, timed deploy; fake board at `app/job_glue.rs:240-299`).
- Ledger refs: `LEDGER.md:43` (steady lead bar), `:112` (real-time ETA fix), `:321` (progress honesty).

---

## 6. Everywhere the app guesses agent state from text (integration error risks)

Principle in `.agents/rules/agent-channels.md`: Tidewatch should not parse agent text. Live status is structured (hooks `core/status.rs:120-182`, MCP `update_progress`, status-line JSON `core/statusline.rs:58-91`), but these text-dependent paths exist. A grep found no scraping for "esc to interrupt", a trust prompt, a ready prompt or rate-limit text (rate limits come from the `StopFailure` hook `status.rs:166-174` and status-line JSON). Findings from an agent read of the code, not all re-verified by me; `app/*` was not read in full.

### High
1. Claude question-menu scrape: `app/question_screen.rs:91-110` (`look`). Joins the grid and looks for `1.` + first option label (20-char prefix, cursor/tick glyphs allowed). Infers Open / Gone / Unreadable. Used at `app/reader_glue.rs:158,168,956,978` (drop queued keys, close the card 2 s after the menu left, answer for an away owner, refuse with MENU_GONE). Failure: false Gone closes a live card and refuses the answer; false Open types Esc + text into the wrong place. Claude only. Fallback: `Unreadable` default; question text comes from the transcript.
2. Input-box read: `app/prompt_ghost.rs:22-70` (`read`, `screen_of`). Matches rule rows of box-drawing chars, a `>`, `❯` or `›` prompt, faint SGR cells. Infers Free / Typed / NoBox. Used by `app/flow_glue.rs:99`, `app/app/agents.rs:216`, `app/outbox.rs:232-248` (Go / Wait / Refuse HALF_TYPED). Failure on a Claude restyle: sends refused or pasted into a half-typed draft. No structured fallback.
3. Transcript turn marks set status: `core/transcript_marks.rs:67-79` -> `panel_state fold_turn` -> `app/panel_host.rs:509-535` -> `app/agent_run.rs:201,221`. Claude: a `user` line starts a turn, `assistant` with `stop_reason == "end_turn"` or `system` `subtype == "stop_hook_summary"` ends it; Gemini end = assistant text with no toolCalls (weakest). Failure: renamed field leaves a missed hook uncovered (tab stays Working until the 8 s Quiet decay); an unrecognized injected user wrapper opens a false Working turn. Hooks are primary; this is the backup layer.
4. `AskUserQuestion` recognized by tool name: `core/transcript.rs:48,303,333`, input fields in `core/question.rs:303-336`; `app/reader_glue.rs:233-241`, `app/reader_rows.rs:359`. Failure: question card missing, shows as a generic permission prompt whose Allow sends a blind `1`. Other CLIs use the `ask_user` MCP tool.
5. Blind keystroke contract: `app/reader_keys.rs` (`CLAUDE`: Allow = `1`, Deny = Esc; question keys digits, Right, Enter, Type something = N+1; verified on 2.1.296 / 2.1.301). Only the question menu gets the `look` check. Failure: a changed option order can make `1` mean "Yes, and don't ask again" or Allow deny. No fallback.

### Medium
6. Claude `AskUserQuestion` answer text: `core/question.rs:339-382` (`claude_answers`, `pairs_in_text`): structured `toolUseResult.answers` first, else split `: "` and `"="` out of "Your questions have been answered: ...".
7. User-line markup: `core/user_markup.rs:7-18,42-` (`<command-name>`, `<local-command-stdout>`, `<bash-input>`, `<task-notification>`, `<pasted_content id>`, `[Image #N]`, "This session is being continued from a previous conversation") and `[Request interrupted` (`transcript.rs:666`). Drives Reader rows and turn starts (feeds item 3).
8. Background-task card result: `core/user_markup.rs:107-130` (`background_card`): matches `Background task - `, `exit code N`, `passed`, `was stopped`, `killed`, `failed`; default arm is Done (a failed task can show green). Display only.
9. Raw substring prefilters on Claude JSONL: `core/permission_mode.rs:68` (`"permissionMode"`), `core/elsewhere_scan.rs:615` (`-title"`, `"type":"summary"`). Break if spacing or key order changes.
10. Take-over facts: `core/elsewhere.rs:284` (`~/.claude/sessions/<pid>.json`: sessionId, cwd, procStart, pid, startedAt, status idle/busy/shell), `:~200 of_registry_status` (unknown -> Quiet), `elsewhere_flags.rs` (argv flag tables copied from `--help` of claude 2.1.301, codex 0.162.1, gemini 0.46.0, copilot 1.0.96), `program_cli` (`:468`), `host_of_row` (`:176-197`, substring on app paths), `core/transcript_locate.rs:175` (project dir name). Failure: a session missed or wrong activity; a new value-taking flag read as a positional.
11. Claude terminal title: `app/tab_title.rs:119-131` (strips spinner glyphs U+2190-2BFF and `claude code`). Cosmetic.
12. Owner's text vs transcript: `app/reader_sent.rs:44-80` (`squash` equality, `[Pasted text #` 60-char limit, stray-prefix allowance). Failure: message stays `Queued` or shows as a stray You bubble (same symptom as commit 43fe2ef).
13. Remote link scrape: `core/remote.rs:67-100`, `app/remote_session.rs` (`https://claude.ai/code/...` or github.com URL anywhere in the terminal buffer, wrapped rows rejoined).
14. Done-check heuristics on agent-written report text: `core/done_proof.rs:133-160` (`looks_like_command`, `RUNNERS`), `core/done_check.rs:181-230` (`topic_words`, stop-word pairing of Not verified items with Scheduled dates), `core/progress.rs:140-145` (`is_nothing`: nothing / none / n/a), `core/done_proof.rs:101-120` (`failed_count` over test-runner output Tidewatch runs itself).
15. GitHub bot and CLI wording: `core/pr_noise.rs:12-45` (Codex HTML markers, "About Codex in GitHub", "no major issues", 13 status bot names), `core/pr.rs:101` and `done_check.rs:536` (`no pull requests found`), `core/github_forwarder.rs:92-101` (gh webhook stderr), `core/github_clone.rs:233-281`, `core/tools.rs:147 classify_gh`.
16. Hard-coded Claude names: `app/slash.rs:~28-85` (built-in command table with an "opens a dialog" flag, read from Claude Code 2.1.310, used at `reader_glue.rs:828`), `core/status.rs:245-266` (tool names `CronCreate`, `ScheduleWakeup`, `CronDelete`, `Monitor`, `run_in_background` on Bash/Agent/Task; a rename means missed wake-ups and wrong Away / keep-going), `core/status.rs:137-182` (hook event names, notification types `permission_prompt`, `idle_prompt`, `elicitation_dialog`). Fallback `status.rs:518-545` (terminal and process layers).

### Low
17. End block: `core/end_block.rs:46-80` (Done / Needs you / Next headings in any markdown form). Layout only (`app/reader_turns.rs:224`, `app/reader_markdown.rs:49`); `needs_input()` has no caller outside its file; no status decision.
18. Link scan: `core/link_scan.rs` (artifact, PR, issue URLs in chat text; link board and Meeseeks targets `core/meeseeks_target.rs:48`).
19. Sub-agents: `core/subagents.rs:45,170-197` (`finished` in `.meta.json`, `stop_reason != tool_use`).
20. Other CLIs' transcripts: Codex `core/transcript.rs:481-520` (`response_item` payload types, `codex_injected` prefixes `:707` `<environment_context>`, `# AGENTS.md instructions`, `event_msg` `task_started` / `task_complete`), Gemini `gemini_injected` (`:~690`), Copilot event types and `interactionId` (`transcript_marks.rs:103-117`). A wrapper shown as a You line can open a false turn.
21. Version probe: `core/agents.rs:480` (`parse_version`); informational, nothing gates on it.
22. Guards: `core/guard_bash.rs` (agent Bash command strings: heredocs, gh words, `Co-Authored-By`, `Generated with`), `core/own_hooks.rs:13-61` (hooks containing `comment-guard`). A miss means a guard does not fire.

Structured channels that already cover jobs: status (hooks, with transcript, terminal, process layers behind), questions for non-Claude CLIs (`ask_user` MCP), task state (`update_progress`), limits and cost (status-line JSON), PR news (events file + webhooks). No structured channel covers items 1, 2 and 5 (reading and driving Claude's own dialogs): that is where a Claude layout change hurts most.

---

## 7. Keyboard shortcuts (from `docs/shortcuts.md`; Linux in brackets)

Command ids come from `app:commands.rs` (table at `:362-578`). Every command except dialog keys and the bare file-view keys is also in the palette.

Tabs
- New tab `Cmd+T` [`Ctrl+Shift+T`] (`new-tab`); Close tab `Cmd+W` [`Ctrl+Shift+W`] (`close-tab`); tab 1 (main) to 9 `Cmd+1..9` [`Alt+1..9`] (`tab-1`..`tab-9`)
- Move tab left / right `Cmd+Shift+Left/Right` [`Ctrl+Shift+PageUp/PageDown`] (`move-tab-left`, `move-tab-right`); Park tab `Cmd+Shift+K` [`Ctrl+Shift+K`] (`park-tab`)
- Split pane right `Cmd+D` [`Ctrl+Shift+D`] (`split-right`); down `Cmd+Shift+D` [`Ctrl+Alt+D`] (`split-down`); focus pane `Cmd+Alt+arrows` [`Alt+Shift+arrows`] (`pane-left/right/up/down`)
- Next / previous repo `Cmd+Ctrl+]` / `Cmd+Ctrl+[` [`Alt+]` / `Alt+[`] (`next-repo`, `prev-repo`)

View
- Overview `Cmd+0` [`Alt+0`] (`overview`); Focus mode `Cmd+.` [`Ctrl+.`] (`focus`)
- Interface bigger / smaller / 100% `Cmd+=` `Cmd+-` `Cmd+Shift+0` [`Ctrl+Shift+=`, `-`, `0`] (`zoom-in`, `zoom-out`, `zoom-reset`)
- Reader or raw terminal `Cmd+Shift+T` [`Ctrl+Shift+R`] (`reader`); Terminal or last file `Cmd+J` [`Ctrl+Shift+J`] (`file-view`); Back to the terminal `Esc` (`back-to-terminal`)
- Previous / next file `Up` / `Down` (`prev-file`, `next-file`); previous / next commit `[` / `]` (`prev-commit`, `next-commit`) (only while a file's diff is open; never while typing a note)
- Find a commit `Cmd+F` [`Ctrl+Shift+F`] (`find-commit`)

App
- Settings `Cmd+,` [`Ctrl+,`] (`settings`); Keyboard shortcuts `Cmd+/` [`Ctrl+Shift+/`] (`shortcuts`); Open repo `Cmd+O` [`Ctrl+Shift+O`] (`open-repo`); Command palette `Cmd+Shift+P` [`Ctrl+Shift+P`] (`palette`)
- Palette only (no chord): Move sessions to Tidewatch (`move-sessions`), Amphetamine (`amphetamine`), Toggle away (`away`)

Dialogs: Confirm `Cmd+Enter` [`Ctrl+Enter`] (`confirm`); Enter, Esc and arrows inside dialogs and the palette are fixed.

New-tab form (bare keys, only while no text field has the keyboard): `A`, `M`, `S` pick Agent / Meeseeks / Shell, `R` Resume, `1-9` pick a card (`1-4` for a Meeseeks), `Up/Down` lane, `Left/Right` permission level (not for a Meeseeks), `Enter` or `/` into the message box, `Esc` closes the draft, `Cmd+Enter` starts.

Question card: `1-9`, `Space`, `Up/Down`, `Enter`, `Cmd+Enter`, `G` (Go with your picks). Reply box: `Enter` send, `Shift+Enter` newline, `Up/Down` recall, `Tab`/`Enter` in `@` `:` `/` lists. Message all agents: `Enter` / `Cmd+Enter` send, `Cmd+Shift+Enter` from anywhere.

In the terminal (not commands): `Alt+Left/Right` word, `Cmd+Left/Right` [`Home`/`End`] line start/end, `Alt+Backspace` delete word, `Cmd+Backspace` [`Ctrl+U`] delete to line start.

---

## Notes and gaps

- `docs/layout.md` says Settings has seven pages; code (`app:settings.rs:16`) has six: General, Agents and profiles, Folder trust, Shortcuts, House style, Worktree setup.
- Not covered in depth: quake/hotkey details (`app:quake.rs`, `app:hotkey.rs`), kelp-ui graph/diff internals (sibling repo `../kelp`), stdusk terminal internals (`../stdusk`), avatar ask/draw flow (`app:avatar_glue.rs`), Reader tool-chip details.
- Items marked "not verified" in 5 and the 6 section were read from source only; nothing was run.
