//! Scroll areas with Quilt's scrollbar: `.overflow_y_scrollbar()` and its kin on any `div`.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::{panic::Location, rc::Rc};

use gpui::{
    App, Div, Element, ElementId, FocusHandle, InteractiveElement, Interactivity, IntoElement,
    Overflow, ParentElement, PointRefinement, Refineable as _, RenderOnce, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use quilt_seam::{ScrollWheel, ScrollbarAxis, ScrollbarHandle};

use super::{Scrollbar, reveal::reveal_focus};

/// Scrollbars for an element that scrolls, or one that should.
///
/// `scrollbar` and its kin lay a scrollbar over an element that already scrolls through a
/// handle. `overflow_y_scrollbar` and its kin make the element itself the scroll area, with a
/// scrollbar over it. Either way, a control that takes keyboard focus inside is scrolled into
/// view.
pub trait ScrollableElement: InteractiveElement + Styled + ParentElement + Element {
    /// Lays a scrollbar for `axis` over this element, reading the area `handle` scrolls.
    #[track_caller]
    #[must_use]
    fn scrollbar<H: ScrollbarHandle + Clone>(
        self,
        handle: &H,
        axis: impl Into<ScrollbarAxis>,
    ) -> Self {
        let axis = axis.into();
        let shared: Rc<dyn ScrollbarHandle> = Rc::new(handle.clone());
        reveal_focus(self, shared, axis).child(scrollbar_layer(caller_id(), handle, axis))
    }

    /// Lays a vertical scrollbar over this element.
    #[track_caller]
    #[must_use]
    fn vertical_scrollbar<H: ScrollbarHandle + Clone>(self, handle: &H) -> Self {
        self.scrollbar(handle, ScrollbarAxis::Vertical)
    }

    /// Lays a horizontal scrollbar over this element.
    #[track_caller]
    #[must_use]
    fn horizontal_scrollbar<H: ScrollbarHandle + Clone>(self, handle: &H) -> Self {
        self.scrollbar(handle, ScrollbarAxis::Horizontal)
    }

    /// Scrolls this element both ways, with scrollbars.
    #[track_caller]
    fn overflow_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Both)
    }

    /// Scrolls this element sideways, with a scrollbar; a plain mouse wheel scrolls it too.
    #[track_caller]
    fn overflow_x_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Horizontal)
    }

    /// Scrolls this element up and down, with a scrollbar.
    #[track_caller]
    fn overflow_y_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Vertical)
    }
}

impl ScrollableElement for Div {}

impl<E> ScrollableElement for Stateful<E>
where
    E: ParentElement + Styled + Element,
    Self: InteractiveElement,
{
}

/// An element made a scroll area, with a scrollbar laid over it.
///
/// The element keeps its size and place in its parent's layout, and holds its content. The
/// scroll position is kept by the call site, so give each one an [`id`](Self::id) when one
/// line of code builds several.
#[derive(IntoElement)]
pub struct Scrollable<E: InteractiveElement + Styled + ParentElement + Element> {
    id: ElementId,
    element: E,
    axis: ScrollbarAxis,
}

impl<E> std::fmt::Debug for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scrollable")
            .field("id", &self.id)
            .field("axis", &self.axis)
            .finish_non_exhaustive()
    }
}

impl<E> Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    #[track_caller]
    fn new(element: E, axis: ScrollbarAxis) -> Self {
        Self {
            id: caller_id(),
            element,
            axis,
        }
    }

    /// Names the area, so areas built by one line of code keep their own scroll positions.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
}

impl<E> Styled for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E> ParentElement for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.element.extend(elements);
    }
}

impl<E> InteractiveElement for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }

    fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.element = self.element.track_focus(focus_handle);
        self
    }
}

impl<E> RenderOnce for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element + 'static,
{
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
            .read(cx)
            .clone();
        // The wrapper takes the element's size and place in its parent; the element itself
        // becomes the content.
        let root_style = root_style_from(&mut self.element, self.axis);
        let axis = self.axis;

