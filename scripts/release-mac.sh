#!/bin/sh
# Mac half of a release (Apple Silicon only): `sh scripts/release-mac.sh` after pushing the tag (see README).
# Builds and signs the updater bundle here, then uploads the .dmg, .app.tar.gz and .sig to the draft release
# that CI created for the tag. The CI publish job waits for these files, writes latest.json and publishes.
# Never `set -x`: the signing key and the GitHub token live in the environment.
set -eu
cd "$(dirname "$0")/.."

repo=joacomonte/monti-git
key_file=/Users/monti/.config/monti-access/monti-git-updater.key
version=$(sed -nE 's/^version = "([^"]+)"/\1/p' src-tauri/Cargo.toml | head -n1)
tag="v$version"
bundle=src-tauri/target/aarch64-apple-darwin/release/bundle
dmg="$bundle/dmg/Monti Git_${version}_aarch64.dmg"
archive="$bundle/macos/Monti Git.app.tar.gz"

fail() { echo "release-mac: $*" >&2; exit 1; }

[ -n "$version" ] || fail "no version in src-tauri/Cargo.toml"
[ -r "$key_file" ] || fail "no signing key at $key_file"

# The build must match the pushed tag (annotated tags: the peeled ^{} line, listed last, is the commit).
tag_sha=$(git ls-remote --tags origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -n1 | cut -f1)
[ -n "$tag_sha" ] || fail "tag $tag isn't on origin: git tag $tag && git push origin main $tag"
[ "$tag_sha" = "$(git rev-parse HEAD)" ] || fail "HEAD isn't $tag: check out the tagged commit"

# The active gh account can't push to this repo: always the joacomonte token.
GH_TOKEN=$(gh auth token --user joacomonte) || fail "no gh login for joacomonte: gh auth login"
export GH_TOKEN

echo "Building $tag for Apple Silicon…"
TAURI_SIGNING_PRIVATE_KEY=$(cat "$key_file") TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" \
  pnpm tauri build --target aarch64-apple-darwin
for f in "$dmg" "$archive" "$archive.sig"; do [ -f "$f" ] || fail "build output missing: $f"; done

# Drafts aren't findable by tag: list the releases and pick the draft for it. CI creates it within a minute
# of the tag push; wait up to 20 min (60 × 20 s).
tries=0
while :; do
  id=$(gh api "repos/$repo/releases" --jq ".[] | select(.draft and .tag_name == \"$tag\") | .id" | head -n1)
  [ -n "$id" ] && break
  tries=$((tries + 1))
  [ "$tries" -lt 60 ] || fail "no draft release for $tag after 20 min: check the release workflow"
  echo "Waiting for the draft release of $tag…"
  sleep 20
done

existing=$(gh api "repos/$repo/releases/$id" --jq '.assets[].name')
upload() { # file, asset name; the token goes through stdin so it doesn't show in `ps`
  if printf '%s\n' "$existing" | grep -qxF "$2"; then fail "$2 is already in the draft: delete it there to re-upload"; fi
  printf 'Authorization: Bearer %s\n' "$GH_TOKEN" | curl -sSf -X POST -H @- -H "Content-Type: application/octet-stream" \
    --data-binary @"$1" "https://uploads.github.com/repos/$repo/releases/$id/assets?name=$2" > /dev/null
  echo "Uploaded $2"
}
# The .sig goes last: the publish job takes it as the sign that the Mac files are all there.
upload "$dmg" "Monti.Git_${version}_aarch64.dmg"
upload "$archive" "Monti.Git_${version}_aarch64.app.tar.gz"
upload "$archive.sig" "Monti.Git_${version}_aarch64.app.tar.gz.sig"
echo "Done: CI publishes $tag once Windows is built."
