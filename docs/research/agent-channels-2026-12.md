# Agent apps and channels research (2026-12-04)
Local: claude 2.1.337, codex-cli 0.167.2, copilot 1.0.109.

## Channels (the zero-error core)
- ACP (agentclientprotocol.com): JSON-RPC; session/new, session/load, session/prompt, session/cancel, session/update (tool calls, plans), session/request_permission, elicitation/create. Agents: claude-agent-acp adapter (wraps Agent SDK, claude >= 2.1.328), codex-acp, gemini --acp, copilot --acp --stdio (local help confirms), opencode acp.
- Claude: `claude -p --input-format stream-json --output-format stream-json --include-hook-events --permission-prompts host`; canUseTool fires for permissions AND AskUserQuestion (questions[] with options[] and multiSelect; answers keyed by question text; can stay pending). pending_permission_requests + reinitialize() after a transport gap. system/api_retry with error category (rate_limit). rate_limit_event (status, resetsAt, rateLimitType; unofficial, unit seconds or ms, may be cut mid-line). TERMS RISK: Anthropic says third parties may not offer claude.ai login for Agent SDK products unless approved; ask before building Claude on it. Keep the terminal path for Claude until then.
- Codex app-server: JSON-RPC stdio; `codex app-server generate-json-schema` gives types. turn/started, turn/completed, turn/plan/updated, item/*, commandExecution outputDelta, mcpToolCall/progress, account/rateLimits/updated (usedPercent, resetsAt); requests: */requestApproval, item/tool/requestUserInput (experimental). Errors: usageLimitExceeded, rateLimitExceeded.
- Claude hooks: 34 events incl. PermissionRequest, PermissionDenied, PostToolUseFailure, Notification (permission_prompt, idle_prompt, elicitation_dialog, agent_needs_input, quota_auto_resume_*), Elicitation, SubagentStart/Stop (last_assistant_message), StopFailure (rate_limit, authentication_failed, billing_error, server_error, max_output_tokens), Pre/PostCompact, TaskCreated/TaskCompleted. Hooks are best-effort: non-blocking on failure, reconcile from transcript.

## Competitors
Conductor (worktree per task, Mac), Claude Squad (tmux + worktree, profiles = launch commands), Crystal -> Nimbalyst, Sculptor (Docker per agent), Vibe Kanban (kanban, inline diff comments, built-in browser; sunsetting), Cursor Agents Window (worktrees, move to foreground, setup file), Codex app (threads + worktrees, Triage inbox with unread filter, auto-archive empty runs), Zed (ACP registry), Warp (live status per pane), GitHub Agent HQ (mission control), Jules (plan approval first), Devin (take over in IDE), OpenCode server (permission reply endpoint, durable event log), Amp. None documents multi-account.

## ETA
indicatif: double-smoothed time-weighted EWMA, data older than 15 s weighs 0.1, bias-normalised; window in seconds not updates (issue 534). Show ETA only after enough samples; show Stalled instead of a frozen ETA.

## Noise
Linear inbox: priority tab, snooze (H), unread; Codex Triage: unread filter, auto-archive no-op runs; Jules/Amp notify only on done or needs input.

## Adopt
1 ACP client for Codex/Gemini/Copilot/OpenCode tabs. 2 Codex app-server direct, schema pinned per version. 3 Claude: hooks now (PermissionRequest, Notification types, StopFailure, TaskCreated/Completed); stream-json/SDK only after the terms answer. 4 Idempotent reconnects keyed by request id. 5 Hooks best-effort, reconcile from transcript. 6 Defensive rate-limit parsing. 7 EWMA ETA 15 s + stall state. 8 Inbox with snooze, unread, badge counts only needs-you and failed. 9 Worktree setup script + move to foreground. 10 Accounts per profile via CLAUDE_CONFIG_DIR / CODEX_HOME.
