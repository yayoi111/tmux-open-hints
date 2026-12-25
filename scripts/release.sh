#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
fail() { echo "$*" >&2; exit 1; }
repo=yayoi111/tmux-open-hints
number='(0|[1-9][0-9]*)'
[[ ${VERSION:-} =~ ^$number\.$number\.$number$ ]] || fail "Usage: make $1 VERSION=X.Y.Z"
tag="v$VERSION"
branch="release/$tag"
out="$PWD/bin/releases/$tag"
[[ $(gh api user --jq .login) == yayoi111 ]] || fail "Only the repository owner can release."
for url in "$(git remote get-url origin)" "$(git remote get-url --push origin)"; do
    case "${url%.git}" in
        "https://github.com/$repo"|"git@github.com:$repo") ;;
        *) fail "Check origin." ;;
    esac
done
git fetch origin main
main=$(git rev-parse FETCH_HEAD)
tags=$(git ls-remote origin "refs/tags/$tag")
[[ -z $tags ]] || fail "$tag already exists."

prepare() {
    [[ -z $(git status --porcelain) ]] || fail "Commit your changes first."
    git merge-base --is-ancestor "$main" HEAD || fail "Update your branch from main first."
    [[ ! -e $out ]] || fail "Already staged in $out. Keep the reviewed artifacts."
    branches=$(git ls-remote origin "refs/heads/$branch")
    [[ -z $branches ]] || fail "$branch already exists."
    if git cat-file -e "$main:SHA256SUMS" 2>/dev/null; then
        current=$(git show "$main:Cargo.toml" | awk -F '"' '/^version = / {print $2; exit}')
        [[ $VERSION != "$current" && $(printf '%s\n' "$current" "$VERSION" | sort -V | tail -1) == "$VERSION" ]] ||
            fail "Choose a version newer than $current."
    fi
    tmp=$(mktemp -d /tmp/tmux-open-hints.XXXXXXXX)
    git worktree add --detach "$tmp" HEAD
    trap 'git worktree remove --force "$tmp"' EXIT
    (
        cd "$tmp"
        # Change only our own package version. Keep dependency versions locked.
        sed -i.bak "/^\[package\]/,/^\[/s/^version = .*/version = \"$VERSION\"/" Cargo.toml
        sed -i.bak "/^name = \"tmux-open-hints\"$/{n;s/^version = .*/version = \"$VERSION\"/;}" Cargo.lock
        rm Cargo.toml.bak Cargo.lock.bak
        make check test dist
        cp target/dist/SHA256SUMS .
        git add Cargo.toml Cargo.lock SHA256SUMS
        git commit -m "Prepare $tag"
        mkdir -p "$out"
        cp target/dist/* "$out/"
        git rev-parse 'HEAD^{tree}' > "$out/tree"
        git push --force-with-lease="refs/heads/$branch:" origin "HEAD:refs/heads/$branch"
    )
    gh pr create -R "$repo" --base main --head "$branch" --title "Release $tag" \
        --body "Review the code and SHA256SUMS for $tag. Confirm owner-review in Actions, then merge. The owner can publish the exact reviewed archives with \`make publish VERSION=$VERSION\`."
}

publish() {
    [[ -f $out/tree ]] || fail "Missing local release files in $out."
    merged=$(gh pr list -R "$repo" --head "$branch" --base main --state merged \
        --json mergeCommit,mergedBy,isCrossRepository \
        --jq '.[] | select(.isCrossRepository == false and .mergedBy.login == "yayoi111") | .mergeCommit.oid')
    [[ $merged == "$main" ]] || fail "The owner must merge $branch into main before publishing."
    [[ $(git rev-parse "$main^{tree}") == "$(<"$out/tree")" ]] || fail "Reviewed source changed."
    [[ $(gh api "repos/$repo/immutable-releases" --jq .enabled) == true ]] || fail "Enable immutable releases."
    git show "$main:SHA256SUMS" | cmp - "$out/SHA256SUMS"
    cd "$out"
    files=("tmux-open-hints-$tag-"{linux-aarch64,linux-x86_64,macos-universal}.tar.gz)
    shasum -a 256 "${files[@]}" | cmp - SHA256SUMS
    gh release create "$tag" -R "$repo" --target "$main" --title "$tag" --generate-notes \
        SHA256SUMS "${files[@]}"
}

case "$1" in
    release) prepare ;;
    publish) publish ;;
    *) fail "Use make release or make publish." ;;
esac
