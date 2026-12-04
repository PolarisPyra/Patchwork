//! Monotonic capability versions and feature bitmasks for compatibility and feature gating
//! between Patchwork peers.
//!
//! Inspired by Tailscale's `CapabilityVersion`: one monotonic integer advances whenever a wire
//! contract evolves, while a separate minimum floor only advances when compatibility with older
//! builds is intentionally dropped. Alongside the version range, a `u64` [`Features`] bitmask
//! advertises individual optional capabilities so either peer can gate specific buttons or flows
//! cleanly without breaking the whole session.

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

/// A monotonic wire capability version.
///
/// Every meaningful wire addition (a new method, field, push, or message part) gets a named
/// constant here and bumps [`Self::CURRENT`]. [`Self::MIN_SUPPORTED`] only rises when an older
/// contract is actually removed or changed incompatibly.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct CapabilityVersion(pub u32);

impl CapabilityVersion {
    /// A peer built before capability versions existed (desktop `<= 26.12.6`).
    pub const LEGACY: Self = Self(0);

    /// The first capability-versioned contract: chats, messages, approvals, file uploads, queued
    /// turns (`queue`, `turn.steer`, `turn.unqueue`), and paired device management
    /// (`auth.devices*`).
    pub const BASELINE: Self = Self(1);

    /// The newest capability version this build speaks.
    pub const CURRENT: Self = Self::BASELINE;

    /// The oldest capability version this build still accepts from a peer.
    pub const MIN_SUPPORTED: Self = Self::BASELINE;

    /// The numeric value sent on the wire.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

const _: () = assert!(
    CapabilityVersion::CURRENT.0 >= CapabilityVersion::MIN_SUPPORTED.0,
    "CapabilityVersion::MIN_SUPPORTED cannot exceed CapabilityVersion::CURRENT"
);

impl fmt::Display for CapabilityVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Bitmask of optional wire features a Patchwork build supports.
///
/// Unknown high bits from newer builds are preserved losslessly as raw `u64` bits so older builds
/// can round-trip and persist them without losing information.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Features(pub u64);

impl Features {
    /// No advertised feature bits (e.g. a legacy build before feature bitmasks existed).
    pub const EMPTY: Self = Self(0);

    /// Browsing projects and managing chats (create, rename, pin, archive, delete).
    pub const CHATS: Self = Self(1 << 0);
    /// Live turn streaming with structured message parts (thinking, tools, plans).
    pub const STREAMING: Self = Self(1 << 1);
    /// Interactive tool approval prompts (`approvals.answer`).
    pub const APPROVALS: Self = Self(1 << 2);
    /// Uploading file and image attachments with turns.
    pub const ATTACHMENTS: Self = Self(1 << 3);
    /// Queuing follow-up turns (`queue`, `turn.steer`, `turn.unqueue`).
    pub const TURN_QUEUE: Self = Self(1 << 4);
    /// Paired device listing, self-description, and revocation (`auth.devices*`).
    pub const DEVICES: Self = Self(1 << 5);
    /// Voice dictation turns from mobile clients.
    pub const VOICE: Self = Self(1 << 6);
    /// Subscription usage limits per connected agent (`usage.list`).
    pub const USAGE: Self = Self(1 << 7);
    /// Streaming text sent as what was added (`message.appended`), not the whole message again.
    pub const DELTAS: Self = Self(1 << 8);
    /// Updating Patchwork on the computer from a paired device (`update.status`, `update.install`).
    pub const UPDATES: Self = Self(1 << 9);

