//! The latest release as latest.json describes it, and its download, checked as it arrives.

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::channel::UpdateChannel;
use super::status::ReleaseNotes;
use crate::platform::Error;

const LATEST_RELEASE: &str =
    "https://github.com/PolarisPyra/Patchwork/releases/latest/download/latest.json";
/// The page a copy that cannot install updates sends the user to for the download.
pub const RELEASES_URL: &str = "https://github.com/PolarisPyra/Patchwork/releases/latest";
const LATEST_TAG: &str = "https://patchworkeditor.com/latest.txt";
const MAX_TAG: u64 = 64;
/// How many changes a release's notes list before they point at its page for the rest. A big
/// release has dozens, and the Updates pane lays out every line it is given.
const MAX_CHANGES: usize = 10;

/// Shapes a release's section of CHANGELOG.md into the notes the app shows.
///
/// The notes end where the folded "Full changelog" starts, and link to the release's page for it.
/// Notes without highlights are the full list alone, which stops after [`MAX_CHANGES`] entries.
#[must_use]
pub fn notes(version: &str, body: &str) -> ReleaseNotes {
    let page = format!("https://github.com/PolarisPyra/Patchwork/releases/tag/{version}");
    if let Some((summary, _)) = body.split_once("<details>") {
        return ReleaseNotes {
            text: summary.trim().to_string(),
            more: Some(page),
        };
    }
    let mut changes = 0;
    let mut text = String::new();
    for line in body.lines() {
        let line = line.trim_end();
        if line.starts_with("- ") || line.starts_with("* ") {
            changes += 1;
        }
        // Past the limit, the headings go with their entries.
        if changes > MAX_CHANGES || (changes == MAX_CHANGES && line.starts_with('#')) {
            continue;
        }
        if line.is_empty() && (text.is_empty() || text.ends_with("\n\n")) {
            continue;
        }
        text.push_str(line);
        text.push('\n');
    }
    ReleaseNotes {
        text: text.trim_end().to_string(),
        more: (changes > MAX_CHANGES).then_some(page),
    }
}

/// The release signing key's public half. The Release workflow reads it from here to check each
/// signature before it publishes.
const SIGNING_KEY: &str = "RWRXprrQ+eDX1VTXegp1CNjQ85EUGvB2gw6QQR/8pzPzVHjoIsayrxzc";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The latest release, in the shape of GitHub's release API. The Release workflow publishes it.
#[derive(Debug, Deserialize)]
pub(super) struct Release {
    tag_name: String,
    /// The channel whose manifest this is; absent from Stable's.
    #[serde(default)]
    channel: UpdateChannel,
    /// The release's section of CHANGELOG.md.
    #[serde(default)]
    pub(super) body: Option<String>,
    /// Tags pulled after they went out broken. A copy running one of them goes back to this
    /// release, even though it is older.
    #[serde(default)]
    withdrawn: Vec<String>,
    assets: Vec<Asset>,
    /// The SSH host helpers, apart from `assets` so no app takes one for its own update.
    #[serde(default)]
    helpers: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    /// Absent from releases that only named their files.
    browser_download_url: Option<String>,
    /// `sha256:<hex>`.
    digest: Option<String>,
    /// The file's minisign signature, as the text of its `.minisig` file.
    signature: Option<String>,
}

/// One file of a release and what it must match.
pub(super) struct Download<'a> {
    url: &'a str,
    sha256: &'a str,
    signature: Signature,
}

/// latest.json is a few kilobytes of notes and three files' details.
const MAX_MANIFEST: u64 = 1 << 20;

/// No release file is near this size, so a download that passes it is not one.
const MAX_DOWNLOAD: u64 = 2 << 30;

fn is_own_asset(name: &str) -> bool {
    let kind = super::install::asset_kind();
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(kind))
}

/// `26.11.32`, `26.12.0-pre.2` or `26.12.0-nightly.20261218.560`, ordered the way semver orders
/// versions: a prerelease comes before the release it leads to, and a nightly before a preview.
fn parse(version: &str) -> Option<Version> {
    Version::parse(version.trim_start_matches('v')).ok()
}

/// The channel `version` was built for; Stable when it is not a version.
pub(super) fn channel_of(version: &str) -> UpdateChannel {
    parse(version).map_or(UpdateChannel::Stable, |version| {
        UpdateChannel::of_version(&version)
    })
}

