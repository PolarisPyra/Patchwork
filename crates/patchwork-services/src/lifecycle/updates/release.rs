//! The latest release as latest.json describes it, and its download, checked as it arrives.

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::UpdateChannel;
use super::status::ReleaseNotes;
use crate::platform::Error;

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
    let tag = if channel_of(version) == UpdateChannel::Nightly {
        "nightly"
    } else {
        version
    };
    let page = format!("https://github.com/PolarisPyra/Patchwork/releases/tag/{tag}");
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
const MANIFEST_ATTEMPTS: u32 = 4;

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
    let path = Path::new(name);
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(kind))
    {
        return false;
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match std::env::consts::ARCH {
        "x86_64" => stem.ends_with("_amd64") || stem.ends_with("_x86_64") || stem.ends_with("_x64"),
        "aarch64" => stem.ends_with("_aarch64") || stem.ends_with("_arm64"),
        _ => false,
    }
}

/// `26.11.32`, `26.12.0-pre.2` or `26.12.0-nightly.20261218.560`, ordered the way semver orders
/// versions: a prerelease comes before the release it leads to, and a nightly before a preview of
/// the same version, which is why a nightly built after a preview carries the next version.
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

    /// Whether a copy running `current` should move to this release: it is newer on the same
    /// channel, `current` was built for a different channel than this manifest's, or `current`
    /// was withdrawn.
    ///
    /// Switching channels moves to the chosen channel's latest build even when its version is
    /// lower than the running one.
    pub(super) fn replaces(&self, current: &str) -> bool {
        let (latest, running) = (parse(self.version()), parse(current));
        let newer =
            matches!((&latest, &running), (Some(latest), Some(running)) if latest > running);
        let switched_channel = latest.is_some()
            && running.is_some_and(|running| UpdateChannel::of_version(&running) != self.channel);
        newer
            || switched_channel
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

fn probe_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| agent(PROBE_TIMEOUT))
}

/// The latest release's tag, from a file the website serves and each release refreshes. Blocks.
pub(super) fn latest_tag() -> Option<String> {
    let body = probe_agent()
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

enum ManifestFetchError {
    Retryable(Error),
    Fatal(Error),
}

impl ManifestFetchError {
    fn into_error(self) -> Error {
        match self {
            Self::Retryable(err) | Self::Fatal(err) => err,
        }
    }

    fn map_err(self, f: impl FnOnce(Error) -> Error) -> Self {
        match self {
            Self::Retryable(err) => Self::Retryable(f(err)),
            Self::Fatal(err) => Self::Fatal(f(err)),
        }
    }
}

fn is_manifest_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::StatusCode(code) => *code == 404 || *code == 429 || (500..=599).contains(code),
        _ => true,
    }
}

fn fetch_manifest_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, ManifestFetchError> {
    let mut response = agent.get(url).call().map_err(|e| {
        let message = Error::from(crate::platform::unreachable("the update server", &e));
        if is_manifest_retryable(&e) {
            ManifestFetchError::Retryable(message)
        } else {
            ManifestFetchError::Fatal(message)
        }
    })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST)
        .read_to_vec()
        .map_err(|e| {
            let message = Error::from(format!("The update server sent an unreadable release: {e}"));
            if is_manifest_retryable(&e) {
                ManifestFetchError::Retryable(message)
            } else {
                ManifestFetchError::Fatal(message)
            }
        })
}

/// Asks GitHub for the latest release, and checks it is signed with the release key. Blocks.
///
/// The signature covers the whole of latest.json: its version, the versions it withdraws, and
/// each file's checksum. Without it, whoever could change that file could name an older signed
/// build as the newest, or withdraw the running one.
pub(super) fn latest(channel: UpdateChannel) -> Result<Release, Error> {
    let agent = agent(CHECK_TIMEOUT);
    let url = channel.manifest_url();
    let signature_url = format!("{url}.minisig");
    let mut attempt = 0;
    let release = loop {
        attempt += 1;
        let result = fetch_manifest_bytes(&agent, url).and_then(|manifest| {
            let signature = fetch_manifest_bytes(&agent, &signature_url).map_err(|e| {
                e.map_err(|err| {
                    format!("Could not read the signature of the release's description: {err}")
                        .into()
                })
            })?;
            read_signed_checked(&manifest, &String::from_utf8_lossy(&signature), SIGNING_KEY)
        });
        match result {
            Ok(release) => break release,
            Err(ManifestFetchError::Retryable(_)) if attempt < MANIFEST_ATTEMPTS => {
                std::thread::sleep(Duration::from_secs(u64::from(attempt)));
            }
            Err(err) => return Err(err.into_error()),
        }
    };
    if release.channel != channel
        || !parse(release.version()).is_some_and(|version| channel.matches_version(&version))
    {
        return Err("Unexpected update channel.".into());
    }
    Ok(release)
}

