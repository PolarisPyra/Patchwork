#!/usr/bin/env bash
# Build one native Linux desktop binary without the offline voice engine.
set -euo pipefail
cd "$(dirname "$0")/.."

# The binary runs where it was built, so it can use the relocation format its glibc supports.
export PATCHWORK_RELR="${PATCHWORK_RELR:-1}"
cargo build --locked --profile compact -p patchwork --no-default-features
binary="${CARGO_TARGET_DIR:-target}/compact/patchwork"
bytes=$(wc -c < "$binary")
printf '%s weighs %d bytes\n' "$binary" "$bytes"
if (( bytes >= 60000000 )); then
    echo 'Compact desktop must be smaller than 60 MB.' >&2
    exit 1
fi
