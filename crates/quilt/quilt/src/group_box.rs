//! A group box: an optional title over a plain, filled or outlined surface holding related
//! content, with an optional footer below it.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AnyElement, App, Background, ElementId, StyleRefinement, Window, div, prelude::*, px, relative,
};
use quilt_swatch::{radius, theme};

use crate::{StyledExt as _, v_flex};

/// How a [\``GroupBox`\`] draws its surface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum GroupBoxVariant {
    /// No surface: the content sits on the background.
    #[default]
    Normal,
    /// A panel-colored surface, padded.
    Fill,
    /// A bordered surface, padded.
    Outline,
}

impl GroupBoxVariant {
    /// The variant named \`s\`, in any case; [\`Normal\`](Self::Normal) for any other name.
    #[must_use]
    #[expect(
        clippy::should_implement_trait,
        reason = "kept from the kit: an infallible lookup the callers already use"
    )]
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "fill" => Self::Fill,
            "outline" => Self::Outline,
            _ => Self::Normal,
        }
    }

    /// The variant's name, in lower case.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Fill => "fill",
            Self::Outline => "outline",
        }
    }
}

/// Picks a [\``GroupBoxVariant`\`].
pub trait GroupBoxVariants: Sized {
    /// Draws the surface as \`variant\`.
    #[must_use]
    fn with_variant(self, variant: GroupBoxVariant) -> Self;

    /// No surface.
    #[must_use]
    fn normal(self) -> Self {
        self.with_variant(GroupBoxVariant::Normal)
    }

    /// A filled surface.
    #[must_use]
    fn fill(self) -> Self {
        self.with_variant(GroupBoxVariant::Fill)
    }

    /// An outlined surface.
    #[must_use]
    fn outline(self) -> Self {
        self.with_variant(GroupBoxVariant::Outline)
    }
}

/// Related content grouped under an optional title. Children go on the surface.
#[derive(IntoElement)]
pub struct GroupBox {
    id: Option<ElementId>,
    variant: GroupBoxVariant,
    style: StyleRefinement,
    title_style: StyleRefinement,
    title: Option<AnyElement>,
    content_style: StyleRefinement,
    children: Vec<AnyElement>,
    footer: Option<AnyElement>,
}

impl std::fmt::Debug for GroupBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupBox")
            .field("id", &self.id)
            .field("variant", &self.variant)
            .finish_non_exhaustive()
    }
}

impl Default for GroupBox {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupBox {
    /// An empty group with no surface.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: None,
            variant: GroupBoxVariant::default(),
            style: StyleRefinement::default(),
            title_style: StyleRefinement::default(),
            title: None,
            content_style: StyleRefinement::default(),
            children: Vec::new(),
            footer: None,
        }
    }

    /// The group's element id; \`"group-box"\` by default.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// A title above the surface, in muted text.
    #[must_use]
    pub fn title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(title.into_any_element());
        self
    }

    /// Style laid over the title's own.
    #[must_use]
    pub fn title_style(mut self, style: StyleRefinement) -> Self {
        self.title_style = style;
        self
    }

    /// Style laid over the surface's own.
    #[must_use]
    pub fn content_style(mut self, style: StyleRefinement) -> Self {
        self.content_style = style;
        self
    }

    /// Supporting content 8 px below the surface, in small muted text, on the title's edge.
    #[must_use]
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
}

impl ParentElement for GroupBox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for GroupBox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl GroupBoxVariants for GroupBox {
    fn with_variant(mut self, variant: GroupBoxVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl RenderOnce for GroupBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let (bg, border, padded): (Option<Background>, _, _) = match self.variant {
            GroupBoxVariant::Normal => (None, None, false),
            GroupBoxVariant::Fill => (Some(t.bg_panel.into()), None, true),
            GroupBoxVariant::Outline => (None, Some(t.border), true),
        };

        v_flex()
            .id(self.id.unwrap_or_else(|| "group-box".into()))
            .w_full()
            .when(padded, Styled::gap_3)
            .when(!padded, Styled::gap_4)
            .refine_style(&self.style)
            .when_some(self.title, |this, title| {
                this.child(
                    div()
                        .text_color(t.text_muted)
                        .line_height(relative(1.25))
                        .refine_style(&self.title_style)
                        .child(title),
                )
            })
            .child(
                // The footer sits in the surface's own column, so its gap does not follow the
                // root's gap between the title and the surface.
                v_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .when_some(bg, gpui::Styled::bg)
                            .when_some(border, |this, border| this.border_color(border).border_1())
                            .text_color(t.text)
                            .when(padded, Styled::p_4)
                            .gap_4()
                            .rounded(px(radius()))
                            .refine_style(&self.content_style)
                            .children(self.children),
                    )
                    .when_some(self.footer, |this, footer| {
                        this.child(div().text_sm().text_color(t.text_muted).child(footer))
                    }),
            )
    }
}
