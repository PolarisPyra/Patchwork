# Desktop app (`patchwork-app`, `apps/desktop`)

status: verified 2026-12-17 at 58e02c1c

Layers 6 and 7 on the desktop: the window, navigation and every screen, and the thin binary over them.

## Shape

- `crates/patchwork-app/src/lib.rs` selects the desktop platform with `gpui_platform::current_platform`.

- `apps/desktop/src/main.rs` calls `patchwork_app::run`. `apps/desktop` is the `patchwork` package.
  It sets mimalloc as the allocator and has it return freed memory at once
  (`purge_freed_memory_at_once`).
- `crates/patchwork-app/src/lib.rs` (`run`): opens the core, starts the server phones connect to,
  background tasks and the window.
- `window_frame.rs` wraps the live root with native resize grips.
- `window.rs`: the `Workspace`, the window's state and regions. It holds the chat's `ChatUi`,
  derefs to it, and implements `ChatWindow`; the chat is written over that trait.
- `nav/`: `Page`, `View` and `Place`; back and forward, and the place saved for the next launch.
- `panels/`: the window's frame and keys, and its panels (home, chat, details, dock).
- `screens/`: one file per screen area that makes its view, implements its host trait over the
  `Workspace`, and does what its events ask.
- Screen areas take an `Rc<dyn …Host>` for what they read and emit an event enum for what they ask:
  `sidebar/`, `chat/`, `taskboard/` (the Board), `canvas/`, `dock/`, `source_control/`, `usage/`,
  `settings/`, `onboarding/`, `dialogs/`, `row_menu/`, and `search.rs`, `bars.rs`,
  `machines.rs`, `shortcuts.rs`, `updates.rs`, `title_bar.rs`, `tray.rs`, `background.rs`, `background_picker.rs`.
- About update channel and downloads: `settings/updates.rs` and `bars.rs`.
- Settings text fields: `settings/controls/fields.rs` (`field`, and `field_with` for a button such
  as the show-password eye inside the box, which makes the field a size taller).
- `crates/patchwork-startup/`: startup timing shared with the renderer.

## Why this shape

A screen area never names another; `screens/<area>.rs` wires one area's events to another.

## Connected to

- Owns: presentation state ([../data/state-ownership.md](../data/state-ownership.md)).
- Owned by: nothing.
- Looks like but is not: [phone-app.md](phone-app.md), which draws its own screens from the same client.

## If you change this

- Hits: the area's `screens/<area>.rs` wiring, and `_shared/ui.md`'s rules.
- Does not hit: the phone; it has its own screens.

See: `crates/patchwork-app/src/lib.rs`
