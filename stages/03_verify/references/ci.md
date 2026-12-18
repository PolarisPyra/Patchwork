# CI and deploys

The GitHub Actions workflows in `.github/workflows`: what starts each one, what it does when it
fails, the caches and secrets they use, and how long they take.

## The pipeline

```text
Pull request ──► CI (changes ─► fmt, clippy, clippy-windows, clippy-android, android-host, workflows ─► check; deny)
             ├─► PR Title (Conventional Commits check)
             └─► Site (when site/ changes: check pages)

Push to main ──► CI (fmt, clippy, clippy-windows, clippy-android, android-host, workflows ─► check; deny; prune-caches)
             └─► Site (when site/ changes: check, deploy to Cloudflare Pages)

Push tag YY.M.N (or workflow_dispatch)
  └─► Release: notes ──► linux & windows & macos & android ──► publish (+ attestations)
                                                            └─► prune-caches (on main)
        ├─► GitHub release (marked latest: signed files + latest.json)
        │     ├─► Website download links (releases/latest/download)
        │     └─► App update check (latest.json)
        ├─► SLSA build provenance attestations
        ├─► Discord announcement
        └─► "Release YY.M.N" commit on main
  (failed, no runner) ──► Retry (re-runs jobs that never started) ──► Release
```

| Workflow | Starts on | Jobs |
| --- | --- | --- |
| CI (`ci.yml`) | Every PR, every push to `main`, Mondays on `main`, by hand | `changes` classifies changed files, then runs `fmt`, `clippy` (workspace, Linux), `clippy-windows` (workspace, Windows), `clippy-android` (`aarch64-linux-android`), `android-host` (Kotlin + R8 with cached Gradle) and `workflows` (`actionlint` + `zizmor`) in parallel, skipping untouched areas on PRs. `check` requires all of them. `deny` runs `cargo deny check` (advisories, licenses, bans, sources) without blocking merges. `prune-caches` keeps the cache footprint under 10 GiB on `main`. |
| PR Title (`pr-title.yml`) | PR opened, edited, synchronized or reopened | Checks that the PR title follows Conventional Commits. |
| Site (`site.yml`) | A PR or a push to `main` that changes `site/`, `.github/deploy/` or the workflow | Checks the pages; on `main`, deploys `site/` to Cloudflare Pages and checks the deployed page. |
| Release (`release.yml`), run "Release YY.M.N" | Tuesdays 16:00 UTC (skips unless a preview is 48 hours old), `gh workflow run release.yml` on `main` (builds the commit of the newest preview; `-f source=branch` builds the branch it runs on), or a pushed tag `YY.M.N` | `notes`, then `linux`, `windows`, `macos` and `android` side by side, then `publish` (signs, publishes, attests provenance, announces, commits) and `prune-caches` ([Releasing](../../04_release/references/release.md)). |
| Release (`release.yml`), run "Desktop preview" | `gh workflow run release.yml -f mode=preview` on `main` | Builds `main` for Linux, Windows and macOS, publishes it as the `YY.M.N-pre.K` prerelease, and points the `preview` release's latest.json and the `preview` tag at it; skips a commit that already has a preview ([Channels](../../04_release/references/channels.md)). |
| Release (`release.yml`), run "Desktop nightly" | 05:27 UTC daily, or `gh workflow run release.yml -f mode=nightly` | Builds `main` for Linux, Windows and macOS, publishes the `nightly` prerelease and moves the `nightly` tag; a scheduled run skips when the tag already points at `main` ([Channels](../../04_release/references/channels.md)). |
| Release (`release.yml`), run "Withdraw YY.M.N" | `gh workflow run release.yml -f mode=withdraw -f version=YY.M.N` | Makes the release before it the latest again, with the pulled version in its re-signed latest.json's `withdrawn` list; builds nothing ([Running releases](../../04_release/references/operations.md)). |
| Release (`release.yml`), run "Release build check" | `gh workflow run release.yml -f mode=check` | Builds all four platforms to verify release compilation and refresh caches; publishes nothing. |
| Retry (`retry.yml`) | A Release run that failed | Re-runs the run's failed jobs when the failure was the runner's rather than the code's, at most twice. |

## A pull request

CI runs its jobs in parallel and skips unchanged areas (`android-host`, `clippy-android`,
`workflows`, or all Rust jobs on docs-only PRs). The ruleset on `main` requires a PR, squash
merging and the `check` status, which passes when every required job passed or was skipped. `deny`
reports advisories or policy issues without blocking unrelated merges. `PR Title` checks the
Conventional Commits format used for generated release notes. A PR that changes the website runs
Site's checks too. Nothing is deployed or published, and no secret is read: a PR from a fork gets
none.

