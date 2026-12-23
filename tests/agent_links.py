"""Offline checks for hook input, local files, and pane ownership."""

import json
import os
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch

bridge = runpy.run_path("scripts/agent-links.py")
documents = bridge["documents"]
reply = bridge["reply"]


class AgentLinks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        env = patch.dict(os.environ, HOME=tmp.name, TMUX="test", TMUX_PANE="%42")
        env.start()
        self.addCleanup(env.stop)
        self.file = self.home / "demo file.html"
        self.file.touch()
        self.message = f"[Demo]({self.file})"

    def test_local_documents_only(self):
        self.assertEqual(documents(self.message), {"Demo": self.file.as_uri()})
        self.assertEqual(documents(f"[Demo]({self.file.as_uri()})"), documents(self.message))
        for msg in [self.message * 2, "!" + self.message, "`" + self.message + "`",
                    "```\n" + self.message + "\n```", "[Demo](https://example.org)",
                    "[Demo](//remote/a.html)", f"[Demo]({self.home}/missing.txt)"]:
            self.assertEqual(documents(msg), {})
        symlink = self.home / "link.html"
        symlink.symlink_to(self.file)
        self.assertEqual(documents(f"[Link]({symlink})"), {})
        self.file.chmod(0o700)
        self.assertEqual(documents(self.message), {})

    def test_shared_server_rejects_ambiguous_and_unrelated_panes(self):
        target = bridge["target"]
        with patch.dict(target.__globals__, tmux=lambda *args: "%1 codex 0\n%2 codex 0"):
            self.assertIsNone(target("codex"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 sh 0\n%2 codex 0"):
            self.assertIsNone(target("codex"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 2.1.357 0"):
            self.assertEqual(target("claude"), ("%42", "2.1.357"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 codex 1"):
            self.assertIsNone(target("codex"))

    def test_unsupported_events_and_optional_adapters(self):
        self.assertIsNone(reply("codex", {"hook_event_name": "UserPromptSubmit"}))
        self.assertIsNone(reply("claude", {"hook_event_name": "StopFailure"}))
        self.assertEqual(reply("cursor", {"hook_event_name": "afterAgentResponse", "text": "A"}), "A")
        self.assertEqual(reply("opencode", {"type": "assistant", "text": "B"}), "B")

    def test_custom_commands_require_the_exact_pane_and_literal_name(self):
        target = bridge["target"]
        self.assertIsNone(reply("generic", {"type": "user", "text": "C"}))
        self.assertEqual(reply("generic", {"type": "assistant", "text": "C"}), "C")
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 term.cli 0\n%7 node 0"):
            self.assertEqual(target("generic", "term.cli"), ("%42", "term.cli"))
            for name in [None, "node", ".*", "term.cli;id", "term.cli 0", "termXcli"]:
                self.assertIsNone(target("generic", name))
        with patch.dict(target.__globals__, tmux=lambda *args: "%7 term.cli 0"):
            self.assertIsNone(target("generic", "term.cli"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 termXcli 0"):
            self.assertIsNone(target("generic", "term.cli"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 term.cli 1"):
            self.assertIsNone(target("generic", "term.cli"))

    def test_agy_reads_only_the_current_completed_turn(self):
        cid = "ae62c053-44fe-4a93-beca-789b15c6488e"
        path = self.home / ".gemini/antigravity-cli/brain" / cid / ".system_generated/logs/transcript.jsonl"
        path.parent.mkdir(parents=True)
        event = dict(hookEventName="Stop", fullyIdle=True, terminationReason="NO_TOOL_CALL",
                     conversationId=cid, transcriptPath=str(path))
        line = json.dumps(dict(type="PLANNER_RESPONSE", status="DONE", source="MODEL", content=self.message))
        path.write_text(line + "\n")
        self.assertEqual(reply("agy", event), self.message)
        for change in [dict(fullyIdle=False), dict(rootConversationId="other"),
                       dict(terminationReason="ERROR"), dict(transcriptPath=str(self.file))]:
            self.assertIsNone(reply("agy", dict(event, **change)))
        for end in ['{"type":"USER_INPUT"}', '{"type":"PLANNER_RESPONSE","tool_calls":[{}]}',
                    json.dumps({"type": "GENERIC", "content": "x" * 70000})]:
            path.write_text(line + "\n" + end + "\n")
            self.assertEqual(reply("agy", event), "")
        path.unlink()
        path.symlink_to(self.file)
        self.assertIsNone(reply("agy", event))


if __name__ == "__main__":
    unittest.main()
