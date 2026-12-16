#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

usage="usage: scripts/check.sh [--no-android | --package NAME | --help]"
android=1
case "${1:-}" in
  --package)
    if [ "$#" -ne 2 ]; then echo "$usage" >&2; exit 2; fi
    exec cargo check -p "$2"
    ;;
  --help|-h)
    echo "$usage"
    echo "Run workspace checks, skip the Android cross-check, or check one package."
    exit 0
    ;;
  --no-android) android=0 ;;
  "") ;;
  *) echo "$usage" >&2; exit 2 ;;
esac
if [ "$#" -gt 1 ]; then echo "$usage" >&2; exit 2; fi

step() { printf '\n== %s\n' "$1"; }

step "fmt"
cargo fmt --all -- --check

step "clippy"
cargo clippy --workspace --exclude patchwork-android --all-targets -- -D warnings

step "remote helper"
cargo check -p patchwork-runtime --bin patchwork-remote

if [ "$android" = 1 ]; then
  sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
  ndk=${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -n1)}
  if [ -z "$ndk" ] || [ ! -d "$ndk" ]; then
    echo "no Android NDK found; set ANDROID_NDK_HOME or pass --no-android" >&2
    exit 1
  fi
  bin=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
  step "clippy android"
  CC_aarch64_linux_android=$bin/aarch64-linux-android30-clang \
  CXX_aarch64_linux_android=$bin/aarch64-linux-android30-clang++ \
  AR_aarch64_linux_android=$bin/llvm-ar \
  CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$bin/aarch64-linux-android30-clang \
  ANDROID_NDK_HOME=$ndk \
    cargo clippy -p patchwork-android -p loom-android --target aarch64-linux-android --all-targets -- -D warnings
fi

step "ok"
