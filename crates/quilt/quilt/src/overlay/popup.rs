//! A popup: content hung from a trigger, measured where the trigger is drawn and kept inside
//! the window.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use gpui::{
    Anchor, AnyElement, App, AvailableSpace, Bounds, Div, ElementId, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, Stateful, StyleRefinement, Styled, Window,
    Refineable as _, anchored, canvas, deferred, div, px,
};
use quilt_seam::dropdown_attachment;

/// The paint priority of a popup's layer: above dialogs and the app's own deferred layers.
pub const POPUP_PRIORITY: usize = 100;
/// The room a popup keeps from the window's edges.
const WINDOW_MARGIN: Pixels = px(8.);

/// A trigger, with `content` hung from it while there is any.
///
/// The caller keeps whether it is open: content given is shown, with its `anchor` corner
/// against the trigger's opposite edge, `offset` away, and moved to stay inside the window.
/// What the content covers takes the mouse.
#[derive(IntoElement)]
pub struct Popup {
    id: ElementId,
    style: StyleRefinement,
    anchor: Anchor,
    offset: Pixels,
    trigger: AnyElement,
    content: Option<AnyElement>,
}

impl std::fmt::Debug for Popup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Popup")
            .field("id", &self.id)
            .field("anchor", &self.anchor)
            .field("open", &self.content.is_some())
            .finish_non_exhaustive()
    }
}

impl Popup {
    /// `trigger`, with nothing hung from it yet.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            anchor: Anchor::TopLeft,
            offset: px(0.),
            trigger: trigger.into_any_element(),
            content: None,
        }
    }

    /// The content's corner put against the trigger.
    #[must_use]
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// The gap from the trigger, away from it; none by default.
    #[must_use]
    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    /// What hangs from the trigger, shown while given.
    #[must_use]
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl Styled for Popup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Popup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut root = div().id(self.id).child(self.trigger);
        root.style().refine(&self.style);
        match self.content {
            Some(content) => hang(root, content, self.anchor, self.offset),
            None => root,
        }
    }
}

/// Hangs `content` from `root`, with its `anchor` corner `offset` away from `root`'s edge.
pub(crate) fn hang(
    root: Stateful<Div>,
    content: AnyElement,
    anchor: Anchor,
    offset: Pixels,
) -> Stateful<Div> {
    // Placed while the trigger is laid out, so the content sits against it on the frame it
    // opens rather than the one after.
    root.child(
        canvas(
            move |trigger, window, cx| place(content, anchor, trigger, offset, window, cx),
            |_, mut layer, window, cx| layer.paint(window, cx),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

/// Lays `content` over the window with its `anchor` corner `offset` away from `trigger`, kept
/// inside the window, in a deferred layer at `priority`.
pub(crate) fn hang_over(
    content: AnyElement,
    anchor: Anchor,
    trigger: Bounds<Pixels>,
    offset: Pixels,
    priority: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (corner, delta) = dropdown_attachment(anchor, offset);
    let mut layer = deferred(
        anchored()
            .attach(trigger, corner)
            .anchor(anchor)
            .offset(delta)
            .snap_to_window_with_margin(WINDOW_MARGIN)
            .child(content),
    )
    .with_priority(priority)
    .into_any_element();
    layer.prepaint_as_root(trigger.origin, AvailableSpace::min_size(), window, cx);
    layer
}

/// Lays `content` over the window with its `anchor` corner against `trigger`.
fn place(
    content: AnyElement,
    anchor: Anchor,
    trigger: Bounds<Pixels>,
    offset: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    hang_over(
        div().occlude().child(content).into_any_element(),
        anchor,
        trigger,
        offset,
        POPUP_PRIORITY,
        window,
        cx,
    )
}
