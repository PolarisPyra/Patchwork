#!/usr/bin/env bash
# Points an update channel's release at the version just published, if the release contains
# everything the channel already has.
# Usage: point-channel.sh CHANNEL TRACKS [dispatch]
#   CHANNEL: preview or nightly; TRACKS: Preview or Stable, what the channel currently follows.
#   dispatch: when "dispatch", a channel whose base version collides with a release that does not
#   contain it dispatches a fresh Nightly from main.
set -euo pipefail
cd "$(dirname "$0")/../.."

channel=${1:?usage: point-channel.sh CHANNEL TRACKS [dispatch]}
tracks=${2:?usage: point-channel.sh CHANNEL TRACKS [dispatch]}
dispatch=${3:-}
name=${channel^}

gh release view "$channel" --repo "$GITHUB_REPOSITORY" > /dev/null 2>&1 \
  || { echo "There is no $name channel yet."; exit 0; }
mkdir -p "$RUNNER_TEMP/$channel"
current=$(gh release download "$channel" --repo "$GITHUB_REPOSITORY" -p latest.json -O - | jq -r .tag_name)
git -C main fetch -q origin "$SHA" 2> /dev/null || true
git -C main fetch -q origin tag "$channel" 2> /dev/null || true
channel_sha=$(git -C main rev-parse -q --verify "refs/tags/$channel^{commit}" || true)
if [ -n "$channel_sha" ] && ! git -C main merge-base --is-ancestor "$channel_sha" "$SHA"; then
  echo "$name is on $current ($channel_sha), which has commits not in $VERSION ($SHA)."
  if [ "$dispatch" = dispatch ] && [ "${current%%-*}" = "$VERSION" ]; then
    echo "$name's base version collides with $VERSION; dispatching a fresh $name from main."
    gh workflow run release.yml --repo "$GITHUB_REPOSITORY" --ref main -f mode="$channel" || true
  fi
  exit 0
fi
newest=$(printf '%s\n' "$VERSION" "$current" | sed 's/-/~/g' | sort -V | sed 's/~/-/g' | tail -n 1)
if [ "$newest" != "$VERSION" ]; then
  echo "$name is on $current, ahead of $VERSION."
  exit 0
fi
key=$(sed -n 's/^const SIGNING_KEY: &str = "\(.*\)";$/\1/p' \
  "$GITHUB_WORKSPACE/crates/patchwork-services/src/lifecycle/updates/release.rs")
jq --arg channel "$channel" '.channel = $channel' "$GITHUB_WORKSPACE/release/latest.json" > "$RUNNER_TEMP/$channel/latest.json"
(
  cd "$RUNNER_TEMP/$channel"
  "$GITHUB_WORKSPACE/.github/signer/node_modules/.bin/tauri" signer sign --app-version "$VERSION" latest.json > /dev/null
  base64 -d latest.json.sig > latest.json.minisig
  minisign -Vq -P "$key" -m latest.json -x latest.json.minisig
)
gh release upload "$channel" --repo "$GITHUB_REPOSITORY" --clobber \
  "$RUNNER_TEMP/$channel/latest.json" "$RUNNER_TEMP/$channel/latest.json.minisig"
gh release edit "$channel" --repo "$GITHUB_REPOSITORY" \
  --title "$name ($VERSION)" \
  --notes-file <(printf '%s currently tracks %s %s (%s, %s UTC). Settings → About → Updates → %s follows these builds.\n\n' "$name" "$tracks" "$VERSION" "$SHA" "$(date -u +'%Y-%m-%d %H:%M')" "$name"; cat "$RUNNER_TEMP/notes/notes.md")
git -C main push --force origin "$SHA:refs/tags/$channel"
