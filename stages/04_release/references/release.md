# Releasing

How a version of Patchwork is cut, built and published.

## What a release is

A GitHub release tagged `YY.M.N` (CalVer: the next N this month, or 0 in a new month) with:

| File | What it is |
| --- | --- |
| `Patchwork_amd64.AppImage` | Linux, built by `_tools/build.sh` |
| `Patchwork_amd64.tar.xz` | Managed Linux installation with launcher, SSH helpers, icon and desktop file |
| `Patchwork_amd64.deb`, `Patchwork_x86_64.rpm` | Debian and RPM packages |
| `Patchwork_x86_64.flatpak` | Flatpak bundle for Freedesktop 25.08 |
| `PKGBUILD` | Arch package recipe pinned to this release's archive checksum |
| `Patchwork_x64.exe` | Windows, the release build of the app, which the updater of a copy run on its own replaces in place |
| `Patchwork_x64.msi` | Windows installer for that exe (`packaging/windows/Patchwork.wxs`): installs it for the user in `%LOCALAPPDATA%\Programs\Patchwork`, with a Start menu entry and an uninstaller in Settings → Apps. The updater of a copy it installed runs the next release's MSI instead of replacing the exe |
| `Patchwork_aarch64.dmg` | macOS on Apple silicon, `Patchwork.app` signed ad hoc |
| `Patchwork_android.apk` | Android (`arm64-v8a`), signed with the Android release key |
| `latest.json` | The release's tag and notes, each app's address, SHA-256 and signature, which the app's updater reads, and each SSH helper's SHA-256 and signature, which the app checks before copying it to a host. The release publishes no other `.minisig` |
| `latest.json.minisig` | The release key's signature over `latest.json` |
| `patchwork-remote-*` (five) | The helpers the app copies to SSH hosts: Linux and macOS on x86_64 and aarch64, and Windows on x86_64 |

Its notes are GitHub's generated notes for the commits since the previous tag. Each change is a
squash-merged PR, one commit whose subject ends in "(#N)", or a commit pushed straight to `main`.
The app's update notes and Settings → Updates show their first ten entries, with a "Read more"
link to the release's page.

## Cutting one

1. Merge the PRs the release should have and cut a preview of them. A release ships the commit of
   the newest preview (`channels.md`); `-f source=branch` ships the branch it runs on instead.
2. Let Tuesday's weekly run release it, or start the Release workflow on `main`. It picks the next `YY.M.N` version this month (or `0` in a
   new month), writes the notes, builds all four platforms, signs and publishes the release,
   creates the git tag on that commit, and commits `Release YY.M.N` to `main`:

   ```sh
   gh workflow run release.yml
   ```

   To pass a specific version, add `-f version=26.12.0`. Manual tagging (`git fetch origin --tags`,
   `git tag <YY.M.N> origin/main`, `git push origin <YY.M.N>`) also starts the same workflow.

3. The run takes about 10 to 15 minutes, longer when the Mac waits for a runner. Nothing else needs
   doing while it runs:

   ```sh
   gh run list --workflow release.yml --limit 3
   ```

4. When it has finished, the release is on GitHub with all its files, the website's download links
   and the app's update check point at it, Discord has the post, and `main` has a `Release YY.M.N`
   commit. Pull it before the next push:

   ```sh
   git pull --rebase origin main
   ```

### What the workflow does

The Release workflow (`.github/workflows/release.yml`) runs these jobs:

1. `notes` writes the notes, sets the tag's version in `Cargo.toml` and `Cargo.lock`, and puts the
   notes at the top of `CHANGELOG.md` as `## [YY.M.N] - YYYY-MM-DD`, for the builds only.
2. `linux`, `windows`, `macos` and `android` build the four apps and the helpers at that
   version, side by side. `android` builds `Patchwork_android.apk` for `arm64-v8a` phones with
   Gradle (`apps/android`), signed with the Android release key (below).
3. `publish` starts once all four are built. It signs every file, pushes the tag with the release
   deploy key, publishes the release with all of them at once, starts a Site deploy that writes the release's tag
   to `latest.txt` on the website (which the app polls every minute to notice a release), publishes SLSA build provenance
   attestations (`actions/attest-build-provenance`), announces it on Discord, and commits the
   version and the notes to `main` as "Release YY.M.N". The tag is pushed with the deploy key
   because `GITHUB_TOKEN` may not tag a commit that changes a workflow file. Its message, "Made by
   release run N", tells the Release run that the tag's push starts to do nothing.

Until step 3, nothing is published: the app's update check and the website's download links
(`releases/latest/download/…`) keep pointing at the previous release.

### When it fails

- **The Mac job is cancelled with no steps run, or fails outside its "Build the app" step.** GitHub
  had no Mac runner free, or the runner failed under it, such as hdiutil's "Resource busy" while
  packaging (that step already tries hdiutil five times). The Retry workflow re-runs only the Mac
  job and then `publish`, twice at most, keeping the other builds; after that, re-run it yourself.
  A failure in "Build the app" is the code's and is not retried: read its log.
- **A build or check failed.** Nothing was published. Read the log, fix the code, merge the fix
  and tag it as the next version. If the cause was outside the code, such as a download that timed
  out, re-run the failed jobs.
