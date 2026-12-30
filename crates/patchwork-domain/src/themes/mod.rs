//! Patchwork's appearance as data: color schemes, animated backgrounds, and what the appearance
//! settings come to.
//!
//! The core reads and writes these files and settings; the views draw from them. Nothing here
//! reads a file or the settings itself.

mod applied;
mod backdrop;
mod entry;
mod scene;
mod theme_file;

#[doc(inline)]
pub use applied::{Applied, Density, Paint, Palette, TextSize};
#[doc(inline)]
pub use backdrop::{Backdrop, BackdropChoice, Shown};
#[doc(inline)]
pub use entry::{Entry, SavedScene, Theme, Unreadable};
#[doc(inline)]
pub use scene::{CellSize, Dust, Motion, SceneFile, Scene, Sprite};
#[doc(inline)]
pub use theme_file::{Anchors, Color, Fonts, Overrides, Scheme, ThemeFile};

/// The accents offered in place of a color scheme's own.
pub const ACCENTS: [(&str, u32); 9] = [
    ("Blue", 0x003b_82f6),
    ("Indigo", 0x0063_66f1),
    ("Violet", 0x008b_5cf6),
    ("Pink", 0x00ec_4899),
    ("Red", 0x00ef_4444),
    ("Orange", 0x00f9_7316),
    ("Amber", 0x00f5_9e0b),
    ("Green", 0x0022_c55e),
    ("Teal", 0x0014_b8a6),
];

pub const DENSITIES: [(Density, &str); 3] = [
    (Density::Compact, "Compact"),
    (Density::Comfortable, "Comfortable"),
    (Density::Roomy, "Roomy"),
];
