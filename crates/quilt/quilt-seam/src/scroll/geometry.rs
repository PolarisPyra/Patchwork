//! Where a scrollbar's thumb sits along its track, and which offset a point on the track means.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{Axis, Pixels, Point};

/// The thumb's place along one axis of its track.
///
/// One geometry drives painting, track clicks and drags, so the thumb stays under the pointer.
/// `length` leaves out the inset at both ends; `travel` is how far the whole thumb can move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThumbGeometry {
    /// Where the track starts, in window coordinates.
    pub origin: Pixels,
    /// How far the drawn thumb sits in from each end of its logical length.
    pub inset: Pixels,
    /// The drawn thumb's length.
    pub length: Pixels,
    /// How far the thumb can move along the track.
    pub travel: Pixels,
    /// How far the content can scroll.
    pub extent: Pixels,
}

impl ThumbGeometry {
    /// The thumb for a track `track_size` long, starting at `origin`.
    ///
    /// The thumb is as long as the viewport's share of the content, at least `min_length` and
    /// at most the track. `margin_end` is kept free at the track's end, as where a horizontal
    /// track meets a vertical one.
    #[must_use]
    pub fn new(
        origin: Pixels,
        track_size: Pixels,
        viewport_size: Pixels,
        content: Pixels,
        margin_end: Pixels,
        inset: Pixels,
        min_length: Pixels,
    ) -> Self {
        let track = (track_size - margin_end).max(Pixels::ZERO);
        let logical_length = (viewport_size / content * track).max(min_length).min(track);
        let inset = inset.clamp(Pixels::ZERO, logical_length / 2.);
        Self {
            origin,
            inset,
            length: logical_length - inset * 2.,
            travel: track - logical_length,
            extent: content - viewport_size,
        }
    }

    /// Where the drawn thumb starts when the content is scrolled to `offset`.
    #[must_use]
    pub fn start(self, offset: Pixels) -> Pixels {
        self.origin + self.inset + (-offset / self.extent).clamp(0., 1.) * self.travel
    }

    /// The offset that puts the thumb's grab point `grab` under `position`.
    #[must_use]
    pub fn offset(self, position: Pixels, grab: Pixels) -> Pixels {
        if self.travel <= Pixels::ZERO {
            return Pixels::ZERO;
        }
        -self.extent * ((position - self.origin - self.inset - grab) / self.travel).clamp(0., 1.)
    }

    /// `offset` with its `axis` part moved so the grab point `grab` sits under `position`.
    ///
    /// A thumb with no room to move leaves `offset` as it is.
    #[must_use]
    pub fn drag_offset(
        self,
        axis: Axis,
        position: Point<Pixels>,
        grab: Point<Pixels>,
        mut offset: Point<Pixels>,
    ) -> Point<Pixels> {
        if self.travel <= Pixels::ZERO {
            return offset;
        }
        match axis {
            Axis::Vertical => offset.y = self.offset(position.y, grab.y),
            Axis::Horizontal => offset.x = self.offset(position.x, grab.x),
        }
        offset
    }
}
