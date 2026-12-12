# Keyboard shortcuts

Generated from the command table in `crates/tidewatch/src/commands.rs`. A test fails when this file differs from the table. Rewrite it with `TIDEWATCH_BLESS=1 cargo test -p tidewatch shortcuts_doc`.

On Linux a plain Ctrl chord would reach the shell, so Linux uses Ctrl+Shift or Alt where macOS uses Cmd. Every command except the dialog keys and the bare keys of the review is also in the command palette. Esc, Up, Down, [ and ] only work while a file's diff is open in the review, and never while a note is being typed; in the terminal they go to the shell. In the New agent sheet, P, I and B list pull requests, issues and branches to start from, A goes back to a blank message, S opens a plain shell, R lists closed sessions, M and E open the Model and Effort dropdowns, 1 to 9 pick an agent, Left and Right change the permission level and Esc closes the sheet, all while no text field has the keyboard; Enter or / then moves into the message box, and Esc leaves a text field; Cmd+Enter (Ctrl+Enter on Linux) starts it. Enter, Esc and the arrow keys inside dialogs and the palette are fixed. Cmd+T (Ctrl+Shift+T on Linux) always starts a new agent, also while a repo's terminal is on show. There Cmd+Alt+T (Alt+Shift+T on Linux) opens a shell tab, Cmd+W closes the shell tab, and 1 to 9 switch between its shell tabs; Esc and every other key reach the shell.

## Tabs

| Command | macOS | Linux |
| --- | --- | --- |
| New tab | `Cmd+T` | `Ctrl+Shift+T` |
| Close tab | `Cmd+W` | `Ctrl+Shift+W` |
| Switch to the terminal (1) or agent 2 to 9 | `Cmd+1 to 9` | `Alt+1 to 9` |
| Move tab left | `Cmd+Shift+Left` | `Ctrl+Shift+PageUp` |
| Move tab right | `Cmd+Shift+Right` | `Ctrl+Shift+PageDown` |
| Split pane right | `Cmd+D` | `Ctrl+Shift+D` |
| Split pane down | `Cmd+Shift+D` | `Ctrl+Alt+D` |
| Focus pane left | `Cmd+Alt+Left` | `Alt+Shift+Left` |
| Focus pane right | `Cmd+Alt+Right` | `Alt+Shift+Right` |
| Focus pane up | `Cmd+Alt+Up` | `Alt+Shift+Up` |
| Focus pane down | `Cmd+Alt+Down` | `Alt+Shift+Down` |
| Next repo | `Cmd+Ctrl+]` | `Alt+]` |
| Previous repo | `Cmd+Ctrl+[` | `Alt+[` |
| Terminal | `Cmd+`` | `Alt+`` |
| New shell tab | `Cmd+Alt+T` | `Alt+Shift+T` |
| Next agent that needs you | `Cmd+Shift+N` | `Ctrl+Shift+N` |
| Next shell tab | `Cmd+Shift+]` | `Ctrl+Shift+]` |
| Previous shell tab | `Cmd+Shift+[` | `Ctrl+Shift+[` |
| Restart agent | palette only | palette only |

## View

| Command | macOS | Linux |
| --- | --- | --- |
| Overview | `Cmd+0` | `Alt+0` |
| Focus mode | `Cmd+.` | `Ctrl+.` |
| Fold or open the right panel | `Cmd+Shift+B` | `Ctrl+Shift+B` |
| Interface bigger | `Cmd+=` | `Ctrl+Shift+=` |
| Interface smaller | `Cmd+-` | `Ctrl+Shift+-` |
| Interface size 100% | `Cmd+Shift+0` | `Ctrl+Shift+0` |
| Reader or raw terminal | `Cmd+Shift+T` | `Ctrl+Shift+R` |
| Terminal or last file | `Cmd+J` | `Ctrl+Shift+J` |
| Back to the terminal | `Esc` | `Esc` |
| Previous file | `Up` | `Up` |
| Next file | `Down` | `Down` |
| Previous commit | `[` | `[` |
| Next commit | `]` | `]` |
| Find a commit | `Cmd+F` | `Ctrl+Shift+F` |

## App

| Command | macOS | Linux |
| --- | --- | --- |
| Settings | `Cmd+,` | `Ctrl+,` |
| Keyboard shortcuts | `Cmd+/` | `Ctrl+Shift+/` |
| Open repo | `Cmd+O` | `Ctrl+Shift+O` |
| Command palette | `Cmd+Shift+P` | `Ctrl+Shift+P` |
| Command palette, short key | `Cmd+K` | `Alt+K` |
| Amphetamine | palette only | palette only |
| Toggle away | palette only | palette only |

## Dialogs

| Command | macOS | Linux |
| --- | --- | --- |
| Confirm the dialog | `Cmd+Enter` | `Ctrl+Enter` |

## In the terminal

These are not commands: the terminal turns them into the bytes your shell reads, so they edit the line in zsh, bash and most prompts.

| Key | macOS | Linux |
| --- | --- | --- |
| Back one word | `Alt+Left` | `Alt+Left` |
| Forward one word | `Alt+Right` | `Alt+Right` |
| Start of the line | `Cmd+Left` | `Home` |
| End of the line | `Cmd+Right` | `End` |
| Delete the previous word | `Alt+Backspace` | `Alt+Backspace` |
| Delete to the start of the line | `Cmd+Backspace` | `Ctrl+U` |
