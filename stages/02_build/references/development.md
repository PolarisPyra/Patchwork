# Development

How to build Patchwork from source, run it in development, and run the checks before you send a change.

## Requirements

- Rust: `rust-toolchain.toml` pins the version CI uses, and rustup installs it on the first
  `cargo` command
- On Linux, the desktop app needs ALSA, D-Bus, fontconfig, FreeType, Wayland, xcb, and
  xkbcommon (on Debian and Ubuntu, `libasound2-dev libdbus-1-dev libfontconfig-dev libfreetype-dev
  libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`)

## Run the app in development

```sh
cargo run
```

`apps/desktop` (`patchwork`) is the workspace's default member, so `cargo run` and `cargo build`
target the desktop app directly (`cargo run -p patchwork` is equivalent). It is a thin `main` over
`crates/patchwork-app`, which holds the window and every screen. The debug build optimizes
its dependencies (see the root `Cargo.toml`), so the first build takes a while and later ones
rebuild only what changed.

## GPUI and icons

- **GPUI** is `gpui-kit` from crates.io (`gpui = { package = "gpui-kit" }` in `Cargo.toml`), so
  `use gpui::…` is the only import whose name differs from its package. Its
  components draw in Patchwork's theme, which `crates/patchwork-ui/src/theme/component_theme.rs` copies
  into gpui-component's on every theme change.
- **Icons** live as SVGs under `assets/icons/`. `crates/patchwork-ui/build.rs`
  packs and compresses them at build time into `icons.pack` and generates the typed `IconName` enum;
  in debug builds, icons are read from disk, so an edited icon shows on the next launch. `IconName`
  implements gpui-component's `IconNamed`, so a kit button takes one as `.icon(IconName::X)`.

## Build the compact Linux desktop

Run `./_tools/build-compact.sh` or `just build-compact`. The script builds
`target/compact/patchwork` and fails if the executable reaches 60,000,000 bytes.
It uses the size-optimized Cargo profile and skips the offline voice engine,
including dictation, voice conversations and read-aloud. The executable runs
directly without unpacking on startup. Existing voice preferences and downloaded
models remain available to the default build.

Use `cargo build --release -p patchwork` for the full desktop with voice.
On GNU/Linux with glibc 2.36 or newer and a compatible linker, setting
`PATCHWORK_RELR=1` also packs relative relocations.

## Build the AppImage

```sh
_tools/build.sh
```

It writes `target/release/Patchwork_amd64.AppImage`; see [Releasing](../../04_release/references/release.md). The AppImage
carries the helper Patchwork copies to SSH hosts (`patchwork-remote`, in
`crates/patchwork-runtime/src/bin/patchwork-remote`), which the script cross-compiles, so it needs `zig` and `cargo-zigbuild` on `PATH`, and these targets in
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

While editing a single crate, use `_tools/check.sh --package patchwork-app` or pass the
name of another workspace package. This runs only `cargo check -p` for that package.
Run the complete checks before submitting changes.

For dependency reviews, inspect `cargo tree --duplicates` and use `cargo tree -i NAME`
to find existing consumers. Check the workspace manifest and GPUI Kit for overlapping
functionality before adding a crate. Declare shared versions in the root manifest and
enable features in the consuming package. Use `cargo build --timings` to inspect build cost.

```sh
_tools/check.sh
```

It runs what CI runs, stopping at the first failure:

| Check | Command |
| --- | --- |
| Format | `cargo fmt --all -- --check` (`cargo fmt --all` fixes it) |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| SSH helper | `cargo check -p patchwork-runtime --bin patchwork-remote` |
| Android lint | `cargo clippy -p patchwork-android -p loom-android --target aarch64-linux-android --all-targets -- -D warnings`, with the NDK's clang |

The Android step finds the NDK at `$ANDROID_NDK_HOME`, or the newest under `$ANDROID_HOME/ndk`
(`~/Android/Sdk` by default). Pass `--no-android` to skip it.

## Where things are

See [Architecture](../../../map/AGENTS.md) for a where-to-find table, the crate layers and the data
model, and
[Agent CLIs](../../../_shared/agent-clis.md) for how Patchwork talks to each agent.

## Offline voice

The Voice step in setup downloads the voice packs: Kokoro voices and English
speech recognition. If you skipped it, press the voice button in the composer and
choose Download, or use Download voice packs under Models in Settings > Voice. Patchwork checks the SHA-256 digest before extracting either
model, and both run offline afterward.

Preview a voice in Settings > Voice, or read the last reply with the speaker
button in the composer. Enable Read replies to typed messages aloud for automatic
playback in the active chat with a local voice. Typing again stops playback.
Neither action needs microphone access. For voice chat, use the waveform button
or Ctrl+Shift+Space (Cmd+Shift+Space on macOS) with any agent: speech becomes the
message, and the reply is read aloud. Esc or the same shortcut ends it. Test
microphone in Settings > Voice, or in the setup step, shows the input level and
the words it heard. The microphone pauses during replies. Skip ends playback and
listening resumes when the agent finishes.

On Android, the microphone button in the composer starts the same voice chat. It
uses the phone's on-device speech recognizer and an offline text-to-speech voice
for the phone's language, so nothing is downloaded. If either is missing, the app
says what to add in the phone's settings.
