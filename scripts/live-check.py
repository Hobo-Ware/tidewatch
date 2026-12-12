#!/usr/bin/env python3
"""Checks, against the installed Claude Code, the behaviour Tidewatch relies on.

Run it from a folder Claude already trusts: scripts/live-check.py [folder]
It starts a real `claude --model haiku` with only Read and `sleep`, prints one PASS or FAIL line per
claim and exits 1 on a FAIL, or 2 when the checks could not run.
"""

import contextlib
import fcntl
import json
import os
import pathlib
import pty
import re
import select
import signal
import struct
import sys
import tempfile
import termios
import time

ESC = b"\x1b"
PIECE_CHARS = 200
PIECE_GAP = 0.005
PASTE_GAP = 0.3
ENTER_DELAY = 0.5
HOOKS = ["UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"]
INTERRUPT_LINE = "[Request interrupted by user"


def record_hook(folder):
    payload = json.load(sys.stdin)
    with open(pathlib.Path(folder) / "events.jsonl", "a") as log:
        log.write(json.dumps({"at": time.time(), "payload": payload}) + "\n")


class Claude:
    """One interactive Claude Code in a pty, with every hook logged to a file."""

    def __init__(self, cwd, box):
        self.events_file = pathlib.Path(box) / "events.jsonl"
        command = " ".join(f"'{part}'" for part in [sys.executable, os.path.abspath(__file__), "--hook", str(box)])
        entry = [{"hooks": [{"type": "command", "command": command}]}]
        settings = pathlib.Path(box) / "settings.json"
        settings.write_text(json.dumps({"hooks": {name: entry for name in HOOKS}}))
        args = ["claude", "--model", "haiku", "--setting-sources", "", "--strict-mcp-config"]
        args += ["--settings", str(settings), "--tools", "Read,Bash"]
        args += ["--allowedTools", "Read,Bash(sleep:*)"]
        env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        env |= {"TERM": "xterm-256color", "CLAUDE_CODE_FORCE_SESSION_PERSISTENCE": "1"}
        self.screen = b""
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(cwd)
            os.execvpe("claude", args, env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))

    def pump(self, seconds):
        end = time.time() + seconds
        while time.time() < end:
            ready, _, _ = select.select([self.fd], [], [], 0.02)
            if ready:
                try:
                    self.screen += os.read(self.fd, 65536)
                except OSError:
                    return

    def text(self):
        return re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]", b"", self.screen).decode(errors="ignore")

    def needs_trust(self):
        return "trustthisfolder" in re.sub(r"\s", "", self.text())

    def events(self, name=None):
        if not self.events_file.exists():
            return []
        rows = [json.loads(line) for line in self.events_file.read_text().splitlines()]
        return [row for row in rows if name in (None, row["payload"]["hook_event_name"])]

    def wait(self, name, count, seconds=60):
        end = time.time() + seconds
        while len(self.events(name)) < count and time.time() < end:
            self.pump(0.1)
        return len(self.events(name)) >= count

    def write(self, data):
        while data:
            data = data[os.write(self.fd, data) :]

    def type(self, text):
        for start in range(0, len(text), PIECE_CHARS):
            self.write(text[start : start + PIECE_CHARS].encode())
            self.pump(PIECE_GAP)

    def paste(self, text):
        self.write(b"\x1b[200~" + text.encode() + b"\x1b[201~")
        self.pump(PASTE_GAP)

    def send(self, text):
        self.type(text)
        self.pump(ENTER_DELAY)
        self.write(b"\r")

    def prompts(self):
        return [row["payload"].get("prompt", "") for row in self.events("UserPromptSubmit")]

    def interrupts(self):
        paths = [row["payload"].get("transcript_path") for row in self.events()]
        path = pathlib.Path(paths[-1]) if paths and paths[-1] else None
        rows = [json.loads(line) for line in path.read_text().splitlines()] if path and path.exists() else []
        texts = [json.dumps(row["message"]["content"]) for row in rows if row.get("type") == "user"]
        return sum(INTERRUPT_LINE in text for text in texts)

    def settle(self, seconds=90):
        """Waits until no hook has fired for a few seconds after a Stop."""
        end = time.time() + seconds
        seen, since = -1, time.time()
        while time.time() < end:
            events = self.events()
            if len(events) != seen:
                seen, since = len(events), time.time()
            over = not events or events[-1]["payload"]["hook_event_name"] == "Stop"
            if over and time.time() - since > 3:
                return
            self.pump(0.2)

    def close(self):
        for stop in (signal.SIGTERM, signal.SIGKILL):
            with contextlib.suppress(ProcessLookupError):
                os.kill(self.pid, stop)
            for _ in range(30):
                self.pump(0.1)
                with contextlib.suppress(ChildProcessError):
                    if os.waitpid(self.pid, os.WNOHANG)[0] == 0:
                        continue
                return


