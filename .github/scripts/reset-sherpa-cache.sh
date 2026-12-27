#!/usr/bin/env bash
# Clears a half-downloaded sherpa-onnx prebuilt cache, whose missing library would otherwise stay
# cached for every later build.
set -euo pipefail
cd "$(dirname "$0")/../.."

found=false
for lib in target/sherpa-onnx-prebuilt/*/lib/*sherpa-onnx-c-api.*; do
  [ -f "$lib" ] && found=true && break
done
if [ "$found" = false ]; then
  rm -rf target/sherpa-onnx-prebuilt target/release/build/sherpa-onnx-sys-* target/release/.fingerprint/sherpa-onnx-sys-*
fi
