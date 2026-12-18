# Phone app (`apps/android`, `loom`)

status: verified 2026-12-17 at 58e02c1c

Layers 6 and 7 on Android: a GPUI app that connects to a running Patchwork.

## Shape

- Runs on `crates/loom/loom-android/` (a windowless GPUI guest whose tree Java builds into Android
  views) and `crates/loom/loom-core/`. The Gradle project in `apps/android` packs it into an APK
  beside the Kotlin host.
- Reads `patchwork_client::Session`, draws with `patchwork-ui`, and never links the engine.
- `apps/android/guest/start.rs`, `guest/shell/`: GPUI startup with `GuestPlatform` and the root view.
- `apps/android/guest/screens/`: one module per screen; `guest/shared/` and `guest/ui/`: what they share.
- `apps/android/guest/storage/`, `guest/device/`: saved pairing and preferences, and the phone itself.
- `apps/android/guest/screens/chat/composer/send.rs`: upload readiness and retry.
- `_shared/android.md` covers the frame contract and the checks before a phone change ships.

## Connected to

- Owned by: nothing.
- Looks like but is not: [desktop-app.md](desktop-app.md).

## If you change this

- Hits: the APK and the Kotlin host when the frame contract changes.
- Does not hit: the desktop.

See: `apps/android/guest/start.rs`
