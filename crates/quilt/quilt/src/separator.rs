//! A thin rule between things, across a row or down a column.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    App, Axis, Div, IntoElement, ParentElement as _, RenderOnce, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};
use quilt_swatch::theme;

use crate::StyledExt as _;

/// A one-pixel line in the border color, horizontal or vertical.
///
/// Styles set on it with [`Styled`] go on the box the line is centered in, so `h_4()` makes a
/// vertical separator four units tall and `mx_1()` sets it off from its neighbors.
#[derive(IntoElement)]
pub struct Separator {
    base: Div,
    style: StyleRefinement,
    axis: Axis,
}

impl std::fmt::Debug for Separator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Separator")
            .field("axis", &self.axis)
            .finish_non_exhaustive()
    }
}

impl Separator {
    /// A line down the full height of its container.
    #[must_use]
    pub fn vertical() -> Self {
        Self {
            base: div().h_full(),
            style: StyleRefinement::default(),
            axis: Axis::Vertical,
        }
    }

    /// A line across the full width of its container.
    #[must_use]
    pub fn horizontal() -> Self {
        Self {
            base: div(),
            style: StyleRefinement::default(),
            axis: Axis::Horizontal,
        }
    }
}

impl Styled for Separator {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Separator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = theme(cx).border;
        let axis = self.axis;
        self.base
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .refine_style(&self.style)
            .child(div().absolute().bg(color).map(|this| match axis {
                Axis::Vertical => this.w(px(1.)).h_full(),
                Axis::Horizontal => this.h(px(1.)).w_full(),
            }))
    }
}
