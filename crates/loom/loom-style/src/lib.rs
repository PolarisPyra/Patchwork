//! Colors, typography, borders, shadows, and a style that becomes element properties.

mod color;
mod style;

pub use color::{Color, Hsla, ParseColorError};
pub use style::{Border, Shadow, Style, Typography, Weight};
