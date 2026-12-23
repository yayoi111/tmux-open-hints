"""Optional local document links for tmux-open-hints. Uses only Python's stdlib."""

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time
from urllib.parse import unquote

OPTION = "@jump-agent-links"
MAX_TAIL = 64 * 1024
# Only simple inline document links. Ignore images, code, and remote destinations.
LINK = re.compile(
    r"(?<![!\\])\[([^\[\]\r\n]{1,180})\]\((?:file://)?(/(?:[^()\r\n]|\([^()\r\n]*\))+)\)"
)
DOCUMENTS = frozenset(
    ".html .htm .png .jpg .jpeg .gif .webp .pdf .csv .tsv .txt .md .json "
    ".xlsx .docx .pptx .svg .mp4 .mov .webm .wav .mp3".split()
)
COMMANDS = {
    "codex": r"codex",
    "claude": r"claude|claude-code|\d+\.\d+\.\d+",
    "agy": r"agy",
    "gemini": r"gemini|gemini-cli",
    "cursor": r"agent|cursor-agent",
    "opencode": r"opencode",
}


def agy_reply(event):
    """Only the CLI's current conversation can supply a transcript."""
    conversation = event.get("conversationId", "")
    if (event.get("hookEventName") != "Stop" or event.get("fullyIdle") is not True
            or event.get("terminationReason") != "NO_TOOL_CALL"
            or not re.fullmatch(r"[\da-fA-F]{8}(?:-[\da-fA-F]{4}){3}-[\da-fA-F]{12}", conversation)
            or event.get("rootConversationId") not in (None, "", conversation)):
        return None
    relative = (Path(".gemini/antigravity-cli/brain") / conversation
                / ".system_generated/logs/transcript.jsonl")
    path = Path.home() / relative
    if Path(event.get("transcriptPath", "")).expanduser() != path:
        return None
    if path.resolve() != Path.home().resolve() / relative or not path.is_file():
        return None
    with path.open("rb") as stream:
        start = max(0, os.fstat(stream.fileno()).st_size - MAX_TAIL)
        stream.seek(start)
        lines = stream.read(MAX_TAIL).splitlines()
    for line in reversed(lines[1 if start else 0:]):
        if not line.strip():
            continue
        step = json.loads(line)
        if step.get("type") in ("USER_INPUT", "USER_MESSAGE"):
            break
        if step.get("type") == "PLANNER_RESPONSE":
            if step.get("source") != "MODEL" or step.get("status") != "DONE" or step.get("tool_calls"):
                return ""
            return step.get("content") or ""
    return ""


def reply(agent, event):
    if agent in ("claude", "codex") and event.get("hook_event_name") == "Stop":
        return event.get("last_assistant_message") or ""
    if agent == "agy":
        return agy_reply(event)
    if agent == "gemini" and event.get("hook_event_name") == "AfterAgent":
        return event.get("prompt_response") or ""
    if agent == "cursor" and event.get("hook_event_name") == "afterAgentResponse":
        return event.get("text") or ""
    if agent in ("opencode", "generic") and event.get("type") == "assistant":
        return event.get("text") or ""
    return None


def documents(message):
    found = {}
    fence = None
    for line in message.splitlines():
        marker = line.lstrip()[:3]
        if marker in ("```", "~~~"):
            fence = None if marker == fence else fence or marker
            continue
        if fence or line.startswith(("    ", "\t")):
            continue
        for match in LINK.finditer(re.sub(r"`[^`]*`", "", line)):
            label, destination = match.groups()
            if label in found:
                found[label] = None
                continue
            found[label] = None
            path = Path(unquote(destination, errors="strict"))
            if (not label.strip() or not label.isprintable() or not str(path).isprintable()
                    or str(path).startswith("//") or path.suffix.lower() not in DOCUMENTS):
                continue
            try:
                mode = path.lstat().st_mode
            except (ValueError, OSError):
                continue
            if stat.S_ISREG(mode) and not mode & 0o111:
                found[label] = path.as_uri()
    return {label: uri for label, uri in found.items() if uri}


