"""Optional local document links for tmux-open-hints. Uses only Python's stdlib."""

from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time
from typing import Callable, Optional
from urllib.parse import unquote

OPTION = "@jump-agent-links"
MAX_TAIL = 64 * 1024
RENDER_DELAYS = (0, 0.08, 0.2)
# Keep the original wire timestamp so existing panes remain usable. After
# this deadline the reader checks the file again before offering a hint.
FRESH_FOR = 15 * 60
TTL = 24 * 60 * 60
MAX_OPTION = 8192
# Only simple inline document links. Ignore images, code, and remote destinations.
LINK = re.compile(
    r"(?<![!\\])\[([^\[\]\r\n]{1,180})\]\("
    r"(<[^<>\r\n]+>|(?:[^()<>\r\n]|\([^()<>\r\n]*\))+)\)"
)
SCHEME = re.compile(r"[a-zA-Z][a-zA-Z0-9+.-]*:")
# Select a viewer only after a file has qualified for a hint. Other files
# go to EDITOR, including source code and names without a suffix.
DESKTOP_DOCUMENTS = frozenset(
    ".html .htm .png .jpg .jpeg .gif .webp .pdf .csv .tsv .txt .md .json "
    ".xlsx .docx .pptx .svg .mp4 .mov .webm .wav .mp3".split()
)


@dataclass(frozen=True)
class Adapter:
    """Agent-specific foreground command and completed-message extraction."""

    pattern: str
    reply: Callable[[dict], Optional[str]]
    direct_only: bool = False


def message_field(event_key, event_name, field):
    def extract(event):
        if event.get(event_key) != event_name:
            return None
        # An empty answer is a completed turn. An unrelated event is not.
        return event.get(field) or ""
    return extract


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


stop_reply = message_field("hook_event_name", "Stop", "last_assistant_message")
assistant_reply = message_field("type", "assistant", "text")
ADAPTERS = {
    "codex": Adapter(r"codex", stop_reply),
    "claude": Adapter(r"claude|claude-code|\d+\.\d+\.\d+", stop_reply),
    "agy": Adapter(r"agy", agy_reply),
    "gemini": Adapter(r"gemini|gemini-cli", message_field("hook_event_name", "AfterAgent", "prompt_response")),
    "cursor": Adapter(r"agent|cursor-agent", message_field("hook_event_name", "afterAgentResponse", "text")),
    "opencode": Adapter(r"opencode", assistant_reply),
}


def adapter_for(agent, expected_command=None):
    if agent != "generic":
        return ADAPTERS.get(agent)
    # A custom client must identify its own pane. Never infer ownership
    # from a common runtime name such as node.
    if not re.fullmatch(r"[a-zA-Z0-9_.+-]{1,128}", expected_command or ""):
        return None
    return Adapter(re.escape(expected_command), assistant_reply, direct_only=True)


def markdown_links(message):
    """Yield inline links and quote context, without interpreting file paths."""
    fence = None
    for line in message.splitlines():
        marker = line.lstrip()[:3]
        if marker in ("```", "~~~"):
            fence = None if marker == fence else fence or marker
            continue
        if fence or line.startswith(("    ", "\t")):
            continue
        quoted = line.lstrip().startswith(">")
        for match in LINK.finditer(re.sub(r"`[^`]*`", "", line)):
            label, destination = match.groups()
            if destination.startswith("<"):
                destination = destination[1:-1]
            yield label, destination, quoted


def decode_path(destination):
    """Decode a local Markdown destination without touching the filesystem."""
    if destination.startswith("file:///"):
        destination = destination[len("file://"):]
    elif SCHEME.match(destination):
        return None
    try:
        decoded = unquote(destination, errors="strict")
    except UnicodeDecodeError:
        return None
    if (not decoded.isprintable() or decoded.startswith(("//", "~", "#", "?"))
            or (decoded.startswith("/") and not destination.startswith("/"))
            or SCHEME.match(decoded)):
        return None
    return Path(decoded)


def relative_path(path, cwd):
    """Resolve relative links only inside the directory of the agent."""
    if not cwd or not Path(cwd).is_absolute() or ".." in path.parts:
        return None
    base = Path(cwd)
    try:
        # A symlink in a relative path must not lead outside the project.
        (base / path.parent).resolve(strict=True).relative_to(base.resolve(strict=True))
    except (OSError, RuntimeError, ValueError):
        return None
    return base / path


def document_uri(path):
    if path is None or not str(path).isprintable() or str(path).startswith("//"):
        return None
    try:
        mode = path.lstat().st_mode
    except (ValueError, OSError):
        return None
    if stat.S_ISREG(mode) and not mode & 0o111:
        return path.as_uri()
    return None


def documents(message, cwd=None, *, fallback_cwd=None):
    """Resolve unambiguous labels. Consult the pane at most once, on demand."""
    found = {}
    for label, destination, quoted in markdown_links(message):
        if label in found or not label.strip() or not label.isprintable():
            found[label] = None
            continue
        found[label] = None
        path = decode_path(destination)
        if path is None:
            continue
        if not path.is_absolute():
            if quoted:
                continue
            if cwd is None and fallback_cwd is not None:
                cwd = fallback_cwd()
                fallback_cwd = None
            path = relative_path(path, cwd)
        found[label] = document_uri(path)
    return {label: uri for label, uri in found.items() if uri}


