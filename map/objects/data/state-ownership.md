# State ownership

status: verified 2026-12-17 at 58e02c1c

Every piece of state belongs to one layer, so desktop and phone screens never keep two sources of truth.

## Shape

| Category | Examples | Owner |
| --- | --- | --- |
| Persistent | Projects, chats, messages, settings, KV app state | `patchwork-services` + `patchwork-storage` |
| Session | Active selection, connection state, cached lists, approvals | `patchwork-client` (`AppState`, `Session`) |
| Feature | Unsent draft, picker selections, composer queue override | Feature view or client operation |
| Presentation | Hover, focus, popover open state, scroll offsets | `patchwork-app` / `apps/android` view |

## If you change this

- Hits: the owner's card. State moved to a new owner moves on every screen that reads it.
- Does not hit: the other app's screens, unless the state is session or persistent.

See: `crates/patchwork-client/src/lib.rs`
