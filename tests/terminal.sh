#!/usr/bin/env bash
# The nested client has no matching GUI window, so auto must use the popup.
# No network, desktop clipboard or existing tmux server is used.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TMUX TMUX_PANE DISPLAY WAYLAND_DISPLAY
export TERM=xterm-256color SHELL=/bin/sh
work=$(mktemp -d)
inner() { tmux -S "$work/inside" -f /dev/null "$@"; }
outer() { tmux -S "$work/outside" -f /dev/null "$@"; }
cleanup() {
    outer kill-server 2>/dev/null || true
    inner kill-server 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT
if [[ $(uname -s) == Darwin && -x bin/JumpOverlay ]]; then
    swiftc macos/Geometry.swift tests/GeometryTests.swift -o "$work/check-grid"
    "$work/check-grid"
    read -r _ default_color < themes.txt
    overlay="$PWD/bin/JumpOverlay"
    (cd "$work" && env -u TMUX_JUMP_THEME "$overlay" --sample default.png)
    TMUX_JUMP_THEME="$default_color" "$overlay" --sample "$work/explicit.png"
    cmp "$work/default.png" "$work/explicit.png"
fi

wait_for() {
    for ((i=0; i<80; i++)); do
        if "$@"; then return 0; fi
        sleep .05
    done
    echo "Timed out waiting for $*" >&2
    outer capture-pane -p >&2
    exit 1
}
visible() { outer capture-pane -t terminal -p | grep -Fq -- "$1"; }
copied() { [[ $(inner show-buffer 2>/dev/null || true) == "$1" ]]; }
active_theme() { [[ $(inner show -gqv @jump-theme) == "$1" ]]; }
prefix_active() { [[ $(inner display-message -p '#{client_key_table}') == prefix ]]; }

inner new-session -d -x 90 -y 22 -s check sh -c 'printf "Left pane\n"; sleep 90'
inner set-option -s set-clipboard off
cat > "$work/pbcopy" <<'COPY'
#!/bin/sh
cat > "$(dirname "$0")/clipboard"
COPY
chmod +x "$work/pbcopy"
inner set-option -s copy-command "$work/pbcopy"
[[ $(inner show-options -sv copy-command) == "$work/pbcopy" ]]
inner set-option -g display-time 600
inner set-option -s escape-time 20
inner split-window -h -l 56 sh -c 'printf "  Docs     (https://example.org/docs).\n  File     src/main.rs:42:7\n"; sleep 90'
# A TPM reload must preserve existing shortcuts and reuse a current build.
inner bind-key T display-message preserved
inner run-shell "$PWD/jump.tmux"
inner list-keys -T prefix T | grep -q preserved
inner unbind-key T
inner run-shell "$PWD/jump.tmux"
make -sq all
outer new-session -d -x 90 -y 23 -s terminal env -u TMUX -u TMUX_PANE tmux -S "$work/inside" attach -t check
outer set-option -s set-clipboard off
wait_for visible 'https://example.org/docs'
outer send-keys C-b
wait_for prefix_active
outer send-keys f
wait_for visible 'https://example.org/docs). a'
[[ $(inner display-message -p '#{client_key_table}') == root ]]
outer send-keys A
wait_for copied 'https://example.org/docs'
wait_for visible 'Copied'
printf %s 'https://example.org/docs' > "$work/expected-copy"
cmp "$work/expected-copy" "$work/clipboard"
sleep 1
if visible 'Copied'; then
    echo 'The notification outlasted the configured display time.' >&2
    exit 1
fi
outer send-keys C-b T
wait_for visible 'Jump colors'
outer send-keys m
wait_for active_theme mint
# An explicit terminal override must work without reloading the bindings.
inner set-option -g @jump-renderer terminal
outer send-keys C-b f
wait_for visible 's src/main.rs:42'
outer capture-pane -ep | grep -q '150;239;204'
outer send-keys Escape
wait_for visible 'File     src/main.rs:42'
visible 'Left pane'
copied 'https://example.org/docs'
echo "Terminal renderer passed."

# An unsupported shell command or a failed helper must leave the buffer intact.
for command in "$work/pbcopy | touch $work/unexpected" "$work/missing/pbcopy"; do
    inner set-option -s copy-command "$command"
    inner set-buffer 'previous value'
    outer send-keys C-b f
    wait_for visible 's src/main.rs:42'
    outer send-keys S
    wait_for copied 'src/main.rs:42:7'
    wait_for visible 'Copied to the tmux buffer only'
    [[ ! -e "$work/unexpected" ]]
    cmp "$work/expected-copy" "$work/clipboard"
done
echo "Clipboard settings and notification timing passed."

# Two sessions on the same server share bindings, but only one requests a
# native panel. The second nested client has no matching desktop window.
inner new-session -d -s other -x 90 -y 22 sh -c 'echo "https://example.org/other"; sleep 60'
inner set-option -t other @jump-renderer native
outer new-session -d -x 90 -y 23 -s second env -u TMUX -u TMUX_PANE tmux -S "$work/inside" attach -t other
second_visible() { outer capture-pane -t second -p | grep -Fq -- "$1"; }
wait_for second_visible 'https://example.org/other'
outer send-keys -t terminal C-b f
wait_for visible 's src/main.rs:42'
outer send-keys -t second C-b f
wait_for second_visible 'Jump '
visible 's src/main.rs:42'
[[ $(inner list-clients -F '#{client_key_table}' | sort -u) == root ]]
outer send-keys -t terminal Escape
wait_for visible 'File     src/main.rs:42'
outer kill-session -t second
inner kill-session -t other
echo "Independent client renderer choices passed."

# Changing the prefix binding on reload should only retire our own old key.
inner set-option -g @jump-key J
inner run-shell "$PWD/jump.tmux"
if inner list-keys -T prefix f 2>/dev/null | grep -q 'tmux-open-hints'; then
    echo 'Old Jump binding survived the key change.' >&2
    exit 1
fi
outer send-keys C-b J
wait_for visible 's src/main.rs:42'
outer send-keys Escape
wait_for visible 'File     src/main.rs:42'
inner bind-key J display-message custom
inner set-option -g @jump-key f
inner run-shell "$PWD/jump.tmux"
inner list-keys -T prefix J | grep -q custom

# The client may switch windows while the original target is still present.
# Use the real key socket in dry-run mode. No open or clipboard commands run.
read -r pid tty pane <<< "$(inner list-clients -F '#{client_pid} #{client_tty} #{pane_id}')"
server="$work/inside,$(inner display-message -p '#{pid}'),0"
dry_jump() { TMUX="$server" "$PWD/bin/tmux-open-hints" "$@"; }
dry_jump test-ui "$pid" "$tty" "$pane" >"$work/result" 2>&1 &
job=$!
wait_for grep -qs FRAME "$work/result"
inner new-window -n another sh -c 'echo "Another window"; sleep 60'
wait_for visible 'Another window'
dry_jump key "$pid" "$tty" a
wait "$job"
grep -q 'The active pane changed' "$work/result"
! grep -q ACTION "$work/result" || exit 1
inner select-window -t "$pane"
wait_for visible 'File     src/main.rs:42'
EDITOR=code dry_jump test-ui "$pid" "$tty" "$pane" >"$work/editor" 2>&1 &
job=$!
wait_for grep -qs FRAME "$work/editor"
# Changing the theme alone must not invalidate the active selection.
inner set-option -g @jump-theme blue
dry_jump key "$pid" "$tty" s
wait "$job"
grep -Fq 'ACTION ["code", "--goto", "' "$work/editor"
grep -Fq '/src/main.rs:42:7"]' "$work/editor"
echo "Custom key, client switch, theme change, and editor location tests passed."

# A missing or invalid EDITOR must not launch an alternative application.
reject_editor() {
    local file="$work/preview"
    : >"$file"
    EDITOR="$1" VISUAL=zed dry_jump test-ui "$pid" "$tty" "$pane" >"$file" 2>&1 &
    job=$!
    wait_for grep -qs FRAME "$file"
    dry_jump key "$pid" "$tty" s
    wait "$job"
    grep -Fq "$2" "$file"
    ! grep -q '^ACTION ' "$file" || exit 1
}
reject_editor "" "Set EDITOR"
reject_editor "code --wait" "without flags"

# Run an isolated terminal editor through the real popup. The path is
# intentionally missing, just as it might be in a pane outside a project.
mkdir -p "$work/my editors"
cat > "$work/my editors/nvim" <<'EDITOR_SCRIPT'
#!/bin/sh
printf '%s\n' "$@" > "$TEST_EDITOR_LOG"
EDITOR_SCRIPT
chmod +x "$work/my editors/nvim"
inner set-environment -t check TEST_EDITOR_LOG "$work/argv"
inner set-environment -t check EDITOR "$work/my editors/nvim"
inner new-window -c "$work" -n outside sh -c 'echo "Outside     src/main.rs:42:7"; sleep 60'
wait_for visible 'Outside     src/main.rs:42:7'
outer send-keys C-b f
wait_for visible 'a src/main.rs:42:7'
outer send-keys a
wait_for grep -qs '/src/main.rs$' "$work/argv"
printf '%s\n' '+call cursor(42,7)' '--' "$(cd "$work" && pwd -P)/src/main.rs" > "$work/expected"
cmp "$work/expected" "$work/argv"
[[ ! -e "$work/src/main.rs" ]]
echo "Editor, missing file, and invalid setting tests passed."

# Output moves the URL up by one row. The hint and its action must agree.
# shellcheck disable=SC2016
inner new-window -n stream sh -c '
    printf "Starting\nURL   https://example.org/live\n"
    read -r rows
    while [ "$rows" -gt 0 ]; do echo Building; rows=$((rows - 1)); done
    sleep 60'
wait_for visible 'https://example.org/live'
pane="$(inner display-message -p '#{pane_id}')"
height="$(inner display-message -p '#{pane_height}')"
dry_jump test-ui "$pid" "$tty" "$pane" >"$work/live" 2>&1 &
job=$!
wait_for grep -qs '^FRAME 6 1 .* a ' "$work/live"
inner send-keys "$((height - 3))" Enter
wait_for grep -q '^FRAME 6 0 .* a ' "$work/live"
dry_jump key "$pid" "$tty" a
wait "$job"
grep -q '^ACTION .*https://example.org/live' "$work/live"
echo "Live hint followed scrolling output."

# Exercise the entire bridge without launching a model or opening real files.
if command -v python3 >/dev/null; then
    python3 -I -S tests/agent_links.py
    script="$PWD/scripts/agent-links.py"
    conversation=ae62c053-44fe-4a93-beca-789b15c6488e
    log="$work/.gemini/antigravity-cli/brain/$conversation/.system_generated/logs/transcript.jsonl"
    mkdir -p "$(dirname "$log")"
    touch "$work/demo file.html" "$work/chart.png" "$work/timings.csv"
    message="[HTML demo]($work/demo file.html) | [Chart]($work/chart.png) | [Data]($work/timings.csv)"
    echo 'fn main() { std::thread::sleep(std::time::Duration::from_secs(60)) }' |
        rustc - -o "$work/mock"
    for agent in codex claude agy gemini cursor-agent opencode demo-cli; do
        cp "$work/mock" "$work/$agent"
        inner new-window -n "mock-$agent" sh -c \
            "printf '  \\033[4m\\033[38;2;99;168;248mHTML demo\\033[0m | \\033[4mChart\\033[0m | \\033[4mData\\033[0m\\n'; exec '$work/$agent' 60"
        wait_for visible 'HTML demo | Chart | Data'
        pane=$(inner display-message -p '#{pane_id}')
        adapter=("$agent")
        case "$agent" in
            codex|claude) payload="{\"hook_event_name\":\"Stop\",\"session_id\":\"test\",\"last_assistant_message\":\"$message\"}" ;;
            agy)
                printf '{"type":"PLANNER_RESPONSE","status":"DONE","source":"MODEL","content":"%s"}\n' "$message" > "$log"
                payload="{\"hookEventName\":\"Stop\",\"fullyIdle\":true,\"terminationReason\":\"NO_TOOL_CALL\",\"conversationId\":\"$conversation\",\"transcriptPath\":\"$log\"}" ;;
            gemini) payload="{\"hook_event_name\":\"AfterAgent\",\"session_id\":\"test\",\"prompt_response\":\"$message\"}" ;;
            cursor-agent)
                adapter=(cursor)
                payload="{\"hook_event_name\":\"afterAgentResponse\",\"conversation_id\":\"test\",\"text\":\"$message\"}" ;;
            opencode|demo-cli)
                if [[ "$agent" == demo-cli ]]; then adapter=(--command "$agent"); fi
                payload="{\"type\":\"assistant\",\"session_id\":\"test\",\"text\":\"$message\"}" ;;
        esac
        source_pane="$pane"
        if [[ "$agent" == codex ]]; then source_pane=%99999; fi
        HOME="$work" TMUX="$server" TMUX_PANE="$source_pane" python3 -I -S "$script" "${adapter[@]}" <<< "$payload" >/dev/null
        [[ $(inner show -pqv -t "$pane" @jump-agent-links) == "$agent "* ]]
        dry_jump test-ui "$pid" "$tty" "$pane" >"$work/answer" 2>&1 &
        job=$!
        wait_for grep -qs 'FRAME 2 0 9 .* a ' "$work/answer"
        dry_jump key "$pid" "$tty" a
        wait "$job"
        grep '^ACTION ' "$work/answer" | grep -Fq 'demo%20file.html'
        outer send-keys C-b f
        wait_for visible 'a HTML demo'
        outer send-keys S
        wait_for copied "file://$work/chart.png"
        wait_for visible 'HTML demo | Chart | Data'
        if [[ "$agent" == codex ]]; then
            dry_jump test-ui "$pid" "$tty" "$pane" >"$work/stale" 2>&1 &
            job=$!
            wait_for grep -qs FRAME "$work/stale"
            HOME="$work" TMUX="$server" TMUX_PANE="$source_pane" python3 -I -S "$script" codex \
                <<< '{"hook_event_name":"Stop","session_id":"test","last_assistant_message":"No files"}' >/dev/null
            [[ -z $(inner show -pqv -t "$pane" @jump-agent-links) ]]
            dry_jump key "$pid" "$tty" a
            wait "$job"
            ! grep -q '^ACTION ' "$work/stale" || exit 1
        fi
        echo "Local document hook passed for $agent."
    done
fi
