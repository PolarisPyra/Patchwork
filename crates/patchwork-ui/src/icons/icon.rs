//! Drawing an icon from the packed pool.
//!
//! Every [`IconName`] variant is generated at build time from `assets/icons/*.svg` and packed
//! into a compressed binary pool. Icons with a `<name>.secondary.svg` companion automatically
//! paint their duotone secondary layer underneath the primary path.

use gpui::{SharedString, prelude::*, px};
use quilt::Icon;

use crate::icons::IconName;

/// A compile-time checked icon from `assets/icons/`, drawn at `size` square.
#[must_use]
pub fn icon(name: IconName, size: f32) -> Icon {
    Icon::from(name).size(px(size)).flex_none()
}

/// Resolves an icon dynamically by kebab-case name, logging and falling back to
/// [`IconName::Warning`] if unknown. Prefer [`icon`] with [`IconName`] for all static icons.
#[must_use]
pub fn icon_by_name(name: &str, size: f32) -> Icon {
    let resolved = IconName::from_kebab(name).unwrap_or_else(|| {
        log::warn!(name; "unknown icon name {{name}}, falling back to warning icon");
        IconName::Warning
    });
    icon(resolved, size)
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        Self::new(
            SharedString::from(name.asset_path()),
            name.secondary_asset_path().map(SharedString::from),
        )
    }
}

impl From<IconName> for quilt::ButtonIcon {
    fn from(name: IconName) -> Self {
        Self::from(Icon::from(name))
    }
}