/// The release `manifest` describes, once `signature` is found to be `key`'s over it.
fn read_signed_checked(
    manifest: &[u8],
    signature: &str,
    key: &str,
) -> Result<Release, ManifestFetchError> {
    let key =
        PublicKey::from_base64(key).map_err(|e| ManifestFetchError::Fatal(e.to_string().into()))?;
    let signature = Signature::decode(signature).map_err(|e| {
        ManifestFetchError::Fatal(
            format!("The release's description has an unreadable signature: {e}").into(),
        )
    })?;
    key.verify(manifest, &signature, false)
        .map_err(|_mismatch| {
            ManifestFetchError::Retryable(
                "The release's description is not signed with Patchwork's release key.".into(),
            )
        })?;
    serde_json::from_slice(manifest).map_err(|e| {
        ManifestFetchError::Fatal(
            format!("The update server sent an unreadable release: {e}").into(),
        )
    })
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
const HELPER_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HELPER_BODY_TIMEOUT: Duration = Duration::from_secs(60);
const HELPER_ATTEMPTS: u32 = 3;

fn helper_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(HELPER_CONNECT_TIMEOUT))
        .timeout_recv_body(Some(HELPER_BODY_TIMEOUT))
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .user_agent(format!("Patchwork/{}", crate::platform::VERSION))
        .build()
        .into()
}

fn fetch_helper_bytes(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, ureq::Error> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let result = agent
            .get(url)
            .call()
            .and_then(|mut response| response.body_mut().with_config().limit(limit).read_to_vec());
        match result {
            Ok(bytes) => return Ok(bytes),
            Err(err) if attempt < HELPER_ATTEMPTS && is_retryable(&err) => {
                std::thread::sleep(Duration::from_secs(u64::from(attempt)));
            }
            Err(err) => return Err(err),
        }
    }
}

fn is_retryable(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::StatusCode(code) => *code == 429 || (500..=599).contains(code),
        _ => true,
    }
}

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
    let (release_tag, prefix) = helper_files(version);
    let exact_base =
        format!("https://github.com/PolarisPyra/Patchwork/releases/download/{release_tag}");
    let agent = helper_agent();
    let (base, prefix, strict_version, manifest) = match fetch_helper_bytes(
        &agent,
        &format!("{exact_base}/{prefix}latest.json"),
        MAX_MANIFEST,
    ) {
        Ok(manifest) => (exact_base, prefix, true, manifest),
        // Dev builds may carry an unreleased version in Cargo.toml; fall back to the latest
        // signed release so remote SSH connections still work out of the box.
        Err(ureq::Error::StatusCode(404)) if cfg!(debug_assertions) => {
            let latest_base =
                "https://github.com/PolarisPyra/Patchwork/releases/latest/download".to_string();
            let manifest =
                fetch_helper_bytes(&agent, &format!("{latest_base}/latest.json"), MAX_MANIFEST)
                    .map_err(|e| format!("Could not download {name}: {e}"))?;
            (latest_base, String::new(), false, manifest)
        }
        Err(e) => return Err(format!("Could not download {name}: {e}").into()),
    };
    let manifest_url = format!("{base}/{prefix}latest.json");
    let signature_url = format!("{base}/{prefix}latest.json.minisig");
    let mut attempt = 0;
    let mut pending_manifest = Some(manifest);
    let described = loop {
        attempt += 1;
        let manifest_result = match pending_manifest.take() {
            Some(bytes) => Ok(bytes),
            None => fetch_helper_bytes(&agent, &manifest_url, MAX_MANIFEST).map_err(|e| {
                let message = Error::from(format!("Could not download {name}: {e}"));
                if is_manifest_retryable(&e) {
                    ManifestFetchError::Retryable(message)
                } else {
                    ManifestFetchError::Fatal(message)
                }
            }),
        };
        let result = manifest_result.and_then(|manifest| {
            let signed = fetch_helper_bytes(&agent, &signature_url, MAX_MANIFEST).map_err(|e| {
                let message = Error::from(format!("Could not download {name}: {e}"));
                if is_manifest_retryable(&e) {
                    ManifestFetchError::Retryable(message)
                } else {
                    ManifestFetchError::Fatal(message)
                }
            })?;
            read_signed_checked(&manifest, &String::from_utf8_lossy(&signed), SIGNING_KEY)
        });
        match result {
            Ok(described) => break described,
            Err(ManifestFetchError::Retryable(_)) if attempt < MANIFEST_ATTEMPTS => {
                std::thread::sleep(Duration::from_secs(u64::from(attempt)));
            }
            Err(err) => return Err(err.into_error()),
        }
    };
    if strict_version && described.version() != version {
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
    let bytes = fetch_helper_bytes(&agent, &format!("{base}/{prefix}{name}"), MAX_HELPER)
        .map_err(|e| format!("Could not download {name}: {e}"))?;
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
