# What each agent can do with Tidewatch

This page is made from `crates/tidewatch-core/src/support.rs`. A plain Yes is checked against the real CLI by `scripts/live-check.py`: run it before a release and after a CLI update.

| | Claude Code | Codex | Gemini CLI | Copilot CLI |
| --- | --- | --- | --- | --- |
| Tells Tidewatch it received a message | Yes | Not yet: messages are pasted and looked up in its session file | Not yet: messages are pasted and looked up in its session file | Not yet: messages are pasted and looked up in its session file |
| Reports the start and end of a turn | Yes | Yes, seen on 0.162.1 | Yes, seen on 0.46.0 | Yes, seen on 1.0.91 |
| Takes a message while it works | Yes | Not yet: a message waits for the end of the turn | Not yet: a message waits for the end of the turn | Not yet: a message waits for the end of the turn |
| Permission card answers it directly | Yes | Not yet: the card types the answer into its menu | Not yet: the card types the answer into its menu | Not yet: the card types the answer into its menu |
| Opens a closed conversation again | Yes | Yes, seen on 0.162.1 | Yes, seen on 0.46.0 | Yes, seen on 1.0.91 |
| Its own questions show as a card | Yes, seen on 2.1.346 | Not yet: it has one, and nothing here reads a call of it | Not yet: it has one, and nothing here reads a call of it | No: Tidewatch gives it the ask_user tool |
| Can wake itself up | Yes, seen on 2.1.346 | No: it has no such tool, so it writes what it waits for in its report | No: it has no such tool, so it writes what it waits for in its report | No: it has no such tool, so it writes what it waits for in its report |
| Just ask | Yes | Not yet: no read-only copy was tried | Not yet: no read-only copy was tried | Not yet: no read-only copy was tried |