def tmux(*args):
    return subprocess.check_output(
        ["tmux", "-u", *args], stderr=subprocess.DEVNULL, timeout=1, encoding="utf-8"
    ).rstrip("\n")


def pane_directory(pane):
    try:
        return tmux("display-message", "-p", "-t", pane, "#{pane_current_path}")
    except (OSError, subprocess.SubprocessError, UnicodeError):
        # Only relative links need the working directory.
        return None


def pane_candidates(adapter, rows):
    candidates = set()
    for row in rows:
        pane, _, details = row.partition(" ")
        command, _, mode = details.rpartition(" ")
        if mode in ("0", "copy-mode") and re.fullmatch(adapter.pattern, command):
            candidates.add((pane, command))
    return candidates


def codex_candidates(rows, active, cwd, links):
    """Identify a first linked reply even if the user switched windows."""
    project = os.path.realpath(cwd)
    nearby = set()
    for pane, command in pane_candidates(ADAPTERS["codex"], rows):
        path = pane_directory(pane)
        if path and os.path.realpath(path) == project:
            nearby.add((pane, command))

    # A single active pane already gets a reply check, including offscreen links.
    if not nearby or (len(nearby) == 1 and nearby <= active):
        return nearby
    expected = list(links)
    for delay in RENDER_DELAYS:
        time.sleep(delay)
        matches = set()
        for pane, command in nearby:
            raw = tmux("capture-pane", "-epJ", "-t", pane)
            if matching_labels(links, raw) == expected:
                matches.add((pane, command))
        if matches:
            return matches
    return active & nearby


def target(adapter, token, cwd=None, links=None):
    # Prefer the launching pane. A shared CLI server may inherit a dead pane ID.
    fmt = "#{pane_id} #{pane_current_command} #{?pane_in_mode,#{pane_mode},0}"
    source = os.environ.get("TMUX_PANE")
    rows = tmux("list-panes", "-a", "-F", fmt).splitlines()
    exact = [row for row in rows if row.partition(" ")[0] == source]
    if not exact and adapter.direct_only:
        return None
    if not exact:
        # A shared server can finish a turn after the user switches windows.
        # Match the session inside tmux without reading other panes' links.
        known = "#{m:* " + token + " *,#{@jump-agent-links}}"
        exact = tmux("list-panes", "-a", "-f", known, "-F", fmt).splitlines()
    if exact:
        candidates = pane_candidates(adapter, exact)
    else:
        clients = tmux("list-clients", "-F", fmt).splitlines()
        candidates = pane_candidates(adapter, clients)
        if adapter is ADAPTERS["codex"] and cwd and links and len(links) > 1:
            candidates = codex_candidates(rows, candidates, cwd, links)
    if len(candidates) == 1:
        return candidates.pop()
    return None


def style_after(underline, italic, params):
    """Keep link underlines distinct from italic headings and color values."""
    fields = iter(params.split(";"))
    for field in fields:
        if field in ("", "0"):
            underline = italic = False
        elif field in ("3", "23"):
            italic = field == "3"
        elif field in ("24", "4:0"):
            underline = False
        elif field in ("4", "21", "4:1", "4:2", "4:3", "4:4", "4:5"):
            underline = True
        elif field in ("38", "48", "58"):
            count = {"2": 3, "5": 1}.get(next(fields, None))
            if count is None or any(next(fields, None) is None for _ in range(count)):
                return False, False
    return underline, italic


# Match the same control sequences as src/scan.rs. A native OSC 8 link
# already has a destination and cannot identify a recovered label.
ESCAPES = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\]8;[^;\x07\x1b]*;([^\x07\x1b]*)(?:\x07|\x1b\\))")


def styled_runs(raw):
    """Split a tmux capture into text runs with uniform terminal attributes."""
    underline = italic = linked = False
    end = 0
    for match in ESCAPES.finditer(raw):
        if match.start() > end:
            yield raw[end:match.start()], underline, italic, linked
        if match[1] is not None:
            linked = bool(match[1])
        escape = match[0]
        if escape.startswith("\x1b[") and escape.endswith("m"):
            underline, italic = style_after(underline, italic, escape[2:-1])
        else:
            underline = italic = False
        end = match.end()
    if end < len(raw):
        yield raw[end:], underline, italic, linked


def underlined_labels(raw):
    """An italic heading needs a separate underline after its marker."""
    heading = False
    for text, underline, italic, linked in styled_runs(raw):
        if not linked and underline and (not italic or heading):
            label = text.partition("\n")[0]
            if label:
                yield label
        if "\n" in text:
            heading = False
        if not linked and italic and not underline and re.match(r"^\s*#{1,6} ", text.rsplit("\n", 1)[-1]):
            heading = True


def matching_labels(links, raw):
    return [s for s in underlined_labels(raw) if s in links]


