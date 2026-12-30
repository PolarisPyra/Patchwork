//! The update channels a copy can follow, from steadiest to newest.

// Rust guideline compliant 2026-10-09

use std::fmt;

use semver::Version;

/// Where a copy takes its updates from.
///
/// The variants are ordered from steadiest to newest, so `Stable < Preview < Nightly`. Each
/// channel only serves builds published for that channel, and switching channels moves to the
/// chosen channel's latest build even when its version is lower than the running one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    /// Weekly releases, such as `26.12.67`.
    #[default]
    Stable,
    /// Release candidates for Stable, cut weekly from Nightly onto a frozen branch that only takes
    /// backported fixes, such as `26.12.67-pre.2`.
    Preview,
    /// A daily build of `main`, such as `26.12.68-nightly.20261218.560`. Nightlies carry
    /// the version after the newest preview's, so they stay ahead of Preview.
    Nightly,
}

impl UpdateChannel {
    /// Every channel, steadiest first, in the order the settings list shows them.
    pub const ALL: [Self; 3] = [Self::Stable, Self::Preview, Self::Nightly];

    /// The name saved in the `update-channel` file, the launcher's argument and latest.json's
    /// `channel` field.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
            Self::Nightly => "nightly",
        }
    }

    /// The name shown in Settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Preview => "Preview",
            Self::Nightly => "Nightly",
        }
    }

    /// Where the channel's latest.json downloads from: the latest release's for Stable, and the
    /// release named after the channel for the others.
    #[must_use]
    pub const fn manifest_url(self) -> &'static str {
        match self {
            Self::Stable => {
                "https://github.com/PolarisPyra/Patchwork/releases/latest/download/latest.json"
            }
            Self::Preview => {
                "https://github.com/PolarisPyra/Patchwork/releases/download/preview/latest.json"
            }
            Self::Nightly => {
                "https://github.com/PolarisPyra/Patchwork/releases/download/nightly/latest.json"
            }
        }
    }

    /// The channel a saved name stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.as_str() == name.trim())
    }

    /// The channel a version written out, such as `26.12.67-pre.2`, was built for, or Stable when
    /// it is not a version.
    #[must_use]
    pub fn of_version_name(version: &str) -> Self {
        Version::parse(version.trim_start_matches('v'))
            .map_or(Self::Stable, |version| Self::of_version(&version))
    }

    /// The channel a version was built for: `-nightly.*` is Nightly, `-pre.*` is Preview, and a
    /// version without a prerelease is Stable. Any other prerelease counts as Nightly, the least
    /// steady, so a move to Preview or Stable replaces it.
    #[must_use]
    pub fn of_version(version: &Version) -> Self {
        match version.pre.as_str().split('.').next() {
            Some("") => Self::Stable,
            Some("pre") => Self::Preview,
            _ => Self::Nightly,
        }
    }

    /// Whether `version` was published specifically for this channel: bare `YY.M.N` for Stable,
    /// `-pre.*` for Preview, and `-nightly.*` for Nightly.
    #[must_use]
    pub fn matches_version(self, version: &Version) -> bool {
        matches!(
            (self, version.pre.as_str().split('.').next()),
            (Self::Stable, Some(""))
                | (Self::Preview, Some("pre"))
                | (Self::Nightly, Some("nightly"))
        )
    }
}

impl fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
