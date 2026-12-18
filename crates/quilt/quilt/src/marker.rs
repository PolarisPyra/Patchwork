//! A compact row for a status or system notice in a conversation, such as "Context compacted".
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::fmt;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, StyledText,
    Window, div, prelude::FluentBuilder as _, px, relative, rems,
};

use crate::{Sizable as _, Spinner, StyledExt as _, h_flex};

/// How a [`Marker`] is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkerVariant {
    /// An inline marker with no divider.
    #[default]
    Plain,
    /// A marker with a divider line on each side of its label.
    Separator,
    /// A marker with a line under it.
    Border,
}

/// Where a [`Marker`] places its children in its full-width row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerAlignment {
    /// At the leading edge.
    Start,
    /// Centered, like a system notice in a transcript.
    Center,
    /// At the trailing edge.
    End,
}

/// One child of a [`Marker`]: its content slot, or any element.
enum MarkerChild {
    Content(Box<MarkerContent>),
    Element(AnyElement),
}

/// A compact, full-width row for a conversation status or system notice.
///
/// Its children are any elements, with [`MarkerContent`] for its label. Text is small and muted
/// unless styled otherwise through [`Styled`].
#[derive(IntoElement)]
pub struct Marker {
    id: Option<ElementId>,
    style: StyleRefinement,
    variant: MarkerVariant,
    alignment: Option<MarkerAlignment>,
    loading: bool,
    role: Option<Role>,
    children: Vec<MarkerChild>,
}

impl Marker {
    /// A plain marker with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: None,
            style: StyleRefinement::default(),
            variant: MarkerVariant::default(),
            alignment: None,
            loading: false,
            role: None,
            children: Vec::new(),
        }
    }

    /// Gives the marker a stable identity, so it can appear in the accessibility tree.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the role assistive technology announces, such as [`Role::Status`] for a row that
    /// reports progress.
    ///
    /// A marker is presentational by default. The role takes effect only together with
    /// [`Self::id`], since an accessibility node needs a stable identity.
    #[must_use]
    pub fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets how the marker is drawn.
    #[must_use]
    pub fn with_variant(mut self, variant: MarkerVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets where the row places its children.
    ///
    /// Unset, a [`MarkerVariant::Separator`] centers its label between its lines and every
    /// other variant starts at the leading edge. A separator keeps only the line on the far
    /// side of its label, so `Start` draws the trailing line and `End` the leading one.
    #[must_use]
    pub fn alignment(mut self, alignment: MarkerAlignment) -> Self {
        self.alignment = Some(alignment);
        self
    }

    /// Shows a small spinner before the marker's children while `loading` is true.
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Adds the marker's label.
    #[must_use]
    pub fn content(mut self, content: MarkerContent) -> Self {
        self.children.push(MarkerChild::Content(Box::new(content)));
        self
    }

    /// The alignment set, or the variant's own.
    fn resolved_alignment(&self) -> MarkerAlignment {
        self.alignment.unwrap_or(match self.variant {
            MarkerVariant::Separator => MarkerAlignment::Center,
            MarkerVariant::Plain | MarkerVariant::Border => MarkerAlignment::Start,
        })
    }
}

impl Default for Marker {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Marker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Marker")
            .field("id", &self.id)
            .field("variant", &self.variant)
            .field("alignment", &self.alignment)
            .field("loading", &self.loading)
            .field("role", &self.role)
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl ParentElement for Marker {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children
            .extend(elements.into_iter().map(MarkerChild::Element));
    }
}

impl Styled for Marker {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// A divider line beside a separator marker's label.
fn rule(cx: &App) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .h(px(1.))
        .bg(quilt_swatch::theme(cx).border)
}

impl RenderOnce for Marker {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = quilt_swatch::theme(cx);
        let variant = self.variant;
        let alignment = self.resolved_alignment();
        let separator = variant == MarkerVariant::Separator;
        let children = self.children.into_iter().map(move |child| match child {
            MarkerChild::Content(mut content) => {
                content.separator = separator;
                content.alignment = alignment;
                (*content).into_any_element()
            }
            MarkerChild::Element(element) => element,
        });

        let row = h_flex()
            .w_full()
            .min_h(rems(1.))
            .gap_2()
            .text_sm()
            .line_height(relative(1.5))
            .text_color(theme.text_muted)
            .map(|this| match alignment {
                MarkerAlignment::Start => this.justify_start().text_left(),
                MarkerAlignment::Center => this.justify_center().text_center(),
                MarkerAlignment::End => this.justify_end().text_right(),
            })
            .when(variant == MarkerVariant::Border, |this| {
                this.border_b_1().border_color(theme.border).pb_2()
            })
            .when(separator && alignment != MarkerAlignment::Start, |this| {
                this.child(rule(cx).mr(rems(0.25)))
            })
            .when(self.loading, |this| {
                this.child(
                    h_flex()
                        .size_4()
                        .flex_none()
                        .justify_center()
                        .child(Spinner::new().xsmall()),
                )
            })
            .children(children)
            .when(separator && alignment != MarkerAlignment::End, |this| {
                this.child(rule(cx).ml(rems(0.25)))
            })
            .refine_style(&self.style);

        // The role lives on the stateful element: an accessibility node needs the stable
        // identity only an element id gives.
        match (self.id, self.role) {
            (Some(id), Some(role)) => row.id(id).role(role).into_any_element(),
            (Some(id), None) => row.id(id).into_any_element(),
            (None, _) => row.into_any_element(),
        }
    }
}

/// One child of a [`MarkerContent`].
enum ContentChild {
    Text(SharedString),
    Element(AnyElement),
}

/// The label of a [`Marker`], styleable on its own.
#[derive(IntoElement)]
pub struct MarkerContent {
    style: StyleRefinement,
    separator: bool,
    alignment: MarkerAlignment,
    children: Vec<ContentChild>,
}

impl MarkerContent {
    /// An empty label.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            separator: false,
            alignment: MarkerAlignment::Start,
            children: Vec::new(),
        }
    }

    /// Adds `text` to the label; any element can be added with [`ParentElement`].
    #[must_use]
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.children.push(ContentChild::Text(text.into()));
        self
    }
}

impl Default for MarkerContent {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MarkerContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MarkerContent")
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl ParentElement for MarkerContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children
            .extend(elements.into_iter().map(ContentChild::Element));
    }
}

impl Styled for MarkerContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MarkerContent {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .min_w_0()
            // Between separator lines the label keeps its own width so the lines take the
            // rest; elsewhere it may shrink and wrap.
            .when(self.separator, gpui::Styled::flex_none)
            .map(|this| match self.alignment {
                MarkerAlignment::Start => this.text_left(),
                MarkerAlignment::Center => this.text_center(),
                MarkerAlignment::End => this.text_right(),
            })
            .refine_style(&self.style)
            .children(self.children.into_iter().map(|child| match child {
                ContentChild::Text(text) => StyledText::new(text).into_any_element(),
                ContentChild::Element(element) => element,
            }))
    }
}
