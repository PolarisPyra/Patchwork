//! Patchwork's look: the palette, sizes, fonts and buttons, a child drawn in another scheme,
//! and the files built into the binary that the window draws with.

// Rust guideline compliant 2026-11-29

mod alert;
mod assets;
mod button;
mod component_theme;
mod divider;
mod in_scheme;
mod measured_list;
mod palette;
mod sizes;

pub use alert::alert_with_actions;
pub use assets::{Assets, asset, fonts};
pub use button::{ACTION_MIN_W, action_button, button};
pub use divider::divider;
pub use in_scheme::{InSchemeElement, in_scheme};
pub use measured_list::{MeasuredList, RenderRow};
#[doc(inline)]
pub use palette::{
    InScheme, Theme, applied, apply, border_focus, follow, glass_over, ink_over, input_placeholder,
    theme,
};
#[doc(inline)]
pub use sizes::{
    ACTIVITY_BAR_W, FONT_MONO, FONT_UI, STATUSBAR_H, TOOLBAR_H, font_mono, font_ui, fs, fs_lg,
    fs_md, fs_sm, fs_xl, fs_xs, fs_xxl, radius, radius_lg, radius_sm, roomy, tabular_figures,
};
