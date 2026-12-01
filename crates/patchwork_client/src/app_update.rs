//! Whether a newer Patchwork for Android is out, read from the latest release on GitHub: the
//! same `latest.json` the desktop app checks, which lists every file the release ships.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

/// The latest release's list of files.
const LATEST_URL: &str =
    "https://github.com/PolarisPyra/Patchwork/releases/latest/download/latest.json";

/// The name the release gives the Android app.
const APK: &str = "Patchwork_android.apk";

/// The longest the check waits for GitHub.
const TIMEOUT: Duration = Duration::from_secs(15);

/// A release of the Android app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    /// Its version, such as `26.12.0`.
    pub version: String,
    /// Where its APK downloads from.
    pub download_url: String,
}

/// Fetches the latest release of the Android app. It blocks, so call it off the main thread.
///
/// # Errors
///
/// Returns what went wrong, in words for the screen, when GitHub cannot be reached or the
/// release has no Android app.
pub fn latest_android_release() -> Result<AppRelease, String> {
    let body = ureq::get(LATEST_URL)
        .config()
        .timeout_global(Some(TIMEOUT))
        .build()
        .call()
        .and_then(|response| response.into_body().read_to_string())
        .map_err(|error| {
            log::warn!("checking for an app update failed: {error}");
            "Could not reach GitHub to check for updates".to_string()
        })?;
    parse_release(&body).ok_or_else(|| "The latest release has no Android app".to_string())
}

/// Reads the Android app's release out of `latest.json`.
fn parse_release(json: &str) -> Option<AppRelease> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = value.get("tag_name")?.as_str()?.to_string();
    let download_url = value
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| asset.get("name").and_then(serde_json::Value::as_str) == Some(APK))?
        .get("browser_download_url")?
        .as_str()?
        .to_string();
    Some(AppRelease {
        version,
        download_url,
    })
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
    use super::{AppRelease, is_newer, parse_release};

    #[test]
    fn the_android_app_is_found_among_the_release_files() {
        let json = r#"{"tag_name":"26.12.0","assets":[
            {"name":"Patchwork_amd64.AppImage","browser_download_url":"https://x/a"},
            {"name":"Patchwork_android.apk","browser_download_url":"https://x/apk"}]}"#;
        assert_eq!(
            parse_release(json),
            Some(AppRelease {
                version: "26.12.0".into(),
                download_url: "https://x/apk".into(),
            })
        );
    }

    #[test]
    fn a_release_without_the_android_app_has_nothing_to_offer() {
        let json = r#"{"tag_name":"26.12.0","assets":[{"name":"a","browser_download_url":"b"}]}"#;
        assert_eq!(parse_release(json), None);
        assert_eq!(parse_release("not json"), None);
    }

    #[test]
    fn versions_compare_by_their_numbers_not_their_text() {
        assert!(is_newer("26.12.0", "26.11.184"));
        assert!(is_newer("26.11.185", "26.11.184"));
        assert!(!is_newer("26.11.184", "26.11.184"));
        assert!(!is_newer("26.11.9", "26.11.184"));
    }
}
