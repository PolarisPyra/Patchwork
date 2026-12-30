//! Where each release of Patchwork for Android downloads from, and how versions compare.
//!
//! The app updates to the version of the Patchwork it is paired with rather than past it, whether
//! the update is optional (same capability range) or required after a breaking capability bump.
//! It also reads an update channel's signed latest.json for the APK built on that channel, which
//! Android installs only over a build with a lower version code after verifying its SHA-256.

use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use patchwork_domain::update_channel::UpdateChannel;
use serde::Deserialize;

/// The release signing key's public half, matching the desktop updater and release workflow.
const SIGNING_KEY: &str = "RWRXprrQ+eDX1VTXegp1CNjQ85EUGvB2gw6QQR/8pzPzVHjoIsayrxzc";

/// Where the releases' files download from, one folder for each version's tag.
const RELEASES: &str = "https://github.com/PolarisPyra/Patchwork/releases/download";

/// The name the release gives the Android app.
const APK: &str = "Patchwork_android.apk";

/// The most a channel's latest.json or its signature may take up.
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
    /// Expected lowercase hex SHA-256 digest from a minisign-verified `latest.json`, when known.
    pub sha256: Option<String>,
}

impl AppRelease {
    /// The release of the Android app at `version`, such as the Patchwork's on the computer.
    #[must_use]
    pub fn of(version: &str) -> Self {
        let version = version.trim_start_matches('v');
        Self {
            version: version.to_string(),
            download_url: format!("{RELEASES}/{version}/{APK}"),
            sha256: None,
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
    /// The build's version, download URL, and verified SHA-256 digest.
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
    digest: Option<String>,
    version_code: Option<u32>,
}

enum FetchError {
    Retryable(String),
    Fatal(String),
}

impl FetchError {
    fn into_message(self) -> String {
        match self {
            Self::Retryable(message) | Self::Fatal(message) => message,
        }
    }
}

fn is_manifest_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::StatusCode(code) => *code == 404 || *code == 429 || (500..=599).contains(code),
        _ => true,
    }
}

fn fetch_bytes(agent: &ureq::Agent, url: &str, label: &str) -> Result<Vec<u8>, FetchError> {
    let mut response = agent.get(url).call().map_err(|e| {
        let message = format!("Couldn't reach the {label}: {e}");
        if is_manifest_retryable(&e) {
            FetchError::Retryable(message)
        } else {
            FetchError::Fatal(message)
        }
    })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST)
        .read_to_vec()
        .map_err(|e| {
            let message = format!("Couldn't read the {label}: {e}");
            if is_manifest_retryable(&e) {
                FetchError::Retryable(message)
            } else {
                FetchError::Fatal(message)
            }
        })
}

fn verify_signed_manifest(
    manifest_bytes: &[u8],
    signature_bytes: &[u8],
    label: &str,
) -> Result<Manifest, FetchError> {
    let key = PublicKey::from_base64(SIGNING_KEY).map_err(|e| FetchError::Fatal(e.to_string()))?;
    let signature_text = String::from_utf8_lossy(signature_bytes);
    let signature = Signature::decode(&signature_text).map_err(|e| {
        FetchError::Fatal(format!(
            "The {label} release has an unreadable signature: {e}"
        ))
    })?;
    // A release being updated can briefly serve a new latest.json beside the previous signature,
    // so retry signature mismatches before failing closed.
    key.verify(manifest_bytes, &signature, false)
        .map_err(|_mismatch| {
            FetchError::Retryable(format!(
                "The {label} release is not signed with Patchwork's release key."
            ))
        })?;
    serde_json::from_slice(manifest_bytes)
        .map_err(|e| FetchError::Fatal(format!("The {label} sent an unreadable release: {e}")))
}

fn fetch_signed_manifest(manifest_url: &str, label: &str) -> Result<Manifest, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FEED_TIMEOUT))
        .build()
        .into();
    let signature_url = format!("{manifest_url}.minisig");
    let mut attempt = 0;
    loop {
        attempt += 1;
        let result = fetch_bytes(&agent, manifest_url, label).and_then(|manifest_bytes| {
            let signature_bytes = fetch_bytes(&agent, &signature_url, label)?;
            verify_signed_manifest(&manifest_bytes, &signature_bytes, label)
        });
        match result {
            Ok(manifest) => return Ok(manifest),
            Err(FetchError::Retryable(_)) if attempt < MANIFEST_ATTEMPTS => {
                std::thread::sleep(Duration::from_secs(u64::from(attempt)));
            }
            Err(err) => return Err(err.into_message()),
        }
    }
}

fn parse_sha256(digest: Option<&str>) -> Option<String> {
    let hex = digest?.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex.to_ascii_lowercase())
}

fn verified_apk_url(url: Option<String>) -> Option<String> {
    url.filter(|u| u.starts_with("https://"))
}

/// Reads and verifies `channel`'s signed latest.json for the Android build on it.
///
/// It blocks while it downloads, so call it off the UI thread. A channel whose latest build lists
/// no APK with a version code and verified SHA-256 digest offers nothing.
///
/// # Errors
///
/// Returns why the signed latest.json could not be downloaded, verified, or read.
pub fn channel_build(channel: UpdateChannel) -> Result<Option<ChannelBuild>, String> {
    let label = format!("{channel} channel");
    let manifest = fetch_signed_manifest(channel.manifest_url(), &label)?;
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
            let download_url = verified_apk_url(asset.browser_download_url)?;
            let sha256 = parse_sha256(asset.digest.as_deref())?;
            Some(ChannelBuild {
                release: AppRelease {
                    version,
                    download_url,
                    sha256: Some(sha256),
                },
                version_code: asset.version_code?,
            })
        }))
}

/// Fetches and verifies the signed `latest.json` published with release tag `version`, returning
/// the Android APK's download URL and verified SHA-256 digest.
///
/// # Errors
///
/// Returns why the release manifest or its signature could not be verified, or if the release
/// does not list a verified Android APK.
pub fn verified_release(version: &str) -> Result<AppRelease, String> {
    let version = version.trim_start_matches('v');
    let manifest_url = format!("{RELEASES}/{version}/latest.json");
    let label = format!("release {version}");
    let manifest = fetch_signed_manifest(&manifest_url, &label)?;
    let tag_version = manifest.tag_name.trim_start_matches('v');
    if tag_version != version {
        return Err(format!(
            "Release {version} returned a manifest for another version ({tag_version})."
        ));
    }
    manifest
        .assets
        .into_iter()
        .find(|asset| asset.name == APK)
        .and_then(|asset| {
            let download_url = verified_apk_url(asset.browser_download_url)?;
            let sha256 = parse_sha256(asset.digest.as_deref())?;
            Some(AppRelease {
                version: version.to_string(),
                download_url,
                sha256: Some(sha256),
            })
        })
        .ok_or_else(|| format!("Release {version} does not include a verified Android update."))
}
