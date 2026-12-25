# Local document links in coding assistants

A terminal can show **HTML demo** without printing the path behind it.
If the CLI sends a standard OSC 8 link, tmux-open-hints can already use
its destination when tmux preserves the metadata. Plain URLs and paths
also work without a hook.

The optional helper handles a narrower case. It reads inline Markdown
links from a completed answer, then matches them to unique, underlined
labels in the same tmux pane. Press **prefix**, then **f**, and type the hint
to open the local document. Hold **Shift** to copy its `file:///` URI.

To revisit a link, scroll to it inside the CLI or use tmux copy mode
(`prefix` then `[`). Press **prefix**, then **f** while the label is visible.
If you scroll again during selection, start a new selection at the new position.

## Enable the helper

Review [the Python script](../scripts/agent-links.py) before enabling it.
It needs Python 3.9 or later and uses only the standard library. These
examples assume the default TPM directory. Copying the script lets you
review updates before they take effect.

```sh
mkdir -p ~/.local/share/tmux-open-hints
cp ~/.tmux/plugins/tmux-open-hints/scripts/agent-links.py ~/.local/share/tmux-open-hints/
```

Merge the relevant entry into your existing settings. Preserve any other
hook groups. Start a new CLI session in tmux and approve the hook if the
CLI asks. Installation through TPM alone never changes an assistant's
configuration.

### Codex CLI and Claude Code

Add this group to `hooks.Stop` in `~/.codex/hooks.json` or
`~/.claude/settings.json`. Replace `codex` with `claude` for Claude Code.
Use `/hooks` in Codex to review the new command.

```json
{
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python3 -I -S ~/.local/share/tmux-open-hints/agent-links.py codex",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
```

