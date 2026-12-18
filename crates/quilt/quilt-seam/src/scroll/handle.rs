//! What a scrollbar reads from and writes to the area it scrolls, and which axes it covers.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{Axis, Bounds, ListState, Pixels, Point, ScrollHandle, Size, UniformListScrollHandle};

/// A scroll position a scrollbar can read and move.
///
/// Implemented for GPUI's own handles: a scrolled `div`'s [`ScrollHandle`], a
/// [`UniformListScrollHandle`] and a [`ListState`]. Offsets are negative, as GPUI keeps them:
/// `-y` is how far the content has moved up.
pub trait ScrollbarHandle: 'static {
    /// The bounds of the viewport the scrollbar overlays.
    fn viewport_bounds(&self) -> Bounds<Pixels>;
    /// The current scroll offset.
    fn offset(&self) -> Point<Pixels>;
    /// Moves the content to `offset`.
    fn set_offset(&self, offset: Point<Pixels>);
    /// The full size of the content, padding included.
    fn content_size(&self) -> Size<Pixels>;
    /// Called when a drag of the thumb starts.
    fn start_drag(&self) {}
    /// Called when a drag of the thumb ends.
    fn end_drag(&self) {}
}

impl ScrollbarHandle for ScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        ScrollHandle::offset(self)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        ScrollHandle::set_offset(self, offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        (self.max_offset() + self.bounds().size.into()).into()
    }
}

impl ScrollbarHandle for UniformListScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().base_handle.bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.0.borrow().base_handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.borrow_mut().base_handle.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let base_handle = &self.0.borrow().base_handle;
        (base_handle.max_offset() + base_handle.bounds().size.into()).into()
    }
}

impl ScrollbarHandle for ListState {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        ListState::viewport_bounds(self)
    }

    fn offset(&self) -> Point<Pixels> {
        self.scroll_px_offset_for_scrollbar()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_offset_from_scrollbar(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        ListState::viewport_bounds(self).size + self.max_offset_for_scrollbar().into()
    }

    fn start_drag(&self) {
        self.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.scrollbar_drag_ended();
    }
}

/// How far `handle` can scroll on each axis: its content less its viewport, never negative.
#[must_use]
pub fn max_scroll(handle: &dyn ScrollbarHandle) -> Size<Pixels> {
    let content = handle.content_size();
    let viewport = handle.viewport_bounds().size;
    Size {
        width: (content.width - viewport.width).max(Pixels::ZERO),
        height: (content.height - viewport.height).max(Pixels::ZERO),
    }
}

/// Which axes a scrollbar covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarAxis {
    /// Only the vertical axis.
    #[default]
    Vertical,
    /// Only the horizontal axis.
    Horizontal,
    /// Both axes.
    Both,
}

impl From<Axis> for ScrollbarAxis {
    fn from(axis: Axis) -> Self {
        match axis {
            Axis::Vertical => Self::Vertical,
            Axis::Horizontal => Self::Horizontal,
        }
    }
}

impl ScrollbarAxis {
    /// Whether this covers the vertical axis.
    #[must_use]
    pub fn has_vertical(self) -> bool {
        self != Self::Horizontal
    }

    /// Whether this covers the horizontal axis.
    #[must_use]
    pub fn has_horizontal(self) -> bool {
        self != Self::Vertical
    }

    /// The axes this covers, vertical first.
    #[must_use]
    pub fn axes(self) -> &'static [Axis] {
        match self {
            Self::Vertical => &[Axis::Vertical],
            Self::Horizontal => &[Axis::Horizontal],
            Self::Both => &[Axis::Vertical, Axis::Horizontal],
        }
    }
}
