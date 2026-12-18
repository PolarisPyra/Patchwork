# 04_release - ship a verified change

One job: get a verified change onto `main`, or cut a release, only when the user asks.

## Inputs

- Working: `stages/03_verify/output/check.md`, starting with `pass`.
- Reference: `stages/04_release/references/release.md` (versions, the changelog, the release workflow).
- Reference: `stages/04_release/references/channels.md` (Stable, Preview, Nightly, promotion, hotfixes).
- Reference: `stages/04_release/references/operations.md` (secrets, failed or skipped scheduled runs, pulling a broken release).
- Reference: `stages/04_release/references/git-sync.md` (after PRs merge).
- Reference: `stages/03_verify/references/ci.md` (what each workflow runs).
- Do NOT load: `stages/02_build/references/`.

## Process

1. If the user has not asked to push, open a PR or release, stop: leave the change uncommitted.
2. If `check.md` does not start with `pass`, stop and go to `stages/03_verify/CONTEXT.md`.
3. For a PR: branch from fresh `origin/main`, commit with a conventional title, push, and open the PR. One PR per change.
4. "Push to git and update": open and merge the PR, sync `main`, then start a preview with `gh workflow run release.yml -f mode=preview`.
5. For a release: follow `references/release.md`.
6. After PRs merge: follow `references/git-sync.md`.
7. Write the PR or release link to `output/shipped.md`.

## Outputs

- `shipped.md` -> `output/`

## Check

The PR's CI `check` job passes, or the release lists its files. Don't watch the run unless asked.
