use loom_core::{Element, ElementKind, names};
use loom_layout::{Rect, Size};

/// How an image fills its frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fit {
    /// The whole image shows, letterboxed.
    #[default]
    Contain,
    /// The frame fills, the image cropped.
    Cover,
    /// The image stretches to the frame.
    Fill,
}

impl Fit {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Fill => "fill",
        }
    }
}

#[must_use]
pub fn image(src: &str, alt: &str, fit: Fit) -> Element {
    Element::new(ElementKind::Image)
        .with_prop(names::SRC, src)
        .with_prop(names::LABEL, alt)
        .with_prop("fit", fit.as_str())
}

/// Where an image `natural` in size is drawn in `frame`, centred.
#[must_use]
pub fn fit_rect(natural: Size, frame: Rect, fit: Fit) -> Rect {
    if fit == Fit::Fill || natural.width <= 0. || natural.height <= 0. {
        return frame;
    }
    let sx = frame.width / natural.width;
    let sy = frame.height / natural.height;
    let scale = match fit {
        Fit::Cover => sx.max(sy),
        Fit::Contain | Fit::Fill => sx.min(sy),
    };
    let (width, height) = (natural.width * scale, natural.height * scale);
    Rect::new(
        frame.x + (frame.width - width) / 2.,
        frame.y + (frame.height - height) / 2.,
        width,
        height,
    )
}
