//! Quilt's design tokens: the colors of each palette, the text sizes, fonts and corner radii that
//! follow Settings, the fixed sizes of the bars, and a child drawn in another scheme's colors.
//!
//! Nothing here draws a component; `quilt` builds its components from these.

mod in_scheme;
mod oklab;
mod palette;
mod sizes;

#[doc(inline)]
pub use in_scheme::{InSchemeElement, in_scheme};
#[doc(inline)]
pub use oklab::mix_oklab;
#[doc(inline)]
pub use palette::{InScheme, Theme, applied, apply, border_focus, follow, glass_over, ink_over, theme};
#[doc(inline)]
pub use sizes::{
    ACTIVITY_BAR_W, FONT_MONO, FONT_UI, RADIUS_LG, STATUSBAR_H, TOOLBAR_H, font_mono, font_ui, fs,
    fs_lg, fs_md, fs_sm, fs_xl, fs_xs, fs_xxl, line_height, radius, radius_lg, radius_sm,
    radius_xl, roomy, tabular_figures, text_scale,
};
