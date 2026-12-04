use loom_core::{Element, Properties, names};

use crate::color::Color;

/// A font weight from 100 to 900.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Weight(u16);

impl Weight {
    pub const REGULAR: Self = Self(400);
    pub const MEDIUM: Self = Self(500);
    pub const BOLD: Self = Self(700);

    /// The nearest standard weight to `value`.
    #[must_use]
    pub fn new(value: u16) -> Self {
        Self((value.clamp(100, 900) + 50) / 100 * 100)
    }

    #[must_use]
    pub fn get(self) -> u16 {
        self.0
    }
}

/// How text is set.
#[derive(Debug, Clone, PartialEq)]
pub struct Typography {
    pub family: String,
    pub size: f32,
    pub weight: Weight,
    /// Line height as a multiple of the size.
    pub line_height: f32,
}

impl Default for Typography {
    fn default() -> Self {
        Self::body()
    }
}

impl Typography {
    #[must_use]
    pub fn body() -> Self {
        Self {
            family: "system-ui".to_owned(),
            size: 15.,
            weight: Weight::REGULAR,
            line_height: 1.4,
        }
    }

    #[must_use]
    pub fn title() -> Self {
        Self {
            size: 22.,
            weight: Weight::BOLD,
            line_height: 1.2,
            ..Self::body()
        }
    }

    #[must_use]
    pub fn caption() -> Self {
        Self {
            size: 12.,
            ..Self::body()
        }
    }

    #[must_use]
    pub fn line_height_px(&self) -> f32 {
        self.size * self.line_height
    }
}

/// A border around an element, with rounded corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: Color,
    pub radius: f32,
}

/// A drop shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

impl Shadow {
    /// A soft shadow for something raised `elevation` points off the page.
    #[must_use]
    pub fn elevation(elevation: f32) -> Self {
        Self {
            x: 0.,
            y: elevation / 2.,
            blur: elevation * 2.,
            spread: 0.,
            color: Color::BLACK.with_alpha(0.12 + elevation.min(24.) * 0.005),
        }
    }

    /// As CSS `box-shadow` writes it.
    #[must_use]
    pub fn to_css(&self) -> String {
        format!(
            "{}px {}px {}px {}px {}",
            self.x,
            self.y,
            self.blur,
            self.spread,
            self.color.to_hex()
        )
    }
}

/// How an element looks, set as its properties.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Style {
    pub background: Option<Color>,
    pub foreground: Option<Color>,
    pub typography: Option<Typography>,
    pub border: Option<Border>,
    pub shadow: Option<Shadow>,
    pub padding: Option<f32>,
    pub opacity: Option<f32>,
}

impl Style {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    #[must_use]
    pub fn foreground(mut self, color: Color) -> Self {
        self.foreground = Some(color);
        self
    }

    #[must_use]
    pub fn typography(mut self, typography: Typography) -> Self {
        self.typography = Some(typography);
        self
    }

    #[must_use]
    pub fn border(mut self, border: Border) -> Self {
        self.border = Some(border);
        self
    }

    #[must_use]
    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    #[must_use]
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = Some(padding);
        self
    }

    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity.clamp(0., 1.));
        self
    }

    /// `other`'s settings over `self`'s.
    #[must_use]
    pub fn merge(&self, other: &Self) -> Self {
        Self {
            background: other.background.or(self.background),
            foreground: other.foreground.or(self.foreground),
            typography: other.typography.clone().or_else(|| self.typography.clone()),
            border: other.border.or(self.border),
            shadow: other.shadow.or(self.shadow),
            padding: other.padding.or(self.padding),
            opacity: other.opacity.or(self.opacity),
        }
    }

    #[must_use]
    pub fn to_properties(&self) -> Properties {
        let mut props = Properties::new();
        if let Some(color) = self.background {
            props.set("background", color);
        }
        if let Some(color) = self.foreground {
            props.set("foreground", color);
        }
        if let Some(t) = &self.typography {
            props.set("font_family", t.family.as_str());
            props.set(names::FONT_SIZE, t.size);
            props.set("font_weight", i64::from(t.weight.get()));
            props.set("line_height", t.line_height_px());
        }
        if let Some(border) = self.border {
            props.set("border_width", border.width);
            props.set("border_color", border.color);
            props.set("radius", border.radius);
        }
        if let Some(shadow) = self.shadow {
            props.set("shadow", shadow.to_css());
        }
        if let Some(padding) = self.padding {
            props.set(names::PADDING, padding);
        }
        if let Some(opacity) = self.opacity {
            props.set("opacity", opacity);
        }
        props
    }

    /// `element` with this style's properties set on it.
    #[must_use]
    pub fn apply(&self, element: Element) -> Element {
        self.to_properties()
            .iter()
            .fold(element, |element, (name, value)| {
                element.with_prop(name, value.clone())
            })
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, PropValue};

    use super::{Border, Shadow, Style, Typography, Weight};
    use crate::Color;

    #[test]
    fn weights_snap_to_the_nearest_hundred() {
        assert_eq!(Weight::new(449).get(), 400);
        assert_eq!(Weight::new(450).get(), 500);
        assert_eq!(Weight::new(5).get(), 100);
        assert_eq!(Weight::new(2000).get(), 900);
    }

    #[test]
    fn a_style_becomes_properties_and_merges_over_another() {
        let base = Style::new()
            .background(Color::WHITE)
            .padding(8.)
            .typography(Typography::body());
        let accent = Style::new()
            .background(Color::BLACK)
            .border(Border {
                width: 1.,
                color: Color::BLACK,
                radius: 6.,
            })
            .opacity(2.);
        let merged = base.merge(&accent);
        let props = merged.to_properties();
        assert_eq!(
            props.get("background"),
            Some(&PropValue::Color(0x0000_00ff))
        );
        assert_eq!(props.float("padding"), Some(8.));
        assert_eq!(props.float("opacity"), Some(1.));
        assert_eq!(props.float("radius"), Some(6.));
        assert_eq!(props.get("font_weight"), Some(&PropValue::Int(400)));
        let element = merged.apply(Element::new(ElementKind::View));
        assert_eq!(element.props(), &props);
    }

    #[test]
    fn shadows_print_as_css() {
        assert_eq!(Shadow::elevation(4.).to_css(), "0px 2px 8px 0px #00000024");
        assert!((Typography::title().line_height_px() - 26.4).abs() < 0.01);
    }
}
