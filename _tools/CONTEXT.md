# _tools - the scripts

Run each from the repository root. `justfile` names the common ones (`just --list`).

| Script | What it does | Stage |
| --- | --- | --- |
| `check.sh` | Format, clippy and the SSH helper; `--no-android` skips the NDK, `--package NAME` checks one crate | 03_verify |
| `build-compact.sh` | One native Linux binary without the offline voice engine | 02_build |
| `build.sh` | The Linux AppImage at `target/release/Patchwork_amd64.AppImage` | 04_release |
| `package-linux.sh` | The `.deb`, `.rpm` and Arch packages, after `build.sh` | 04_release |
| `android-measure` | Cold start, scroll frames and memory on a connected phone | 03_verify |
| `measure-startup.py` | First and populated frame on Linux, with an isolated home | 03_verify |
| `build-ordered.sh` | An optional Linux build laid out in startup order | 04_release |
| `startup_order.py` | The ELF page sampling and order file that `measure-startup.py --record-order` writes for `build-ordered.sh` | 04_release |
| `set-version.sh` | The release version in `Cargo.toml` and each workspace crate's `Cargo.lock` entry | 04_release |
| `isolated-run.sh` | Runs a build with no network, no desktop session and its own data, labels its window, and kills everything it started on exit; `--sample` prints memory | 03_verify |
| `measure-browser.html` | Browser frame timing, for comparison with the app | 03_verify |

`_shared/startup.md` explains the startup measurements; `_shared/android.md` the phone's.
