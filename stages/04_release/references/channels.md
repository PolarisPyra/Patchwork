# Stable and Nightly

How the two update channels move. The workflow is `.github/workflows/release.yml`; the app's
channel switch is under Settings → About → Updates.

## Refs

| Ref | What it is | What moves it |
| --- | --- | --- |
| `main` | All development; every PR squash-merges here | Merged PRs, and each release's `Release YY.M.N` commit |
| `nightly` tag | The `main` commit the Nightly channel serves | The nightly run, once Linux, Windows and macOS are built and published |
| `YY.M.N` tags | What each Stable release was built from | The release run; never moved or deleted |
| `release/YY.M.N` branches | A hotfix line off one release | Cherry-picked fixes, then deleted after the hotfix ships |

Stable is the newest `YY.M.N` tag; there is no `stable` branch. Rulesets keep the refs honest:
release tags cannot be moved or deleted, the `nightly` tag moves only by the release deploy key
(`RELEASE_DEPLOY_KEY`), and `release/*` branches cannot be force-pushed. `gh api repos/{owner}/{repo}/rulesets` lists them.

## Nightly

The run at 05:27 UTC builds `main` as Linux, Windows and macOS nightly versions numbered
`99.0.<run number>`, signs them, replaces the files on the `nightly` prerelease and moves the
`nightly` tag to that commit. When the tag already points at `main`, the run stops before
building. To build one now, after a fix merges:

```sh
gh workflow run release.yml -f mode=nightly
```

Android has no Nightly: a `99.0.N` APK would carry a versionCode that no Stable APK could install
over. Nightly versions sort above every Stable one, so switching back to Stable is a downgrade the
desktop updater and `site/install.sh` allow only for a signed Stable release.

## Promoting to Stable

A release builds the commit the `nightly` tag points at, so Stable ships only what Nightly users
already ran. Let a nightly run for a day or so, then:

```sh
gh workflow run release.yml
```

The run's summary names the commit it built, and the new `YY.M.N` tag marks it. `-f
source=branch` builds `main` as it is instead, for when the Nightly build itself is broken. A
release with nothing new since the last tag stops in `notes`.

## Hotfixes

When Stable needs a fix and `main` holds work that must not ship yet, patch the release on its
own branch, as VS Code, Zed and Rust do:

1. Land the fix on `main` through a PR, like any change.
2. Branch from the release tag and cherry-pick the squash commit:

   ```sh
   git switch -c release/26.12.66 26.12.66
   git cherry-pick -x <fix-sha>
   git push -u origin release/26.12.66
   ```

3. Release from that branch. It gets the next `YY.M.N`, the notes cover the cherry-picks, and
   `main` gets the `Release YY.M.N` commit as usual:

   ```sh
   gh workflow run release.yml --ref release/26.12.66 -f source=branch
   ```

4. Delete the branch once the release is out; its tag keeps the history.

The next promotion from `nightly` already holds the fix, since it landed on `main` first.
