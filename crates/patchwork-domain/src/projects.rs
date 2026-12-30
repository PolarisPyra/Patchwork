//! Shared project organization types used by desktop, core, and mobile.

use serde::{Deserialize, Serialize};

/// How projects are ordered inside the sidebar and project lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectSort {
    /// User-defined order (drag-and-drop on desktop).
    #[default]
    Manual,
    /// Most recently active project first, by latest non-archived chat activity.
    Recent,
    /// Alphabetical by project name (A to Z).
    Name,
}

impl ProjectSort {
    pub const ALL: [Self; 3] = [Self::Manual, Self::Recent, Self::Name];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual order",
            Self::Recent => "Recent activity",
            Self::Name => "Name (A to Z)",
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Recent => "recent",
            Self::Name => "name",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "manual" => Some(Self::Manual),
            "recent" => Some(Self::Recent),
            "name" => Some(Self::Name),
            _ => None,
        }
    }
}
