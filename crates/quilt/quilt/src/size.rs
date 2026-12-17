//! The sizes a control comes in.

use gpui::Pixels;

/// How large a control draws: one of the steps, or an exact size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Size {
    Size(Pixels),
    XSmall,
    Small,
    #[default]
    Medium,
    Large,
}

impl From<Pixels> for Size {
    fn from(size: Pixels) -> Self {
        Self::Size(size)
    }
}

/// A control that comes in [`Size`]s.
pub trait Sizable: Sized {
    /// Draws the control at `size`.
    #[must_use]
    fn with_size(self, size: impl Into<Size>) -> Self;

    #[must_use]
    fn xsmall(self) -> Self {
        self.with_size(Size::XSmall)
    }

    #[must_use]
    fn small(self) -> Self {
        self.with_size(Size::Small)
    }

    #[must_use]
    fn medium(self) -> Self {
        self.with_size(Size::Medium)
    }

    #[must_use]
    fn large(self) -> Self {
        self.with_size(Size::Large)
    }
}
