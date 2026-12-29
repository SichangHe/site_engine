#!/usr/bin/env bash
# Usage: release.sh
# Releases the version in Cargo.toml from the pushed `main`, waits until the file can be
# downloaded (about 2 minutes), and prints the two lines for scripts/build.sh of the website.
# Needs a signed-in `gh`; takes very little of this machine.
set -euo pipefail
cd "$(dirname "$0")"
version=v$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
git fetch -q --tags origin
[ -z "$(git status --porcelain)" ] && [ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] ||
    { echo "Commit and push to main first." >&2; exit 1; }
if ! git rev-parse -q --verify "refs/tags/$version" >/dev/null; then
    git tag "$version"
    git push -q origin "$version"
fi
[ "$(git rev-parse "$version^{commit}")" = "$(git rev-parse HEAD)" ] ||
    { echo "$version is released already: raise the version in Cargo.toml." >&2; exit 1; }
until run=$(gh run list --branch "$version" --limit 1 --json databaseId -q '.[0].databaseId') && [ -n "$run" ]; do sleep 3; done
gh run watch "$run" --exit-status --interval 5 >/dev/null || { echo "The release failed: gh run view $run --log-failed" >&2; exit 1; }
file=site_engine-x86_64-unknown-linux-musl
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
gh release download "$version" --dir "$dir" --pattern "$file*"
(cd "$dir" && sha256sum --check --quiet "$file.sha256")
echo "version=$version"
echo "sha256=$(cut -d' ' -f1 "$dir/$file.sha256")"
