set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# Check formatting across the workspace
fmt-check:
    cargo fmt --all -- --check

# Format all crates in the workspace
fmt:
    cargo fmt --all

# Run workspace clippy with warnings denied
clippy:
    cargo clippy --workspace --exclude patchwork-android --all-targets -- -D warnings

# Run workspace clippy offline with warnings denied
clippy-offline:
    cargo clippy --offline --workspace --exclude patchwork-android --all-targets -- -D warnings

# Fast type-check of a single crate (e.g. just check-crate patchwork-app)
check-crate crate:
    cargo check -p {{crate}}

# Check formatting, clippy, and the remote helper without Android NDK
check:
    ./scripts/check.sh --no-android

# Run the full verification suite including Android targets
check-all:
    ./scripts/check.sh

# Check the SSH remote helper binary
remote-helper:
    cargo check -p patchwork-runtime --bin patchwork-remote

# Build the desktop app in debug mode
build-desktop:
    cargo build -p patchwork

# Build a single native Linux binary under 60 MB without local voice
build-compact:
    ./scripts/build-compact.sh

# Build the Linux AppImage release artifact
build-appimage:
    ./scripts/build.sh

# Audit dependencies against deny.toml
deny:
    cargo deny check

# Show duplicate dependency versions in the workspace graph
duplicates:
    cargo tree --duplicates

# Measure workspace compilation timings
timings:
    cargo build --workspace --timings
