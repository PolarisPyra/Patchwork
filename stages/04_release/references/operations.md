# Running releases

Read `channels.md` first. This file is what a team taking over releases needs beyond it: the
secrets, what to do when a scheduled run fails or skips, and how to pull a broken release.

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

## Pulling a broken release

Withdraw a broken Stable release with the `withdraw` mode, passing the broken version as its tag
reads (`26.12.67`, no `v`). It must be the current latest release (`gh release view --json
tagName` prints it), and the run refuses any other: copies on an older release already update to
the latest one.

```sh
gh workflow run release.yml -f mode=withdraw -f version=26.12.67
```

The run takes the highest-numbered Stable release other than the pulled one, skipping releases
withdrawn before, and makes it the latest again.
It adds the pulled version to that release's latest.json under `withdrawn` and signs the file
again. The updater installs a release whose `withdrawn` list names the running version even when
that release is older, so desktop copies on the pulled version, app and `site/install.sh`
installs alike, move back to the earlier release on their next update check. When Preview's
latest.json names the pulled version, the run points it at the same earlier release. The pulled
release stays on GitHub as a prerelease titled "Patchwork 26.12.67 (withdrawn)", with its files.
Nightly is left alone. To check the result, `gh release view` (the latest release) should show
the earlier version, and `gh release download <earlier> -p latest.json -O - | jq .withdrawn`
should list the pulled one. If the run fails partway, `gh run rerun <id> --failed` finishes it.
The run stops without changing anything when no earlier Stable release exists.

Android cannot install a lower version, so Android users keep the pulled build until a fixed
release ships; make that release soon.

Then release a fix: land it on `main`, cut a preview and release it by hand (`gh workflow run
release.yml`), or take the hotfix route in `channels.md`. The fixed release gets a higher number
than the pulled one, so every channel moves to it.

## Checks before handing over

- `gh api repos/{owner}/{repo}/rulesets` lists these, which the workflow relies on:

  | Ruleset | Protects | Bypass |
  | --- | --- | --- |
  | release tags | `*.*.*` tags, previews included, from being moved or deleted | none |
  | preview tag, nightly tag | the `preview` and `nightly` tags | the deploy key, which moves them |
  | nightly helper tags | `nightly-helpers-*` tags of the monthly helper archives, from being moved or deleted | none |
  | release branches | `release/*` branches from force-pushes | none |
- `gh workflow run release.yml -f mode=check` builds Linux, Windows, macOS and Android and
  publishes nothing.
