# Local document links in coding assistants

A terminal can show **HTML demo** without printing the path behind it.
If the CLI sends a standard OSC 8 link, tmux-open-hints can already use
its destination when tmux preserves the metadata. Plain URLs and paths
also work without a hook.

The optional helper handles a narrower case. It reads inline Markdown
links from a completed answer, then matches them to unique, underlined
labels in the same tmux pane. Press **prefix**, then **f**, and type the hint
to open the local document. Hold **Shift** to copy its `file:///` URI.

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
transcripts.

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
session ID and send replies without links too, so old hints expire
immediately. The callback must inherit `TMUX` and `TMUX_PANE` from the
interactive CLI. The helper checks the literal foreground command name
in that pane and never runs it. It does not search for another pane.

If the CLI exposes no link destination, visible path, or completion
callback, the plugin cannot infer a file from the label alone.

## What the helper matches

- The current reply must contain a simple inline Markdown link such as
  `[Chart](/tmp/plot.png)`, with an absolute local path or a local file URI.
  The script accepts common document, image, and media extensions. It
  skips missing files, executable files, symlinks, and duplicate labels.
- The CLI must run inside tmux and display a unique underlined label on
  one line. A shared process may have a stale pane ID. In that case the
  helper requires a single active candidate and verifies the label order.
  A lone label needs matching surrounding text as well.
- The hook stores the command name, an expiry time, a session fingerprint,
  and label/URI pairs in the pane option `@jump-agent-links`. Clients with
  access to the tmux server can read this option. The plugin ignores it
  after 15 minutes, in copy mode, or when the foreground command changes.
  The hook replaces the mapping on the next completed reply. The helper
  writes no transcript to disk and sends nothing over the network.
- The plugin rechecks the pane and visible text before opening anything.
  The mapping relies on rendered text. Use Shift to inspect a destination
  before opening a document you do not trust.

To disable the integration, remove the hook entry from the CLI settings
and restart the CLI. Run `tmux set-option -pu @jump-agent-links` in the
affected pane to clear the mapping immediately.
