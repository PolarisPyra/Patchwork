//! A bridge to gpui-component while the app moves over: Quilt's controls take its sizes, open
//! its dropdown menus and read as its sizable controls, so code that still imports its traits
//! keeps working.

use gpui::component::Size as KitSize;
use gpui::component::menu::DropdownMenu;

use crate::{Button, Size, Spinner};

impl From<KitSize> for Size {
    fn from(size: KitSize) -> Self {
        match size {
            KitSize::Size(px) => Self::Size(px),
            KitSize::XSmall => Self::XSmall,
            KitSize::Small => Self::Small,
            KitSize::Medium => Self::Medium,
            KitSize::Large => Self::Large,
        }
    }
}

impl gpui::component::Sizable for Button {
    fn with_size(self, size: impl Into<KitSize>) -> Self {
        crate::Sizable::with_size(self, Size::from(size.into()))
    }
}

impl gpui::component::Sizable for Spinner {
    fn with_size(self, size: impl Into<KitSize>) -> Self {
        crate::Sizable::with_size(self, Size::from(size.into()))
    }
}

impl DropdownMenu for Button {}
