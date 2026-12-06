use std::fmt;

/// The platform a host runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Desktop,
    Android,
}

impl Platform {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Android => "android",
        }
    }

    /// What a host on this platform can usually do.
    #[must_use]
    pub fn default_capabilities(self) -> Capabilities {
        use Capability::{Clipboard, Haptics, Hover, Keyboard, MultiWindow, OpenUrl, SafeArea, Touch};
        match self {
            Self::Desktop => Capabilities::of(&[Clipboard, OpenUrl, Keyboard, Hover, MultiWindow]),
            Self::Android => {
                Capabilities::of(&[Clipboard, OpenUrl, Haptics, SafeArea, Touch, Keyboard])
            }
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One thing a host may be able to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    Clipboard,
    OpenUrl,
    Haptics,
    SafeArea,
    Touch,
    Keyboard,
    Hover,
    MultiWindow,
}

impl Capability {
    pub const ALL: [Self; 8] = [
        Self::Clipboard,
        Self::OpenUrl,
        Self::Haptics,
        Self::SafeArea,
        Self::Touch,
        Self::Keyboard,
        Self::Hover,
        Self::MultiWindow,
    ];

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// A set of capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities(u16);

impl Capabilities {
    #[must_use]
    pub fn none() -> Self {
        Self(0)
    }

    #[must_use]
    pub fn of(capabilities: &[Capability]) -> Self {
        capabilities
            .iter()
            .fold(Self::none(), |set, capability| set.with(*capability))
    }

    #[must_use]
    pub fn with(self, capability: Capability) -> Self {
        Self(self.0 | capability.bit())
    }

    #[must_use]
    pub fn without(self, capability: Capability) -> Self {
        Self(self.0 & !capability.bit())
    }

    #[must_use]
    pub fn contains(self, capability: Capability) -> bool {
        self.0 & capability.bit() != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Capability> {
        Capability::ALL
            .into_iter()
            .filter(move |capability| self.contains(*capability))
    }
}
