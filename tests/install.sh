#!/usr/bin/env bash
# Offline installer tests. The fake downloader only accepts a versioned asset.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/plugin/scripts" "$work/tools" "$work/pkg"
cp scripts/install.sh "$work/plugin/scripts/"
cd "$work/plugin"
export PATH="$work/tools:$PATH" FIXTURES="$work"
cat > "$work/tools/uname" <<'SH'
#!/bin/sh
case "$1" in -s) echo "$OS";; -m) echo "$ARCH";; esac
SH
cat > "$work/tools/curl" <<'SH'
#!/bin/bash
set -eu
while [[ $1 != -o ]]; do shift; done
[[ $3 == "https://github.com/yayoi111/tmux-open-hints/releases/download/v$VERSION/$ASSET" ]]
echo "$3" >> "$FIXTURES/requests"
cp "$FIXTURES/$ASSET" "$2"
SH
cat > "$work/tools/make" <<'SH'
#!/bin/sh
touch "$FIXTURES/unexpected-build"
exit 1
SH
chmod +x "$work/tools/"*
cat > "$work/pkg/tmux-open-hints" <<'SH'
#!/bin/sh
echo "tmux-open-hints $VERSION"
SH
touch "$work/pkg/JumpOverlay"

fixture() {
    export OS=$1 ARCH=$2 VERSION=$3 ASSET="tmux-open-hints-v$3-$4.tar.gz"
    printf 'version = "%s"\n' "$VERSION" > Cargo.toml
    tar -czf "$work/$ASSET" -C "$work/pkg" tmux-open-hints JumpOverlay
    if command -v sha256sum >/dev/null; then
        (cd "$work" && sha256sum "$ASSET") > SHA256SUMS
    else
        (cd "$work" && shasum -a 256 "$ASSET") > SHA256SUMS
    fi
}
reject() {
    if ./scripts/install.sh >"$work/log" 2>&1; then
        echo "Unexpected install success" >&2
        exit 1
    fi
    cmp "$work/previous" prebuilt/tmux-open-hints
    cmp "$work/marker" prebuilt/.installed
}

fixture Linux x86_64 1.0.0 linux-x86_64
bin=$(./scripts/install.sh)
[[ -x $bin && ! -e prebuilt/JumpOverlay ]]
cp "$bin" "$work/previous"
cp prebuilt/.installed "$work/marker"
[[ $(./scripts/install.sh) == "$bin" && $(wc -l < "$work/requests") -eq 1 ]]

fixture Linux aarch64 1.1.0 linux-aarch64
echo corrupt > "$work/$ASSET"
reject
grep -q 'SHA-256 mismatch' "$work/log"
echo 'untrusted manifest' > SHA256SUMS
reject
printf '#!/bin/sh\necho "tmux-open-hints 0.0.1"\n' > "$work/pkg/tmux-open-hints"
fixture Linux arm64 1.1.0 linux-aarch64
reject
grep -q 'Unexpected binary version' "$work/log"
cp "$work/previous" "$work/pkg/tmux-open-hints"
fixture Linux aarch64 1.1.0 linux-aarch64
./scripts/install.sh >/dev/null
grep -q 'linux-aarch64' "$work/requests"
fixture Darwin arm64 1.2.0 macos-universal
./scripts/install.sh >/dev/null
[[ -x prebuilt/JumpOverlay ]]
ARCH=x86_64 ./scripts/install.sh >/dev/null
[[ $(wc -l < "$work/requests") -eq 5 && ! -e $work/unexpected-build ]]
echo 'Prebuilt installation, cache, upgrade and integrity checks passed.'
