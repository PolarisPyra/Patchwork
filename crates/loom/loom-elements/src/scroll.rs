use loom_core::{Axis, Element, ElementKind, names};

#[must_use]
pub fn scroll(axis: Axis, offset: f32) -> Element {
    Element::new(ElementKind::Scroll)
        .with_prop(names::AXIS, axis)
        .with_prop("offset", offset)
}

/// `offset` kept within what `content` long content scrolls in a `viewport` long view.
#[must_use]
pub fn clamp_offset(offset: f32, content: f32, viewport: f32) -> f32 {
    offset.clamp(0., (content - viewport).max(0.))
}

/// The least scroll from `offset` that brings an item at `start`, `len` long, into view.
#[must_use]
pub fn scroll_into_view(offset: f32, viewport: f32, start: f32, len: f32) -> f32 {
    let end = start + len;
    if start < offset || len > viewport {
        start
    } else if end > offset + viewport {
        end - viewport
    } else {
        offset
    }
}
