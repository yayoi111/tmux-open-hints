# tmux-open-hints

**Open links by their labels.** Jump straight from a coding agent's reply
to a file in tmux.

Press **prefix**, then **f**, and type the letter beside **HTML preview**
to open the report. Hold **Shift** while typing the hint to copy the link.

![Press Ctrl+b, f, then a to open a local traffic report from the HTML preview label](agent-demo.gif)

The demo shows a [sample reply](agent-demo.png) in tmux on Linux.
[Check the setup for your CLI](#links-in-coding-assistants).

You can also open a URL in your browser or jump to `src/main.rs:42:7`
in your editor.

## Install with TPM

On macOS 12+ (Apple Silicon and Intel) and Linux (x86_64 and ARM64),
**no Rust toolchain is needed**. The tmux server needs tmux 3.3a+, Bash,
`curl` or `wget`, `tar` with gzip support, and `sha256sum` or `shasum`.
The macOS download includes the transparent overlay.

Add one line to `~/.tmux.conf` before [TPM](https://github.com/tmux-plugins/tpm)
starts. If another plugin binds `prefix f`, put this line after that plugin
or [choose a different key](#keys).

```tmux
set -g @plugin 'yayoi111/tmux-open-hints'
```

Press **prefix**, then **I** (uppercase) to install the plugin.
The default prefix is **Ctrl+b**. To try it, run this command inside tmux.

```sh
printf 'Docs  https://example.org\nFile  ~/.tmux/plugins/tmux-open-hints/src/main.rs:42:7\n'
```

Press **prefix**, then **f**. Type the hint beside the URL to open it in
your browser. Try the hint beside the file to open it in `$EDITOR`.

To update, press **prefix**, then **U**, and select `tmux-open-hints`.
The installer fetches the matching [release](https://github.com/yayoi111/tmux-open-hints/releases)
and checks it against [SHA256SUMS](SHA256SUMS) in the plugin checkout
before unpacking. Normal reloads reuse the cached build in `prebuilt/`.
If installation fails, run `~/.tmux/plugins/tmux-open-hints/scripts/install.sh`
to see the error. A failed download leaves the previous binary in place.

To opt out of downloads, add `set -g @jump-build-from-source on` before
TPM starts. This uses the [development tools](#development) and the local
`bin/` directory. Other CPU architectures also use the source build.

<details>
<summary>Install without TPM</summary>

```sh
git clone https://github.com/yayoi111/tmux-open-hints.git ~/.tmux/tmux-open-hints
```

Add this line near the end of `~/.tmux.conf` and reload the configuration.

```tmux
run-shell '~/.tmux/tmux-open-hints/jump.tmux'
```

Remove this line if you switch to TPM.

</details>

## Keys

| Press | Action |
| --- | --- |
| `prefix` then `f` | Show hints in the active pane |
| Hint letters in lowercase | Open a link or file, or copy an identifier |
| `Shift` + hint letters | Copy the target, including any line and column numbers |
| `Backspace` | Undo the last letter of a longer hint |
| `Esc` or `Ctrl+c` | Cancel |
| `prefix` then `T` | Choose a color if the key is free |

To jump from scrollback, press `prefix` then `[`, scroll to the link, and
press `prefix` then `f` without leaving copy mode. If a full-screen CLI
manages its own history, scroll inside the CLI first.

Hints disappear after 20 seconds. To use `prefix J` instead of `prefix f`,
add `set -g @jump-key J` before TPM starts and reload the configuration.
The plugin takes over the key you choose. It leaves an existing `prefix T`
binding alone unless you choose `T` as your hint key.

<details>
<summary>Watch a URL being copied and the hint color changing</summary>

![Copying a URL and switching to mint hints in Linux tmux](demo.gif)

</details>

## What opens and what gets copied?

| Example | Action |
| --- | --- |
| `https://example.org`, `http://localhost:3000`, `file:///tmp/log` | Open with the system handler |
| `src/main.rs:42:7` | Open line 42, column 7 in `$EDITOR` |
| `./README.md`, `../plugins/tmux-open-hints` | Open an existing file or directory with the system handler |
| `abc1234`, `192.0.2.1`, a UUID, or a missing path like `./missing.txt` | Copy the text |

Relative paths start in the active pane's working directory. A missing file
with a line number opens as a new editor buffer if the editor supports it.
The plugin never creates the file or searches other projects for it. Paths
containing spaces are hard to distinguish from surrounding text and may be
split into multiple hints.

The underline shows exactly which text belongs to a hint, even when a URL
wraps across rows. For OSC 8 hyperlinks, the underline follows the visible
label and the action uses the destination URL when tmux exposes it.

### Links in coding assistants

Try **prefix**, then **f** in any CLI. Visible paths and URLs work directly.
So do labeled links when tmux preserves their destinations. We tested
**HTML preview** and **CSV data** in Pi 1.11.0 with tmux 3.6b without
extra setup.

If you see an underlined label without a hint, check the
[optional setup for Codex CLI, Claude Code, and Antigravity CLI](docs/agent-links.md).
The helper can recover local document links from completed replies for up
to 24 hours, including text files such as `refactor.diff.txt` and links
that scrolled away before the reply finished.
Recovered links to source files such as `agent-links.py`, unfamiliar file
types and extensionless files such as `Makefile` open in `$EDITOR`. Common
documents, images and media still use the system viewer.
For other clients, see [integrating another CLI](docs/agent-links.md#integrating-another-cli).

### Editor

The plugin reads `$EDITOR` from the tmux environment. Use one executable
name or the absolute path to a trusted editor, without flags. If the setting
is missing or invalid, the plugin shows a message. You can still use
**Shift** to copy the location.

| Editor | How the plugin opens a location |
| --- | --- |
| `nvim`, `vim` | Open a new tmux window at the requested line and one-based byte column |
| `vi`, `emacs`, `emacsclient` | Open a new tmux window at the requested line |
| `nano` | Open a new tmux window with `+line,column` |
| `hx` | Open a new tmux window with `path:line:column` |
| `code`, `code-insiders`, `codium`, `cursor` | Pass `--goto path:line:column` |
| `zed` | Pass `path:line:column` |
| Other editors | Open a new tmux window with the filename |

### Clipboard and notifications

Copying always saves the selection in a tmux buffer. Press **prefix**, then
**]** to paste it. If tmux has a `copy-command`, the plugin sends the
selection to that program on standard input. It never evaluates the setting
as a shell command.

Supported commands are `pbcopy`, `wl-copy`, `xclip`, and `xsel`. The plugin
also accepts absolute paths without spaces and the following arguments.

| Program | Supported arguments |
| --- | --- |
| `wl-copy` | `-n` or `--trim-newline` |
| `xclip` | `-selection clipboard` |
| `xsel` | `--clipboard --input` or `-ib` |

If the command fails or uses unsupported options, pipes, or shell syntax,
the selection stays in the tmux buffer. When `copy-command` is empty,
the plugin chooses a clipboard tool on the server host.

| Server | Open | Copy |
| --- | --- | --- |
| macOS | `open` | `pbcopy` |
| Linux with Wayland | `xdg-open` | `wl-copy` |
| Linux with X11 | `xdg-open` | `xclip` or `xsel` |
| Linux without a graphical session | Save to the tmux buffer | tmux buffer |

On Linux, install `xdg-utils` to open links and `wl-clipboard`, `xclip`, or
`xsel` to use the desktop clipboard. Over SSH, these tools run on the
server. Notifications follow the session's tmux `display-time` setting.

## Appearance

Press **prefix**, then **T** to choose a color. Yellow is the default.
Press **c** in the menu to enter a background color, optionally followed
by text and underline colors. Use `RRGGBB` or `RRGGBBAA` with or without
`#`. If you omit the text color, the plugin picks a light or dark shade.

Menu choices apply across the tmux server. To keep a choice across
restarts, add one of these settings to `~/.tmux.conf`.

```tmux
set -g @jump-theme mint
# set -g @jump-theme '#333766 #FFFFFF #B39AFF'
```

[themes.txt](themes.txt) lists the presets. The first entry supplies the
default color for both renderers and the macOS preview.

### Terminal popup and macOS overlay

The borderless tmux popup shows a snapshot of the active pane, preserving
text colors. Hint backgrounds are opaque. Underline colors depend on the
terminal. No terminal-specific configuration is required.

On macOS, the plugin can draw hints over live output using the system
monospaced font. The overlay follows targets as they scroll.

![Translucent yellow hints beside two links and a file location on macOS](sample.png)

Each time you show hints, the plugin checks whether the frontmost app owns
the tmux client and whether the terminal grid fits the window. If either
check fails, it uses the popup. You can override this for one tmux session.

```sh
tmux set @jump-renderer terminal  # Always use the popup
tmux set @jump-renderer native    # Require the macOS overlay
tmux set -u @jump-renderer        # Inherit the server setting (auto by default)
```

If the terminal reports its grid size without an origin, the plugin centers
the grid only when the unused space on each axis fits within both four
display points and half a cell. For a known layout, specify the insets in
macOS points in **top, right, bottom, left** order. Include the title bar.

```sh
tmux set @jump-insets '38 2 2 2'
tmux set -u @jump-insets  # Clear the session override
```

## Time to display three visible URLs

![Median time to show three links over 40 runs on an Apple M4. tmux-open-hints took 100.7 ms, tmux-thumbs took 183.9 ms, and tmux-fzf-links took 240.5 ms.](benchmark.png)

Medians from 40 runs on one Apple M4. The test measures time to show
choices for three visible URLs. It excludes the optional hook and the time
to launch a viewer.

## Development

Building from source needs GNU Make, Rust 1.85+, Cargo and a linker.
On macOS, a local build includes the overlay if Swift is available.
Use `set -g @jump-build-from-source on` to try local changes in tmux.

[The TPM entry point](jump.tmux) starts [the Rust binary](src/main.rs).
It reads the [active pane](src/tmux.rs) and [settings](src/config.rs),
[scans visible text](src/scan.rs), and [assigns stable hints](src/tracking.rs).
The [popup](src/render/terminal.rs) and [overlay](src/render/native.rs)
share the same [selection logic](src/selection.rs).

Before [opening, editing, or copying](src/action.rs), the plugin checks the
client, session, window, pane, layout, working directory, and selected text
again. A moved target keeps its hint only if it appears exactly once in
both captures. New output never inherits an old hint.

Scanning runs locally. The macOS helper receives the client ID, grid
dimensions, colors, hint letters, and coordinates. The plugin takes no
screenshots and runs no background service.

```sh
make         # Build the plugin in bin/
make test    # Run unit tests and isolated tmux sessions
make check   # Run rustfmt, Clippy, and ShellCheck
./bin/JumpOverlay --sample sample.png  # Render a macOS preview with sample text
```

### Releases

The maintainer builds on macOS with Swift, Rust, ShellCheck, tmux, Python 3
and the GitHub CLI. Install the cross-compilation targets once.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin \
  aarch64-unknown-linux-musl x86_64-unknown-linux-musl
make dist  # Local preview in target/dist, no GitHub changes
```

1. From a clean, committed branch based on current `main`, run
   `make release VERSION=0.1.0` with a new version. This tests a separate
   checkout, packages three archives and opens a PR with the version and
   checksums. Keep `bin/releases/v0.1.0/` on this machine until publication.
2. Review the diff and checksums. The protected `owner-review` environment
   requires `@yayoi111` to approve the PR revision in **Actions → Review
   deployments**. The check runs no PR code. Merge the approved PR as the owner.
3. Immediately run `make publish VERSION=0.1.0` from the same checkout.
   It checks the merge, source tree and local archives against `main`, then
   publishes an immutable GitHub release. Until publication, fresh installs
   of that version cannot download the archives. Only the owner can create tags.

## License

[MIT](LICENSE)
