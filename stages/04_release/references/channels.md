# Stable, Preview and Nightly

How the three desktop update channels move. Stable is for everyone, Preview gets a build each time
someone starts one after merging, and Nightly gets whatever is on `main` each day. The workflow that builds all
three is `.github/workflows/release.yml`; users pick a channel under Settings → About → Updates.

Each channel has a signed `latest.json` manifest, attached to a GitHub release, that the app and
`site/install.sh` read to find the newest build. Versions are `YY.M.N`: year, month, and the count
of releases that month.

| Channel | Built | Ships |
| --- | --- | --- |
| Preview | By hand: `gh workflow run release.yml -f mode=preview` | `main`, as `YY.M.N-pre.K` |
| Stable | Weekly, Tuesday 16:00 UTC | The newest preview at least 48 hours old, rebuilt as `YY.M.N` |
| Nightly | Daily, 05:27 UTC | `main`, as `YY.M.N-nightly.YYYYMMDD.RUN` |

## Refs

| Ref | What it is | What moves it |
| --- | --- | --- |
| `main` | All development; every PR squash-merges here | Merged PRs, and each release's `Release YY.M.N` commit |
| `YY.M.N-pre.K` tags | What each preview was built from, each with its own GitHub prerelease | The preview run; never moved or deleted |
| `preview` tag | The commit of the newest preview; the GitHub release on it holds Preview's latest.json | The preview run |
| `nightly` tag | The `main` commit the Nightly channel serves | The nightly run |
| `YY.M.N` tags | What each Stable release was built from | The release run; never moved or deleted |
| `release/YY.M.N` branches | A hotfix line off one release | Cherry-picked fixes, then deleted after the hotfix ships |

Stable is the newest `YY.M.N` tag; there is no `stable` branch. GitHub rulesets protect the refs:
version tags (`*.*.*`, previews included) cannot be moved or deleted, the `preview` and `nightly`
tags move only by the release deploy key (`RELEASE_DEPLOY_KEY`), and `release/*` branches cannot
be force-pushed. `gh api repos/{owner}/{repo}/rulesets` lists them.

## Preview

Every change reaches users through Preview first. "Push to git and update" means: merge the PR as
usual, then start a preview of `main`:

```sh
gh workflow run release.yml -f mode=preview
```

Its update notes are GitHub's generated notes for the changes since the previous preview. It builds Linux, Windows and macOS, tags the commit `YY.M.N-pre.K` (K counts the previews of that
version), publishes them as their own prerelease, and points the `preview` release's signed
latest.json at it. A preview of a commit that already has one stops before building.

## Stable

The weekly run takes the newest preview that has been out for 48 hours and rebuilds its commit as
`YY.M.N`: same code, binaries that report the release's version. It skips, and says why in the
run summary, when no preview is old enough or the newest old-enough one was released to Stable already. After
a release, the `preview` latest.json points at it unless a newer preview is out, so Preview users
get it too.

To release before Tuesday, or after a skipped week, promote the newest preview by hand, whatever
its age:

```sh
gh workflow run release.yml
```

With `-f source=branch` it builds the branch the run starts on rather than a preview. A release
with no commits since the last tag stops in the workflow's first job, `notes`.

## Nightly

The daily run builds `main`, replaces the files on the `nightly` prerelease, with notes for the
changes since the last nightly, and moves the `nightly` tag. When the tag already points at
`main` it stops before building. Each nightly's SSH host helpers,
which a copy of Patchwork downloads for systems it does not bundle, are kept with its latest.json
in that month's `nightly-helpers-YYYYMM` release, named after the version. To build one now:
`gh workflow run release.yml -f mode=nightly`.

## Versions

The workflow's `mode` input picks the run: `release` (the default), `preview`, `nightly`,
`withdraw` (pulls a Stable release; see `operations.md`), or `check`, which builds everything and
publishes nothing.

Previews and nightlies are semver prereleases of the next Stable version, which the notes job
works out once and every build sets with `_tools/set-version.sh`:

`26.12.66 < 26.12.67-nightly.20261218.560 < 26.12.67-pre.1 < 26.12.67-pre.2 < 26.12.67`

The desktop updater compares versions with the `semver` crate and `site/install.sh` with its
`newer` function. Moving to a steadier channel (Nightly → Preview → Stable) installs that channel's
latest even when its version is lower. Formats that take numbers only get the numeric part
(`26.12.67`): the MSI version, the macOS bundle version and the Windows exe's VERSIONINFO. deb, rpm
and PKGBUILD write `26.12.67~pre.2`, which they sort below `26.12.67`.

Android is Stable only. Its versionCode is built from the three numbers, so a preview and its
release would share one.

## Hotfixes

When Stable needs a fix and `main` holds work that must not ship yet, patch the release on its
own branch. The commands below use `26.12.66` as the release being fixed:

1. Land the fix on `main` through a PR, like any change.
2. Branch from the release tag and cherry-pick the fix's squash commit on `main` (`<fix-sha>`):

   ```sh
   git switch -c release/26.12.66 26.12.66
   git cherry-pick -x <fix-sha>
   git push -u origin release/26.12.66
   ```

3. Release from that branch. It skips Preview and gets the next number this month (`26.12.67`
   if no release came between); the run commits `Release YY.M.N` to `main` as every release does:

   ```sh
   gh workflow run release.yml --ref release/26.12.66 -f source=branch
   ```

4. Delete the branch once the release is out; its tag keeps the history.

The next preview already holds the fix, since it landed on `main` first.
