//! A small status chip: a word or two in a tinted, bordered box.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AbsoluteLength, AnyElement, App, Hsla, IntoElement, ParentElement, RenderOnce, StyleRefinement,
    Styled, Window, div, prelude::FluentBuilder as _, px, relative, rems, transparent_white,
};
use quilt_swatch::{Theme, radius, theme};

use crate::{Sizable, Size, StyledExt as _};

/// The text size of a small tag, in rems: under `text_xs`, as gpui-component had it.
const SMALL_TEXT: f32 = 0.625;

/// The colors of a [`Tag`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TagVariant {
    /// A quiet chip on the editor's color.
    #[default]
    Secondary,
    /// Something that failed.
    Danger,
    /// The caller's own fill, text and border colors.
    Custom {
        /// The fill.
        color: Hsla,
        /// The text.
        foreground: Hsla,
        /// The border.
        border: Hsla,
    },
}

impl TagVariant {
    /// The fill of a tag that is not outlined.
    fn bg(self, t: &Theme) -> Hsla {
        match self {
            Self::Secondary => t.bg_editor,
            Self::Danger => t.danger,
            Self::Custom { color, .. } => color,
        }
    }

    fn border(self, t: &Theme) -> Hsla {
        match self {
            Self::Secondary => t.border,
            Self::Danger => t.danger,
            Self::Custom { border, .. } => border,
        }
    }

    /// The text color, on the fill or, when `outline`, on the page.
    fn fg(self, outline: bool, t: &Theme) -> Hsla {
        match self {
            Self::Secondary if outline => t.text_muted,
            Self::Secondary => t.text,
            Self::Danger if outline => t.danger,
            Self::Danger => t.text_on_accent,
            Self::Custom { foreground, .. } => foreground,
        }
    }
}

/// A small status indicator. It comes in [`Size::Small`] and the default size; extra small
/// draws as small and large with larger text.
#[derive(IntoElement)]
pub struct Tag {
    style: StyleRefinement,
    variant: TagVariant,
    outline: bool,
    size: Size,
    rounded: Option<AbsoluteLength>,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tag")
            .field("variant", &self.variant)
            .field("outline", &self.outline)
            .field("size", &self.size)
            .field("rounded", &self.rounded)
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl Tag {
    /// A [`TagVariant::Secondary`] tag.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            variant: TagVariant::default(),
            outline: false,
            size: Size::default(),
            rounded: None,
            children: Vec::new(),
        }
    }

    /// A [`TagVariant::Secondary`] tag.
    #[must_use]
    pub fn secondary() -> Self {
        Self::new().with_variant(TagVariant::Secondary)
    }

    /// A [`TagVariant::Danger`] tag.
    #[must_use]
    pub fn danger() -> Self {
        Self::new().with_variant(TagVariant::Danger)
    }

    /// A [`TagVariant::Custom`] tag: `color` fills it, `foreground` is its text and `border`
    /// its edge.
    #[must_use]
    pub fn custom(color: Hsla, foreground: Hsla, border: Hsla) -> Self {
        Self::new().with_variant(TagVariant::Custom {
            color,
            foreground,
            border,
        })
    }

    /// Draws the tag in the colors of `variant`.
    #[must_use]
    pub fn with_variant(mut self, variant: TagVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Draws the tag without a fill, its text in the variant's color.
    #[must_use]
    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    /// Rounds the tag's ends into a pill.
    #[must_use]
    pub fn rounded_full(mut self) -> Self {
        // One rem rounds anything as short as a tag fully, as gpui-component did.
        self.rounded = Some(rems(1.).into());
        self
    }

    /// The fill, text and border colors the tag draws in.
    fn colors(&self, t: &Theme) -> (Hsla, Hsla, Hsla) {
        let bg = if self.outline {
            transparent_white()
        } else {
            self.variant.bg(t)
        };
        (bg, self.variant.fg(self.outline, t), self.variant.border(t))
    }
}

impl Default for Tag {
    fn default() -> Self {
        Self::new()
    }
}

impl Sizable for Tag {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl ParentElement for Tag {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Tag {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tag {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (bg, fg, border) = self.colors(theme(cx));
        let small = matches!(self.size, Size::XSmall | Size::Small);
        let rounded = self.rounded.unwrap_or_else(|| {
            // Half a button's corner on a small tag.
            px(if small { radius() / 2. } else { radius() }).into()
        });
        let size = self.size;

        div()
            .flex()
            .items_center()
            .border_1()
            .line_height(relative(1.25))
            .map(|this| match size {
                Size::XSmall | Size::Small => this.text_size(rems(SMALL_TEXT)),
                Size::Large => this.text_sm(),
                Size::Medium | Size::Size(_) => this.text_xs(),
            })
            .map(|this| {
                if small {
                    this.px_1p5().py_0p5()
                } else {
                    this.px_2p5().py_1()
                }
            })
            .bg(bg)
            .text_color(fg)
            .border_color(border)
            .rounded(rounded)
            .refine_style(&self.style)
            .children(self.children)
    }
}
