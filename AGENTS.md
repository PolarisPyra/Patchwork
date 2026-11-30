# Patchwork: Git rules

Run all Git commands from the repository root.

## Ground rules

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless the user explicitly asks ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** The ruleset on `main` requires a PR and passing CI. Only the Release workflow pushes to `main` directly.
- **One PR per change.** Keep unrelated changes separate.
- **Branch every PR from fresh `origin/main`**, never from another PR's branch or from local `main`.
- **No destructive Git operations without explicit confirmation:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **Ask before deleting, moving, or renaming files.**
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.
- **Sync local `main` after your PRs merge.** Work ships from branches built off `origin/main`, so
  the working tree still holds the merged edits and `git status` lists them as uncommitted. As soon
  as the PRs have merged, run `git fetch origin`, then check that the shipped files match:
  `git diff origin/main -- <shipped files>` must print nothing. Don't wait for a release to start
  or finish. If they match, run `git reset origin/main` (a mixed reset; it keeps the files). When
  a release later pushes its commit, run `git pull --ff-only` to pick it up. If the tree then shows
  the release's `CHANGELOG.md`, `Cargo.toml` or `Cargo.lock` as changed and has no edits of its own
  to them, run `git checkout origin/main -- CHANGELOG.md Cargo.toml Cargo.lock`. This rule stands
  as the confirmation for the reset and the checkout, here only. If any shipped file differs, or
  the tree has edits that weren't shipped, leave those edits in place and ask before doing anything
  that would drop them.

# Patchwork: Running things

Run nothing the user already has running.

- **Don't launch Patchwork.** The user runs the dev build (`target/debug/patchwork`) themselves.
  Unless they ask, check a change in the window that is already up. A copy of your own is a second
  app and shows you the wrong one.
- **Know which app you are looking at.** The installed release (`~/AppImages/patchwork.appimage`)
  may be running beside the dev build. Each keeps its own settings: the release in
  `~/.local/share/patchwork/patchwork.db`, the dev build in `~/.local/share/patchwork-dev/patchwork.db`.
  A setting made in one is not in the other.
- **Clean up what you do start.** A process you started must be stopped before you finish.


# Patchwork: UI

Follow GPUI Kit's guides for all UI work. They are the rules, not suggestions:

- [docs/gpui-kit/design-guides.md](docs/gpui-kit/design-guides.md): look, layout, interaction,
  cursors, copy and accessibility.
- [docs/gpui-kit/coding-guides.md](docs/gpui-kit/coding-guides.md): architecture, state, theme
  tokens, focus, scrolling, naming and tests.

Build UI from gpui-kit's components (`gpui::component::*`, `gpui::base::*`) before writing a
custom element. Look up what exists before you build:

- [docs/gpui-kit/components.md](docs/gpui-kit/components.md): every component and base primitive,
  what it is for, and the module that holds it in gpui-kit 0.11, the version Patchwork uses.
- [docs/gpui-kit/docs/](docs/gpui-kit/docs/README.md): GPUI Kit's general docs, such as actions,
  focus, entities, rendering, text, windows and testing.

These are copies from gpui-kit.com, which documents the latest release. Check a component's API
against its 0.11 source in `~/.cargo/registry/src/*/gpui-component-0.11.0/src/` before using it.

# Patchwork: Tests

Write tests as the coding guide's "Testing strategy" describes, at the lowest layer that proves the
behaviour: plain Rust tests for pure logic, GPUI context tests for entities, `VisualTestContext`
for focus, input and layout. Test the components you migrate to gpui-kit. Before you finish, run
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test` on the crates you changed, and check the change in the running app.
