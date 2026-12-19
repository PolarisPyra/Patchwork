#!/usr/bin/env bash
# Set the workspace version in Cargo.toml and every workspace member's entry in Cargo.lock.
# Usage: .github/scripts/set-version.sh YY.M.N, a preview such as 26.12.67-pre.2, or a nightly such as
# 26.12.67-nightly.20261218.560
set -euo pipefail
cd "$(dirname "$0")/../.."

version=${1:?usage: set-version.sh VERSION}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]+\.[0-9]+|-pre\.[0-9]+)?$ ]] \
    || { echo "$version is not a version (YY.M.N, YY.M.N-pre.K or YY.M.N-nightly.DATE.RUN)" >&2; exit 1; }

sed -i.bak "/^\[workspace.package\]/,/^\[/s/^version = \".*\"/version = \"$version\"/" Cargo.toml
rm Cargo.toml.bak

# Workspace members are the lockfile packages with no source line. The first pass finds them, the
# second rewrites the version line that follows each one's name.
tmp=$(mktemp)
awk -v version="$version" '
    FNR == NR { if (/^name = /) { member[$3] = 1; last = $3 } if (/^source = /) delete member[last]; next }
    /^name = / { name = $3 }
    /^version = / && name in member { $0 = "version = \"" version "\"" }
    { print }' Cargo.lock Cargo.lock > "$tmp"
mv "$tmp" Cargo.lock
