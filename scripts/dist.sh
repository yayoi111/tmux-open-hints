#!/usr/bin/env bash
# Build a universal macOS package and two static Linux packages from macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -s) == Darwin ]] || { echo "Packaging requires a Mac with Swift." >&2; exit 1; }
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
prefix="tmux-open-hints-v$version"
out="$PWD/target/dist"
mkdir -p "$out"
work=$(mktemp -d "$out/.build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
export MACOSX_DEPLOYMENT_TARGET=12.0 COPYFILE_DISABLE=1
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
cargo build --locked --release --target-dir target \
    --target aarch64-apple-darwin --target x86_64-apple-darwin \
    --target aarch64-unknown-linux-musl --target x86_64-unknown-linux-musl

for arch in arm64 x86_64; do
    swiftc -O -target "$arch-apple-macosx$MACOSX_DEPLOYMENT_TARGET" macos/*.swift -o "$work/$arch"
done
lipo -create "$work/arm64" "$work/x86_64" -output "$work/JumpOverlay"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/tmux-open-hints -output "$work/tmux-open-hints"
for file in tmux-open-hints JumpOverlay; do
    lipo "$work/$file" -verify_arch arm64 x86_64
    codesign --force --sign - "$work/$file"
    codesign --verify --all-architectures "$work/$file"
done
[[ $("$work/tmux-open-hints" --version) == "tmux-open-hints $version" ]]
tar -czf "$out/$prefix-macos-universal.tar.gz" -C "$work" tmux-open-hints JumpOverlay
for arch in aarch64 x86_64; do
    tar -czf "$out/$prefix-linux-$arch.tar.gz" \
        -C "target/$arch-unknown-linux-musl/release" tmux-open-hints
done
cd "$out"
shasum -a 256 "$prefix-"{linux-aarch64,linux-x86_64,macos-universal}.tar.gz > SHA256SUMS
cat SHA256SUMS
