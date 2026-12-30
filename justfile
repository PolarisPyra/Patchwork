set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# Run the pre-PR checks in order and stop on the first failure
verify: fmt-check clippy

# Link the desktop app only after the pre-PR checks pass
verify-desktop: verify build-desktop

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

# Check the SSH remote helper binary
remote-helper:
    cargo check -p patchwork-runtime --bin patchwork-remote

# Build the desktop app in debug mode
build-desktop:
    cargo build -p patchwork

# Build the Linux AppImage release artifact
build-appimage:
    ./.github/scripts/build.sh

# Audit dependencies against deny.toml
deny:
    cargo deny check

# Show duplicate dependency versions in the workspace graph
duplicates:
    cargo tree --duplicates

# Measure workspace compilation timings
timings:
    cargo build --workspace --timings
