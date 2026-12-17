# Design and views (`patchwork-ui`, `quilt`)

status: verified 2026-12-17 at 58e02c1c

Layer 5: drawing that knows nothing of a window. It may read `patchwork-domain`, never the client or the core.

## Shape

- Design modules in `crates/patchwork-ui/src/` (`theme`, `icons`, `text`, `editor`,
  `backgrounds`, `tasks` and the small widget modules) read no domain types.
- View modules (`logos`, `chat`, `actions`) are drawn from Patchwork's data.
- `crates/patchwork-ui/src/editor/` owns text input, selection and undo.
- `crates/quilt/quilt-swatch/`: the design tokens (palettes, text sizes, fonts, radii, bar sizes).
  `crates/quilt/quilt-seam/`: popover placement, focus visibility, tooltips.
  `crates/quilt/quilt/`: the components drawn from those tokens.
- The rules for anything drawn are in `_shared/ui.md`.

## Connected to

- Owned by: [desktop-app.md](desktop-app.md), [phone-app.md](phone-app.md).
- Looks like but is not: the screens in `crates/patchwork-app/src/`, which own layout and behaviour.

## If you change this

- Hits: every screen that uses the token or widget, on the desktop and the phone, in light and dark.
- Does not hit: the client or the engine.

See: `crates/patchwork-ui/src/lib.rs`
