# Patchwork

## Git

Run all Git commands from the repository root.

### Ground rules

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless the user explicitly asks ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** The ruleset on `main` requires a PR and passing CI. Only the Release workflow pushes to `main` directly.
- **One PR per change.** Keep unrelated changes separate.
- **Branch every PR from fresh `origin/main`**, never from another PR's branch or from local `main`.
- **No destructive Git operations without explicit confirmation:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **Ask before deleting, moving, or renaming files.**
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.

### Syncing local `main` after PRs merge

Work ships from branches built off `origin/main`, so the working tree still holds the merged edits and `git status` lists them as uncommitted. As soon as the PRs have merged (don't wait for a release):

1. Run `git fetch origin` and verify `git diff origin/main -- <shipped files>` prints nothing.
2. If they match, run `git reset origin/main` (mixed reset; keeps the files).
3. When a release later pushes its commit, run `git pull --ff-only`.
4. If the tree then shows the release's `CHANGELOG.md`, `Cargo.toml`, or `Cargo.lock` as changed with no local edits of its own, run `git checkout origin/main -- CHANGELOG.md Cargo.toml Cargo.lock`.

This rule stands as the confirmation for the reset and checkout here only. If any shipped file differs, or the tree has unshipped edits, leave them in place and ask before doing anything that would drop them.

## Code

- **Stay strictly within scope.** Never modify, refactor, rename, or reformat code outside the task you were asked to do.
- **No new dependencies without asking.** Do not add crates to `Cargo.toml` unless the user explicitly approves them first.
- **No code comments.** Do not add inline comments, doc-comment filler, or explanatory notes unless explicitly asked.
- **Don't loop on failed file edits.** If `edit_file` fails 3 times on the same file, stop retrying—re-read the relevant lines to see why the match is failing, fix your context or switch approaches, and then apply the edit.

## Running things

Run nothing the user already has running.

- **Don't launch Patchwork.** The user runs the dev build (`target/debug/patchwork`) themselves. Unless asked, verify changes in the window that is already up—launching a second copy shows the wrong instance.
- **Know which app you are looking at.** The installed release (`~/AppImages/patchwork.appimage`) may run beside the dev build. Each keeps its own database:
  - Release: `~/.local/share/patchwork/patchwork.db`
  - Dev build: `~/.local/share/patchwork-dev/patchwork.db`
- **Clean up what you start.** Stop any process you launched before finishing.

## UI

Strip out generic AI-generated clutter and decorative chrome. Every element must earn its place.

- **Design tokens only.** Never hardcode colors or spacing values—always use theme and design tokens.
- **One primary indicator per state.** Never stack multiple active/selected cues on the same element (e.g., do not combine a tinted background, a vertical left accent bar, *and* a filled checkmark/radio on one row). If a row already has a radio, checkbox, or checkmark, use at most a subtle surface tint—never add a decorative left accent bar.
- **No gratuitous borders or nested chrome.** Use spacing and surface contrast before adding `1px` borders, dividers, or card-in-card wrappers. Remove any border whose absence does not hurt scannability.
- **Don't wrap primitives in custom decoration.** Use native component states and theme tokens instead of adding floating accent strips, glowing pills, or extra container boxes.
- **Consistent badges and icons.** Every badge, pill, status dot, and icon must have a repeatable semantic role. Do not add decorative icons to headings or labels to fill space, and use muted text instead of colored pills for plain metadata.
- **Cut redundant copy.** If a label is self-explanatory, do not add a muted subtitle or helper line underneath it. Use typography and spacing for hierarchy.

## Tests

- **Never edit tests to make them pass.** If an existing test fails, fix the implementation—or stop and ask if the test's expectation is genuinely outdated.

Write tests at the lowest layer that proves the behavior: plain Rust tests for pure logic, GPUI context tests for entities, and `VisualTestContext` for focus, input, and layout.

Before finishing:
1. Run `cargo fmt --all -- --check`
2. Run `cargo clippy --workspace --all-targets -- -D warnings`
3. Run `cargo test` on the crates you changed
4. Verify the change in the running app