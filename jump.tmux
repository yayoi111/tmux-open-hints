#!/usr/bin/env bash
set -euo pipefail
base="$(cd "$(dirname "$0")" && pwd)"

key="$(tmux show-option -gqv @jump-key)"
key=${key:-f}
if [[ ! "$key" =~ ^[[:alnum:]_+.-]+$ || "$key" == -* ]]; then
    tmux display-message 'Jump · Invalid @jump-key. Try f, J, Space, or C-f.'
    exit 1
fi

# TPM suppresses stderr. Keep the installer runnable outside tmux for diagnostics.
source_build="$(tmux show-option -gqv @jump-build-from-source)"
if ! bin="$("$base/scripts/install.sh" "$source_build")"; then
    tmux display-message "Jump · Install failed. Run '$base/scripts/install.sh' ${source_build} for details."
    exit 1
fi

bind_hint_keys() {
    local client='#{client_pid} #{q:client_tty}'
    local recover='tmux switch-client -c #{q:client_tty} -T root'
    local letter
    for letter in {a..z} {A..Z} BSpace; do
        printf "bind-key -T jump-hint %s { switch-client -T jump-hint ; run-shell '\"%s\" key %s %s || %s' }\n" "$letter" "$bin" "$client" "${letter/BSpace/back}" "$recover"
    done
    for letter in Escape C-c Any; do
        printf "bind-key -T jump-hint %s run-shell '\"%s\" key %s cancel'\n" "$letter" "$bin" "$client"
    done
}
bind_jump() {
    # Reserve hint keys before the process starts. The same entry point
    # chooses a display for each client and releases the table for popups.
    printf "bind-key -T prefix -N 'Jump to link or copy with Shift' '%s' { switch-client -T jump-hint ; run-shell -b '\"%s\" start #{client_pid} #{q:client_tty} #{pane_id} || tmux switch-client -c #{q:client_tty} -T root' }\n" "$key" "$bin"
    bind_hint_keys
    # Leave an existing user binding alone. The theme option also works
    # without the menu, including in a session with a different prefix.
    local existing name color
    existing="$(tmux list-keys -T prefix T 2>/dev/null || true)"
    if [[ "$key" != T && ( -z "$existing" || "$existing" == *"Jump colors"* ) ]]; then
        printf "bind-key -T prefix -N 'Jump colors' T display-menu -T 'Jump colors' -x C -y C"
        while read -r name color; do
            printf " '#[fg=#%s]██#[default] %s' %s { set-option -g @jump-theme %s }" "$color" "$name" "${name:0:1}" "$name"
        done < "$base/themes.txt"
        printf "%s\n" " '' 'custom hex' c { command-prompt -p 'Jump hex: background [text] [underline]' { set-option -g @jump-theme '%%' } }"
    fi
}
# Install the replacement before retiring the old key. A different plugin
# or the user may already have rebound it during the same reload.
old="$(tmux show-option -gqv @jump-bound-key)"
bind_jump | tmux source-file -
if [[ -n "$old" && "$old" != "$key" ]]; then
    binding="$(tmux list-keys -T prefix -- "$old" 2>/dev/null || true)"
    if [[ "$binding" == *"$bin"* ]]; then
        tmux unbind-key -T prefix -- "$old"
    fi
fi
tmux set-option -g @jump-bound-key "$key"
