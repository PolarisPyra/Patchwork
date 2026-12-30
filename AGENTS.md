# Patchwork

A desktop and phone app for running coding agents, written in Rust on GPUI.

## Layout

- `apps/` - desktop (`apps/desktop`) and Android (`apps/android`) app entrypoints
- `crates/` - workspace crates (`patchwork-app`, `patchwork-ui`, `patchwork-client`, `patchwork-services`, `patchwork-domain`, `patchwork-runtime`, `quilt`, etc.)
- `assets/`, `packaging/`, `site/` - icons, fonts and themes; installers; website
- `.github/scripts/` - release and packaging scripts

## Build and verify

- For now, never write, add, regenerate, or restore tests anywhere in this repository. Use build, lint, formatting, and manual checks until the user lifts this rule.
- **GPUI git pin:** `gpui`, `gpui_macros`, `gpui_platform`, and `sum-tree` in `Cargo.toml` are temporarily pinned to Zed's `zed-industries/gpui` commit (`ae352876787d0f3ec39592b7ba8fc6186eb4700e`) to pick up post-`0.3.0` Windows title bar fixes (`gpui_platform_windows` #349, #481, #483, #601, #603, #607 and `reuse_paint` window control hitboxes). Once a crates.io release after `0.3.0` ships these fixes, switch back to crates.io versions in `Cargo.toml` and remove the temporary `allow-git` entries from `deny.toml`.
- While editing, use `just check-crate <crate>` for fast feedback. Before a PR, run `just verify` once for formatting and workspace Clippy. Use `just verify-desktop` instead when you also need a runnable app.
- Cargo commands sharing a target directory wait on the same build lock. Run them in order and share one final verification pass across agents working on the same revision. Keep the warm target directory. If memory is tight, limit parallel compilation for that invocation, for example `CARGO_BUILD_JOBS=4 just verify-desktop`.
- Standard checks (see `justfile`):
  - `just fmt-check` (`cargo fmt --all -- --check`)
  - `just clippy` (`cargo clippy --workspace --exclude patchwork-android --all-targets -- -D warnings`)
  - `just remote-helper` (`cargo check -p patchwork-runtime --bin patchwork-remote`)
  - `just build-desktop` (`cargo build -p patchwork`)

## Git

Run all Git commands from the repository root.

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless explicitly asked ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** Branch every PR from fresh `origin/main`, never from another PR's branch or local `main`. One PR per change. Title PRs as conventional commits in plain user-facing language.
- **Avoid destructive Git operations:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.
- **After PRs merge:** sync local `main` with `git fetch origin` and fast-forward or pull `origin/main`.

## Releases

Builds move Nightly → Preview → Stable as a weekly release train. Nightly builds automatically once a day (01:13 UTC) from `main` when shipping changes have landed. Every Monday (03:13 UTC) Preview is cut from the commit Nightly is on: it takes the next version, ships as `YY.M.N-pre.1` and opens a frozen `preview/YY.M.N` branch. That branch only takes backported fixes, and each one ships as the next `-pre.K`. Stable is run by hand and promotes the newest Preview under the version it was cut as. The release workflow (`.github/workflows/release.yml`) handles Stable, Preview, Nightly, post-stable hotfixes, and withdrawals, and `.github/workflows/hotfix.yml` backports merged fixes on `main` to a hotfix or preview branch:

- Cut a Preview now, from Nightly's commit: `gh workflow run release.yml -f mode=preview`
- Backport a fix to the current Preview: `gh workflow run hotfix.yml -f to=preview -f commits=<pr-or-sha>`
- Stable from newest preview: `gh workflow run release.yml`
- Stable directly from `main`: `gh workflow run release.yml -f mode=release -f source=branch`
- Nightly from `main`: `gh workflow run release.yml -f mode=nightly`
- Create or update a post-stable hotfix branch: `gh workflow run hotfix.yml -f commits=<pr-or-sha>` (optional `-f base=26.12.74`)
- Ship a hotfix branch to Stable: `gh workflow run release.yml -f mode=hotfix -f branch=hotfix/26.12.74`
- Withdraw the latest Stable release: `gh workflow run release.yml -f mode=withdraw -f version=26.12.74`

## UI rules

Read before changing anything the user sees, on the desktop or the phone. Strip out generic AI-generated clutter and decorative chrome. Every element must earn its place.

### Tokens, color and typography

- **Design tokens only.** Never hardcode colors or spacing values. Always use theme and design tokens.
- **Strict color budget.** Never use more than 2 colors and 3 shades.
- **Strict type budget.** Use at most 4 type scales and only Regular and Bold font weights.
- **No cliché AI fonts.** Never use Inter, Instrument Serif, Geist, or monospace for standard UI text.
- **No em dashes in UI copy.**

### Layout and chrome

- **One primary indicator per state.** Never stack multiple active/selected cues on the same element (e.g., do not combine a tinted background, a vertical left accent bar, and a filled checkmark/radio on one row). If a row already has a radio, checkbox, or checkmark, use at most a subtle surface tint; never add a decorative left accent bar.
- **No gratuitous borders or nested chrome.** Use spacing and surface contrast instead of wrapping sections in `1px` borders or card-in-card containers.
- **Dividers only between structural regions.** Keep the 1px `t.border` lines the app already draws: the activity bar and Settings nav edges, the title and tab bar bottom edge, panel edges, dialog headers and footers, and the resizable `patchwork_ui::divider()` handles. Don't add new divider lines inside content (lists, sections, cards, menus); separate those with whitespace and alignment.
- **No pills.** Do not add pill badges or chips for plain metadata; use muted text instead.
- **No micro text below UI components.** If a label is self-explanatory, do not add helper text or subtitles underneath it.
- **Motion explains, never decorates.** Animate only to show what changed or where something went: screens, sheets and menus sliding in and out, rows collapsing when removed or archived, selection checks appearing. Keep it short and use the platform's easing. No looping, pulsing, glowing or attention-seeking motion.

