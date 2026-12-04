# Patchwork

## Git

Run all Git commands from the repository root.

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless explicitly asked ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** Branch every PR from fresh `origin/main`, never from another PR's branch or local `main`. One PR per change.
- **Avoid destructive Git operations:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.
- **After PRs merge:** Follow [docs/git-sync.md](docs/git-sync.md) to sync local `main`.

## Code

- **Stay strictly within scope.** Never modify, refactor, rename, or reformat code outside the requested task.
- **Prefer existing dependencies.** Add a dependency only when necessary.
- **No code comments.** Do not add inline comments, doc-comment filler, or explanatory notes unless explicitly asked.
- **No `.unwrap()` or `.expect()` in non-test code.** Handle errors explicitly or propagate them.
- **Don't loop on failed edits or errors.** Re-read the relevant context and change approach when attempts fail.
- **Preserve compatibility** when changing SQLite schema/migrations or public APIs across crates.

## Running things

Run nothing the user already has running.

- **Don't launch Patchwork.** The user runs the dev build (`target/debug/patchwork`) themselves. Launching a second copy opens the wrong instance.
- **Know which app you are looking at.** The installed release (`~/AppImages/patchwork.appimage`) may run beside the dev build. Each keeps its own database:
  - Release: `~/.local/share/patchwork/patchwork.db`
  - Dev build: `~/.local/share/patchwork-dev/patchwork.db`
- **Clean up what you start.** Stop any process you launched before finishing.

## Tests & Verification

- **Never edit tests to make them pass.** Fix the implementation, or update an expectation only when it is genuinely outdated.
- Write tests at the lowest layer that proves the behavior: plain Rust tests for pure logic, GPUI context tests for entities, and `VisualTestContext` for focus, input, and layout.
- **While iterating:** Use `cargo check -p <crate>` and `cargo test -p <crate> <test_name>` for fast feedback.
- **Before finishing:**
  1. `cargo fmt --all -- --check`
  2. `cargo clippy --workspace --all-targets -- -D warnings`
  3. `cargo test -p <changed_crates>`
  4. Hand off to the user to inspect the change in their running dev build (do not launch the app yourself).

## UI

Strip out generic AI-generated clutter and decorative chrome. Every element must earn its place.

### Tokens, Color & Typography

- **Design tokens only.** Never hardcode colors or spacing values. Always use theme and design tokens.
- **Strict color budget.** Never use more than 2 colors and 3 shades.
- **Strict type budget.** Use at most 4 type scales and only Regular and Bold font weights.
- **No cliché AI fonts.** Never use Inter, Instrument Serif, Geist, or monospace for standard UI text.
- **No em dashes in UI copy.**

### Layout & Chrome

- **One primary indicator per state.** Never stack multiple active/selected cues on the same element (e.g., do not combine a tinted background, a vertical left accent bar, and a filled checkmark/radio on one row). If a row already has a radio, checkbox, or checkmark, use at most a subtle surface tint; never add a decorative left accent bar.
- **No gratuitous borders or nested chrome.** Use spacing and surface contrast instead of wrapping sections in `1px` borders or card-in-card containers.
- **No dividers.** Separate elements with whitespace and alignment rather than horizontal or vertical divider lines.
- **No pills.** Do not add pill badges or chips for plain metadata; use muted text instead.
- **No micro text below UI components.** If a label is self-explanatory, do not add helper text or subtitles underneath it.
- **No animations or complex line art.** Do not add decorative motion or complex line-art illustrations.
- **Don't wrap primitives in custom decoration.** Use native component states and theme tokens instead of floating accent strips, glowing pills, or extra container boxes.
- **Consistent icons.** Every icon must have a repeatable semantic role. Do not add decorative icons to headings or labels to fill space.