    /// Every named feature known to this build, in bit order, for diagnostics and settings UI.
    pub const ALL_NAMED: &'static [(Self, &'static str)] = &[
        (Self::CHATS, "Projects & chats"),
        (Self::STREAMING, "Live streaming"),
        (Self::APPROVALS, "Tool approvals"),
        (Self::ATTACHMENTS, "File attachments"),
        (Self::TURN_QUEUE, "Queued turns & steering"),
        (Self::DEVICES, "Device management"),
        (Self::VOICE, "Voice dictation"),
        (Self::USAGE, "Usage limits"),
        (Self::DELTAS, "Incremental streaming"),
        (Self::UPDATES, "Desktop updates"),
    ];

    /// Features present in the initial `BASELINE` capability version before explicit feature
    /// bitmasks were added.
    pub const BASELINE: Self = Self(
        Self::CHATS.0
            | Self::STREAMING.0
            | Self::APPROVALS.0
            | Self::ATTACHMENTS.0
            | Self::TURN_QUEUE.0
            | Self::DEVICES.0
            | Self::VOICE.0,
    );

    /// Every feature this build supports.
    pub const ALL_CURRENT: Self =
        Self(Self::BASELINE.0 | Self::USAGE.0 | Self::DELTAS.0 | Self::UPDATES.0);

    /// Creates a bitmask from raw `u64` bits, preserving unknown future bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// The raw `u64` bitmask value.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Whether no feature bits are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether `self` includes every bit in `required`.
    #[must_use]
    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    /// Every feature set in either `self` or `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Every feature supported by both `self` and `other`.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Number of feature bits enabled in `self`.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Human-readable names of the known features enabled in `self`.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        Self::ALL_NAMED
            .iter()
            .filter_map(|&(flag, label)| self.contains(flag).then_some(label))
            .collect()
    }

    /// Parses a decimal or `0x`-prefixed hexadecimal feature bitmask from an HTTP header or query
    /// parameter.
    #[must_use]
    pub fn parse_wire(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let bits = if let Some(hex) = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
        {
            u64::from_str_radix(hex, 16).ok()?
        } else {
            trimmed.parse::<u64>().ok()?
        };
        Some(Self(bits))
    }
}

impl BitOr for Features {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for Features {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for Features {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for Features {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl fmt::Display for Features {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}

/// The capability version range and feature bitmask a build speaks and accepts.
///
/// Missing on the wire from builds before capability versions existed, which deserialize as
/// [`Capabilities::LEGACY`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    /// The newest capability version this build speaks.
    pub current: CapabilityVersion,
    /// The oldest capability version this build still accepts from a peer.
    pub min: CapabilityVersion,
    /// Bitmask of optional wire features this build supports.
    pub features: Features,
}

impl Capabilities {
    /// What a peer built before capability versions existed advertises: `0..=0`, no feature bits.
    pub const LEGACY: Self = Self {
        current: CapabilityVersion::LEGACY,
        min: CapabilityVersion::LEGACY,
        features: Features::EMPTY,
    };

    /// The capabilities of this build.
    #[must_use]
    pub const fn current() -> Self {
        Self {
            current: CapabilityVersion::CURRENT,
            min: CapabilityVersion::MIN_SUPPORTED,
            features: Features::ALL_CURRENT,
        }
    }

    /// Whether a peer advertising `self` speaks at least `capability`.
    #[must_use]
    pub const fn supports(self, capability: CapabilityVersion) -> bool {
        self.current.0 >= capability.0
    }

    /// Whether a peer advertising `self` supports every bit in `feature`.
    ///
    /// A `BASELINE` peer that omitted the `features` field (e.g. an early v1 build before feature
    /// bitmasks were added) has `features == Features::EMPTY` while `current >= BASELINE`; in that
    /// case baseline features are treated as implied so those peers keep working smoothly.
    #[must_use]
    pub const fn has_feature(self, feature: Features) -> bool {
        if self.features.is_empty() && self.current.0 >= CapabilityVersion::BASELINE.0 {
            Features::BASELINE.contains(feature)
        } else {
            self.features.contains(feature)
        }
    }

    /// The effective feature bitmask advertised by `self`, filling in baseline defaults for an
    /// early v1 build that did not send an explicit bitmask.
    #[must_use]
    pub const fn effective_features(self) -> Features {
        if self.features.is_empty() && self.current.0 >= CapabilityVersion::BASELINE.0 {
            Features::BASELINE
        } else {
            self.features
        }
    }

    /// The features supported by both `self` and `peer`.
    #[must_use]
    pub const fn negotiated_features(self, peer: Self) -> Features {
        self.effective_features()
            .intersection(peer.effective_features())
    }

    /// Whether `self` came from a build before capability versions existed.
    #[must_use]
    pub const fn is_legacy(self) -> bool {
        self.current.0 == CapabilityVersion::LEGACY.0
    }

