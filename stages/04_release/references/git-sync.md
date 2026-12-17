# Syncing Local `main` After PRs Merge

Work ships from branches built off `origin/main`, so the working tree still holds the merged edits and `git status` lists them as uncommitted. As soon as the PRs have merged (don't wait for a release):

1. Run `git fetch origin` and verify `git diff origin/main -- <shipped files>` prints nothing.
2. If they match, run `git reset origin/main` (mixed reset; keeps the files).
3. When a release later pushes its commit, run `git pull --ff-only`.
4. If the tree then shows the release's `CHANGELOG.md`, `Cargo.toml`, or `Cargo.lock` as changed with no local edits of its own, run `git checkout origin/main -- CHANGELOG.md Cargo.toml Cargo.lock`.

This document stands as the confirmation for the reset and checkout here only. If any shipped file differs, or the tree has unshipped edits, leave them in place and ask before doing anything that would drop them.
