//! A region whose content shows only while it is open, under a part that always shows.
//!
//! Adapted from gpui-component 1.0 and gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::fmt;

use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window, div,
};

use crate::StyledExt as _;

/// One child of a [`Collapsible`]: shown always, or only while it is open.
enum Child {
    Element(AnyElement),
    Content(AnyElement),
}

/// A column that expands or collapses: its children always show, its content only while open.
///
/// The caller owns the open state and the trigger; a collapsible only decides what is drawn.
#[derive(IntoElement)]
pub struct Collapsible {
    style: StyleRefinement,
    children: Vec<Child>,
    open: bool,
}

impl Collapsible {
    /// A closed collapsible with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
            open: false,
        }
    }

    /// Sets whether the content shows; closed by default.
    #[must_use]
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Adds content that shows only while the collapsible is open, after the children added
    /// before it.
    #[must_use]
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.children
            .push(Child::Content(content.into_any_element()));
        self
    }
}

impl Default for Collapsible {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Collapsible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collapsible")
            .field("open", &self.open)
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl Styled for Collapsible {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Collapsible {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children
            .extend(elements.into_iter().map(Child::Element));
    }
}

impl RenderOnce for Collapsible {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let open = self.open;
        div()
            .v_flex()
            .refine_style(&self.style)
            .children(
                self.children
                    .into_iter()
                    .filter_map(move |child| match child {
                        Child::Element(element) => Some(element),
                        Child::Content(content) => open.then_some(content),
                    }),
            )
    }
}
