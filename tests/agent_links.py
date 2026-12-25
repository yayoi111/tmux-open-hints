"""Offline checks for hook input, local files, and pane ownership."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

bridge = runpy.run_path("scripts/agent-links.py")
documents = bridge["documents"]
adapter_for = bridge["adapter_for"]
LinkOption = bridge["LinkOption"]
target = bridge["target"]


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
        self.assertEqual(documents("[Invalid](/%FF.html) " + self.message), documents(self.message))
        for msg in [self.message * 2, "!" + self.message, "`" + self.message + "`",
                    "```\n" + self.message + "\n```", "[Demo](https://example.org)",
                    "[Demo](//remote/a.html)", f"[Demo]({self.home}/missing.txt)"]:
            self.assertEqual(documents(msg), {})
        symlink = self.home / "link.html"
        symlink.symlink_to(self.file)
        self.assertEqual(documents(f"[Link]({symlink})"), {})
        self.file.chmod(0o700)
        self.assertEqual(documents(self.message), {})

    def test_source_links_do_not_require_a_known_extension(self):
        for name in ["agent-links.py", "lib.rs", "settings.toml", "series.patch",
                     "Makefile", "Dockerfile", ".gitignore", "source.unknown"]:
            path = self.home / name
            path.touch()
            message = f"[Source]({path})"
            self.assertEqual(documents(message), {"Source": path.as_uri()})
            record = LinkOption("codex", "thread", 10000).encode(documents(message), [])
            self.assertTrue(record.endswith("=edit:" + path.as_uri()))
            path.chmod(0o755)
            self.assertEqual(documents(message), {})
        self.assertEqual(documents(f"[Directory]({self.home})"), {})

    def test_angle_destinations_use_the_same_local_file_checks(self):
        for dest in [str(self.file), self.file.as_uri(), "./demo%20file.html"]:
            self.assertEqual(documents(f"### [Demo](<{dest}>)", self.home),
                             {"Demo": self.file.as_uri()})
        sub = self.home / "sub"
        sub.mkdir()
        for dest in ["<../demo file.html>", "<..%2Fdemo file.html>", "<https://example.org>",
                     "<file://remote/doc>", f"<{self.file}", f"{self.file}>", f"<<{self.file}>>"]:
            self.assertEqual(documents(f"[Demo]({dest})", sub), {})
        path = self.home / "report (final.html"
        path.touch()
        self.assertEqual(documents(f"[Demo](<{path}>)"), {"Demo": path.as_uri()})
        self.assertEqual(documents(f"[Demo](<{self.file}>) " + self.message), {})
        self.file.chmod(0o700)
        self.assertEqual(documents(f"[Demo](<{self.file}>)"), {})

    def test_separately_underlined_link_in_an_italic_heading(self):
        labels = bridge["underlined_labels"]
        label = "\U0001f4ca API dashboard"
        prefix = "\033[1;3m\033[38;2;194;134;63m### "
        link = "\033[4m\033[38;2;99;168;248m" + label + "\033[0m"
        raw = "Latest rankings\n  " + prefix + link
        message = f"Latest rankings\n### [{label}](<{self.file}>)"
        self.assertEqual(list(labels(raw)), [label])
        self.assertTrue(bridge["in_reply"](message, documents(message), raw))

    def test_label_styles_match_the_rust_reader(self):
        for case in Path("tests/label-styles.txt").read_text().splitlines():
            expected, _, escaped = case.partition("|")
            raw = escaped.replace("\\e", "\033").replace("\\n", "\n")
            self.assertEqual(list(bridge["underlined_labels"](raw)), expected.split(), case)

    def test_relative_markdown_uses_the_agent_directory(self):
        path = self.home / ".local" / "report file.html"
        path.parent.mkdir()
        path.touch()
        message = "**[Storage report](.local/report%20file.html)**"
        self.assertEqual(documents(message, self.home), {"Storage report": path.as_uri()})
        self.assertEqual(documents(message), {})
        self.assertEqual(documents(message, "."), {})
        self.assertEqual(documents("[Demo](demo file.html)", self.home), documents(self.message))
        for link in ["https://example.org/doc", "file://remote/doc", "//remote/doc",
                     "mailto:user@example.org", "file:relative", "file://%2Fremote/doc",
                     "%2Ftmp/secret"]:
            self.assertIsNone(bridge["decode_path"](link))
        for link in ["../outside", "..%2Foutside", "%2e%2e/outside"]:
            self.assertIsNone(bridge["relative_path"](bridge["decode_path"](link), self.home))
        self.assertEqual(documents("> " + message, self.home), {})
        subdir = self.home / "subdir"
        subdir.mkdir()
        (subdir / "outside").symlink_to(self.home)
        self.assertEqual(documents("[Demo](outside/demo file.html)", subdir), {})

    def test_agent_cwd_takes_priority_over_the_hook_process(self):
        update = bridge["update"]
        event = dict(hook_event_name="Stop", session_id="thread", cwd=str(self.home),
                     last_assistant_message="**[Output](./demo%20file.html)**")
        calls = Mock(side_effect=["%42 codex 0", "", "%42 codex 0", "", ""])
        with patch.dict(update.__globals__, tmux=calls):
            update("codex", event)
        self.assertIn(self.file.as_uri(), calls.call_args.args[-1])

    def test_missing_pane_directory_preserves_absolute_links(self):
        update = bridge["update"]
        event = dict(hook_event_name="Stop", session_id="thread",
                     last_assistant_message=self.message + " [Other](report.html)")
        calls = Mock(side_effect=["%42 codex 0", "", subprocess.TimeoutExpired("tmux", 1),
                                  "%42 codex 0", "", ""])
        with patch.dict(update.__globals__, tmux=calls):
            update("codex", event)
        self.assertIn(self.file.as_uri(), calls.call_args.args[-1])
        self.assertNotIn("report.html", calls.call_args.args[-1])

    def test_pane_directory_is_lazy_and_only_consulted_once(self):
        lookup = Mock(return_value=self.home)
        body = self.message + " [Site](<https://example.org>) " + "`[Code](notes.txt)`"
        self.assertEqual(documents(body, fallback_cwd=lookup), documents(self.message))
        lookup.assert_not_called()
        links = documents(body + " [Also](<demo file.html>) [Third](missing)", fallback_cwd=lookup)
        self.assertEqual(links, {"Demo": self.file.as_uri(), "Also": self.file.as_uri()})
        lookup.assert_called_once_with()

    def test_bold_underlined_labels_verify_the_reply(self):
        raw = "\033[1;4m\033[38;2;99;168;248mDemo\n\033[0m"
        self.assertTrue(bridge["in_reply"]("Output files\n**" + self.message + "**",
                                         documents(self.message), "Output files\n" + raw))

    def test_shared_server_rejects_ambiguous_and_unrelated_panes(self):
        with patch.dict(target.__globals__, tmux=lambda *args: "%1 codex 0\n%2 codex 0"):
            self.assertIsNone(target(adapter_for("codex"), "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 sh 0\n%2 codex 0"):
            self.assertIsNone(target(adapter_for("codex"), "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 2.1.357 0"):
            self.assertEqual(target(adapter_for("claude"), "thread"), ("%42", "2.1.357"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 codex 1"):
            self.assertIsNone(target(adapter_for("codex"), "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 codex copy-mode"):
            self.assertEqual(target(adapter_for("codex"), "thread"), ("%42", "codex"))

    def test_first_codex_links_in_a_background_window(self):
        update = bridge["update"]
        (self.home / "notes.md").touch()
        message = "- [性能レポート](./demo%20file.html)\n- [計測メモ](./notes.md)"
        event = dict(hook_event_name="Stop", session_id="new", cwd=str(self.home),
                     last_assistant_message=message)
        first = "  • \033[4m\033[38;2;99;168;248m性能レポート\033[0m"
        second = "  • \033[4m計測メモ\033[0m"
        rendered = first + "\n" + second
        self.assertEqual(list(documents(message, self.home)), ["性能レポート", "計測メモ"])

        def run(background, active="", changed=False):
            captures = []
            writes = []

            def tmux(*args):
                if args[0] == "list-panes":
                    if "-f" in args:
                        return ""
                    return "%1 codex 0\n%2 codex 0\n%3 codex 0\n%4 sh 0\n%1 codex 0"
                if args[0] == "list-clients":
                    return "%2 codex 0"
                pane = args[args.index("-t") + 1]
                if args[0] == "display-message":
                    return str(self.home / "other" if pane == "%3" else self.home)
                if args[0] == "capture-pane":
                    self.assertIn(pane, ("%1", "%2"))
                    captures.append(pane)
                    if pane == "%2":
                        return rendered if changed and captures.count(pane) > 1 else active
                    return background
                if args[0] == "set-option":
                    writes.append((pane, args[-1]))
                else:
                    self.assertEqual(args[0], "show-options")
                return ""

            with patch.dict(update.__globals__, tmux=tmux), patch("time.sleep"):
                update("codex", event)
            return writes

        [(pane, record)] = run(rendered)
        self.assertEqual(pane, "%1")
        self.assertIn(self.file.as_uri(), record)
        self.assertIn((self.home / "notes.md").as_uri(), record)
        self.assertFalse(run(rendered, rendered))
        self.assertFalse(run(rendered, changed=True))
        self.assertFalse(run(first))
        self.assertFalse(run(second + "\n" + first))
        self.assertFalse(run(rendered + "\n" + second))

    def test_shared_server_requires_evidence_for_an_offscreen_link(self):
        matches = bridge["in_reply"]
        links = documents(self.message)
        label = "\033[4m\033[38;2;99;168;248mDemo\033[0m"
        report = self.message + "\n**The weekly report** has finished rendering."
        self.assertTrue(matches(report, links, "The weekly report has\nfinished rendering."))
        self.assertFalse(matches(report, links, "A different report has finished."))
        self.assertFalse(matches(self.message, links, label))
        self.assertFalse(matches("Done.\n" + self.message, links, "Done."))
        self.assertTrue(matches("Output files\n" + self.message, links, "Output files\n" + label))

    def test_inline_label_preserves_the_words_on_both_sides(self):
        matches = bridge["in_reply"]
        message = "Open " + self.message + " here."
        links = documents(message)
        raw = "Open \033[4m\033[38;2;99;168;248mDemo\033[0m here."
        self.assertTrue(matches(message, links, raw))
        self.assertFalse(matches(message, links, raw.replace("here", "later")))
        self.assertFalse(matches(message, links, raw.replace("Open", "Save")))
        self.assertFalse(matches(message, links, "Open here."))

    def test_wire_format_matches_the_rust_reader(self):
        expected = Path("tests/agent-links.txt").read_text().splitlines()
        previous = ""
        for saved, (now, links) in zip(expected, [
            (1699999700, {"Preview": "file:///tmp/old.html", "Data": "file:///tmp/report%7Cdata.csv"}),
            (1700000000, {"Preview": "file:///tmp/new.html", "Chart \u2605": "file:///tmp/a%20b.png"}),
            (1700000010, {}),
        ]):
            option = LinkOption("codex", "0123456789abcdef", now)
            previous = option.encode(links, option.recent(previous))
            self.assertEqual(previous, saved)
        self.assertEqual(len(expected), 3)

    def test_history_expires_without_being_extended_by_new_turns(self):
        now = 10000
        old = LinkOption("codex", "thread", now).encode(documents(self.message), [])
        self.assertNotIn("Demo", old)
        self.assertIn("demo%20file.html", old)
        self.assertFalse(list(LinkOption("codex", "other", now).recent(old)))
        self.assertFalse(list(LinkOption("agy", "thread", now).recent(old)))
        self.assertFalse(list(LinkOption("codex", "thread", now - 1).recent(old)))
        self.assertFalse(list(LinkOption("codex", "thread", now).recent("bad header|" + old)))
        history = list(LinkOption("codex", "thread", now + 50).recent(old))
        self.assertEqual(history, [old])
        new = LinkOption("codex", "thread", now + 50).encode({}, history)
        self.assertEqual(new.split("|")[1:], [old])
        overnight = LinkOption("codex", "thread", now + 12 * 3600)
        self.assertEqual(list(overnight.recent(new)), [old])
        self.assertFalse(list(LinkOption("codex", "thread", now + 24 * 3600).recent(new)))
        self.assertEqual(LinkOption("codex", "thread", now).encode({}, []), "")
        full = LinkOption("codex", "thread", now).encode({"Current": "file:///current.txt"}, history * 500)
        self.assertLessEqual(len(full), bridge["MAX_OPTION"])
        self.assertIn("file:///current.txt", full.split("|")[0])
        self.assertTrue(full.endswith("|" + old))

    def test_direct_hook_does_not_need_screen_access_or_overwrite_a_newer_turn(self):
        update = bridge["update"]
        event = dict(hook_event_name="Stop", session_id="thread", last_assistant_message=self.message)
        for later in ["", "another update"]:
            calls = Mock(side_effect=["%42 codex 0", "", "%42 codex 0", later, ""])
            with patch.dict(update.__globals__, tmux=calls):
                update("codex", event)
            commands = [call.args[0] for call in calls.call_args_list]
            self.assertNotIn("capture-pane", commands)
            if later:
                self.assertNotIn("set-option", commands)
            else:
                self.assertEqual(commands[-1], "set-option")
                self.assertIn(self.file.as_uri(), calls.call_args.args[-1])

    def test_unsupported_events_and_optional_adapters(self):
        self.assertIsNone(adapter_for("unknown"))
        self.assertEqual(adapter_for("codex").reply({"hook_event_name": "Stop"}), "")
        self.assertIsNone(adapter_for("codex").reply({"hook_event_name": "UserPromptSubmit"}))
        self.assertIsNone(adapter_for("claude").reply({"hook_event_name": "StopFailure"}))
        self.assertEqual(adapter_for("cursor").reply({"hook_event_name": "afterAgentResponse", "text": "A"}), "A")
        self.assertEqual(adapter_for("opencode").reply({"type": "assistant", "text": "B"}), "B")

    def test_custom_commands_require_the_exact_pane_and_literal_name(self):
        custom = adapter_for("generic", "term.cli")
        self.assertIsNone(custom.reply({"type": "user", "text": "C"}))
        self.assertEqual(custom.reply({"type": "assistant", "text": "C"}), "C")
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 term.cli 0\n%7 node 0"):
            self.assertEqual(target(custom, "thread"), ("%42", "term.cli"))
            for name in [None, ".*", "term.cli;id", "term.cli 0"]:
                self.assertIsNone(adapter_for("generic", name))
            for name in ["node", "termXcli"]:
                self.assertIsNone(target(adapter_for("generic", name), "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%7 term.cli 0"):
            self.assertIsNone(target(custom, "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 termXcli 0"):
            self.assertIsNone(target(custom, "thread"))
        with patch.dict(target.__globals__, tmux=lambda *args: "%42 term.cli 1"):
            self.assertIsNone(target(custom, "thread"))

    def test_agy_reads_only_the_current_completed_turn(self):
        cid = "ae62c053-44fe-4a93-beca-789b15c6488e"
        path = self.home / ".gemini/antigravity-cli/brain" / cid / ".system_generated/logs/transcript.jsonl"
        path.parent.mkdir(parents=True)
        event = dict(hookEventName="Stop", fullyIdle=True, terminationReason="NO_TOOL_CALL",
                     conversationId=cid, transcriptPath=str(path))
        line = json.dumps(dict(type="PLANNER_RESPONSE", status="DONE", source="MODEL", content=self.message))
        path.write_text(line + "\n")
        self.assertEqual(adapter_for("agy").reply(event), self.message)
        for change in [dict(fullyIdle=False), dict(rootConversationId="other"),
                       dict(terminationReason="ERROR"), dict(transcriptPath=str(self.file))]:
            self.assertIsNone(adapter_for("agy").reply(dict(event, **change)))
        for end in ['{"type":"USER_INPUT"}', '{"type":"PLANNER_RESPONSE","tool_calls":[{}]}',
                    json.dumps({"type": "GENERIC", "content": "x" * 70000})]:
            path.write_text(line + "\n" + end + "\n")
            self.assertEqual(adapter_for("agy").reply(event), "")
        path.unlink()
        path.symlink_to(self.file)
        self.assertIsNone(adapter_for("agy").reply(event))


if __name__ == "__main__":
    unittest.main()
