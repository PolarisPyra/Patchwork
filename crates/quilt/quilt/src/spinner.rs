//! Quilt's spinner: a faint ring with a quarter arc running around it.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use crate::{Sizable, Size};
use gpui::{App, Hsla, Role, TimedTransformation, Transformation, Window, div, prelude::*, px, svg};

/// How long the arc takes to run once around the ring.
///
/// Fast enough to read as busy, slow enough that the arc stays a clear quarter at 60 Hz.
const LAP: Duration = Duration::from_millis(800);

/// The full ring, a 9-unit circle with a 3-unit stroke in a 24-unit box, drawn faint under the arc.
const RING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="none" stroke="#000" stroke-width="3"/></svg>"##;

/// A quarter of the ring, from the top to the right, with round caps, centered in a box twice
/// the ring's.
///
/// The atlas packs sprites with no gap between them, so a turned sprite's edge pixels pick up
/// the texels of the sprite beside it. The empty margin moves those edges out of the spinner's
/// clip at every angle: they stay at least the spinner's whole side from its centre, past the
/// corners of its box.
const ARC: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-12 -12 48 48"><path d="M12 3A9 9 0 0 1 21 12" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round"/></svg>"##;

/// How strongly the ring under the arc shows, against the arc's full colour.
const RING_OPACITY: f32 = 0.25;

/// A steady loading spinner, used like gpui-component's own:
/// `Spinner::new().with_size(px(12.)).color(t.text_muted)`.
///
/// The arc turns in the window's scene as a timed transformation: it is painted once, and later
/// frames move it without rendering the view again. Every spinner follows the app's shared
/// animation clock, so all of them turn in step however late each appears. With reduced motion
/// on, the arc stands still at the top right and asks for no frames.
#[derive(Debug, IntoElement)]
pub struct Spinner {
    size: Size,
    color: Option<Hsla>,
}

impl Spinner {
    /// A spinner the size of a medium icon, in the text's colour.
    #[must_use]
    pub fn new() -> Self {
        Self {
            size: Size::Medium,
            color: None,
        }
    }

    /// Draws the spinner in `color`.
    #[must_use]
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Sizable for Spinner {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

/// The spinner's width in pixels for `size`, matching the kit's icon sizes.
fn side(size: Size) -> f32 {
    match size {
        Size::Size(px) => px.as_f32(),
        Size::XSmall => 12.,
        Size::Small => 14.,
        Size::Medium => 16.,
        Size::Large => 24.,
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let side = px(side(self.size));
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        let ring = svg()
            .data(RING)
            .absolute()
            .size(side)
            .text_color(color.opacity(RING_OPACITY));
        let arc = svg()
            .data(ARC)
            .absolute()
            .left(-side / 2.)
            .top(-side / 2.)
            .size(side * 2.)
            .text_color(color)
            .with_timed_transformation(TimedTransformation::rotation(
                LAP,
                Transformation::default(),
            ));
        div()
            .id("spinner")
            .role(Role::ProgressIndicator)
            .aria_label("Loading")
            .relative()
            .flex_none()
            .size(side)
            .overflow_hidden()
            .child(ring)
            .child(arc)
    }
}
