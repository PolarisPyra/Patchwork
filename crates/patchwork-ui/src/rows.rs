use std::fmt;

use quilt::Sizable as _;
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    Refineable as _, SharedString, Style, StyleRefinement, Window, div, prelude::*, px,
};
use crate::icons::Spinner;

use crate::Theme;

/// A list's placeholder while it is read: a spinner and what is being read, at a row's height so
/// the rows that replace it don't shift the pane.
pub fn loading_row(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2p5()
        .text_color(t.text_muted)
        .child(Spinner::new().with_size(px(14.)).color(t.text_muted))
        .child(text.into())
}

type BuildRow = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

/// A row of a scrolling list, built only while some of it is on screen.
///
/// A list that mixes rows with headings, folders and drop targets can't be a uniform list, but
/// most of what it holds is still rows scrolled out of sight. Those keep their place and cost
/// nothing else. The row is as wide as its parent and needs a height given to it here, since its
/// contents can't be measured.
pub fn row_in_view(build: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static) -> RowInView {
    RowInView {
        style: StyleRefinement::default(),
        build: Some(Box::new(build)),
    }
    .w_full()
    .flex_none()
}

/// The element of [`row_in_view`].
pub struct RowInView {
    style: StyleRefinement,
    build: Option<BuildRow>,
}

impl Styled for RowInView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl fmt::Debug for RowInView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowInView").finish_non_exhaustive()
    }
}

impl Element for RowInView {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.refine(&self.style);
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !bounds.intersects(&window.content_mask().bounds) {
            return None;
        }
        let row = (self.build.take()?)(window, cx);
        let mut row = div().size_full().child(row).into_any_element();
        row.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
        Some(row)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        prepaint: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(prepaint) = prepaint {
            prepaint.paint(window, cx);
        }
    }
}
