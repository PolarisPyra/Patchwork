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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_filled_square() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2" fill="#ff0000"/></svg>"##;
        let pixels = rasterize(svg, 4).unwrap_or_default();
        assert_eq!(pixels.len(), 16);
        assert!(pixels.iter().all(|&p| p == 0xFFFF_0000));
    }

    #[test]
    fn refuses_garbage() {
        assert_eq!(rasterize(b"nope", 4), None);
    }
}
