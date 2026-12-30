//! Where each release of Patchwork for Android downloads from, and how versions compare.
//!
//! The app updates to the version of the Patchwork it is paired with rather than past it, whether
//! the update is optional (same capability range) or required after a breaking capability bump.
//! It also reads an update channel's latest.json for the APK built on that channel, which Android
//! installs only over a build with a lower version code.

use std::time::Duration;

use patchwork_domain::update_channel::UpdateChannel;
use serde::Deserialize;

/// Where the releases' files download from, one folder for each version's tag.
const RELEASES: &str = "https://github.com/PolarisPyra/Patchwork/releases/download";

/// The name the release gives the Android app.
const APK: &str = "Patchwork_android.apk";

/// The most a channel's latest.json may take up.
const MAX_MANIFEST: u64 = 1 << 20;

/// How long reading a channel's latest.json may take.
const FEED_TIMEOUT: Duration = Duration::from_secs(20);
const MANIFEST_ATTEMPTS: u32 = 4;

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

/// The Android build a channel's latest.json lists, and the version code Android orders it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelBuild {
    /// The build's version and where its APK downloads from.
    pub release: AppRelease,
    /// Android installs it only over a build whose version code is lower.
    pub version_code: u32,
}

#[derive(Deserialize)]
struct Manifest {
    tag_name: String,
    #[serde(default)]
    channel: UpdateChannel,
    #[serde(default)]
    assets: Vec<ManifestAsset>,
}

#[derive(Deserialize)]
struct ManifestAsset {
    name: String,
    browser_download_url: Option<String>,
    version_code: Option<u32>,
}

/// Reads `channel`'s latest.json for the Android build on it.
///
/// It blocks while it downloads, so call it off the UI thread. A channel whose latest build lists
/// no APK with a version code, as builds before channels had one did not, offers nothing.
///
/// # Errors
///
/// Returns why the latest.json could not be downloaded or read.
fn is_manifest_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::StatusCode(code) => *code == 404 || *code == 429 || (500..=599).contains(code),
        _ => true,
    }
}

pub fn channel_build(channel: UpdateChannel) -> Result<Option<ChannelBuild>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FEED_TIMEOUT))
        .build()
        .into();
    let mut attempt = 0;
    let body = loop {
        attempt += 1;
        let result = agent.get(channel.manifest_url()).call().map_err(|e| {
            (
                is_manifest_retryable(&e),
                format!("Couldn't reach the {channel} channel: {e}"),
            )
        });
        let result = result.and_then(|mut response| {
            response
                .body_mut()
                .with_config()
                .limit(MAX_MANIFEST)
                .read_to_vec()
                .map_err(|e| {
                    (
                        is_manifest_retryable(&e),
                        format!("Couldn't read the {channel} channel: {e}"),
                    )
                })
        });
        match result {
            Ok(body) => break body,
            Err((true, _)) if attempt < MANIFEST_ATTEMPTS => {
                std::thread::sleep(Duration::from_secs(u64::from(attempt)));
            }
            Err((_, message)) => return Err(message),
        }
    };
    let manifest: Manifest = serde_json::from_slice(&body)
        .map_err(|e| format!("The {channel} channel sent an unreadable release: {e}"))?;
    let version = manifest.tag_name.trim_start_matches('v').to_string();
    if manifest.channel != channel
        || !semver::Version::parse(&version).is_ok_and(|parsed| channel.matches_version(&parsed))
    {
        return Err(format!(
            "The {channel} channel returned a build for another channel ({version})."
        ));
    }
    Ok(manifest
        .assets
        .into_iter()
        .find(|asset| asset.name == APK)
        .and_then(|asset| {
            Some(ChannelBuild {
                release: AppRelease {
                    version,
                    download_url: asset.browser_download_url?,
                },
                version_code: asset.version_code?,
            })
        }))
}