### Building blocks

Match what the app already draws. Reuse these before writing anything new, and copy the nearest existing screen when unsure.

- **Colors come from `theme(cx)`** (`patchwork_ui::Theme`), never `hsla(...)` or hex in app code.
  - Surfaces: `bg_app` for the window and its bars, `bg_panel` for sidebars and panels, `bg_editor` for content, `bg_elevated` for popups and dialogs, `bg_input` for fields.
  - Rows: `bg_hover` under the pointer and `bg_selected_muted` when picked; task rows use `tree_hover` and `tree_selected`.
  - Text: `text` for primary text, `text_muted` for secondary text (the default for labels, metadata and resting controls), `text_subtle` for the faintest.
  - Accent: `accent`, `accent_text` and `bg_accent_soft`, used sparingly. `success`, `warning` and `danger` (with their `_soft` fills) only for those states.
  - Pages drawn over a backdrop, such as the Board, use `glass(alpha)` and `ink(alpha)` (`glass_over` / `ink_over`) instead of panel colors.
- **Text sizes come from `fs_xs()` (11), `fs_sm()` (12), `fs_md()` (13, body), `fs_lg()` (15), `fs_xl()` (20) and `fs_xxl()` (28).** They follow the text size in Settings, so never write a raw `px(13.)` for text. Most UI is `fs_sm` and `fs_xs`; `fs_lg` and up are for page titles only. Counts and timers that change in place use `tabular_figures()`.
- **Fonts:** `font_ui()` for interface text and `font_mono()` only for code, paths and terminals.
- **Corners:** `radius()` for buttons and fields, `radius_sm()` for small things, `radius_lg()` for cards and dialogs, `radius_xl()` for large surfaces. They follow the scheme's corner setting, so never hardcode a radius.
- **Spacing:** gpui's scale only (`gap_1`, `gap_1p5`, `gap_2`, `gap_3`, `px_2`, `px_3`, `py_1p5`, `py_2`...). Rows usually use `gap_1p5` or `gap_2`, sections `gap_3` or `gap_4`.
- **Icons:** `patchwork_ui::icons::icon(IconName::..., size)` from `assets/icons/` (Phosphor). 12 to 14 inline with text, 18 in standard icon/title bar buttons (`ICON_BUTTON_ICON`), 20 in the activity bar. They take the text color around them; don't color them separately.
- **Components:**
  - Buttons: `patchwork_ui::button`, `action_button` for dialog actions, and `icon_button` (`28x28`, `18px` icon, `radius()` corners, `chrome_button_look`) for all standalone icon buttons outside the sidebar activity bar and window caption buttons.
  - Sidebar icons: `activity_button`.
  - Fields and controls: `select_box`, `switch`, and `segmented` for two to five choices.
  - Overlays and feedback: `popover_card` / `place_popover` for popovers, `modal_sheet` and `scrim` for sheets, `push_toast` / `undo_toast` for feedback, `text_tooltip` for tooltips. Tooltips sit below the control they describe, never above it; `patchwork_ui::button` places them there, so don't override it.
  - Settings pages: the controls in `settings/controls` (`token_row`, `switch_row`, `section_heading`, `empty`, `alert`).
- **Fixed chrome sizes:** `TOOLBAR_H`, `STATUSBAR_H` and `ACTIVITY_BAR_W`; don't change them.
- **Light and dark:** every change must read correctly in both. Use tokens that already switch with the scheme instead of picking a color for one of them.

### Interaction states

- **Consistent icon and chrome buttons.** Every icon button outside the sidebar activity bar (`activity_button`) and window caption buttons (minimize, maximize/restore, close) must use `patchwork_ui::icon_button` (and text-and-icon bar buttons must share `chrome_button_look`): `28x28` square size (`ICON_BUTTON_SIZE`), `18px` Phosphor icon (`ICON_BUTTON_ICON`), `radius()` corners, `gap_1` spacing between adjacent buttons, `t.text_muted` at rest, and `t.bg_hover` fill with `t.text` foreground on hover and press.
- **Controls without chrome fills.** Sidebar navigation icons, dropdowns, and segmented switches keep their resting background on hover and press; only the text or icon goes to full contrast (`ink(1.)` / `t.text`). No accent or blue fill when clicked or selected.
- **Selected is shown by text color alone.** Active items use full text color; inactive ones use muted text. No selected fill on top.
- **Rounded rectangles, not pills,** for dropdown triggers and buttons, matching the button radius.
- **Cards and list rows may tint on hover** (`glass(0.85)` to `glass(1.)`); controls may not.
- **Anything that acts on a click shows the hand cursor.** Buttons, tabs, menu rows, checkboxes, switches and tree rows from Quilt and `patchwork_ui` set it themselves. A hand-built clickable (`div().on_click(...)`) must add `.cursor_pointer()`; disabled controls and plain text keep the arrow.
- **Inputs:** a field's hover and focus fill must read as intentional, never lighter than the surface around it.

### Motion

- **Scrollbars appear only while the user scrolls,** never because content arrived or the view followed new output.
- **Navigation icons animate individually on click,** as in Settings (`settings/nav_motion.rs`): only the clicked icon moves, for about 0.9s, and never with Reduce motion on.
