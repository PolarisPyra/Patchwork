//! Mixing two colors the way CSS `color-mix(in oklab, ...)` does.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{Hsla, Rgba};

/// Mixes `factor` of `color` with the rest of `other`, in the Oklab color space.
///
/// `factor` is clamped to 0..=1, so 1 gives `color` and 0 gives `other`. Alpha is mixed
/// first and the colors are premultiplied by it, as CSS `color-mix` does.
#[must_use]
pub fn mix_oklab(color: Hsla, other: Hsla, factor: f32) -> Hsla {
    let factor = factor.clamp(0., 1.);
    let inv = 1. - factor;
    let alpha = color.a * factor + other.a * inv;
    if alpha == 0. {
        return Hsla::transparent_black();
    }
    let (l1, a1, b1) = rgb_to_oklab(color.to_rgb());
    let (l2, a2, b2) = rgb_to_oklab(other.to_rgb());
    let mix = |x: f32, y: f32| (x * color.a * factor + y * other.a * inv) / alpha;
    let mut rgb = oklab_to_rgb(mix(l1, l2), mix(a1, a2), mix(b1, b2));
    rgb.a = alpha;
    rgb.into()
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

fn rgb_to_oklab(rgb: Rgba) -> (f32, f32, f32) {
    let (red, green, blue) = (to_linear(rgb.r), to_linear(rgb.g), to_linear(rgb.b));
    let l = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
    let m = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let s = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

fn oklab_to_rgb(l: f32, a: f32, b: f32) -> Rgba {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let channel = |x: f32| from_linear(x).clamp(0., 1.);
    Rgba {
        r: channel(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        g: channel(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        b: channel(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
        a: 1.,
    }
}
