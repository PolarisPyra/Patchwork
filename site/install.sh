#!/bin/sh
# Also shipped as the standalone launcher. Keep the entry point last for curl | sh.
set -eu
root=$HOME/.local/lib/patchwork
link=$HOME/.local/bin/patchwork
desktop=$HOME/.local/share/applications/dev.patchwork.ade.standalone.desktop
key='RWRXprrQ+eDX1VTXegp1CNjQ85EUGvB2gw6QQR/8pzPzVHjoIsayrxzc'
repo=https://github.com/PolarisPyra/Patchwork/releases
die() { echo "Patchwork: $*" >&2; exit 1; }
host_arch() {
    case "$(uname -sm)" in
        "Linux x86_64") echo x86_64 ;;
        "Linux aarch64") echo aarch64 ;;
        *) die "Requires Linux x86_64 or aarch64" ;;
    esac
}
asset_for_arch() {
    case "$1" in
        x86_64) echo Patchwork_amd64.tar.xz ;;
        aarch64) echo Patchwork_aarch64.tar.xz ;;
        *) die "Unsupported architecture: $1" ;;
    esac
}
valid() { case "$1" in *[!0-9a-z.-]*) return 1 ;; esac; printf '%s\n' "$1" | grep -Exq '[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]+\.[0-9]+|-pre\.[0-9]+)?'; }
# Whether version $1 is newer than $2, in semver order: 26.12.66, then 26.12.67-nightly.20261218.560,
# 26.12.67-pre.1 and 26.12.67.
# The channel a version was built for: stable, preview or nightly.
channel_of() { case "$1" in *-nightly.*) echo nightly ;; *-pre.*) echo preview ;; *) echo stable ;; esac; }
newer() {
    [ "$1" != "$2" ] || return 1
    if [ "${1%%-*}" != "${2%%-*}" ]; then
        set -- "${1%%-*}" "${2%%-*}"
    else
        case "$1" in *-*) ;; *) return 0 ;; esac
        case "$2" in *-*) ;; *) return 1 ;; esac
    fi
    [ "$(printf '%s\n' "$1" "$2" | sort -V | tail -1)" = "$1" ]
}
version() {
    target=$(readlink "$root/$1") || die "Missing $1"
    v=${target#versions/}
    valid "$v" && [ "$target" = "versions/$v" ] || die "Invalid $1"
    echo "$v"
}
switch_to() {
    ln -s "versions/$2" "$tmp/$1"
    mv -Tf "$tmp/$1" "$root/$1"
    printf '%s %s %s\n' "$(date -u +%FT%TZ)" "$1" "$2" >> "$root/update.log" || true
}
lock() {
    exec 9>"$root/lock"
    flock -n 9 || die "Another installation is in progress"
    tmp=$(mktemp -d "$root/.stage.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
}
rollback() {
    old=$(version previous)
    [ -x "$root/versions/$old/bin/patchwork" ] || die "Missing rollback executable"
    failed=$(version current)
    switch_to current "$old"
    switch_to previous "$failed"
    echo "$failed" > "$root/blocked"
    rm -f "$root/pending"
}
fetch() {
    curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 --connect-timeout 15 --max-time 900 "$@"
}
fetch_manifest() {
    attempt=1
    while [ "$attempt" -lt 4 ]; do
        if fetch "$1/latest.json" -o "$tmp/json" 2>/dev/null \
            && fetch "$1/latest.json.minisig" -o "$tmp/sig" 2>/dev/null \
            && minisign -Vq -P "$key" -m "$tmp/json" -x "$tmp/sig" >/dev/null 2>&1
        then
            return 0
        fi
        sleep "$attempt"
        attempt=$((attempt + 1))
    done
    fetch "$1/latest.json" -o "$tmp/json"
    fetch "$1/latest.json.minisig" -o "$tmp/sig"
    minisign -Vq -P "$key" -m "$tmp/json" -x "$tmp/sig"
}
update() {
    for tool in curl jq minisign xz tar sha256sum; do
        command -v "$tool" >/dev/null || die "Install $tool first"
    done
    case "$channel" in
        stable) url=$repo/latest/download ;;
        preview|nightly) url=$repo/download/$channel ;;
        *) die "Unknown channel" ;;
    esac
    fetch_manifest "$url"
    next=$(jq -er --arg c "$channel" 'select((.channel // "stable")==$c) | .tag_name | ltrimstr("v")' "$tmp/json")
    valid "$next" || die "Invalid version"
    [ "$(channel_of "$next")" = "$channel" ] || die "Unexpected update channel"
    if [ "$installing" = no ]; then
        now=$(version current)
        [ -z "${expected:-}" ] || [ "$expected" = "$next" ] || die "Release changed, check again"
        if [ "$(channel_of "$now")" != "$channel" ]; then
            : # Switching channels moves directly to the chosen channel's latest build.
        elif jq -e --arg now "$now" '(.withdrawn // []) | map(ltrimstr("v")) | index($now)' "$tmp/json" >/dev/null; then
            : # The running version was withdrawn, so this release replaces it even if it is older.
        elif ! newer "$next" "$now"; then
            [ -z "${expected:-}" ] || die "Already updated or newer"
            echo "Up to date ($now)"
            return
        fi
        echo "Available: $next"
        [ "${check:-}" != --check ] || return 0
        [ ! -e "$root/pending" ] || die "Launch the pending version first"
        [ "$(cat "$root/blocked" 2>/dev/null || true)" != "$next" ] || die "Version rolled back"
    fi
    asset_name=$(asset_for_arch "$arch")
    jq -e --arg name "$asset_name" '.assets[] | select(.name==$name)' "$tmp/json" > "$tmp/asset"
    digest=$(jq -er '.digest | capture("^sha256:(?<hash>[a-f0-9]{64})$").hash' "$tmp/asset")
    archive=$root/$digest.part
    [ "$(df -Pk "$root" | awk 'END {print $4}')" -gt 1048576 ] || die "Need 1 GiB free"
    asset=$(jq -er .browser_download_url "$tmp/asset")
    fetch -C - "$asset" -o "$archive" || fetch "$asset" -o "$archive"
    if [ "$(sha256sum < "$archive" | cut -d' ' -f1)" != "$digest" ]; then
        rm -f "$archive"
        die "Checksum mismatch"
    fi
    jq -er .signature "$tmp/asset" > "$tmp/sig"
    minisign -Vq -P "$key" -m "$archive" -x "$tmp/sig"
    mkdir "$tmp/tree"
    tar -xJf "$archive" --no-same-owner -C "$tmp/tree"
    tree=$tmp/tree
    [ "$(cat "$tree/version")" = "$next" ] && [ -x "$tree/bin/patchwork" ] &&
        [ -x "$tree/launcher" ] && [ -f "$tree/logo.png" ] && [ -f "$tree/patchwork.desktop" ] || die "Incomplete archive"
    # An interruption after staging can leave a complete, inactive version.
    if [ -d "$root/versions/$next" ]; then
        diff -qr "$tree" "$root/versions/$next" || die "Existing version differs"
    else
        mv -T "$tree" "$root/versions/$next"
    fi
    rm -f "$archive"
    if [ "$installing" = yes ]; then
        jq -n --arg channel "$channel" --arg arch "$arch" '{schema_version:1,install_type:"standalone",managed_by:"patchwork",architecture:$arch,channel:$channel}' > "$root/install.json"
        switch_to current "$next"
        # Use a separate desktop ID so an existing AppImage entry survives uninstall.
        awk -v exe="$link" -v icon="$root/current/logo.png" '
          /^Exec=/ { print "Exec=\"" exe "\""; next }
          /^Icon=/ { print "Icon=" icon; next } 1' "$root/current/patchwork.desktop" > "$root/desktop"
        (set -C; cat "$root/desktop" > "$desktop")
        ln -s "$root/current/launcher" "$link"
    else
        jq --arg channel "$channel" '.channel=$channel' "$root/install.json" > "$tmp/receipt"
        mv -T "$tmp/receipt" "$root/install.json"
        switch_to previous "$now"
        echo "$next" > "$tmp/pending"
        mv -T "$tmp/pending" "$root/pending"
        switch_to current "$next"
    fi
    echo "Installed Patchwork $next"
}
main() {
    installing=no
    case "$0" in
        */launcher|*/patchwork|patchwork) ;;
        *)
            arch=$(host_arch)
            channel=${1:-stable}
            installing=yes
            for file in "$link" "$desktop" "$root"; do
                [ ! -e "$file" ] && [ ! -L "$file" ] || die "Already exists: $file"
            done
            mkdir -p "$(dirname "$link")" "$(dirname "$desktop")" "$(dirname "$root")"
            mkdir -m 700 "$root"
            (trap 'rm -rf "$root"' EXIT
             mkdir "$root/versions"
             lock
             trap 'rm -rf "$root"' EXIT
             update
             trap - EXIT
             rm -rf "$tmp")
            return ;;
    esac
    [ "$(readlink "$link")" = "$root/current/launcher" ] || die "Invalid installation"
    [ ! -L "$root" ] && [ -f "$root/install.json" ] || die "Missing installation receipt"
    case "${1:-}" in
        version) version current ;;
        update)
            lock
            arch=$(host_arch)
            channel=$(jq -er --arg arch "$arch" 'select(.schema_version==1 and .managed_by=="patchwork" and .install_type=="standalone" and .architecture==$arch) | .channel' "$root/install.json")
            check=${2:-}
            expected=${3:-}
            if [ "$check" = --expect ] && [ -n "${4:-}" ]; then channel=$4; fi
            update ;;
        rollback) lock; rollback ;;
        uninstall)
            lock
            printf 'Remove standalone Patchwork and keep user data? [y/N] '
            read -r answer
            [ "$answer" = y ] || exit 1
            if cmp -s "$root/desktop" "$desktop"; then rm -f "$desktop"; fi
            rm -f "$link"
            rm -rf "$root" ;;
        *)
            if [ ! -f "$root/pending" ] || [ "$#" -gt 0 ]; then exec "$root/current/bin/patchwork" "$@"; fi
            lock
            next=$(version current)
            if [ "$(cat "$root/pending")" != "$next" ]; then
                # The process stopped before the atomic current switch.
                rm -f "$root/pending"
                rm -rf "$tmp"
                exec "$root/current/bin/patchwork" "$@" 9>&-
            fi
            "$root/current/bin/patchwork" "$@" 9>&- &
            pid=$!
            while kill -0 "$pid" 2>/dev/null && [ -f "$root/pending" ]; do sleep 1; done
            if [ -f "$root/pending" ]; then
                rollback
                rm -rf "$tmp"
                exec "$root/current/bin/patchwork" "$@" 9>&-
            fi
            old=$(version previous)
            for dir in "$root"/versions/*; do
                v=${dir##*/}
                if valid "$v" && [ "$v" != "$next" ] && [ "$v" != "$old" ] && [ "$(cat "$dir/version")" = "$v" ]; then
                    rm -rf "$dir"
                fi
            done
            flock -u 9
            wait "$pid" ;;
    esac
}
main "$@"
