//! Scrolling: what a scrollbar reads from a scroll area, where its thumb sits, when it shows,
//! and which nested area a wheel turn moves.

// Rust guideline compliant 2026-10-09

mod geometry;
mod handle;
mod motion;
mod wheel;

pub use geometry::ThumbGeometry;
pub use handle::{ScrollbarAxis, ScrollbarHandle, max_scroll};
pub use motion::{
    SCROLLBAR_ENTER, SCROLLBAR_EXIT, SCROLLBAR_EXPAND, SCROLLBAR_IDLE, ScrollbarEntrance,
    ScrollbarMode, Visibility, VisibilitySample, WidthAnimation, ease_in_cubic, ease_out_cubic,
};
pub use wheel::{ScrollWheel, last_wheel_turn, sideways_wheel, takes_wheel};
