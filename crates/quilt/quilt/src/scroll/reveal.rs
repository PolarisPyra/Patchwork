//! Scroll focused controls into view in the application root.
use std::rc::Rc;
use gpui::{Bounds, InteractiveElement, Pixels, Point};
use quilt_seam::{ScrollbarAxis, ScrollbarHandle};

/// A Quilt scroll area as quilt-base's root sees one, so it can scroll focus into view.
struct KitHandle(Rc<dyn ScrollbarHandle>);

impl quilt_base::ScrollbarHandle for KitHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.0.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set_offset(offset);
    }

    fn content_size(&self) -> gpui::Size<Pixels> {
        self.0.content_size()
    }

    fn start_drag(&self) {
        self.0.start_drag();
    }

    fn end_drag(&self) {
        self.0.end_drag();
    }
}

/// Has `parent` answer quilt-base's root's request to scroll a newly focused control into view.
pub(super) fn reveal_focus<E: InteractiveElement>(
    parent: E,
    handle: Rc<dyn ScrollbarHandle>,
    axis: ScrollbarAxis,
) -> E {
    let axis = match axis {
        ScrollbarAxis::Vertical => quilt_base::ScrollbarAxis::Vertical,
        ScrollbarAxis::Horizontal => quilt_base::ScrollbarAxis::Horizontal,
        ScrollbarAxis::Both => quilt_base::ScrollbarAxis::Both,
    };
    quilt_base::Scrollbar::bind_scroll_parent(parent, Rc::new(KitHandle(handle)), axis)
}
