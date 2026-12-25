#!/usr/bin/env bash
# Builds the Linux AppImage at target/release/Patchwork_<arch>.AppImage (amd64 on x86_64,
# aarch64 on aarch64).
#
# It holds the app, whose libraries (X11, Wayland keyboard, D-Bus) are on every Linux desktop, and
# the helpers Patchwork copies to SSH hosts: static Linux ones for x86_64 and aarch64, and the
# Windows one. They are built with cargo-zigbuild, which needs zig and cargo-zigbuild on PATH and
# the two musl targets and x86_64-pc-windows-gnu in rustup.
# appimagetool comes from PATH, or is downloaded to target/ the first time, and so is the AppImage
# runtime it puts at the front of the file.
set -euo pipefail
cd "$(dirname "$0")/../.."

host_arch=$(uname -m)
case "$host_arch" in
  x86_64)
    appimage_arch=amd64
    tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    appimage_arch=aarch64
    tool_sha256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    runtime_sha256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *)
    echo "Unsupported Linux architecture: $host_arch" >&2
    exit 1
    ;;
esac

# Build all three SSH helpers in one cargo-zigbuild invocation in a separate target dir so build
# scripts and proc macros compile once and run alongside the main app's build. Pass --package-only
# in CI when separate jobs already built the app and helpers into target/.
if [[ ${1:-} != --package-only ]]; then
  cargo zigbuild --release -p patchwork-runtime --bin patchwork-remote \
    --target-dir target/remote \
    --target x86_64-unknown-linux-musl \
    --target aarch64-unknown-linux-musl \
    --target x86_64-pc-windows-gnu &
  helpers=$!
  cargo build --release -p patchwork
  wait "$helpers"
fi

chmod +x target/release/patchwork \
  target/remote/x86_64-unknown-linux-musl/release/patchwork-remote \
  target/remote/aarch64-unknown-linux-musl/release/patchwork-remote

app=target/release/Patchwork.AppDir
rm -rf "$app"
mkdir -p "$app/usr/bin"
cp target/release/patchwork "$app/usr/bin/"
for arch in x86_64 aarch64; do
  cp "target/remote/$arch-unknown-linux-musl/release/patchwork-remote" "$app/usr/bin/patchwork-remote-linux-$arch"
done
cp target/remote/x86_64-pc-windows-gnu/release/patchwork-remote.exe "$app/usr/bin/patchwork-remote-windows-x86_64.exe"
ln -s usr/bin/patchwork "$app/AppRun"
sed 's|@EXEC@|patchwork|' packaging/patchwork.desktop > "$app/dev.patchwork.ade.desktop"
cp assets/logo.png "$app/dev.patchwork.ade.png"

# appimagetool 1.9.1 for the host architecture, by its SHA-256. A new version needs its hashes
# updated above: download each arch and run sha256sum on it.
cached_tool=target/appimagetool-$host_arch
tool=$(command -v appimagetool || echo "$cached_tool")
if [[ ! -x $tool ]]; then
  curl -fsSL --retry 5 --retry-all-errors -o "$tool" \
    "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$host_arch.AppImage"
  chmod +x "$tool"
fi
# The downloaded copy builds what the release then signs, so it is run only when it is the file
# that was pinned, each time. One found on PATH is the system's own to vouch for.
if [[ $tool == "$cached_tool" ]] &&
  ! echo "$tool_sha256  $tool" | sha256sum --check --status; then
  echo "$tool is not appimagetool 1.9.1 ($host_arch) as pinned in .github/scripts/build.sh; delete it and run again" >&2
  exit 1
fi
# The AppImage runtime from type2-runtime's 20251108 release, by its SHA-256. Left to itself,
# appimagetool downloads the newest runtime on every build, and that download fails now and then;
# a pinned copy in target/ is fetched once, with retries, and checked like the tool.
runtime=target/runtime-$host_arch
if ! echo "$runtime_sha256  $runtime" | sha256sum --check --status 2>/dev/null; then
  curl -fsSL --retry 5 --retry-all-errors -o "$runtime" \
    "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$host_arch"
  if ! echo "$runtime_sha256  $runtime" | sha256sum --check --status; then
    echo "$runtime is not the type2 runtime ($host_arch) pinned in .github/scripts/build.sh" >&2
    exit 1
  fi
fi
ARCH=$host_arch "$tool" --no-appstream --runtime-file "$runtime" "$app" \
  "target/release/Patchwork_${appimage_arch}.AppImage"
