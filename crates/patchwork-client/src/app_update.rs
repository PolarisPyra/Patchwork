//! Where each release of Patchwork for Android downloads from, and how versions compare.
//!
//! The app updates to the version of the Patchwork it is paired with rather than past it, whether
//! the update is optional (same capability range) or required after a breaking capability bump.

/// Where the releases' files download from, one folder for each version's tag.
const RELEASES: &str = "https://github.com/PolarisPyra/Patchwork/releases/download";

/// The name the release gives the Android app.
const APK: &str = "Patchwork_android.apk";

/// A release of the Android app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    /// Its version, such as `26.12.0`.
    pub version: String,
    /// Where its APK downloads from.
    pub download_url: String,
}

impl AppRelease {
    /// The release of the Android app at `version`, such as the Patchwork's on the computer.
    #[must_use]
    pub fn of(version: &str) -> Self {
        let version = version.trim_start_matches('v');
        Self {
            version: version.to_string(),
            download_url: format!("{RELEASES}/{version}/{APK}"),
        }
    }
}

/// Whether `latest` is a later release than `current`, in semver order.
///
/// A prerelease, such as a desktop nightly, is never later: Android ships only releases, so there
/// is no APK at that version to update to. Neither is a version that does not parse.
#[must_use]
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |version: &str| semver::Version::parse(version.trim_start_matches('v')).ok();
    match (parse(latest), parse(current)) {
        (Some(latest), Some(current)) => latest.pre.is_empty() && latest > current,
        _ => false,
    }
}

#[test]
fn only_a_later_release_is_newer() {
    assert!(is_newer("26.12.66", "26.12.65"));
    assert!(is_newer("26.12.10", "26.12.9"));
    assert!(is_newer("27.1.0", "26.12.66"));
    assert!(!is_newer("26.12.66", "26.12.66"));
    assert!(!is_newer("26.12.65", "26.12.66"));
    assert!(!is_newer("26.12.67-nightly.20261218.560", "26.12.66"));
    assert!(!is_newer("not a version", "26.12.66"));
}