impl Release {
    pub(super) fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    /// Whether a copy running `current` should move to this release: it is newer, `current` was
    /// built for a less steady channel than this manifest's, or `current` was withdrawn.
    ///
    /// A nightly can be ahead of the latest Preview or Stable release, so a copy switched to one of
    /// those channels takes its latest release even though its version is lower.
    pub(super) fn replaces(&self, current: &str) -> bool {
        let (latest, running) = (parse(self.version()), parse(current));
        let newer =
            matches!((&latest, &running), (Some(latest), Some(running)) if latest > running);
        let to_steadier = latest.is_some()
            && running.is_some_and(|running| UpdateChannel::of_version(&running) > self.channel);
        newer
            || to_steadier
            || self
                .withdrawn
                .iter()
                .any(|tag| tag.trim_start_matches('v') == current)
    }

    /// This system's file, with the checksum and signature the release publishes for it.
    pub(super) fn download(&self) -> Result<Download<'_>, Error> {
        let asset = self
            .assets
            .iter()
            .find(|asset| is_own_asset(&asset.name))
            .ok_or("The release has no download for this system.")?;
        let url = asset
            .browser_download_url
            .as_deref()
            .ok_or("The release does not say where its download is.")?;
        let sha256 = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .ok_or("The release does not publish this download's checksum.")?;
        let signature = asset
            .signature
            .as_deref()
            .ok_or("The release does not publish this download's signature.")?;
        let signature = Signature::decode(signature)
            .map_err(|e| format!("The release has an unreadable signature: {e}"))?;
        Ok(Download {
            url,
            sha256,
            signature,
        })
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(format!("Patchwork/{}", crate::platform::VERSION))
        .build()
        .into()
}

