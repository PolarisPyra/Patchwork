//! An SVG icon, drawn in the text color around it.
//!
//! An icon with a secondary path is duotone: the secondary layer is painted under the primary
//! one, fainter. An icon given no size takes the size of the text around it.

use gpui::{
    AnyElement, App, Hsla, IntoElement, SharedString, StyleRefinement, Transformation, Window,
    canvas, prelude::*, px, svg,
};

use crate::{Sizable, Size};

/// A one-colour or duotone SVG drawn in the text colour around it, so it follows its button's
/// hover colour. A colour set on the icon itself wins.
#[derive(Debug, Clone, IntoElement)]
pub struct Icon {
    path: SharedString,
    secondary_path: Option<SharedString>,
    secondary_color: Option<Hsla>,
    size: Option<Size>,
    transformation: Option<Transformation>,
    style: StyleRefinement,
}

impl Icon {
    /// The SVG asset at `path`, with the duotone layer at `secondary_path` under it if given.
    #[must_use]
    pub fn new(path: impl Into<SharedString>, secondary_path: Option<SharedString>) -> Self {
        Self {
            path: path.into(),
            secondary_path,
            secondary_color: None,
            size: None,
            transformation: None,
            style: StyleRefinement::default(),
        }
    }

    /// An icon with no SVG yet; give it one with [`path`](Self::path).
    #[must_use]
    pub fn empty() -> Self {
        Self::new(SharedString::default(), None)
    }

    /// Draws the SVG asset at `path` instead, in one colour.
    #[must_use]
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = path.into();
        self.secondary_path = None;
        self
    }

    /// Moves, turns, scales or fades the drawing without changing the space the icon takes.
    ///
    /// A transformed icon is drawn in one colour.
    #[must_use]
    pub fn transform(mut self, transformation: Transformation) -> Self {
        self.transformation = Some(transformation);
        self
    }

    /// Whether a size was set on the icon.
    pub(crate) fn has_size(&self) -> bool {
        self.size.is_some() || self.style.size.width.is_some()
    }

    /// The icon without its duotone layer, drawn in one colour.
    #[must_use]
    pub(crate) fn without_secondary(mut self) -> Self {
        self.secondary_path = None;
        self
    }

    /// Overrides the colour used for this icon's duotone layer, when it has one.
    #[must_use]
    pub fn secondary_color(mut self, color: impl Into<Hsla>) -> Self {
        self.secondary_color = Some(color.into());
        self
    }
}

/// A one-colour SVG asset, `size` square.
#[must_use]
pub fn mono_svg(path: SharedString, size: f32) -> Icon {
    Icon::new(path, None).size(px(size)).flex_none()
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Icon {
    /// Steps of 12, 14, 16 and 24px, as gpui-component's icons had.
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl From<Icon> for AnyElement {
    fn from(icon: Icon) -> Self {
        icon.into_any_element()
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let own = self.style.text.color;
        let mut style = self.style;
        if style.size.width.is_none() && style.size.height.is_none() {
            let side = match self.size {
                Some(Size::Size(side)) => side,
                Some(Size::XSmall) => px(12.),
                Some(Size::Small) => px(14.),
                Some(Size::Medium) => px(16.),
                Some(Size::Large) => px(24.),
                // A component renders while its parent lays out, so this is the text around it.
                None => window.text_style().font_size.to_pixels(window.rem_size()),
            };
            style.size.width = Some(side.into());
            style.size.height = Some(side.into());
            if style.flex_shrink.is_none() {
                style.flex_shrink = Some(0.);
            }
        }
        if let Some(transformation) = self.transformation {
            // GPUI's own SVG element applies the transformation; it needs its colour up front,
            // and a component renders while its parent lays out, so the text colour is known.
            let color = own.unwrap_or_else(|| window.text_style().color);
            let mut drawn = svg()
                .path(self.path)
                .with_transformation(transformation)
                .text_color(color);
            *drawn.style() = style;
            drawn.style().text.color = Some(color);
            return drawn.into_any_element();
        }
        let path = self.path;
        let secondary_path = self.secondary_path;
        let secondary_color = self.secondary_color;
        // The colour around it is known while laying out; painting no longer has it.
        let mut drawn = canvas(
            move |_, window, _| own.unwrap_or_else(|| window.text_style().color),
            move |bounds, color, window: &mut Window, cx| {
                if let Some(sec_path) = secondary_path.clone() {
                    let sec_color = secondary_color.unwrap_or_else(|| color.opacity(0.45));
                    if let Err(e) = window.paint_svg(
                        bounds,
                        sec_path.clone(),
                        None,
                        gpui::TransformationMatrix::default(),
                        sec_color,
                        cx,
                    ) {
                        log::warn!(path:% = sec_path, error:% = e; "could not draw {{path}}: {{error}}");
                    }
                }
                if path.is_empty() {
                    return;
                }
                if let Err(e) = window.paint_svg(
                    bounds,
                    path.clone(),
                    None,
                    gpui::TransformationMatrix::default(),
                    color,
                    cx,
                ) {
                    log::warn!(path:%, error:% = e; "could not draw {{path}}: {{error}}");
                }
            },
        );
        *drawn.style() = style;
        drawn.into_any_element()
    }
}
