# The Android app

How the phone app is split between Rust and Android, what each side promises the other, and what
must hold before a change to it ships. [Layers](layers.md) covers the crates; this page covers the
boundary between the Rust guest and the Kotlin host.

## The split

```text
Android views (apps/android/host)          the Kotlin host: views, input, insets, accessibility,
        ▲              │                    permissions, lifecycle
  frames (binary)   events (JNI)
        │              ▼
Loom guest thread (loom-android)           the Rust guest: screens as Loom elements
        │
patchwork-client (Session)                 the client state, kept from protocol pushes
        │
websocket (patchwork-protocol)
        │
the desktop Patchwork                       agents, storage, execution
```

The phone is a client of the desktop. It runs no agents and keeps no chat history of its own.

## Who owns what

| State | Owner | The others hold |
| --- | --- | --- |
| Chats, messages, approvals, settings | The desktop | A copy, replaced on reload |
| Which chat is open, the draft, what is folded | The guest (`apps/android/guest/screens`) | Nothing |
| Scroll position, focus, the keyboard, text selection | The Kotlin host | What the host reports in events |
| Pairing address and token | The guest's files folder (`storage/pairing.rs`) | Nothing |

The host never decides what a screen shows; it shows what the frames say and reports what the person
did. Rust never touches a view; it describes elements and reads events.

Each screen is a folder under `apps/android/guest/screens`. A screen asks the desktop for
anything through the `Session` methods in `crates/patchwork-client/src/ops`, one file per
feature.

## The frame contract

`crates/loom/loom-android/src/frame.rs` writes frames and `Frames.kt` reads them.

- A frame is `LOOM`, a version byte, an operation count, then the operations. Numbers are
  little-endian; lengths and ids are 64-bit; strings are length-prefixed UTF-8.
- The host decodes the whole frame before it applies any of it. A frame that is not whole, has
  another version, an unknown tag, a count past its end or bytes after its last operation is
  turned down whole and logged, so the views never hold half a frame.
- Element kinds are numbered by their place in `ElementKind::ALL`. Adding a kind appends it;
  reordering them changes the format.
- Any change to the bytes bumps `VERSION` on both sides. The golden frame in
  `crates/loom/loom-android/tests/fixtures` pins the format: `cargo test -p loom-android frame`
  fails when Rust writes other bytes, and `scripts/android-contract-test` fails when Kotlin reads
  them differently. After a deliberate change, `LOOM_BLESS=1 cargo test -p loom-android golden`
  writes the fixture again. CI runs both halves.

## Lifecycle

- The guest thread starts once per process. A new activity (after it was destroyed while the
  process lived) sends `Attach`, and the guest sends the whole screen again.
- Rotation, size, density and dark mode changes do not recreate the activity
  (`configChanges` in the manifest); dark mode reaches the guest as an `APPEARANCE` event.
- `RESUME` and `PAUSE` reach the guest. After the process dies, the app starts from the pairing
  saved in the files folder and loads everything from the desktop again.
- With a saved pairing, the app opens on a new chat at once and shows the chats, projects and
  messages kept in `cache.sqlite` while it connects. It keeps trying until the desktop answers,
  so an offline launch still shows the cached chats. Only a phone with no pairing, or one the
  desktop refused, opens on the pairing screen.

## Reconnecting

- Each push carries a sequence number. A number that does not follow the last one (skipped,
  repeated, or restarted after the desktop restarted) is a gap, and the client loads everything
  again (`Arrival::Gap` in `transport/remote.rs`).
- Every new connection loads everything again, so pushes missed while disconnected are not lost.
- An answer is numbered by when it came. Pushes newer than a loaded answer are applied again over
  it, and older ones are dropped (`Session::take` and `take_again`).

## Long chats

The chat builds only its newest 40 messages (`PAGE` in `screens/chat/mod.rs`). Scrolling near
the top loads 40 more. The chat holds at most three pages (`WINDOW`): past that, loading a page
above drops the newest page below, and scrolling near the bottom loads it again and drops the
oldest. While newer messages are dropped, the jump to the newest shows and the messages do not
follow a streaming reply. The host keeps the message at the top of the screen where it was while
rows are added or removed around it, so loading never moves what the person is reading. A jump
from the turns sheet shows from that turn to the newest.

## Before a change ships

Run `scripts/android-ui-test` with the dev build installed. It clears the dev app's data, then drives
pairing, an offline launch and the menu, finding views by the ids the guest sets with `test_id`.

Then run on a phone or an emulator, with a chat of a few hundred messages:

1. `scripts/android-measure` for cold start, then open the long chat and run
   `scripts/android-measure --no-start` for scroll frames and memory. Compare with the numbers
   before the change; a slower start, more janky frames or more memory needs a reason.
2. Stream a long reply while scrolled up: the screen stays still, and the jump to the newest shows.
3. Show and hide the keyboard, rotate, background the app for a minute, and come back: the draft,
   the open chat and the scroll position hold.
4. Turn the network off during a reply and on again: the reply finishes with no gap or repeat.
5. With TalkBack on, move through a chat and send a message; with the largest font size, nothing
   is cut off.

## Not yet decided

- **AndroidX.** The APK is built by Gradle (`apps/android/build.gradle.kts`), but the host uses
  only the platform SDK. `RecyclerView`, Macrobenchmark and instrumented tests need AndroidX
  libraries. The windowed transcript above
  keeps the view count bounded as `RecyclerView` would, until measurements show it is not enough.
- **Loom as the UI.** Loom is kept while a Rust-described chat screen meets the checks above. If
  it cannot, the screens move to native Android over the same client, and the frame contract
  goes with them.
