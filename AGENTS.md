# Patchwork

## Git

Run all Git commands from the repository root.

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless explicitly asked ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** Branch every PR from fresh `origin/main`, never from another PR's branch or local `main`. One PR per change.
- **No destructive Git operations without explicit confirmation:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **Ask before deleting, moving, or renaming files.**
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.
- **After PRs merge:** Follow [docs/git-sync.md](docs/git-sync.md) to sync local `main`.

## Code

- **Stay strictly within scope.** Never modify, refactor, rename, or reformat code outside the requested task.
- **No new dependencies without asking.** Do not add crates to `Cargo.toml` without explicit approval.
- **No code comments.** Do not add inline comments, doc-comment filler, or explanatory notes unless explicitly asked.
- **No `.unwrap()` or `.expect()` in non-test code.** Handle errors explicitly or propagate them.
- **Don't loop on failed edits or errors.** If `edit_file` fails 3 times on the same file, stop retrying, re-read the relevant lines, and fix your context or approach. If the same compiler or test error persists after 3 attempts, stop and ask.
- **Stop and ask before:** changing SQLite schema/migrations or altering public APIs across crates.

## Running things

Run nothing the user already has running.

- **Don't launch Patchwork.** The user runs the dev build (`target/debug/patchwork`) themselves. Launching a second copy opens the wrong instance.
- **Know which app you are looking at.** The installed release (`~/AppImages/patchwork.appimage`) may run beside the dev build. Each keeps its own database:
  - Release: `~/.local/share/patchwork/patchwork.db`
  - Dev build: `~/.local/share/patchwork-dev/patchwork.db`
- **Clean up what you start.** Stop any process you launched before finishing.

## Tests & Verification

- **Never edit tests to make them pass.** If an existing test fails, fix the implementation, or stop and ask if the test's expectation is genuinely outdated.
- Write tests at the lowest layer that proves the behavior: plain Rust tests for pure logic, GPUI context tests for entities, and `VisualTestContext` for focus, input, and layout.
- **While iterating:** Use `cargo check -p <crate>` and `cargo test -p <crate> <test_name>` for fast feedback.
- **Before finishing:**
  1. `cargo fmt --all -- --check`
  2. `cargo clippy --workspace --all-targets -- -D warnings`
  3. `cargo test -p <changed_crates>`
  4. Hand off to the user to inspect the change in their running dev build (do not launch the app yourself).
