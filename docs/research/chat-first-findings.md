# Chat-first redesign: grounded findings (2026-12-04)

Read from the code at a5f4c11 (0.3.5), the owner's saved agent reports (counted read-only, no names kept here) and the running app. Companion files: `ui-inventory-2026-12.md` (every screen, state, fold, shortcut, the job and ETA math, every text-guessing path) and `agent-channels-2026-12.md` (other agent apps, ACP, Claude hooks and SDK, Codex app-server, ETA and inbox patterns). Review pages: proposal https://claude.ai/artifact/1MhQSXWfQvjW5xRAiiK75z, every screen and state https://claude.ai/artifact/2hRnNGXR1mo8r8v9ruRANC (owner-only links).

## 1. The Needs you inbox shows chores as asks
- `overview_inbox.rs:158-169` adds every open step with `when: {"you": true}` from every agent row (needs you, working, waiting, idle) as an inbox row. The agent's state is never checked.
- `who_of` (`overview_inbox.rs:57`) counts the Waiting tone as held up by the owner, so "holds up 3 agents" counts agents waiting on a nightly run or a PR review.
- "waiting 1h 14m" is the agent's `idle_secs`, not the age of the ask.
- Rows merge only on exact lower-cased text, so the same chore from two agents shows twice.
- The `when.you` field (`progress_mcp.rs:68`) says "only the user can decide it", but agents use it for chores and follow-ups.
- Owner's screenshot: 11 rows from 5 agents; 3 agents were waiting on events, 2 were done; none had state `needs_you`.
- Saved reports: 96 reports, 47 open `you` steps; 3 belong to agents in `needs_you`, 26 to finished tasks, 17 to waiting agents.

## 2. A usage limit shows as a failure
- Claude's `StopFailure` hook with `error: "rate_limit"` becomes `AgentStatus::Failed`; `reader_glue.rs:820` maps it to `Blocked::Failed`: the reply box locks ("The agent failed, resume first") and the status bar counts "1 needs you".
- Claude Code continues by itself at the reset, so the Resume button can start a second run.
- The reset time is already known: `statusline.rs:81` reads `rate_limits.five_hour` / `seven_day` with `used_percentage` and `resets_at`.

## 3. "Let's chat about this" speaks for the owner
- `question_card.rs:197` returns `Effect::Chat(choice::chat_message(note))`; `choice.rs:11` `CHAT_TEXT` ("Let's chat about this first. Don't give me another set of options...") is sent in the owner's name, with the typed "Something else" note after a blank line. For a Claude menu the route is Esc plus that message.
- Wanted: with text typed, only that text goes out, exactly as typed; with an empty box the card closes and the reply box takes focus, nothing sent.
- `house_style.rs:45` tells agents to react to the phrase; it changes in the same commit.
- Golden case: a live-deploy question card is a real Needs you and stays one.

## 4. Several accounts are not supported
- `Profile` (`tidewatch-core/src/profiles.rs:27`) has no account or config folder. `CLAUDE_CONFIG_DIR` is read only for memory paths (`main.rs:351`).
- Claude Code 2.1.337 (read from the binary): with `CLAUDE_CONFIG_DIR` set, the Keychain entry is `Claude Code-credentials-<first 8 hex of sha256(config dir)>`, so two folders keep two logins. Not tried with a second real login. Codex uses `CODEX_HOME`.
- Sessions live under the config folder, so a resume must use the account that started it.

## 5. Cost and previews
- The installed app used about 20% CPU and 887 MB (`top`) with 5 agents running and the window shown. The 0% idle rule needs a profile before any toolkit change.
- `image`, `resvg` and `pulldown-cmark` are already dependencies: images, SVG and markdown previews can be native. HTML needs a system web view: wry `build_as_child` works on macOS and Linux X11; Wayland needs a GTK container. No reliable public idle numbers exist for a web view; measure on the owner's Mac.
- HTML/CSS for the whole UI: not advised (terminal is the hot path, ~117k lines of UI). Recommended: egui stays; a web view only in the preview pane, created on open, dropped on hide; decide on a web chat surface from measured numbers.

## 6. Job progress and ETA (details in the inventory, section 5)
- The Now block ETA never shows: `progress_model.rs:382` looks for "about " but `job_model.rs` writes "N left".
- A reporter's `eta_s` is ignored whenever any rate exists (`job.rs:201`).
- Two samples 1 s apart already give an ETA; a job with no total never stalls; feed lines written while the app is closed are lost (`job_glue.rs:209`); closing a tab can drop 3 s of state; wall-clock time breaks across a Mac sleep; the tooltip, Overview and Progress panel can pick different lead jobs.

## 7. Text-guessing paths (details in the inventory, section 6)
High risk, no structured fallback today: the Claude question-menu screen read (`question_screen.rs:91`), the input-box read (`prompt_ghost.rs:22`), transcript turn marks setting status (`transcript_marks.rs:67`), `AskUserQuestion` recognised by name, and blind `1` / Esc keys for permissions (`reader_keys.rs`).
