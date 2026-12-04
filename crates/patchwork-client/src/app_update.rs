//! Where each release of Patchwork for Android downloads from, and how versions compare.
//!
//! The app updates to the version of the Patchwork it is paired with rather than past it, whether
//! the update is optional (same capability range) or required after a breaking capability bump.

// Rust guideline compliant 2026-10-09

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

/// Whether `latest` is a later version than `current`, comparing their dotted numbers in turn.
#[must_use]
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parts = |version: &str| -> Vec<u64> {
        version
            .trim_start_matches('v')
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    parts(latest) > parts(current)
}

#[cfg(test)]
mod tests {
    use super::{AppRelease, is_newer};

    #[test]
    fn a_version_downloads_from_its_own_release() {
        assert_eq!(
            AppRelease::of("26.12.5"),
            AppRelease {
                version: "26.12.5".into(),
                download_url: "https://github.com/PolarisPyra/Patchwork/releases/download/26.12.5/Patchwork_android.apk".into(),
            }
        );
        assert_eq!(AppRelease::of("v26.12.5").version, "26.12.5");
    }

    #[test]
    fn versions_compare_by_their_numbers_not_their_text() {
        assert!(is_newer("26.12.0", "26.11.184"));
        assert!(is_newer("26.11.185", "26.11.184"));
        assert!(!is_newer("26.11.184", "26.11.184"));
        assert!(!is_newer("26.11.9", "26.11.184"));
    }
}