/// The latest release's tag, from a file the website serves and each release refreshes. Blocks.
pub(super) fn latest_tag() -> Option<String> {
    let body = agent(PROBE_TIMEOUT)
        .get(LATEST_TAG)
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(MAX_TAG)
        .read_to_string()
        .ok()?;
    let tag = body.trim();
    (!tag.is_empty() && tag.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .then(|| tag.to_string())
}

/// Asks GitHub for the latest release, and checks it is signed with the release key. Blocks.
///
/// The signature covers the whole of latest.json: its version, the versions it withdraws, and
/// each file's checksum. Without it, whoever could change that file could name an older signed
/// build as the newest, or withdraw the running one.
pub(super) fn latest(channel: UpdateChannel) -> Result<Release, Error> {
    let agent = agent(CHECK_TIMEOUT);
    let fetch = |url: &str| {
        agent
            .get(url)
            .call()
            .map_err(|e| crate::platform::unreachable("the update server", &e))?
            .body_mut()
            .with_config()
            .limit(MAX_MANIFEST)
            .read_to_vec()
            .map_err(|e| format!("The update server sent an unreadable release: {e}"))
    };
    let url = match channel {
        UpdateChannel::Stable => LATEST_RELEASE,
        UpdateChannel::Preview => {
            "https://github.com/PolarisPyra/Patchwork/releases/download/preview/latest.json"
        }
        UpdateChannel::Nightly => {
            "https://github.com/PolarisPyra/Patchwork/releases/download/nightly/latest.json"
        }
    };
    let manifest = fetch(url)?;
    let signature = fetch(&format!("{url}.minisig"))
        .map_err(|e| format!("Could not read the signature of the release's description: {e}"))?;
    let release = read_signed(&manifest, &String::from_utf8_lossy(&signature), SIGNING_KEY)?;
    if release.channel != channel {
        return Err("Unexpected update channel.".into());
    }
    Ok(release)
}

/// The release `manifest` describes, once `signature` is found to be `key`'s over it.
fn read_signed(manifest: &[u8], signature: &str, key: &str) -> Result<Release, Error> {
    let key = PublicKey::from_base64(key).map_err(|e| e.to_string())?;
    let signature = Signature::decode(signature)
        .map_err(|e| format!("The release's description has an unreadable signature: {e}"))?;
    key.verify(manifest, &signature, false).map_err(
        |_mismatch| "The release's description is not signed with Patchwork's release key.",
    )?;
    serde_json::from_slice(manifest)
        .map_err(|e| format!("The update server sent an unreadable release: {e}").into())
}

impl Download<'_> {
    /// Downloads the file into `folder` and checks its SHA-256 and signature, calling `progress`
    /// with the bytes so far and the total at each whole percent. A file that fails a check is
    /// removed. Blocks.
    pub(super) fn fetch(
        &self,
        folder: &Path,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<PathBuf, Error> {
        std::fs::create_dir_all(folder).map_err(|e| format!("Could not save the download: {e}"))?;
        // The name is the release's to choose, so one that is not a plain file name is not used.
        let name = self
            .url
            .rsplit('/')
            .next()
            .filter(|name| {
                !name.contains(['\\', ':', '?', '#']) && !name.trim_matches('.').is_empty()
            })
            .unwrap_or("patchwork-update");
        let path = folder.join(name);
        let result = self.fetch_into(&path, progress);
        if result.is_err() {
            let _ = std::fs::remove_file(&path);
        }
        result.map(|()| path)
    }

    fn fetch_into(&self, path: &Path, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), Error> {
        let key = PublicKey::from_base64(SIGNING_KEY).map_err(|e| e.to_string())?;
        let mut verifier = key
            .verify_stream(&self.signature)
            .map_err(|e| format!("The release has an unusable signature: {e}"))?;
        progress(0, None);
        let mut response = agent(DOWNLOAD_TIMEOUT)
            .get(self.url)
            .call()
            .map_err(|e| format!("The download did not start: {e}"))?;
        let total = response.body().content_length();
        let mut file =
            std::fs::File::create(path).map_err(|e| format!("Could not save the download: {e}"))?;
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .reader();
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let (mut downloaded, mut shown) = (0u64, 0u64);
        // Each whole percent, or each MiB when the size is unknown.
        let step = total.map_or(1 << 20, |t| (t / 100).max(1));
        loop {
            let read = reader
                .read(&mut buf)
                .map_err(|e| format!("The download stopped: {e}"))?;
            if read == 0 {
                break;
            }
            let chunk = &buf[..read];
            hasher.update(chunk);
            verifier.update(chunk);
            file.write_all(chunk)
                .map_err(|e| format!("Could not save the download: {e}"))?;
            downloaded += read as u64;
            if downloaded / step != shown / step {
                shown = downloaded;
                progress(downloaded, total);
            }
        }
        file.sync_all()
            .map_err(|e| format!("Could not save the download: {e}"))?;
        let got = format!("{:x}", hasher.finalize());
        if !got.eq_ignore_ascii_case(self.sha256) {
            return Err("The download does not match its checksum.".into());
        }
        verifier
            .finalize()
            .map_err(|_mismatch| "The download is not signed with Patchwork's release key.".into())
    }
}

/// The most bytes a helper download may have.
const MAX_HELPER: u64 = 64 << 20;

/// The helper `name` from this version's release, checked against the checksum and signature
/// that release's signed latest.json gives for it. Blocks.
///
/// A copy of Patchwork ships only the helpers for the systems it builds on; the others, such as
/// the macOS ones on Linux, come from the release the first time a host needs one. latest.json
/// holds every file's signature, so the release publishes no `.minisig` beside each file.
///
/// Stable releases and previews each have a release of their own. Nightlies share the `nightly`
/// release, whose files are replaced every night, so each nightly's helpers and latest.json are
/// kept in that month's `nightly-helpers-YYYYMM` release, their names prefixed by the version.
///
/// # Errors
///
/// Returns an error when the release has no such file, it cannot be downloaded, its checksum or
/// signature does not match, or it holds another version's helpers.
pub fn helper(name: &str) -> Result<Vec<u8>, Error> {
    let version = crate::platform::VERSION.trim_start_matches('v');
    let (release, prefix) = helper_files(version);
    let release = format!("https://github.com/PolarisPyra/Patchwork/releases/download/{release}");
    let agent = agent(DOWNLOAD_TIMEOUT);
    let fetch = |url: &str, limit: u64| {
        agent
            .get(url)
            .call()
            .map_err(|e| format!("Could not download {name}: {e}"))?
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| format!("Could not download {name}: {e}"))
    };
    let manifest = fetch(&format!("{release}/{prefix}latest.json"), MAX_MANIFEST)?;
    let signed = fetch(
        &format!("{release}/{prefix}latest.json.minisig"),
        MAX_MANIFEST,
    )?;
    let described = read_signed(&manifest, &String::from_utf8_lossy(&signed), SIGNING_KEY)?;
    if described.version() != version {
        return Err(format!(
            "The release holds {name} for {}, not {version}. Update Patchwork to get it.",
            described.version()
        )
        .into());
    }
    let asset = described
        .helpers
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| format!("The release has no {name}"))?;
    let signature = asset
        .signature
        .as_deref()
        .ok_or_else(|| format!("The release does not publish {name}'s signature"))?;
    let signature = Signature::decode(signature)
        .map_err(|e| format!("{name} has an unreadable signature: {e}"))?;
    let bytes = fetch(&format!("{release}/{prefix}{name}"), MAX_HELPER)?;
    if let Some(sha256) = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        && !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(sha256)
    {
        return Err(format!("{name} does not match its checksum").into());
    }
    let key = PublicKey::from_base64(SIGNING_KEY).map_err(|e| e.to_string())?;
    key.verify(&bytes, &signature, false)
        .map_err(|_mismatch| format!("{name} is not signed with Patchwork's release key"))?;
    Ok(bytes)
}

