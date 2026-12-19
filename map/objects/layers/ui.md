# Design and views (`patchwork-ui`, `quilt`)

status: verified 2026-12-17 at 58e02c1c

Layer 5: drawing that knows nothing of a window. It may read `patchwork-domain`, never the client or the core.

## Shape

- Quilt owns tab strips in `src/tab.rs`, split panes in `src/split.rs`, line plots in `src/chart.rs` and window geometry in `src/window.rs`. Settings choices and font previews use Quilt popovers in `crates/patchwork-app/src/settings/controls/select.rs`.
- Design modules in `crates/patchwork-ui/src/` (`theme`, `icons`, `text`, `editor`,
  `backgrounds`, `tasks` and the small widget modules) read no domain types.
- `src/thumbnails.rs` decodes every picture a view shows at the size drawn and keeps them in
  one cache with a byte budget; views draw pictures through it, not through GPUI's image cache.
  `src/backgrounds/` reuses its layers, grids and buffers from frame to frame (`picture.rs`).
- `src/measured_list.rs` measures a list's rows a few per frame. While it does (`measuring`),
  Markdown and thumbnails skip the work only drawing needs.
- `src/actions.rs` (`instance_label`) names an isolated or development instance in its title.
- View modules (`logos`, `chat`, `actions`) are drawn from Patchwork's data.
- `crates/patchwork-ui/src/editor/` owns text input, selection and undo. `TextArea` is both the
  composer's editor and every form field: `TextArea::input` and `TextArea::multi_line`
  (`src/editor/form.rs`, with `InputEvent`), drawn by `Input` and `Textarea`
  (`src/editor/frame.rs`) in Quilt's `InputFrame`.
- `crates/quilt/quilt-swatch/`: the design tokens (palettes, text sizes, fonts, radii, bar sizes).
  `crates/quilt/quilt-seam/`: popover placement, focus visibility, tooltips, and scrolling
  (`src/scroll/`: the handle a scrollbar reads, thumb geometry, show and hide motion, and
  `ScrollWheel`, which gives a wheel turn to the innermost area that can move) and menus
  (`src/menu.rs`: the arrow-key step, dropdown and submenu placement, key labels) and dialogs
  (`src/overlay.rs`: entrance motion and where a dialog sits).
  `crates/quilt/quilt/`: the components drawn from those tokens, among them the overlay
  scrollbar and `ScrollableElement` (`.overflow_y_scrollbar()` and kin) in `src/scroll/`, and
  the menus in `src/menu/`: `PopupMenu`, `.dropdown_menu()` on a `Button`, `.context_menu()`
  on any element. `patchwork_ui::init_menus` binds their keys at startup. Overlays are in
  `src/overlay/`: `Dialog` and `DialogExt` (`window.open_dialog`), the per-window
  `DialogLayer`, `Modal`, `Popover`, `Popup` and `text_tooltip`.
  `patchwork_ui::init_overlays` (`crates/patchwork-ui/src/overlays.rs`) binds their keys and
  hangs each window's `DialogLayer` on quilt-base's `Root`. `src/input.rs` holds `InputFrame`, the
  box, border and padding a text field sits in; focus shows only as the caret.
  `crates/quilt/quilt/src/component.rs` adapts component sizes and scroll handles for focus navigation.
  Quilt exports the form controls and feedback widgets from `src/lib.rs`. See `src/radio/`
  for group focus, `src/slider/` for the transcript rail and settings sliders, `src/button_group.rs`
  for grouped actions, `src/stepper.rs` for onboarding, and `src/spinner.rs` for SVG rotation.
- `crates/quilt/quilt-base/`: the foundations adapted from gpui-base 1.0 (Apache-2.0, see its
  `NOTICE`): the window `Root`, toasts, the Markdown `TextView`, window-wide text selection, the
  code editor in `src/input/`, the virtual list and the theme those read.
  `crates/patchwork-ui/src/theme/base_theme.rs` mirrors Quilt's tokens into that theme.
- The rules for anything drawn are in `_shared/ui.md`.

## Connected to

- Owned by: [desktop-app.md](desktop-app.md), [phone-app.md](phone-app.md).
- Looks like but is not: the screens in `crates/patchwork-app/src/`, which own layout and behaviour.

## If you change this

- Hits: every screen that uses the token or widget, on the desktop and the phone, in light and dark.
  A change in `src/scroll/` hits every scroll area in the app; one in `src/menu/` hits every
  dropdown and right-click menu; one in `src/overlay/` hits every dialog, popover and tooltip.
  One in `src/input.rs` or `src/editor/` hits every text field, the composer's included.
- Does not hit: the client or the engine.

See: `crates/patchwork-ui/src/lib.rs`