[Codex](https://learn.chatgpt.com/docs/hooks#stop) and
[Claude Code](https://code.claude.com/docs/en/hooks#stop) provide
`last_assistant_message` in the hook input. The helper never opens their
transcripts. A link shown only in an interim progress update is unavailable
to this hook. Include it in the final answer to make it selectable.

### Antigravity CLI (agy)

Add a named group to `~/.gemini/config/hooks.json`. The [Antigravity Stop
event](https://antigravity.google/docs/hooks/?tab=cli) supplies a transcript
path instead of the final answer. Enable this integration only if you
want the helper to read up to the last 64 KiB of the current CLI conversation.
It checks the conversation ID and expected path under
`~/.gemini/antigravity-cli/brain/` and looks for a completed model reply.
It skips child conversations, tool calls, and incomplete or failed turns.

```json
{
  "tmux-open-hints": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python3 -I -S ~/.local/share/tmux-open-hints/agent-links.py agy",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
```

### Pi

Try the normal hint keys first. Pi can emit a terminal hyperlink for a
local Markdown link. In Pi 1.11.0 with tmux 3.6b on macOS, the labels
**HTML preview** and **CSV data** worked without a hook. We tested the
interactive CLI with a local sample response. Other terminals or tmux
versions may expose only the path or the label.

### Other clients

The `gemini` adapter accepts the [Gemini CLI AfterAgent event](https://geminicli.com/docs/hooks/reference/)
with `prompt_response`. The `cursor` adapter expects an `afterAgentResponse`
event with `text` and `conversation_id` if the client emits it. An OpenCode
plugin can pipe `{"type":"assistant","session_id":"...","text":"..."}`
to the helper with the `opencode` argument. These are input formats for
optional integrations. Availability depends on the client and version.

### Integrating another CLI

If a CLI sends only the underlined label to tmux, it can still provide
the destination through a completion callback. Have the callback send
one JSON object on standard input per completed reply. For example,
if the foreground command in the pane is `demo-cli`, the callback can run

```sh
python3 -I -S ~/.local/share/tmux-open-hints/agent-links.py --command demo-cli <<'JSON'
{"type":"assistant","session_id":"example","text":"[HTML preview](/tmp/report.html)"}
JSON
```

In an integration, serialize the object with a JSON encoder and pipe it
to the helper. Keep the reply out of the shell command. Use a stable
session ID and send replies without links too, so the helper knows which
links belong to the latest answer. The callback must inherit `TMUX` and `TMUX_PANE` from the
interactive CLI. The helper checks the literal foreground command name
in that pane and never runs it. It does not search for another pane.

If the CLI exposes no link destination, visible path, or completion
callback, the plugin cannot infer a file from the label alone.

## What the helper matches

- A completed reply must contain a simple inline Markdown link such as
  `[Chart](/tmp/plot.png)` or `**[Report](.local/report.html)**`. The
  helper accepts absolute paths, local file URIs and relative paths.
  Angle brackets can delimit a path, as in `[Report](</tmp/API report.html>)`.
  Relative paths start in the directory reported by the agent, or in
  the matched pane's working directory if the agent omits it. The helper
  skips relative paths in block quotes, paths containing `..` components
  and relative links that lead outside that directory.
  The script accepts regular files with any extension or no extension.
  It skips missing files, executable files, symlinks and duplicate labels.
- The extension selects the viewer. Common documents, images and media in
  `DESKTOP_DOCUMENTS` use the system handler. Other recovered files open in
  `$EDITOR` with the absolute path as a single argument. For example, a
  link to `agent-links.py` opens the script for editing. Shift copies the
  original file URI in either case.
- The CLI must run inside tmux. The label can be offscreen when the
  answer finishes. At selection time it must be underlined, appear on
  one line and be unique in the visible pane. Bold underlines work.
  An italic Markdown heading can contain a link if the underline starts
  after the heading marker (`### `). An underline on the entire italic
  heading does not qualify as a link.
- A shared CLI server may inherit a stale pane ID. The helper first
  checks for a pane associated with that session. For an unknown session,
  it can verify a single active pane using reply text or multiple labels
  in order. When Codex reports a working directory and at least two valid
  local links, the helper also checks visible text in other Codex panes
  in that directory. This covers a first linked reply that finishes
  after you switch windows. All the link labels must be underlined and
  appear once in order to identify a background pane. If multiple panes
  match, the helper skips the update.
- The normal screen uses the latest answer. In tmux copy mode and on
  the alternate screen used by full-screen CLIs, recent replies from
  the same session are eligible. If a label has different destinations
  in those replies, the plugin skips it.
- The hook stores the command name, a timestamp, a session fingerprint,
  and label/URI pairs in the pane option `@jump-agent-links`. Clients with
  access to the tmux server can read this option. Each link is eligible
  for up to 24 hours from its original reply, while the foreground command
  matches. Later replies do not extend that window.
  After 15 minutes the plugin checks the visible link's local file again
  and skips missing files, symlinks, directories and executable files.
  Editor links receive this check from the first selection.
  Each update drops expired records and keeps the newest entries that
  fit in 8 KiB. The helper writes no transcript to disk and sends
  nothing over the network.
- The plugin rechecks the pane and visible text before opening anything.
  The mapping relies on rendered text. Use Shift to inspect a destination
  before opening a document you do not trust.

To disable the integration, remove the hook entry from the CLI settings
and restart the CLI. Run `tmux set-option -pu @jump-agent-links` in the
affected pane to clear the mapping immediately.

## Maintaining an adapter

The helper installs as one Python file. Each entry in `ADAPTERS` pairs a
foreground command pattern with a function that extracts a completed
message. Return `None` for an unrelated event and an empty string for a
completed turn without text. The common code handles pane ownership,
document validation and history.

The hook extracts Markdown links before resolving paths. It reads terminal
styles only when checking the identity of a shared pane. During selection,
[the Rust label scanner](../src/agent_links/labels.rs) finds candidate spans
before the plugin looks up a destination. Both readers use the same
[style examples](../tests/label-styles.txt). Each line lists the expected
labels, a vertical bar and the captured text with \e for Escape and \n for
a newline. Add an example when changing either reader.

`LinkOption` writes the pane option and [the Rust decoder](../src/link_protocol.rs)
reads it. An `edit:` marker before a local file URI tells the reader to use
the editor. Older readers ignore these marked entries. Update both the
plugin and the installed copy of the helper to enable them.
Both sides test against [the same examples](../tests/agent-links.txt).
The first example contains a single reply, the second adds a conflicting
label, and the third keeps history after an empty reply. Run `make test`
after changing either side to check compatibility and selection in tmux.
