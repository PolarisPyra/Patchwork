#!/usr/bin/env bash
# Use real signatures and a local transport in a disposable home.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export HOME="$work/home with spaces" PATH="$work:$PATH" FIXTURES="$work"
mkdir -p "$HOME" "$work/tree/bin"
minisign -G -W -p "$work/pub" -s "$work/key" >/dev/null
key=$(tail -1 "$work/pub")
grep -F "$(sed -n 's/^const SIGNING_KEY: \&str = "\(.*\)";$/\1/p' crates/patchwork-services/src/lifecycle/updates/release.rs)" site/install.sh >/dev/null
sed "s|^key=.*|key='$key'|" site/install.sh > "$work/tree/launcher"
chmod +x "$work/tree/launcher"
cp assets/logo.png packaging/patchwork.desktop "$work/tree/"
cat > "$work/curl" <<'SH'
#!/bin/sh
while [ "$#" -gt 3 ]; do shift; done
cp "$FIXTURES/${1##*/}" "$3"
SH
chmod +x "$work/curl"
cd "$work"
sign() { minisign -S -s key -m "$1" -x "$1.minisig"; }
release() {
    echo "$1" > tree/version
    printf '#!/bin/sh\n%s\n' "$2" > tree/bin/patchwork
    chmod +x tree/bin/patchwork
    tar -cJf archive -C tree .
    sign archive
    jq -n --arg tag "$1" --rawfile sig archive.minisig --arg hash "$(sha256sum < archive | cut -d' ' -f1)" \
        '{tag_name:$tag,assets:[{name:"Patchwork_amd64.tar.xz",browser_download_url:"https://example.invalid/archive",digest:("sha256:"+$hash),signature:$sig}]}' > latest.json
    sign latest.json
}
app=$HOME/.local/bin/patchwork
root=$HOME/.local/lib/patchwork
release 1.0.0 'exit 0'
sh < tree/launcher
[[ $("$app" version) == 1.0.0 ]]
release 1.0.1 'rm -f "$HOME/.local/lib/patchwork/pending"'
"$app" update --check
[[ $("$app" version) == 1.0.0 ]]
if flock "$root/lock" "$app" update; then exit 1; fi
echo " " >> latest.json
if "$app" update; then exit 1; fi
sign latest.json
echo bad >> archive
if "$app" update; then exit 1; fi
[[ $("$app" version) == 1.0.0 ]]
release 1.0.1 'rm -f "$HOME/.local/lib/patchwork/pending"'
"$app" update --expect 1.0.1
"$app"
[[ $("$app" version) == 1.0.1 && ! -f "$root/pending" ]]
release 1.0.2 'exit 1'
"$app" update
"$app"
[[ $("$app" version) == 1.0.1 ]]
if "$app" update; then exit 1; fi
release 1.0.3 'rm -f "$HOME/.local/lib/patchwork/pending"'
"$app" update
"$app"
[[ ! -d "$root/versions/1.0.0" ]]
"$app" rollback
[[ $("$app" version) == 1.0.1 ]]
release 1.0.4-nightly.20261218.1 'rm -f "$HOME/.local/lib/patchwork/pending"'
jq '.channel="nightly"' latest.json > temp.json
mv temp.json latest.json
sign latest.json
if "$app" update --expect 1.0.4-nightly.20261218.1 stable; then exit 1; fi
"$app" update --expect 1.0.4-nightly.20261218.1 nightly
"$app"
[[ $("$app" version) == 1.0.4-nightly.20261218.1 && $(jq -r .channel "$root/install.json") == nightly ]]
release 1.0.4 'rm -f "$HOME/.local/lib/patchwork/pending"'
"$app" update --expect 1.0.4 stable
"$app"
[[ $("$app" version) == 1.0.4 && $(jq -r .channel "$root/install.json") == stable ]]
release 1.0.5 'rm -f "$HOME/.local/lib/patchwork/pending"'
"$app" update --expect 1.0.5
"$app"
release 1.0.4 'rm -f "$HOME/.local/lib/patchwork/pending"'
if "$app" update --expect 1.0.4; then exit 1; fi
jq '.withdrawn=["1.0.5"]' latest.json > temp.json
mv temp.json latest.json
sign latest.json
"$app" update --expect 1.0.4
"$app"
[[ $("$app" version) == 1.0.4 ]]
echo y | "$app" uninstall
[[ ! -L "$app" && ! -e "$root" ]]
