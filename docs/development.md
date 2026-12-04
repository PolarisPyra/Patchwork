# Development

How to build Patchwork from source, run it in development, and run the checks before you send a change.

## Requirements

- Rust (edition 2024; see `rust-version` in `Cargo.toml`)
- On Linux, the libraries GPUI links against: D-Bus, fontconfig, FreeType, Wayland, xcb, and
  xkbcommon (on Debian and Ubuntu, `libdbus-1-dev libfontconfig-dev libfreetype-dev
  libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`)

## Run the app in development

```sh
cargo run
```

`apps/desktop` (`patchwork`) is the workspace's default member, so `cargo run` and `cargo build`
target the desktop app directly (`cargo run -p patchwork` is equivalent). The debug build optimizes
its dependencies (see the root `Cargo.toml`), so the first build takes a while and later ones
rebuild only what changed.

## GPUI and icons

- **GPUI** is `gpui-kit` from crates.io (`gpui = { package = "gpui-kit" }` in `Cargo.toml`). Its
  components draw in Patchwork's theme, which `crates/patchwork-ui/src/theme/component_theme.rs` copies
  into gpui-component's on every theme change.
- **Icons** live as SVGs under `assets/icons/`. `crates/patchwork-ui/build.rs`
  packs and compresses them at build time into `icons.pack` and generates the typed `IconName` enum;
  in debug builds, icons are read from disk, so an edited icon shows on the next launch. `IconName`
  implements gpui-component's `IconNamed`, so a kit button takes one as `.icon(IconName::X)`.

## Build the AppImage

```sh
scripts/build.sh
```

It writes `target/release/Patchwork_amd64.AppImage`; see [Releasing](release.md). The AppImage
carries the helpers (`crates/patchwork-services/src/bin/patchwork-remote`, `patchwork-remote`) Patchwork copies to SSH hosts, which the
script cross-compiles, so it needs `zig` and `cargo-zigbuild` on `PATH`, and these targets in
rustup:

```sh
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-pc-windows-gnu
```

## Build the Android client

```sh
scripts/cargo-android
```

It builds `target/android/Patchwork.apk` for the device or emulator `adb` sees, then installs and
opens it. If none is connected, it starts an emulator first: `$PATCHWORK_AVD`, or the first AVD
`emulator -list-avds` prints. `--release` builds the release profile, `--abi x86_64` or
`--abi arm64-v8a` picks the ABI, and `--no-run` only builds the APK, for both ABIs unless `--abi`
is given. It needs a JDK, the Android SDK at `$ANDROID_HOME` (default `~/Android/Sdk`) with an
NDK, build-tools, a platform and the emulator, and these targets in rustup:

```sh
rustup target add x86_64-linux-android aarch64-linux-android
```

Start emulators yourself with `-gpu host`, or set `hw.gpu.mode=host` in the AVD's `config.ini`:
SwiftShader's Vulkan crashes the emulator on wgpu's shaders.

## Checks

| Check | Command |
| --- | --- |
| Format | `cargo fmt --all` (check only: `cargo fmt --all -- --check`) |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |

## Where things are

See [Architecture](architecture.md) for the repo layout and the data model, and
[Agent CLIs](agent-clis.md) for how Patchwork talks to each agent.