def check_receipt_while_idle(claude):
    """a message typed while idle is reported by UserPromptSubmit with its exact text"""
    text = "Reply with only the word ONE."
    claude.send(text)
    return claude.wait("UserPromptSubmit", 1) and claude.prompts()[-1] == text


def check_stop_fires(claude):
    """Stop fires when the turn ends"""
    return claude.wait("Stop", 1)


def check_long_message_is_exact(claude):
    """61 lines typed in 200 character pieces 5 ms apart arrive exact, with no paste wrapper"""
    lines = [f"line {n} with some more words in it to make it long" for n in range(60)]
    text = "\n".join(["Reply with only OK."] + lines)
    prompts = len(claude.prompts())
    claude.send(text)
    return claude.wait("UserPromptSubmit", prompts + 1) and claude.prompts()[-1] == text


def check_picture_path_becomes_a_picture(claude):
    """a picture path pasted between typed words becomes [Image #N] in its place"""
    prompts = len(claude.prompts())
    claude.type("Reply with only OK. ")
    claude.paste(str(pathlib.Path(__file__).resolve().parent.parent / "assets" / "tray.png"))
    claude.send(" is the icon")
    arrived = claude.wait("UserPromptSubmit", prompts + 1)
    return arrived and bool(re.fullmatch(r"Reply with only OK\. \[Image #\d+\] is the icon", claude.prompts()[-1]))


def check_receipt_mid_turn(claude):
    """a message typed while a tool runs is reported before that tool ends"""
    tools = len(claude.events("PreToolUse"))
    claude.send("Run the bash command: sleep 8 . Then reply DONE.")
    if not claude.wait("PreToolUse", tools + 1):
        return False
    claude.pump(1)
    prompts, ended = len(claude.prompts()), len(claude.events("PostToolUse"))
    text = "Also say the word MIDTURN."
    claude.send(text)
    arrived = claude.wait("UserPromptSubmit", prompts + 1, 6)
    return arrived and len(claude.events("PostToolUse")) == ended and claude.prompts()[-1] == text


def check_esc_writes_the_interrupt_line(claude):
    """Esc in the middle of an answer fires no hook and writes the interrupt line"""
    prompts = len(claude.prompts())
    claude.send("Write a 900 word story about a fox. Use no tools.")
    if not claude.wait("UserPromptSubmit", prompts + 1):
        return False
    claude.pump(6)
    events, before = len(claude.events()), claude.interrupts()
    claude.write(ESC)
    claude.pump(2)
    return len(claude.events()) == events and claude.interrupts() == before + 1


CHECKS = [
    check_receipt_while_idle,
    check_stop_fires,
    check_long_message_is_exact,
    check_picture_path_becomes_a_picture,
    check_receipt_mid_turn,
    check_esc_writes_the_interrupt_line,
]


def main(cwd):
    with tempfile.TemporaryDirectory() as box:
        claude = Claude(cwd, box)
        try:
            claude.pump(5)
            if claude.needs_trust():
                print("Claude does not trust this folder yet. Nothing was checked.")
                return 2
            passed = []
            for check in CHECKS:
                claude.settle()
                passed.append(bool(check(claude)))
                print("PASS" if passed[-1] else "FAIL", check.__doc__, flush=True)
            return 0 if all(passed) else 1
        finally:
            claude.close()


if __name__ == "__main__":
    if sys.argv[1:2] == ["--hook"]:
        record_hook(sys.argv[2])
    else:
        sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else os.getcwd()))