        let mut content = self
            .element
            .id((self.id.clone(), "content"))
            .flex_none()
            .map(|this| match axis {
                ScrollbarAxis::Vertical => this.h_auto().min_h_full(),
                ScrollbarAxis::Horizontal => this.w_auto().min_w_full(),
                ScrollbarAxis::Both => this.size_auto().min_size_full(),
            });
        // Left on the content, the caller's maximum size would hold it to the area along the
        // scrolled axis, so nothing would overflow; the wrapper keeps it instead.
        let max_size = &mut content.style().max_size;
        match axis {
            ScrollbarAxis::Vertical => max_size.height = None,
            ScrollbarAxis::Horizontal => max_size.width = None,
            ScrollbarAxis::Both => *max_size = gpui::SizeRefinement::default(),
        }

        // In the normal flow, so the content's size still reaches a parent sized by it.
        let area = div()
            .id((self.id.clone(), "area"))
            .size_full()
            .flex()
            .track_scroll(&handle)
            .map(|this| match axis {
                ScrollbarAxis::Vertical => this.flex_col().overflow_y_scroll(),
                ScrollbarAxis::Horizontal => this.flex_row().overflow_x_scroll(),
                // Start-aligned, so a row doesn't stretch the content to the area's height and
                // stop it overflowing downward.
                ScrollbarAxis::Both => this.flex_row().items_start().overflow_scroll(),
            })
            // Otherwise GPUI turns a sideways swipe into a vertical scroll of a vertical area.
            .restrict_scroll_to_axis()
            .child(content);

        let mut root = div().id(self.id.clone()).size_full();
        root.style().refine(&root_style);
        let shared: Rc<dyn ScrollbarHandle> = Rc::new(handle.clone());
        reveal_focus(root, shared, axis)
            .relative()
            .flex()
            .map(|this| match axis {
                ScrollbarAxis::Horizontal => this.flex_row(),
                ScrollbarAxis::Vertical | ScrollbarAxis::Both => this.flex_col(),
            })
            .child(
                ScrollWheel::new((self.id.clone(), "wheel"), &handle, area)
                    // A plain mouse wheel only turns vertically, which a sideways area ignores.
                    .vertical_wheel(axis == ScrollbarAxis::Horizontal),
            )
            .child(scrollbar_layer((self.id, "scrollbar"), &handle, axis))
    }
}

/// The element's id where it was built, so each call site keeps its own state.
#[track_caller]
fn caller_id() -> ElementId {
    ElementId::CodeLocation(*Location::caller())
}

/// The wrapper's style: the element's size and flex settings, clipped along `axis`.
///
/// A flex item shrinks below its content only when its overflow isn't visible. The scrolling
/// happens inside, so the wrapper clips the scrolled axis itself; without it an area in a flex
/// column pushes its siblings out instead of scrolling. Clipping, rather than a zero minimum,
/// leaves a caller's minimum size in charge and still lets the content size a parent.
fn root_style_from<E: Styled>(element: &mut E, axis: ScrollbarAxis) -> StyleRefinement {
    let style = element.style();
    StyleRefinement {
        size: style.size.clone(),
        min_size: style.min_size.clone(),
        max_size: style.max_size.clone(),
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        flex_basis: style.flex_basis,
        align_self: style.align_self,
        overflow: PointRefinement {
            x: axis.has_horizontal().then_some(Overflow::Hidden),
            y: axis.has_vertical().then_some(Overflow::Hidden),
        },
        ..StyleRefinement::default()
    }
}

/// A layer over its parent holding the scrollbar.
fn scrollbar_layer<H: ScrollbarHandle + Clone>(
    id: impl Into<ElementId>,
    handle: &H,
    axis: ScrollbarAxis,
) -> ScrollbarLayer {
    ScrollbarLayer {
        id: id.into(),
        handle: Rc::new(handle.clone()),
        axis,
    }
}

/// A layer over its parent holding the scrollbar, left out while the inspector picks.
#[derive(IntoElement)]
struct ScrollbarLayer {
    id: ElementId,
    handle: Rc<dyn ScrollbarHandle>,
    axis: ScrollbarAxis,
}

impl RenderOnce for ScrollbarLayer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Left out so the inspector can pick what lies under it.
        if window.is_inspector_picking(cx) {
            return div();
        }
        div().absolute().inset_0().child(
            Scrollbar::from_shared(self.handle)
                .id(self.id)
                .axis(self.axis),
        )
    }
}
