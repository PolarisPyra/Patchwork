//! A status bar: a row along the bottom of a window or pane, with items pinned to its left and
//! right ends and more in the middle.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, App, Div, StyleRefinement, Window, prelude::*};
use quilt_swatch::theme;

use crate::{StyledExt as _, h_flex};

/// A row of status items, usually at the bottom of a window or pane.
///
/// [\`left\`](Self::left) and [\`right\`](Self::right) pin items to each end; \`child\` and
/// \`children\` add to the middle, which is centered with both ends set, pushed right with only
/// the left one, and otherwise starts at the left, like a plain row.
#[derive(IntoElement)]
pub struct StatusBar {
    style: StyleRefinement,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for StatusBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusBar")
            .field("left", &self.left.len())
            .field("right", &self.right.len())
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

impl StatusBar {
    /// An empty status bar.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            left: Vec::new(),
            right: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Adds \`child\` to the left end; call again to add more.
    #[must_use]
    pub fn left(mut self, child: impl IntoElement) -> Self {
        self.left.push(child.into_any_element());
        self
    }

    /// Adds \`child\` to the right end; call again to add more.
    #[must_use]
    pub fn right(mut self, child: impl IntoElement) -> Self {
        self.right.push(child.into_any_element());
        self
    }
}

impl ParentElement for StatusBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for StatusBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// One of the bar's three regions.
fn region() -> Div {
    h_flex()
        .h_full()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_2()
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let has_left = !self.left.is_empty();
        let has_right = !self.right.is_empty();

        h_flex()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap_2()
            .py_1()
            .px_2()
            .border_t_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .text_xs()
            .text_color(t.text_muted)
            .refine_style(&self.style)
            .when(has_left, |this| this.child(region().children(self.left)))
            .child(
                region()
                    .flex_1()
                    .when(has_left && has_right, Styled::justify_center)
                    .when(has_left && !has_right, Styled::justify_end)
                    .children(self.children),
            )
            .when(has_right, |this| {
                this.child(region().flex_none().children(self.right))
            })
    }
}
