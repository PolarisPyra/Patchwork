//! An SVG icon, drawn in the text color around it.
//!
//! An icon with a secondary path is duotone: the secondary layer is painted under the primary
//! one, fainter.

use gpui::{App, Hsla, IntoElement, SharedString, StyleRefinement, Window, canvas, prelude::*, px};

/// A one-colour or duotone SVG drawn in the text colour around it, so it follows its button's
/// hover colour. A colour set on the icon itself wins.
#[derive(Debug, IntoElement)]
pub struct Icon {
    path: SharedString,
    secondary_path: Option<SharedString>,
    secondary_color: Option<Hsla>,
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
            style: StyleRefinement::default(),
        }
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

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let own = self.style.text.color;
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
        *drawn.style() = self.style;
        drawn
    }
}