GitHub offers merge queues only for repositories an organization owns, and this one belongs to a
user account, so there is none. A PR's checks run on its merge with `main` as it was at the last
push to the PR, and CI runs once more on `main` after the merge.

## main

Each push to `main` runs every CI job (including `clippy-android`, `android-host` and `workflows`)
as a full backstop and saves updated Rust, apt and Gradle caches. A push that changes the website
deploys it. Nothing on `main` builds the release apps or publishes; only a release run does.

## A release

Running `gh workflow run release.yml` on `main` (or pushing a tag `YY.M.N`) starts the Release
workflow ([Releasing](../../04_release/references/release.md)):

1. `notes` writes the notes and the tag's version into `Cargo.toml`, `Cargo.lock` and
   `CHANGELOG.md`, which the builds use.
2. `linux`, `windows`, `macos` and `android` build the four apps and the five SSH host helpers in
   parallel.
3. `publish` starts only when all four succeeded. It signs every file, checks each signature
   against the key the app carries, writes and signs `latest.json`, uploads them to a draft
   release, publishes it, publishes SLSA build provenance attestations, posts to Discord and commits
   "Release YY.M.N" to `main`.

The website's download links are `releases/latest/download/<file>`, which GitHub answers with the
newest published release, and the app reads `releases/latest/download/latest.json`. Both move to a
release the moment `publish` publishes it, and never before. A release is marked latest only when
no published release has a higher version.

## When a job fails

- **A runner never came.** GitHub sometimes has no arm64 Mac free: after about 15 minutes the job
  is cancelled with no steps run, and the run fails before anything was published. Retry sees that
  every failed job has no steps (or that macOS failed outside `Build the app`) and re-runs them,
  which re-runs `publish` after them. It tries twice more; after that, re-run the failed jobs by
  hand.
- **A build or check failed.** Retry leaves it alone, since running it again would hide a real
  failure. Nothing was published. Fix the code and tag the fix as the next version, or re-run the
  failed jobs if the cause was outside the code.
- **`publish` failed.** Re-run the failed jobs. Each step is safe to run again: a draft left
  behind gets every file uploaded again, a release already published is left as it is and not
  announced or attested again, and the release commit is skipped when `main` already has the
  release's changelog section.
- **The Discord post failed.** It does not fail the release. Post it by hand.

Re-running a release's failed jobs from the Actions page is always safe. Re-running all its jobs is
safe too, but rebuilds every app.

## Caches

- CI restores three Rust caches (`shared-key: ci` for workspace `clippy`, `ci-windows` for `clippy-windows` and `ci-android`
  for `clippy-android`), saved only by runs on `main`. PRs read them.
- Linux desktop jobs (`clippy` in CI, `linux` in Release) cache their apt packages with
  `cache-apt-pkgs-action`. `clippy-android` needs no desktop apt packages.
- Android jobs (`android-host` in CI, `android` in Release) cache Gradle with
  `gradle/actions/setup-gradle` (`cache-provider: basic`, read-only on PRs and tags, written from
  `main`).
- Each Release build job (`linux`, `windows`, `macos`, `android`) has its own Rust cache, saved
  only by runs on `main`. A tag's run reads the newest one `main` saved.
- Because every release bumps workspace crate versions in `Cargo.lock`, each release saves a new
  set of caches (~4.3 GiB). `prune-caches` runs on `main` at the end of both `ci.yml` and
  `release.yml` to keep only the newest cache per job prefix (and drop non-`main` caches untouched
  for more than 24 hours), keeping total storage well below GitHub's 10 GiB eviction cap.
- Each release started on `main` refreshes the Release caches. To refresh them before a release
  after a dependency changes, run a build check on `main` (`gh workflow run release.yml -f mode=check`).

`gh cache list` shows what is stored. A build that takes much longer than usual has usually missed
its cache: check the `Swatinem/rust-cache` or `setup-gradle` step log.

## Automated updates

`.github/dependabot.yml` opens weekly grouped PRs for GitHub Actions, non-breaking Cargo crate
updates (minor/patch), and Android Gradle dependencies. The isolated npm lockfiles under
`.github/deploy` and `.github/signer` are updated by hand ([Releasing](../../04_release/references/release.md#signing)).

## Secrets

| Secret | Read by | For |
| --- | --- | --- |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | Site | Deploying to the `patchwork-site` Pages project. Without the token the workflow fails. |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Release (`publish`) | Signing the release's files |
| `ANDROID_KEYSTORE`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` | Release (`android`) | Signing the APK. The keystore is base64; every release must use the same one, or phones refuse the update. A release without it fails; a build check signs with a throwaway key |
| `RELEASE_DEPLOY_KEY` | Release | Pushing the release commit and tag to `main` without a PR |
| `DISCORD_RELEASE_WEBHOOK_URL` | Release | Announcing the release; without it nothing is posted |