def tmux(*args):
    return subprocess.check_output(
        ["tmux", *args], stderr=subprocess.DEVNULL, timeout=1, encoding="utf-8"
    ).rstrip("\n")


def target(agent, expected_command=None):
    # Prefer the launching pane. A shared CLI server may inherit a dead pane ID.
    fmt = "#{pane_id} #{pane_current_command} #{pane_in_mode}"
    source = os.environ.get("TMUX_PANE")
    rows = tmux("list-panes", "-a", "-F", fmt).splitlines()
    exact = [row for row in rows if row.split()[0] == source]
    if agent == "generic":
        # A custom client must identify its own pane. Never guess another
        # pane based on a common runtime name such as node.
        if not exact or not re.fullmatch(r"[a-zA-Z0-9_.+-]{1,128}", expected_command or ""):
            return None
        pattern = re.escape(expected_command)
    else:
        pattern = COMMANDS[agent]
    if not exact:
        rows = tmux("list-clients", "-F", fmt).splitlines()
    candidates = set()
    for row in exact or rows:
        pane, command, mode = row.split(" ", 2)
        if mode == "0" and re.fullmatch(pattern, command):
            candidates.add((pane, command))
    if len(candidates) == 1:
        return candidates.pop()
    return None


def update(agent, event, expected_command=None):
    if (agent not in COMMANDS and agent != "generic") or not os.environ.get("TMUX"):
        return
    owner = target(agent, expected_command)
    if not owner:
        return
    message = reply(agent, event)
    if not isinstance(message, str):
        return
    pane, command = owner
    session = event.get("session_id") or event.get("conversationId") or event.get("conversation_id")
    if not session:
        return
    token = hashlib.sha256(session.encode()).hexdigest()[:16]
    direct = pane == os.environ.get("TMUX_PANE")
    previous = tmux("show-options", "-pqv", "-t", pane, OPTION).split()
    # A background reply must not clear a foreground conversation's links.
    if previous and (direct or previous[2:3] == [token]):
        tmux("set-option", "-pu", "-t", pane, OPTION)
    links = documents(message)
    if not links:
        return
    # Wait briefly for the CLI to finish painting. Inspect only the target's
    # current screen. The plugin verifies the underlines again at selection.
    for delay in (0, 0.08, 0.2):
        time.sleep(delay)
        raw = tmux("capture-pane", "-epJ", "-t", pane)
        visible = re.findall(
            r"\x1b\[(?:0;)?4m(?:\x1b\[(?:3[0-79]|9[0-7]|38;[0-9;:]+)m)*([^\x1b\r\n]+)", raw
        )
        if all(label in visible for label in links):
            break
    if not direct:
        # A shared server's pane ID may be stale. Require the complete set
        # of labels in order, plus surrounding text for a single label.
        if [s for s in visible if s in links] != list(links):
            return
        if len(links) == 1:
            plain = re.sub(r"\x1b\[[0-9;:]*m", "", raw)
            context = LINK.sub("", message)
            if not any(s.strip() in plain for s in context.splitlines() if len(s.strip()) >= 6):
                return
    records = [label.encode().hex() + "=" + uri for label, uri in links.items()
               if visible.count(label) == 1]
    if not records or target(agent, expected_command) != owner:
        return
    # Only URI-encoded paths and hex labels enter tmux. No transcript is stored.
    value = " ".join([command, str(int(time.time()) + 900), token, *records])
    if len(value) <= 8192:
        tmux("set-option", "-p", "-t", pane, OPTION, value)


if __name__ == "__main__":
    try:
        if len(sys.argv) == 2:
            update(sys.argv[1], json.load(sys.stdin))
        elif len(sys.argv) == 3 and sys.argv[1] == "--command":
            update("generic", json.load(sys.stdin), sys.argv[2])
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, AttributeError):
        pass
    print('{"decision":"stop"}' if sys.argv[1:] == ["agy"] else "{}")
