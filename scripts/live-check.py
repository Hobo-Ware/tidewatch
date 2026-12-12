#!/usr/bin/env python3
"""Checks, against the installed Claude Code, the behaviour Tidewatch relies on.

Run it from a folder Claude already trusts: scripts/live-check.py [folder] [--messages 100]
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
import subprocess
import sys
import tempfile
import termios
import time

ESC = b"\x1b"
PIECE_CHARS = 200
PIECE_GAP = 0.005
PASTE_GAP = 0.3
ENTER_DELAY = 0.5
HOOKS = ["UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "Stop"]
ALLOWED_BY_HOOK = "touch allowed-by-hook.txt"
INTERRUPT_LINE = "[Request interrupted by user"
AT_PROMPT_TITLE = "\u2733"


def record_hook(folder):
    payload = json.load(sys.stdin)
    with open(pathlib.Path(folder) / "events.jsonl", "a") as log:
        log.write(json.dumps({"at": time.time(), "payload": payload}) + "\n")
    asks = payload["hook_event_name"] == "PermissionRequest"
    if asks and payload.get("tool_input", {}).get("command") == ALLOWED_BY_HOOK:
        decision = {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}
        print(json.dumps({"hookSpecificOutput": decision}))


def clean_env():
    return {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}


class Claude:
    """One interactive Claude Code in a pty, with every hook logged to a file."""

    def __init__(self, cwd, box, resume=None):
        self.cwd, self.box = cwd, box
        self.events_file = pathlib.Path(box) / "events.jsonl"
        command = " ".join(f"'{part}'" for part in [sys.executable, os.path.abspath(__file__), "--hook", str(box)])
        entry = [{"hooks": [{"type": "command", "command": command}]}]
        settings = pathlib.Path(box) / "settings.json"
        settings.write_text(json.dumps({"hooks": {name: entry for name in HOOKS}}))
        args = ["claude", "--model", "haiku", "--setting-sources", "", "--strict-mcp-config"]
        args += ["--permission-mode", "manual"]
        args += ["--settings", str(settings), "--tools", "Read,Bash"]
        args += ["--allowedTools", "Read,Bash(sleep:*)"]
        args += ["--resume", resume] if resume else []
        env = clean_env()
        env |= {"TERM": "xterm-256color", "CLAUDE_CODE_FORCE_SESSION_PERSISTENCE": "1"}
        self.screen = b""
        self.esc_after = -1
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

    def press_esc(self):
        self.esc_after = len(self.events())
        self.write(ESC)

    def at_prompt(self):
        titles = re.findall(rb"\x1b\]0;([^\x07\x1b]*)", self.screen)
        return bool(titles) and titles[-1].decode(errors="ignore").startswith(AT_PROMPT_TITLE)

    def prompts(self):
        return [row["payload"].get("prompt", "") for row in self.events("UserPromptSubmit")]

    def session(self):
        return self.events()[-1]["payload"]["session_id"]

    def transcript(self):
        paths = [row["payload"].get("transcript_path") for row in self.events()]
        return pathlib.Path(paths[-1]) if paths and paths[-1] else None

    def last_words(self):
        return self.events("Stop")[-1]["payload"].get("last_assistant_message", "")

    def interrupts(self):
        path = self.transcript()
        rows = [json.loads(line) for line in path.read_text().splitlines()] if path and path.exists() else []
        texts = [json.dumps(row["message"]["content"]) for row in rows if row.get("type") == "user"]
        return sum(INTERRUPT_LINE in text for text in texts)

    def settle(self, seconds=90):
        """Waits until no hook has fired for a few seconds after a Stop or an Esc."""
        end = time.time() + seconds
        seen, since = -1, time.time()
        while time.time() < end:
            events = self.events()
            if len(events) != seen:
                seen, since = len(events), time.time()
            over = len(events) in (0, self.esc_after) or events[-1]["payload"]["hook_event_name"] == "Stop"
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
    claude.press_esc()
    claude.pump(2)
    return len(claude.events()) == events and claude.interrupts() == before + 1


def check_early_esc_shows_in_the_title(claude):
    """Esc before the first answer is told by the title alone: its spinner becomes the star"""
    prompts = len(claude.prompts())
    claude.send("Think hard, then write a 600 word story about a hen. Use no tools.")
    if not claude.wait("UserPromptSubmit", prompts + 1):
        return False
    claude.pump(0.4)
    was_at_prompt = claude.at_prompt()
    claude.press_esc()
    claude.pump(1.5)
    return not was_at_prompt and claude.at_prompt()


def check_permission_hook_answers(claude):
    """an allow from the PermissionRequest hook runs the command with no key pressed"""
    made = pathlib.Path(claude.cwd) / "allowed-by-hook.txt"
    made.unlink(missing_ok=True)
    stops = len(claude.events("Stop"))
    claude.send(f"Run exactly this bash command: {ALLOWED_BY_HOOK} . Then reply DONE.")
    ended = claude.wait("Stop", stops + 1, 60)
    asked = len(claude.events("PermissionRequest")) > 0
    there = made.exists()
    made.unlink(missing_ok=True)
    return ended and asked and there


def check_copy_leaves_the_session_alone(claude):
    """a read-only copy answers from the conversation and writes nothing into its session file"""
    path = claude.transcript()
    before = path.read_bytes()
    question = "What was the very first word I asked you to reply with? Answer with that word only."
    command = ["claude", "-p", question, "--resume", claude.session(), "--fork-session"]
    command += ["--no-session-persistence", "--tools", "Read,Grep,Glob", "--strict-mcp-config"]
    command += ["--settings", '{"disableAllHooks":true}', "--output-format", "json", "--model", "haiku"]
    ran = subprocess.run(command, cwd=claude.cwd, env=clean_env(), capture_output=True, text=True, timeout=120)
    answer, after = json.loads(ran.stdout).get("result", ""), path.read_bytes()
    untouched = after.startswith(before) and question.encode() not in after
    if "ONE" not in answer or not untouched:
        print(f"  the copy said {answer[:200]!r}, session file untouched: {untouched}")
    return "ONE" in answer and untouched


def check_resume_keeps_the_conversation(claude):
    """--resume opens the same conversation in a new process"""
    session = claude.session()
    claude.close()
    with tempfile.TemporaryDirectory() as box:
        again = Claude(claude.cwd, box, resume=session)
        try:
            again.pump(6)
            again.send("What was the very first word I asked you to reply with? Answer with that word only.")
            return again.wait("Stop", 1) and "ONE" in again.last_words() and again.session() == session
        finally:
            again.close()


def hundred(claude, count):
    """Sends `count` messages: idle, long, mid-turn and after Esc. Each must get exactly one receipt."""
    sent = []
    for n in range(count):
        kind = ["idle", "long", "mid-turn", "after Esc"][n % 4]
        filler = "".join(f"\nfiller line {i} of message {n}" for i in range(20)) if kind == "long" else ""
        text = f"Message {n}: reply with only OK.{filler}"
        claude.settle()
        if kind in ("mid-turn", "after Esc"):
            prompts = len(claude.prompts())
            sent.append(f"Message {n} start: write 150 words about rain. Use no tools.")
            claude.send(sent[-1])
            claude.wait("UserPromptSubmit", prompts + 1, 20)
            claude.pump(1.5)
            if kind == "after Esc":
                claude.write(ESC)
                claude.pump(1)
        claude.send(text)
        sent.append(text)
        end = time.time() + 20
        while text not in claude.prompts() and time.time() < end:
            claude.pump(0.1)
        got = claude.prompts().count(text)
        if got != 1:
            print(f"FAIL message {n} ({kind}): {got} receipts", flush=True)
    claude.settle()
    good = sum(claude.prompts().count(text) == 1 for text in sent)
    extra = len(claude.prompts()) - len(sent)
    passed = good == len(sent) and extra == 0
    print("PASS" if passed else "FAIL", f"{good} of {len(sent)} messages got exactly one receipt, {extra} extra")
    return passed


CHECKS = [
    check_receipt_while_idle,
    check_stop_fires,
    check_long_message_is_exact,
    check_picture_path_becomes_a_picture,
    check_receipt_mid_turn,
    check_esc_writes_the_interrupt_line,
    check_early_esc_shows_in_the_title,
    check_permission_hook_answers,
    check_copy_leaves_the_session_alone,
    check_resume_keeps_the_conversation,
]


def main(cwd, count):
    with tempfile.TemporaryDirectory() as box:
        claude = Claude(cwd, box)
        try:
            claude.pump(5)
            if claude.needs_trust():
                print("Claude does not trust this folder yet. Nothing was checked.")
                return 2
            if count:
                return 0 if hundred(claude, count) else 1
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
        words = sys.argv[1:]
        count = int(words.pop(words.index("--messages") + 1)) if "--messages" in words else 0
        folders = [word for word in words if word != "--messages"]
        sys.exit(main(folders[0] if folders else os.getcwd(), count))
