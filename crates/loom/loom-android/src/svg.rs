//! Draws the app's SVG icons into pixels for Java.

// Rust guideline compliant 2026-10-09

use resvg::{tiny_skia, usvg};

/// Draws `svg` into a `side` by `side` square, as ARGB pixels that are not premultiplied,
/// row by row. None when the SVG cannot be read or `side` is zero.
#[must_use]
pub fn rasterize(svg: &[u8], side: u32) -> Option<Vec<u32>> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let bounds = tree.size();
    let scale = (side as f32 / bounds.width()).min(side as f32 / bounds.height());
    let dx = (side as f32 - bounds.width() * scale) / 2.0;
    let dy = (side as f32 - bounds.height() * scale) / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(
        pixmap
            .pixels()
            .iter()
            .map(|pixel| {
                let color = pixel.demultiply();
                (u32::from(color.alpha()) << 24)
                    | (u32::from(color.red()) << 16)
                    | (u32::from(color.green()) << 8)
                    | u32::from(color.blue())
            })
            .collect(),
    )
}