- **`publish` failed.** Re-run the failed jobs. A re-run never publishes, announces or commits
  twice ([CI and deploys](../../03_verify/references/ci.md#when-a-job-fails)).

Re-run from the run's page with "Re-run failed jobs", or from a terminal:

```sh
gh run list --workflow release.yml --limit 5   # recent runs and their IDs
gh run view <run-id> --log-failed              # the failed steps' logs
gh run rerun <run-id> --failed                 # re-run the failed jobs
```

### Build checks

A "Release build check" run builds the four apps and publishes nothing. It refreshes the Rust
caches that tag runs restore and shows a broken release build before a tag does
([CI and deploys](../../03_verify/references/ci.md#caches)). A release never needs one first. To run one now, for example after changing a dependency or the workflow:

```sh
gh workflow run release.yml -f mode=check --ref main
```

Pushes to `main` do not start the Release workflow.

The notes use only the PR titles, so they are right when the PR is merged. To reword the notes
after publishing, edit the release on GitHub and its section in `CHANGELOG.md`;
the update notes in `latest.json` are signed, so they keep the published words.

## Signing

The app installs a release only when its file matches the SHA-256 in `latest.json` and is signed
with the release key. The publish job signs each file with the `TAURI_SIGNING_PRIVATE_KEY` secret
(and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), then checks the signature with `minisign` against
`SIGNING_KEY` in `crates/patchwork-services/src/lifecycle/updates/release.rs`, the key the app carries, and stops
before publishing if it does not check out. Changing the key means changing both, and copies
already installed keep trusting the old one.

The signer, in the Release workflow, and the website's deploy tool, in the Site workflow, are each
installed from a lockfile, `.github/signer` and `.github/deploy`, in a step of their own before
the key or the deploy token is in any step's environment. `npm ci` takes only the packages a lockfile records, each checked against its hash.
To move either to a new version, change it in that folder's `package.json` and run
`npm install --package-lock-only --ignore-scripts` there. `_tools/build.sh` checks the `appimagetool` and the AppImage runtime it downloads against SHA-256s
written in the script, and CI's `deny` job checks `Cargo.lock` with `cargo-deny` (RustSec
advisories, licenses, bans and sources) on every change and each week.

Every shipped release binary and SSH helper also receives a GitHub SLSA build provenance
attestation, verifiable with `gh attestation verify <file> --owner PolarisPyra`.

`latest.json` is signed too, as `latest.json.minisig` beside it, and the app reads a release only
when that signature checks out. Its version and its `withdrawn` list are then the release key's
word, so an older signed build cannot be passed off as the newest. Editing `latest.json` on a
published release, to withdraw a version, means signing it again with the release key and
replacing `latest.json.minisig` with the new signature.
## Building the AppImage locally

```sh
_tools/build.sh
```

It writes `target/release/Patchwork_amd64.AppImage`. appimagetool comes from PATH, or is
downloaded to `target/` the first time. The AppImage runtime, the part of the file that mounts
and starts the app, is downloaded to `target/` the first time too, from a pinned type2-runtime
release, so appimagetool does not fetch the newest one on every build.

## Standalone Linux updates

Once the site and first archive are published, install on x86_64 Linux with
`curl -fsSL https://patchworkeditor.com/install.sh | sh`. For preview or nightly
builds use `sh -s -- preview` or `sh -s -- nightly` in place of `sh`. To inspect the installer first, download it and
run `sh install.sh`. It requires curl, jq, minisign, GNU coreutils, diffutils, tar,
xz and flock. Allow at least 1 GiB free. The installer refuses existing paths.
Add `~/.local/bin` to PATH if needed.

The launcher reads `~/.local/lib/patchwork/install.json`. GUI updates and
`patchwork update` use the same launcher transaction. Use `patchwork update --check`
to check without installing, and `patchwork version` to see the active version.
Downloads resume from a checksum-specific partial file. Both the manifest and
archive must pass Minisign verification. The updater also checks SHA-256, channel,
version and layout before switching the current symlink. It rejects downgrades.

On the next normal launch without arguments, the launcher waits for the workspace
to open. An exit before confirmation restores the previous version and blocks the
failed release. A hung process must exit before recovery starts. After confirmation,
the launcher retains the previous version and prunes older builds. Use
`patchwork rollback` to switch back manually. Rollback changes executables only,
so data migrations must remain backward compatible. See `update.log` in the install
directory for version switches. Quit the app before `patchwork uninstall`. It asks
for confirmation and leaves application data in place.

Preview and Nightly builds, and how a release promotes a preview to Stable, are in `channels.md`.
Stable releases use the regular CalVer tags. Keep the installer key in sync with
the Rust key. Run `_tools/test-standalone.sh` to exercise signed fixtures offline.

Run `_tools/package-linux.sh` after `_tools/build.sh` with dpkg-deb, rpmbuild
and Flatpak installed. Pass `--archive-only` to skip native packages and Flatpak.
The packages install the executable directly and do not use the standalone receipt.
Publishing assets on GitHub does not register an APT, DNF or Flatpak remote or
submit the PKGBUILD to the AUR. Until those are configured, install newer package
files manually. The Flatpak requests home access for projects and uses sandbox
tools, so host command availability can differ from native installs.
