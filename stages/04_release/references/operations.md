# Running releases

Read `channels.md` first. This file is what a team taking over releases needs beyond it: the secrets, and what to do when a
scheduled run fails or skips.

## Secrets

Repository secrets (Settings → Secrets and variables → Actions). Only `release.yml` reads them.

| Secret | What it does | If it is lost or leaks |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Signs every file and each channel's latest.json. The public half is `SIGNING_KEY` in `crates/patchwork-services/src/lifecycle/updates/release.rs` and `key` in `site/install.sh` | Installed apps accept only this key. A new key needs a release signed with the old one that ships the new public half |
| `RELEASE_DEPLOY_KEY` | SSH deploy key with write access. Pushes release and preview tags, moves the `preview` and `nightly` tags, commits `Release YY.M.N` to `main`. The rulesets name it as their bypass | Make a new deploy key, store its private half here, and add it to each ruleset's bypass list |
| `DISCORD_RELEASE_WEBHOOK_URL` | Announces Stable releases | Releases still publish; the post is skipped with a warning |
| `ANDROID_KEYSTORE`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` | Sign the APK in the `android` job | Android installs only updates signed with the same key; a lost keystore means a new app id |

## When a scheduled run did not ship

`gh run list --workflow release.yml --limit 5` shows recent runs; the summary of each says what it
built or why it skipped.

| What the summary says | What to do |
| --- | --- |
| No preview has been out for 48 hours, so there is no release this week. | Nothing, or `gh workflow run release.yml` to release the newest preview now |
| `<tag>` shipped in `<release>` already, so there is no release this week. | Nothing: no preview since the last release |
| The nightly tag already points at `<sha>`, so there is nothing new to build. | Nothing: no merges since the last nightly |
| `<tag>` is already a preview of `<sha>`. | Nothing: that commit has a preview; merge something first |
| A build job failed | Re-run the failed jobs (`gh run rerun <id> --failed`). `retry.yml` re-runs a Mac job that failed for the runner's sake, at most twice |
| The `publish` or `prerelease` job failed | Re-run it. A re-run uploads the files again to a release still in draft, and leaves a published one alone |

## Holding back a release

Tuesday's run ships the newest preview that is at least 48 hours old. To hold it, cancel that run
(`gh run cancel <id>`) or disable the workflow for the week (`gh workflow disable release.yml`,
which stops Nightly and manual runs too; `gh workflow enable` turns it back on).

A broken Stable release is fixed forward: land the fix, cut a preview, and release it by hand
(`gh workflow run release.yml`), or take the hotfix route in `channels.md`. The app also honors
a `withdrawn` list in latest.json, which moves copies off a listed version even to an older one;
the workflow writes it empty, so using it means editing the publish step.

## Checks before handing over

- `gh api repos/{owner}/{repo}/rulesets` lists "release tags", "preview tag", "nightly tag" and
  "release branches", with the deploy key as the bypass where one is needed.
- `gh workflow run release.yml -f mode=check` builds Linux, Windows, macOS and Android and
  publishes nothing.
