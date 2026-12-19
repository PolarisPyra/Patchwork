# Client (`patchwork-client`)

status: verified 2026-12-17 at 58e02c1c

Layer 4: the state screens read, with no drawing.

## Shape

- `Session`: a GPUI global kept from protocol pushes: pairing, the chat list, the open chat,
  pending approvals. A `Transport` feeds it; the phone uses `RemoteTransport` over a websocket.
  The transport numbers every frame, reloads the lists when a push went missing, and reconnects
  with a growing wait.
- With the `local` feature, `AppState` and `GitModel` hold the desktop's view of an in-process
  `Core`, and `local::core` re-exports the core for the screens. The phone builds without
  `local` and never links the engine.
- `crates/patchwork-client/src/composer.rs`: empty drafts and send, queue or steer intent;
  `crates/patchwork-client/src/ops/turns.rs`: remote turn dispatch;
  `crates/patchwork-client/src/ops/drafts.rs`: sending composer text to the desktop, and making
  a chat begun on the phone once it holds text.

## Connected to

- Owns: [../data/state-ownership.md](../data/state-ownership.md) (session state).
- Owned by: [desktop-app.md](desktop-app.md), [phone-app.md](phone-app.md).

## If you change this

- Hits: both apps' screens. A change behind `local` hits the desktop only.
- Does not hit: saved data; that is the engine's.

See: `crates/patchwork-client/src/lib.rs`