def in_reply(message, links, raw):
    """Verify a shared server's active pane even if the label scrolled away."""
    matches = matching_labels(links, raw)
    if len(links) > 1 and matches == list(links):
        return True

    # Compare fragments of prose, not Markdown formatting or terminal wraps.
    # No part of the surrounding reply is stored.
    def words(text):
        return re.sub(r"[\W_]+", "", text)

    screen = words(ESCAPES.sub("", raw))
    minimum = 6 if matches else 24
    for line in message.splitlines():
        if LINK.search(line):
            # Compare the displayed sentence, but require evidence beyond
            # the label itself. Removing the label would join unrelated words.
            if matches and len(words(LINK.sub("", line))) >= minimum:
                rendered = words(LINK.sub(r"\1", line))
                if rendered in screen:
                    return True
            continue
        text = words(line)
        if len(text) >= minimum and text in screen:
            return True
        if len(text) > 48 and any(text[i:i + 32] in screen for i in range(0, len(text) - 31, 16)):
            return True
    return False


@dataclass(frozen=True)
class LinkOption:
    """The @jump-agent-links format is shared with src/link_protocol.rs."""

    command: str
    token: str
    now: int

    def _within_ttl(self, timestamp):
        if not re.fullmatch(r"[0-9]{1,12}", timestamp):
            return False
        created = int(timestamp) - FRESH_FOR
        return created >= 0 and 0 <= self.now - created < TTL

    def recent(self, previous):
        """Keep complete, unexpired groups for this command and conversation."""
        if len(previous) > MAX_OPTION or not previous.isascii():
            return
        for index, group in enumerate(previous.split("|")):
            fields = group.split()
            if (len(fields) < 3 or fields[0] != self.command or fields[2] != self.token
                    or not self._within_ttl(fields[1])):
                if index == 0:
                    return
                continue
            if len(fields) > 3:
                yield group

    def encode(self, links, history):
        # Keep an empty first group when only older replies have links.
        header = f"{self.command} {self.now + FRESH_FOR} {self.token}"
        value = header
        for label, uri in links.items():
            # Older readers ignore the edit: prefix instead of passing an
            # unfamiliar file type to the desktop's default handler.
            route = "" if Path(uri).suffix.lower() in DESKTOP_DOCUMENTS else "edit:"
            field = f" {label.encode().hex()}={route}{uri}"
            if len(value) + len(field) <= MAX_OPTION:
                value += field
        for group in history:
            if len(value) + 1 + len(group) > MAX_OPTION:
                break
            value += "|" + group
        return value if value != header else ""


def verify_reply(pane, message, links):
    """Allow the CLI to finish rendering before checking an unknown pane."""
    if not links:
        return False
    for delay in RENDER_DELAYS:
        time.sleep(delay)
        if in_reply(message, links, tmux("capture-pane", "-epJ", "-t", pane)):
            return True
    return False


def update(agent, event, expected_command=None):
    adapter = adapter_for(agent, expected_command)
    if adapter is None or not os.environ.get("TMUX"):
        return
    message = adapter.reply(event)
    session = event.get("session_id") or event.get("conversationId") or event.get("conversation_id")
    if not isinstance(message, str) or not isinstance(session, str) or not session:
        return
    token = hashlib.sha256(session.encode()).hexdigest()[:16]
    save_reply(adapter, token, message, event.get("cwd"))


def save_reply(adapter, token, message, cwd=None):
    if not isinstance(cwd, str) or not os.path.isabs(cwd):
        cwd = None
    links = documents(message, cwd) if cwd and adapter is ADAPTERS["codex"] else None
    owner = target(adapter, token, cwd, links)
    if not owner:
        return
    pane, command = owner
    previous = tmux("show-options", "-pqv", "-t", pane, OPTION)
    option = LinkOption(command, token, int(time.time()))
    history = list(option.recent(previous))
    if links is None:
        links = documents(message, cwd, fallback_cwd=lambda: pane_directory(pane))
    # Never attach an unseen reply to an arbitrary active pane.
    direct = pane == os.environ.get("TMUX_PANE")
    if not direct and not history and not verify_reply(pane, message, links):
        return
    # The user can scroll back later. Visibility and uniqueness are checked
    # against the selected viewport by the plugin, including on dispatch.
    value = option.encode(links, history)
    if value == previous or target(adapter, token, cwd, links) != owner:
        return
    if tmux("show-options", "-pqv", "-t", pane, OPTION) != previous:
        return
    if value:
        tmux("set-option", "-p", "-t", pane, OPTION, value)
    elif previous:
        tmux("set-option", "-pu", "-t", pane, OPTION)


if __name__ == "__main__":
    try:
        if len(sys.argv) == 2:
            update(sys.argv[1], json.load(sys.stdin))
        elif len(sys.argv) == 3 and sys.argv[1] == "--command":
            update("generic", json.load(sys.stdin), sys.argv[2])
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, AttributeError):
        pass
    print('{"decision":"stop"}' if sys.argv[1:] == ["agy"] else "{}")
