//! A callout that tells the user something: a message with an icon, in a tone of info, success,
//! warning or error, as a framed box or an edge-to-edge banner.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, div, prelude::FluentBuilder as _, px, transparent_white,
};
use quilt_swatch::{Theme, mix_oklab, radius, radius_lg, theme};

use crate::{Icon, Sizable, Size, StyledExt as _, h_flex};

/// The icon a plain alert shows: gpui-component's `Info`.
const INFO_ICON: &str = "icons/info.svg";
/// The icon of a warning alert: gpui-component's `TriangleAlert`.
const WARNING_ICON: &str = "icons/triangle-alert.svg";
/// The icon of an error alert: gpui-component's `CircleX`.
const ERROR_ICON: &str = "icons/circle-x.svg";

/// How much of a tone's color shows in an alert's fill: a faint wash, as gpui-component drew it.
const FILL_MIX: f32 = 0.04;
/// How much of a tone's color shows in an alert's border, as gpui-component drew it.
const BORDER_MIX: f32 = 0.3;

/// The tone of an [`Alert`]: the colors of its text, fill and border.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AlertVariant {
    /// The page's own colors.
    #[default]
    Default,
    /// Something worth knowing, in the accent.
    Info,
    /// Something that worked.
    Success,
    /// Something that works, but not fully.
    Warning,
    /// Something that failed.
    Error,
}

impl AlertVariant {
    /// The tone's own color, or `None` for [`AlertVariant::Default`].
    fn tone(self, t: &Theme) -> Option<Hsla> {
        match self {
            Self::Default => None,
            Self::Info => Some(t.accent),
            Self::Success => Some(t.success),
            Self::Warning => Some(t.warning),
            Self::Error => Some(t.danger),
        }
    }

    /// The color of the alert's text and icon.
    fn fg(self, t: &Theme) -> Hsla {
        self.tone(t).unwrap_or(t.text)
    }

    /// The alert's fill.
    fn bg(self, t: &Theme) -> Hsla {
        self.tone(t).map_or(t.bg_app, |tone| {
            mix_oklab(tone, transparent_white(), FILL_MIX)
        })
    }

    /// The alert's border.
    fn border_color(self, t: &Theme) -> Hsla {
        self.tone(t).map_or(t.border, |tone| {
            mix_oklab(tone, transparent_white(), BORDER_MIX)
        })
    }
}

/// A message to the user in a tone, announced to assistive technology as an alert.
///
/// Styles set on it with [`Styled`] are laid over its own, so a caller can change its corners,
/// colors, padding or text size.
#[derive(IntoElement)]
pub struct Alert {
    id: ElementId,
    style: StyleRefinement,
    variant: AlertVariant,
    icon: Icon,
    title: Option<SharedString>,
    message: SharedString,
    size: Size,
    banner: bool,
}

impl std::fmt::Debug for Alert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Alert")
            .field("id", &self.id)
            .field("variant", &self.variant)
            .field("title", &self.title)
            .field("message", &self.message)
            .field("size", &self.size)
            .field("banner", &self.banner)
            .finish_non_exhaustive()
    }
}

impl Alert {
    /// An alert in the page's own colors with `message` and an info icon.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            variant: AlertVariant::default(),
            icon: Icon::new(INFO_ICON, None),
            title: None,
            message: message.into(),
            size: Size::default(),
            banner: false,
        }
    }

    /// A [`AlertVariant::Warning`] alert with `message` and a warning triangle.
    #[must_use]
    pub fn warning(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Warning)
            .icon(Icon::new(WARNING_ICON, None))
    }

    /// An [`AlertVariant::Error`] alert with `message` and a crossed circle.
    #[must_use]
    pub fn error(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Error)
            .icon(Icon::new(ERROR_ICON, None))
    }

    /// Draws the alert in the tone of `variant`.
    #[must_use]
    pub fn with_variant(mut self, variant: AlertVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Shows `icon` before the message instead.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Shows `title` in bold over the message; a banner shows no title.
    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Draws the alert as a banner: square corners, its icon centered on the message, no title.
    #[must_use]
    pub fn banner(mut self) -> Self {
        self.banner = true;
        self
    }
}

impl Sizable for Alert {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for Alert {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The corner radius, horizontal and vertical padding, and gap of an alert of `size`.
fn metrics(size: Size) -> (Pixels, Pixels, Pixels, Pixels) {
    let (radius, radius_lg) = (px(radius()), px(radius_lg()));
    match size {
        Size::XSmall => (radius, px(12.), px(6.), px(6.)),
        Size::Small => (radius, px(12.), px(8.), px(6.)),
        Size::Large => (radius_lg, px(20.), px(14.), px(12.)),
        Size::Medium | Size::Size(_) => (radius, px(16.), px(10.), px(12.)),
    }
}

impl RenderOnce for Alert {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let (radius, padding_x, padding_y, gap) = metrics(self.size);
        let banner = self.banner;
        let message = self.message;

        h_flex()
            .id(self.id)
            .role(Role::Alert)
            .w_full()
            .text_color(self.variant.fg(t))
            .bg(self.variant.bg(t))
            .px(padding_x)
            .py(padding_y)
            .gap(gap)
            .justify_between()
            .text_sm()
            .border_1()
            .border_color(self.variant.border_color(t))
            .when(!banner, |this| this.rounded(radius).items_start())
            .refine_style(&self.style)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .when(banner, Styled::items_center)
                    .overflow_hidden()
                    .gap(gap)
                    // Pinned down to sit on a framed alert's first line, as gpui-component did.
                    .child(div().when(!banner, |this| this.mt(px(5.))).child(self.icon))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .gap_3()
                            .when(!banner, |this| {
                                this.when_some(self.title, |this, title| {
                                    this.child(
                                        div()
                                            .id("title")
                                            .w_full()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            // Drawn as a bare string, which GPUI keeps
                                            // out of the accessibility tree.
                                            .when(!title.is_empty(), |this| {
                                                this.role(Role::Label).aria_value(title.clone())
                                            })
                                            .child(title),
                                    )
                                })
                            })
                            .child(
                                div()
                                    .id("message")
                                    // Drawn as a bare string, which GPUI keeps out of the
                                    // accessibility tree.
                                    .when(!message.is_empty(), |this| {
                                        this.role(Role::Label).aria_value(message.clone())
                                    })
                                    .child(message),
                            ),
                    ),
            )
    }
}