    /// Whether `self` (this build) and `peer` (the remote build) can talk.
    ///
    /// Both sides' ranges must overlap: this build must meet `peer.min`, and `peer` must meet
    /// `self.min`.
    #[must_use]
    pub const fn check(self, peer: Self) -> Compatibility {
        if self.current.0 < peer.min.0 {
            Compatibility::LocalTooOld { required: peer.min }
        } else if peer.current.0 < self.min.0 {
            Compatibility::PeerTooOld { required: self.min }
        } else {
            Compatibility::Compatible
        }
    }
}

/// Whether this build and its peer speak a common capability version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    /// Both sides' supported ranges overlap.
    Compatible,
    /// The peer requires a newer capability version than this build speaks.
    LocalTooOld { required: CapabilityVersion },
    /// This build requires a newer capability version than the peer speaks.
    PeerTooOld { required: CapabilityVersion },
}

impl Compatibility {
    /// Whether the two builds can talk.
    #[must_use]
    pub const fn is_compatible(self) -> bool {
        matches!(self, Self::Compatible)
    }
}

#[cfg(test)]
mod tests {
    use super::{Capabilities, CapabilityVersion, Compatibility, Features};

    const fn caps(current: u32, min: u32, features: Features) -> Capabilities {
        Capabilities {
            current: CapabilityVersion(current),
            min: CapabilityVersion(min),
            features,
        }
    }

    #[test]
    fn overlapping_ranges_are_compatible_even_when_current_differs() {
        let all = Features::ALL_CURRENT;
        assert_eq!(
            caps(1, 1, all).check(caps(1, 1, all)),
            Compatibility::Compatible
        );
        assert_eq!(
            caps(1, 1, all).check(caps(5, 1, all)),
            Compatibility::Compatible
        );
        assert_eq!(
            caps(5, 1, all).check(caps(1, 1, all)),
            Compatibility::Compatible
        );
        assert_eq!(
            caps(3, 2, all).check(caps(4, 3, all)),
            Compatibility::Compatible
        );
        assert!(caps(3, 2, all).check(caps(4, 3, all)).is_compatible());
    }

    #[test]
    fn raising_min_past_a_peers_current_blocks_the_older_side() {
        let all = Features::ALL_CURRENT;
        assert_eq!(
            caps(1, 1, all).check(caps(3, 2, all)),
            Compatibility::LocalTooOld {
                required: CapabilityVersion(2),
            }
        );
        assert_eq!(
            caps(3, 2, all).check(caps(1, 1, all)),
            Compatibility::PeerTooOld {
                required: CapabilityVersion(2),
            }
        );
    }

    #[test]
    fn legacy_peers_fail_against_baseline_min() {
        assert!(Capabilities::LEGACY.is_legacy());
        assert!(!Capabilities::LEGACY.has_feature(Features::CHATS));
        assert_eq!(
            Capabilities::current().check(Capabilities::LEGACY),
            Compatibility::PeerTooOld {
                required: CapabilityVersion::MIN_SUPPORTED,
            }
        );
    }

    #[test]
    fn supports_checks_monotonic_capability_threshold() {
        let server = caps(3, 1, Features::ALL_CURRENT);
        assert!(server.supports(CapabilityVersion(1)));
        assert!(server.supports(CapabilityVersion(3)));
        assert!(!server.supports(CapabilityVersion(4)));
    }

    #[test]
    fn feature_bitmask_checks_negotiation_and_unknown_bits() {
        let phone = caps(
            1,
            1,
            Features::CHATS | Features::STREAMING | Features::VOICE,
        );
        let desktop = caps(
            1,
            1,
            Features::CHATS | Features::STREAMING | Features::APPROVALS,
        );
        assert!(phone.has_feature(Features::VOICE));
        assert!(!desktop.has_feature(Features::VOICE));
        assert_eq!(
            phone.negotiated_features(desktop),
            Features::CHATS | Features::STREAMING
        );

        let future = Features::from_bits(Features::ALL_CURRENT.bits() | (1 << 60));
        assert!(future.contains(Features::CHATS));
        assert_eq!(future.bits() & (1 << 60), 1 << 60);
        assert_eq!(Features::parse_wire("0x7f"), Some(Features::BASELINE));
        assert_eq!(Features::parse_wire("0x3ff"), Some(Features::ALL_CURRENT));
        assert_eq!(
            Features::parse_wire(&Features::ALL_CURRENT.bits().to_string()),
            Some(Features::ALL_CURRENT)
        );
    }

    #[test]
    fn early_v1_peer_without_explicit_features_implies_baseline_features() {
        let early_v1 = caps(1, 1, Features::EMPTY);
        assert!(early_v1.has_feature(Features::CHATS));
        assert!(early_v1.has_feature(Features::TURN_QUEUE));
        assert!(!early_v1.has_feature(Features::USAGE));
        assert!(!early_v1.has_feature(Features::from_bits(1 << 40)));
    }
}
