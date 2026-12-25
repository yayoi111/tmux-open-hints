#!/usr/bin/env bash
# Print just the executable path. TPM runs this on every config reload.
set -euo pipefail
cd "$(dirname "$0")/.."

files=(tmux-open-hints)
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64|Darwin-x86_64) platform=macos-universal; files+=(JumpOverlay) ;;
    Linux-aarch64|Linux-arm64) platform=linux-aarch64 ;;
    Linux-x86_64|Linux-amd64) platform=linux-x86_64 ;;
    *) platform=source ;;
esac

if [[ ${1:-} == on || $platform == source ]]; then
    export PATH="$PATH:$HOME/.cargo/bin"
    make -sq all || make -s all >&2
    echo "$PWD/bin/tmux-open-hints"
    exit 0
fi

version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
asset="tmux-open-hints-v$version-$platform.tar.gz"
digest=$(awk -v file="$asset" '$2 == file {print $1}' SHA256SUMS)
if [[ ! $digest =~ ^[a-f0-9]{64}$ ]]; then
    echo "Missing or invalid checksum for $asset" >&2
    exit 1
fi

dest="$PWD/prebuilt"
if [[ -f $dest/.installed && $(<"$dest/.installed") == "$digest $asset" &&
      -x $dest/tmux-open-hints && ( $platform != macos-universal || -x $dest/JumpOverlay ) ]]; then
    echo "$dest/tmux-open-hints"
    exit 0
fi

mkdir -p "$dest"
work=$(mktemp -d "$dest/.download.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"
url="https://github.com/yayoi111/tmux-open-hints/releases/download/v$version/$asset"
if command -v curl >/dev/null; then
    curl -qfsSL --proto '=https' --max-time 30 -o "$asset" "$url"
else
    wget -q -T 30 -t 1 -O "$asset" "$url"
fi
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$asset")
else
    actual=$(shasum -a 256 "$asset")
fi
if [[ ${actual%% *} != "$digest" ]]; then
    echo "SHA-256 mismatch for $asset" >&2
    exit 1
fi

tar -xzf "$asset" "${files[@]}"
chmod 755 "${files[@]}"
[[ $(./tmux-open-hints --version) == "tmux-open-hints $version" ]] || {
    echo "Unexpected binary version in $asset" >&2
    exit 1
}
# Replace complete files on the same filesystem. Write the cache marker last.
for file in "${files[@]}"; do mv -f "$file" "$dest/$file"; done
echo "$digest $asset" > .installed
mv -f .installed "$dest/.installed"
echo "$dest/tmux-open-hints"
