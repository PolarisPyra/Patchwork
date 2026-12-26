# Contributing

Patchwork takes bug fixes from outside the team. New features, redesigns, new providers and ports to
other platforms are decided inside the team, so a PR for one is closed without review. To suggest
one, start an [Ideas discussion](https://github.com/PolarisPyra/Patchwork/discussions/categories/ideas).

Report bugs as [issues](https://github.com/PolarisPyra/Patchwork/issues/new/choose), and security
problems [privately](https://github.com/PolarisPyra/Patchwork/security/advisories/new).

You can help without writing code: point out duplicate issues, say when a bug no longer happens on
the latest release, and try open PRs and comment with what you saw.

## Pull requests

These rules apply to everyone without write access to the repo. Following them doesn't guarantee a
merge.

- **Fix one bug.** A change to how something is meant to work is a feature, even if it's called a
  fix. Link the issue unless the bug is small and obvious. Cleanups and refactors go in their own
  PRs.
- **Show it works.** Say how you reproduced the bug and how you checked the fix. For UI changes,
  attach before and after screenshots to the PR, not to the repo.
- **Title it as a conventional commit.** See [Titles](#titles).

### Titles

The PR title becomes the commit subject, so write it as a conventional commit in plain language,
about what users see: "fix(chat): new threads no longer spike CPU". The release notes are built
from the titles and the start of each PR's description.

## Setup

Use `just check-crate patchwork-app` for a quick check while editing the desktop UI.
Before opening a PR, run `just verify` for formatting and workspace Clippy. If you also
need a desktop build, `just verify-desktop` runs both checks before linking the app.
To build on its own, run `cargo build -p patchwork`.

`Cargo.toml` temporarily pins `gpui`, `gpui_macros`, `gpui_platform`, and `sum-tree` to Zed's
`zed-industries/gpui` commit (`ae35287678`) so Windows gets the upstream title bar fixes that
landed after crates.io `0.3.0`. Once `gpui` publishes a newer release on crates.io, switch those
entries back to crates.io versions and drop the temporary `allow-git` list in `deny.toml`.