/// The release that holds `version`'s helpers and latest.json, and the prefix of their names there.
///
/// A Stable release or a preview holds its own, unprefixed. A nightly
/// `YY.M.N-nightly.YYYYMMDD.RUN` keeps them in `nightly-helpers-YYYYMM`, each name prefixed by
/// `{version}-`.
fn helper_files(version: &str) -> (String, String) {
    let month = parse(version)
        .filter(|parsed| UpdateChannel::of_version(parsed) == UpdateChannel::Nightly)
        .and_then(|parsed| {
            let date = parsed.pre.as_str().split('.').nth(1)?.get(..6)?.to_string();
            date.bytes().all(|b| b.is_ascii_digit()).then_some(date)
        });
    match month {
        Some(month) => (format!("nightly-helpers-{month}"), format!("{version}-")),
        None => (version.to_string(), String::new()),
    }
}

#[test]
fn helpers_come_from_the_release_of_their_version() {
    let files = |version| helper_files(version);
    assert_eq!(files("26.12.66"), ("26.12.66".into(), String::new()));
    assert_eq!(
        files("26.12.67-pre.2"),
        ("26.12.67-pre.2".into(), String::new())
    );
    assert_eq!(
        files("26.12.67-nightly.20261218.560"),
        (
            "nightly-helpers-202612".into(),
            "26.12.67-nightly.20261218.560-".into()
        )
    );
}

#[test]
fn prereleases_order_below_their_release_and_a_steadier_channel_replaces_them() {
    let release = |json: &str| serde_json::from_str::<Release>(json).unwrap();
    let stable = release(r#"{"tag_name":"26.12.66","assets":[]}"#);
    let nightly =
        release(r#"{"tag_name":"26.12.67-nightly.20261218.560","channel":"nightly","assets":[]}"#);
    assert!(nightly.replaces("26.12.66"));
    assert!(nightly.replaces("26.12.67-nightly.20261217.555"));
    assert!(nightly.replaces("26.12.67-nightly.20261218.559"));
    assert!(!nightly.replaces("26.12.67-nightly.20261218.560"));
    assert!(!nightly.replaces("26.12.67"));
    assert!(stable.replaces("26.12.67-nightly.20261218.560"));
    assert!(stable.replaces("26.12.65"));
    assert!(!stable.replaces("26.12.66"));
    assert!(!stable.replaces("26.12.67"));
    let preview = release(r#"{"tag_name":"26.12.67-pre.2","channel":"preview","assets":[]}"#);
    assert!(preview.replaces("26.12.67-pre.1"));
    assert!(preview.replaces("26.12.67-nightly.20261218.560"));
    assert!(preview.replaces("26.12.68-nightly.20261225.570"));
    assert!(preview.replaces("26.12.66"));
    assert!(!preview.replaces("26.12.67-pre.2"));
    assert!(!preview.replaces("26.12.67-pre.10"));
    assert!(!preview.replaces("26.12.67"));
    assert!(stable.replaces("26.12.67-pre.2"));
    assert!(!nightly.replaces("26.12.67-pre.1"));
    let promoted = release(r#"{"tag_name":"26.12.67","channel":"preview","assets":[]}"#);
    assert!(promoted.replaces("26.12.67-pre.2"));
    assert!(!promoted.replaces("26.12.68-pre.1"));
    assert_eq!(channel_of("26.12.67-pre.2"), UpdateChannel::Preview);
    assert_eq!(
        channel_of("26.12.67-nightly.20261218.560"),
        UpdateChannel::Nightly
    );
    assert_eq!(channel_of("26.12.66"), UpdateChannel::Stable);
}
