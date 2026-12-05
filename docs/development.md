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
cd apps/android
./gradlew installDebug -Pabis=x86_64
adb shell am start -n dev.patchwork.ade.android.dev/dev.patchwork.ade.android.PatchworkActivity
```

`apps/android` is a Gradle project. Its `cargoBuild` task builds `libpatchwork_android.so` with
cargo for each ABI and the APK packs it beside the Kotlin host. `assembleDebug` builds "Patchwork
Dev" (`dev.patchwork.ade.android.dev`), installed beside the release app with its own settings and
pairing; `installDebug` also installs it on the device `adb` sees. `assembleRelease` builds the
release app, shrunk by R8. Rust finds the host's classes and methods by name over JNI, so
`apps/android/proguard-rules.pro` keeps those names; a new JNI entry point needs a rule there. The APKs land in `apps/android/build/outputs/apk/`. `-Pabis=x86_64` or
`-Pabis=arm64-v8a` picks the ABIs; without it both are built.

The release APK is signed with the keystore at `$PATCHWORK_ANDROID_KEYSTORE` (its password in
`$PATCHWORK_ANDROID_KEYSTORE_PASSWORD`, its key's alias in `$PATCHWORK_ANDROID_KEY_ALIAS`), or with
the debug key when that is not set. It needs a JDK 17 or newer, the Android SDK at `$ANDROID_HOME`
or in `apps/android/local.properties` with an NDK (`$ANDROID_NDK_HOME`, or the newest under the
SDK's `ndk`), and these targets in rustup:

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
