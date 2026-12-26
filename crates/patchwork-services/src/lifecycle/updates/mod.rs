//! Keeps Patchwork up to date from its GitHub releases, each of which carries a latest.json.
//!
//! Shortly after launch and then as often as Settings asks, it reads the latest release,
//! downloads this system's file, checks it against the release's SHA-256 digest and the release
//! signing key's signature, and installs it. The new version runs from the next start; the update
//! card and Settings offer a restart. On Windows, a copy the MSI installed updates by running the
//! release's MSI, so the installer's record stays true to the version that runs. On Linux,
//! managed standalone installs use the same launcher transaction as the CLI. Unmanaged binaries
//! only report new versions.

pub use install::confirm_startup;
mod install;
mod manager;
mod release;
mod status;

pub(crate) use install::restart_path as install_path;
pub use crate::lifecycle::restart::{RestartResult, restart_path};
pub use patchwork_domain::update_channel::UpdateChannel;
pub use manager::Updates;
pub use release::{RELEASES_URL, helper as release_helper, notes};
pub use status::{ChannelNotes, ReleaseNotes, UpdateSettings, UpdateState, UpdateStatus};
