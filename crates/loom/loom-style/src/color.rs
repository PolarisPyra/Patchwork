use std::error::Error;
use std::fmt;

use loom_core::PropValue;

/// A color in sRGB with straight alpha, each channel from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// A color as hue in degrees, saturation, lightness and alpha.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hsla {
    pub h: f32,
    pub s: f32,
    pub l: f32,
    pub a: f32,
}

/// Why a hex color did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseColorError(pub String);

impl fmt::Display for ParseColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a hex color: {:?}", self.0)
    }
}

impl Error for ParseColorError {}

fn channel(value: f32) -> u8 {
    let scaled = (value.clamp(0., 1.) * 255.).round();
    (0..=u8::MAX)
        .find(|step| f32::from(*step) >= scaled)
        .unwrap_or(u8::MAX)
}

impl Color {
    pub const BLACK: Self = Self::rgba(0., 0., 0., 1.);
    pub const WHITE: Self = Self::rgba(1., 1., 1., 1.);
    pub const TRANSPARENT: Self = Self::rgba(0., 0., 0., 0.);

    #[must_use]
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// From `0xRRGGBBAA`.
    #[must_use]
    pub fn from_u32(packed: u32) -> Self {
        let [r, g, b, a] = packed.to_be_bytes().map(|c| f32::from(c) / 255.);
        Self { r, g, b, a }
    }

    /// As `0xRRGGBBAA`.
    #[must_use]
    pub fn to_u32(self) -> u32 {
        u32::from_be_bytes([self.r, self.g, self.b, self.a].map(channel))
    }

    /// Parses `#rgb`, `#rrggbb` or `#rrggbbaa`, with or without the `#`.
    ///
    /// # Errors
    ///
    /// [`ParseColorError`] for anything else.
    pub fn from_hex(hex: &str) -> Result<Self, ParseColorError> {
        let error = || ParseColorError(hex.to_owned());
        let digits = hex.strip_prefix('#').unwrap_or(hex);
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(error());
        }
        let expanded = match digits.len() {
            3 => digits
                .chars()
                .flat_map(|c| [c, c])
                .chain("ff".chars())
                .collect(),
            6 => format!("{digits}ff"),
            8 => digits.to_owned(),
            _ => return Err(error()),
        };
        u32::from_str_radix(&expanded, 16)
            .ok()
            .map(Self::from_u32)
            .ok_or_else(error)
    }

    /// As `#rrggbb`, or `#rrggbbaa` when not opaque.
    #[must_use]
    pub fn to_hex(self) -> String {
        let packed = self.to_u32();
        if packed & 0xff == 0xff {
            format!("#{:06x}", packed >> 8)
        } else {
            format!("#{packed:08x}")
        }
    }

    #[must_use]
    pub fn to_hsla(self) -> Hsla {
        let max = self.r.max(self.g).max(self.b);
        let min = self.r.min(self.g).min(self.b);
        let l = max.midpoint(min);
        let delta = max - min;
        if delta <= f32::EPSILON {
            return Hsla {
                h: 0.,
                s: 0.,
                l,
                a: self.a,
            };
        }
        let s = delta / (1. - (2. * l - 1.).abs());
        let h = if (max - self.r).abs() <= f32::EPSILON {
            ((self.g - self.b) / delta).rem_euclid(6.)
        } else if (max - self.g).abs() <= f32::EPSILON {
            (self.b - self.r) / delta + 2.
        } else {
            (self.r - self.g) / delta + 4.
        };
        Hsla {
            h: h * 60.,
            s,
            l,
            a: self.a,
        }
    }

    #[must_use]
    #[expect(
        clippy::many_single_char_names,
        reason = "the names of the HSL conversion formula"
    )]
    pub fn from_hsla(hsla: Hsla) -> Self {
        let Hsla { h, s, l, a } = hsla;
        let c = (1. - (2. * l - 1.).abs()) * s.clamp(0., 1.);
        let h = h.rem_euclid(360.) / 60.;
        let x = c * (1. - (h.rem_euclid(2.) - 1.).abs());
        let (r, g, b) = match h {
            h if h < 1. => (c, x, 0.),
            h if h < 2. => (x, c, 0.),
            h if h < 3. => (0., c, x),
            h if h < 4. => (0., x, c),
            h if h < 5. => (x, 0., c),
            _ => (c, 0., x),
        };
        let m = l - c / 2.;
        Self::rgba(r + m, g + m, b + m, a)
    }

    #[must_use]
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// `self` blended `t` of the way to `other`.
    #[must_use]
    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0., 1.);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self::rgba(
            lerp(self.r, other.r),
            lerp(self.g, other.g),
            lerp(self.b, other.b),
            lerp(self.a, other.a),
        )
    }

    /// Lighter by `amount` of lightness, or darker for a negative amount.
    #[must_use]
    pub fn lighten(self, amount: f32) -> Self {
        let mut hsla = self.to_hsla();
        hsla.l = (hsla.l + amount).clamp(0., 1.);
        Self::from_hsla(hsla)
    }
}

impl From<Color> for PropValue {
    fn from(color: Color) -> Self {
        Self::Color(color.to_u32())
    }
}

#[cfg(test)]
mod tests {
    use super::{Color, Hsla};

    #[test]
    fn hex_parses_in_every_form_and_prints_back() {
        assert_eq!(
            Color::from_hex("#f80").map(Color::to_hex),
            Ok("#ff8800".to_owned())
        );
        assert_eq!(
            Color::from_hex("336699").map(Color::to_hex),
            Ok("#336699".to_owned())
        );
        assert_eq!(
            Color::from_hex("#33669980").map(Color::to_u32),
            Ok(0x3366_9980)
        );
        assert_eq!(Color::from_hex("#12345").ok(), None);
        assert_eq!(Color::from_hex("#gggggg").ok(), None);
    }

    #[test]
    fn hsla_round_trips() {
        for hex in [
            "#ff0000", "#00ff00", "#0000ff", "#336699", "#c0ffee", "#808080", "#000000",
        ] {
            let Ok(color) = Color::from_hex(hex) else {
                panic!("{hex} did not parse");
            };
            assert_eq!(Color::from_hsla(color.to_hsla()).to_hex(), hex);
        }
        let red = Color::from_hex("#ff0000").map(Color::to_hsla);
        assert_eq!(
            red,
            Ok(Hsla {
                h: 0.,
                s: 1.,
                l: 0.5,
                a: 1.
            })
        );
    }

    #[test]
    fn mixing_and_lightening_move_toward_the_target() {
        assert_eq!(Color::BLACK.mix(Color::WHITE, 0.5).to_hex(), "#808080");
        assert_eq!(Color::BLACK.lighten(1.).to_hex(), "#ffffff");
        assert_eq!(Color::WHITE.with_alpha(0.).to_hex(), "#ffffff00");
    }
}
