//! The update channels a copy can follow, from steadiest to newest.

// Rust guideline compliant 2026-10-09

use std::fmt;

use semver::Version;

/// Where a copy takes its updates from.
///
/// The variants are ordered from steadiest to newest, so `Stable < Preview < Nightly`. A copy
/// that moves to a steadier channel takes that channel's latest build even when its version is
/// lower than the one it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    /// Weekly releases, such as `26.12.67`.
    #[default]
    Stable,
    /// Builds of `main` cut on request, such as `26.12.67-pre.2`.
    Preview,
    /// Daily builds of `main`, such as `26.12.67-nightly.20261218.560`.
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

    /// The channel a saved name stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.as_str() == name.trim())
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
}

impl fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_name_their_channel() {
        let of = |v: &str| UpdateChannel::of_version(&Version::parse(v).unwrap());
        assert_eq!(of("26.12.67"), UpdateChannel::Stable);
        assert_eq!(of("26.12.67-pre.2"), UpdateChannel::Preview);
        assert_eq!(of("26.12.67-nightly.20261218.560"), UpdateChannel::Nightly);
        assert_eq!(of("26.12.67-rc.1"), UpdateChannel::Nightly);
        assert!(UpdateChannel::Stable < UpdateChannel::Preview);
        assert!(UpdateChannel::Preview < UpdateChannel::Nightly);
        assert_eq!(
            UpdateChannel::from_name("preview\n"),
            Some(UpdateChannel::Preview)
        );
        assert_eq!(UpdateChannel::from_name("beta"), None);
    }
}
